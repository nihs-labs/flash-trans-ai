//! Integration tests of the `net` layer against local servers (SPEC-027).

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use super::pac::{PAC_TTL, PacCache, PacResolver, parse_pac_result};
use super::proxy::{
    DEFAULT_BYPASS, MapEnv, SystemProxy, SystemProxySource, parse_proxy_url, split_bypass,
};
use super::testutil::*;
use super::*;

const NAMES: &[&str] = &[
    "allowed.test",
    "allowed2.test",
    "ai.corp.test",
    "printer.local",
    "localhost",
];

struct FakeSystem(SystemProxy);
impl SystemProxySource for FakeSystem {
    fn read(&self) -> SystemProxy {
        self.0.clone()
    }
}

struct FakePac {
    calls: Arc<std::sync::atomic::AtomicUsize>,
    answer: Result<String, ()>,
    delay: Duration,
}
impl PacResolver for FakePac {
    fn resolve(&self, _url: &url::Url) -> Result<Vec<ProxyChoice>, ()> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(self.delay);
        self.answer.clone().map(|s| parse_pac_result(&s))
    }
}

struct Rig {
    ca: Ca,
    dns: Arc<CountingDns>,
}

impl Rig {
    fn new() -> Self {
        Self {
            ca: make_ca(),
            dns: Arc::new(CountingDns::default()),
        }
    }

    fn server_cfg(&self) -> Arc<rustls::ServerConfig> {
        server_config(&self.ca, NAMES)
    }

    fn ctx_with(&self, env: &[(&str, String)], sys: SystemProxy, pac: PacCache) -> Arc<NetContext> {
        let env = MapEnv(
            env.iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect(),
        );
        NetContext::with_dns(
            ProxyResolver::new(Arc::new(env), Arc::new(FakeSystem(sys)), pac),
            TrustConfig::PlatformWithExtra(vec![self.ca.der.clone()]),
            self.dns.clone(),
        )
    }

    fn ctx(&self) -> Arc<NetContext> {
        self.ctx_with(&[], SystemProxy::default(), PacCache::none())
    }

    fn client(&self, ctx: Arc<NetContext>, allowed: &[&str]) -> HttpClient {
        HttpClient::with_context(
            ctx,
            HostPolicy::new(
                allowed.iter().map(|s| s.to_string()).collect(),
                NetPolicy::default(),
            ),
            HttpOptions {
                timeout: Some(Duration::from_secs(10)),
                redirect: Redirect::Checked { max: 10 },
                ..HttpOptions::default()
            },
        )
    }
}

fn ok_server_handler(_: &Req) -> Resp {
    Resp::ok("ok")
}

#[tokio::test]
async fn ac_027_31_host_outside_the_allow_list_never_connects() {
    let rig = Rig::new();
    let evil = counter().await;
    let c = rig.client(rig.ctx(), &["allowed.test"]);
    let e = c
        .get(&format!("https://evil.test:{}/x", evil.port()))
        .await
        .unwrap_err();
    assert!(e.is_host_not_allowed());
    assert_eq!(e.host.as_deref(), Some("evil.test"));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(evil.conns.load(Ordering::SeqCst), 0);
    assert_eq!(
        rig.dns.lookups.load(Ordering::SeqCst),
        0,
        "not even resolved"
    );
}

#[tokio::test]
async fn ac_027_32_redirect_out_of_the_allow_list_stops() {
    let rig = Rig::new();
    let evil = counter().await;
    let evil_port = evil.port();
    let srv = tls_server(rig.server_cfg(), move |r| {
        if r.path == "/to-evil" {
            Resp::redirect(&format!("https://evil.test:{evil_port}/x"))
        } else {
            Resp::ok("fine")
        }
    })
    .await;
    let c = rig.client(rig.ctx(), &["allowed.test"]);
    let e = c
        .get(&format!("https://allowed.test:{}/to-evil", srv.port()))
        .await
        .unwrap_err();
    assert!(e.is_host_not_allowed(), "{e}");
    assert_eq!(e.host.as_deref(), Some("evil.test"));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(evil.conns.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn ac_027_32_redirect_between_allowed_hosts_is_followed_up_to_ten_steps() {
    let rig = Rig::new();
    let port = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let p2 = port.clone();
    let srv = tls_server(rig.server_cfg(), move |r| {
        let hop: usize = r.path.trim_start_matches("/hop/").parse().unwrap_or(0);
        if r.path.starts_with("/hop/") && hop < 5 {
            let host = if hop.is_multiple_of(2) {
                "allowed2.test"
            } else {
                "allowed.test"
            };
            Resp::redirect(&format!(
                "https://{host}:{}/hop/{}",
                p2.load(Ordering::SeqCst),
                hop + 1
            ))
        } else if r.path == "/loop" {
            Resp::redirect(&format!(
                "https://allowed.test:{}/loop",
                p2.load(Ordering::SeqCst)
            ))
        } else {
            Resp::ok("done")
        }
    })
    .await;
    port.store(srv.port() as usize, Ordering::SeqCst);
    let c = rig.client(rig.ctx(), &["allowed.test", "allowed2.test"]);
    let r = c
        .get(&format!("https://allowed.test:{}/hop/0", srv.port()))
        .await
        .unwrap();
    assert_eq!(r.text().await.unwrap(), "done");
    // Endless redirects stop at 10 steps.
    let e = c
        .get(&format!("https://allowed.test:{}/loop", srv.port()))
        .await
        .unwrap_err();
    assert!(!e.is_host_not_allowed());
    assert!(srv.request_count() < 20, "{}", srv.request_count());
}

#[tokio::test]
async fn ac_027_35_loopback_client_never_uses_a_proxy_and_only_127_0_0_1() {
    let proxy = http_proxy(ProxyBehavior::Tunnel).await;
    let side = plain_server(|_| Resp::ok("{\"status\":\"ok\"}")).await;
    // SAFETY: only this test touches these variables; other tests give their
    // clients explicit proxy settings and `no_proxy()`.
    unsafe {
        std::env::set_var("HTTP_PROXY", format!("http://127.0.0.1:{}", proxy.port()));
        std::env::set_var("ALL_PROXY", format!("http://127.0.0.1:{}", proxy.port()));
    }
    let c = LoopbackClient::new();
    let r = c
        .get(&format!("http://127.0.0.1:{}/health", side.port()))
        .unwrap()
        .send()
        .await
        .unwrap();
    // SAFETY: see above.
    unsafe {
        std::env::remove_var("HTTP_PROXY");
        std::env::remove_var("ALL_PROXY");
    }
    assert_eq!(r.status(), 200);
    assert_eq!(side.request_count(), 1);
    assert_eq!(proxy.conns.load(Ordering::SeqCst), 0);
    for bad in [
        "http://localhost:1/x",
        "http://10.0.0.1:1/x",
        "https://127.0.0.1:1/x",
        "http://evil.test/x",
    ] {
        assert!(c.get(bad).is_err(), "{bad}");
        assert!(c.post(bad).is_err(), "{bad}");
    }
}

#[tokio::test]
async fn ac_027_64_loopback_ignores_manual_proxy_and_pac() {
    let rig = Rig::new();
    let proxy = http_proxy(ProxyBehavior::Tunnel).await;
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let pac = PacCache::new(
        Arc::new(FakePac {
            calls: calls.clone(),
            answer: Ok(format!("PROXY 127.0.0.1:{}", proxy.port())),
            delay: Duration::ZERO,
        }),
        Duration::from_secs(5),
        PAC_TTL,
    );
    let ctx = rig.ctx_with(
        &[("HTTPS_PROXY", format!("http://127.0.0.1:{}", proxy.port()))],
        SystemProxy {
            pac_enabled: true,
            ..SystemProxy::default()
        },
        pac,
    );
    ctx.set_proxy(ProxyConfig::manual(
        parse_proxy_url(&format!("127.0.0.1:{}", proxy.port())).unwrap(),
        vec![],
    ));
    let side = plain_server(|_| Resp::ok("ok")).await;
    let r = LoopbackClient::new()
        .get(&format!("http://127.0.0.1:{}/health", side.port()))
        .unwrap()
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(proxy.conns.load(Ordering::SeqCst), 0);
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn ac_027_36_allowed_host_goes_through_the_proxy_and_others_never_touch_it() {
    let rig = Rig::new();
    let proxy = http_proxy(ProxyBehavior::Tunnel).await;
    let srv = tls_server(rig.server_cfg(), ok_server_handler).await;
    let evil = counter().await;
    let ctx = rig.ctx_with(
        &[("HTTPS_PROXY", format!("http://127.0.0.1:{}", proxy.port()))],
        SystemProxy::default(),
        PacCache::none(),
    );
    let c = rig.client(ctx, &["allowed.test"]);
    let r = c
        .get(&format!("https://allowed.test:{}/a", srv.port()))
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(
        proxy.connects.lock().unwrap()[0].target,
        format!("allowed.test:{}", srv.port())
    );
    let before = proxy.conns.load(Ordering::SeqCst);
    let e = c
        .get(&format!("https://evil.test:{}/a", evil.port()))
        .await
        .unwrap_err();
    assert!(e.is_host_not_allowed());
    assert_eq!(
        proxy.conns.load(Ordering::SeqCst),
        before,
        "proxy untouched"
    );
    assert_eq!(evil.conns.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn ac_027_63_disallowed_host_never_reaches_the_pac_or_the_proxy() {
    let rig = Rig::new();
    let proxy = http_proxy(ProxyBehavior::Tunnel).await;
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let pac = PacCache::new(
        Arc::new(FakePac {
            calls: calls.clone(),
            answer: Ok(format!("PROXY 127.0.0.1:{}", proxy.port())),
            delay: Duration::ZERO,
        }),
        Duration::from_secs(5),
        PAC_TTL,
    );
    let ctx = rig.ctx_with(
        &[],
        SystemProxy {
            pac_enabled: true,
            ..SystemProxy::default()
        },
        pac,
    );
    let c = rig.client(ctx.clone(), &["allowed.test"]);
    assert!(
        c.get("https://evil.test/x")
            .await
            .unwrap_err()
            .is_host_not_allowed()
    );
    ctx.set_proxy(ProxyConfig::manual(
        parse_proxy_url(&format!("127.0.0.1:{}", proxy.port())).unwrap(),
        vec![],
    ));
    assert!(
        c.get("https://evil.test/x")
            .await
            .unwrap_err()
            .is_host_not_allowed()
    );
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert_eq!(proxy.conns.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn ac_027_50_trusts_the_os_store_plus_extra_ca_and_nothing_else() {
    let rig = Rig::new();
    let srv = tls_server(rig.server_cfg(), ok_server_handler).await;
    let url = format!("https://allowed.test:{}/a", srv.port());
    let c = rig.client(rig.ctx(), &["allowed.test"]);
    assert_eq!(c.get(&url).await.unwrap().status(), 200);
    assert_eq!(srv.request_count(), 1);
    // The same server without the test CA in the trust store.
    let bare = NetContext::with_dns(
        ProxyResolver::new(
            Arc::new(MapEnv::default()),
            Arc::new(FakeSystem(SystemProxy::default())),
            PacCache::none(),
        ),
        TrustConfig::Platform,
        rig.dns.clone(),
    );
    let c2 = rig.client(bare, &["allowed.test"]);
    let e = c2.get(&url).await.unwrap_err();
    assert_eq!(e.kind, NetKind::Tls, "{e}");
    assert_eq!(srv.request_count(), 1, "no HTTP request reached the server");
}

#[tokio::test]
async fn ac_027_54_mode_none_goes_direct_whatever_the_environment_says() {
    let rig = Rig::new();
    let proxy = http_proxy(ProxyBehavior::Tunnel).await;
    let srv = tls_server(rig.server_cfg(), ok_server_handler).await;
    let ctx = rig.ctx_with(
        &[("HTTPS_PROXY", format!("http://127.0.0.1:{}", proxy.port()))],
        SystemProxy {
            https: parse_proxy_url(&format!("127.0.0.1:{}", proxy.port())),
            ..SystemProxy::default()
        },
        PacCache::none(),
    );
    ctx.set_proxy(ProxyConfig::none());
    let c = rig.client(ctx, &["allowed.test"]);
    let r = c
        .get(&format!("https://allowed.test:{}/a", srv.port()))
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(proxy.conns.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn ac_027_55_manual_http_proxy_sends_basic_auth_to_the_proxy_only() {
    let rig = Rig::new();
    let proxy = http_proxy(ProxyBehavior::Tunnel).await;
    let srv = tls_server(rig.server_cfg(), ok_server_handler).await;
    let ctx = rig.ctx();
    let mut ep = parse_proxy_url(&format!("127.0.0.1:{}", proxy.port())).unwrap();
    ep.username = Some("u".into());
    ep.password = Some("p@ss:1".into());
    ctx.set_proxy(ProxyConfig::manual(ep, vec![]));
    let c = rig.client(ctx, &["allowed.test"]);
    let r = c
        .get(&format!("https://allowed.test:{}/a", srv.port()))
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let con = proxy.connects.lock().unwrap()[0].clone();
    assert_eq!(con.target, format!("allowed.test:{}", srv.port()));
    use base64::Engine;
    let want = format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode("u:p@ss:1")
    );
    assert_eq!(con.header("proxy-authorization"), Some(want.as_str()));
    let seen = srv.requests.lock().unwrap()[0].clone();
    assert!(seen.header("proxy-authorization").is_none());
    let allowed = [
        "host",
        "user-agent",
        "accept",
        "accept-encoding",
        "if-none-match",
        "range",
        "content-type",
        "content-length",
    ];
    for (k, _) in &seen.headers {
        assert!(
            allowed.contains(&k.to_ascii_lowercase().as_str()),
            "header {k}"
        );
    }
}

#[tokio::test]
async fn ac_027_56_socks5_authenticates_and_the_proxy_resolves_the_name() {
    let rig = Rig::new();
    let socks = socks5_proxy().await;
    let srv = tls_server(rig.server_cfg(), ok_server_handler).await;
    let ctx = rig.ctx();
    let mut ep = parse_proxy_url(&format!("socks5://127.0.0.1:{}", socks.addr.port())).unwrap();
    ep.username = Some("user".into());
    ep.password = Some("pw:1".into());
    ctx.set_proxy(ProxyConfig::manual(ep, vec![]));
    let c = rig.client(ctx, &["allowed.test"]);
    let r = c
        .get(&format!("https://allowed.test:{}/a", srv.port()))
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let con = socks.connects.lock().unwrap()[0].clone();
    assert_eq!(con.auth, Some(("user".into(), "pw:1".into())));
    assert_eq!(con.atyp, 3, "domain name, resolved by the proxy");
    assert_eq!(con.host, "allowed.test");
    assert_eq!(
        rig.dns.lookups.load(Ordering::SeqCst),
        0,
        "no local DNS lookup"
    );
}

#[tokio::test]
async fn ac_027_60_pac_list_is_tried_in_order_and_remembered() {
    let rig = Rig::new();
    let p2 = http_proxy(ProxyBehavior::Tunnel).await;
    let dead = closed_port();
    let srv = tls_server(rig.server_cfg(), ok_server_handler).await;
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let pac = PacCache::new(
        Arc::new(FakePac {
            calls: calls.clone(),
            answer: Ok(format!(
                "PROXY 127.0.0.1:{dead}; PROXY 127.0.0.1:{}; DIRECT",
                p2.port()
            )),
            delay: Duration::ZERO,
        }),
        Duration::from_secs(5),
        PAC_TTL,
    );
    let ctx = rig.ctx_with(
        &[],
        SystemProxy {
            pac_enabled: true,
            ..SystemProxy::default()
        },
        pac,
    );
    let c = rig.client(ctx, &["allowed.test"]);
    let url = format!("https://allowed.test:{}/a", srv.port());
    let t = Instant::now();
    assert_eq!(c.get(&url).await.unwrap().status(), 200);
    assert!(t.elapsed() < Duration::from_secs(4), "{:?}", t.elapsed());
    assert_eq!(p2.connect_count(), 1);
    assert_eq!(c.get(&url).await.unwrap().status(), 200);
    assert_eq!(p2.connect_count(), 2);
    assert_eq!(calls.load(Ordering::SeqCst), 1, "PAC evaluated once");
}

#[tokio::test]
async fn ac_027_60_all_pac_proxies_down_falls_back_to_direct() {
    let rig = Rig::new();
    let srv = tls_server(rig.server_cfg(), ok_server_handler).await;
    let pac = PacCache::new(
        Arc::new(FakePac {
            calls: Arc::new(Default::default()),
            answer: Ok(format!(
                "PROXY 127.0.0.1:{}; PROXY 127.0.0.1:{}",
                closed_port(),
                closed_port()
            )),
            delay: Duration::ZERO,
        }),
        Duration::from_secs(5),
        PAC_TTL,
    );
    let ctx = rig.ctx_with(
        &[],
        SystemProxy {
            pac_enabled: true,
            ..SystemProxy::default()
        },
        pac,
    );
    let c = rig.client(ctx, &["allowed.test"]);
    let r = c
        .get(&format!("https://allowed.test:{}/a", srv.port()))
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
}

#[tokio::test]
async fn ac_027_61_pac_failure_is_a_proxy_error_when_direct_fails_too() {
    let rig = Rig::new();
    let pac = PacCache::new(
        Arc::new(FakePac {
            calls: Arc::new(Default::default()),
            answer: Err(()),
            delay: Duration::ZERO,
        }),
        Duration::from_secs(5),
        PAC_TTL,
    );
    let ctx = rig.ctx_with(
        &[],
        SystemProxy {
            pac_enabled: true,
            ..SystemProxy::default()
        },
        pac,
    );
    let c = rig.client(ctx, &["allowed.test"]);
    let e = c
        .get(&format!("https://allowed.test:{}/a", closed_port()))
        .await
        .unwrap_err();
    assert_eq!(e.kind, NetKind::Proxy);
    assert_eq!(e.detail, Some("pac_failed"));
    assert!(
        !e.to_string().contains("allowed.test:"),
        "no URL in the error"
    );
}

#[tokio::test]
async fn ac_027_66_manual_bypass_goes_direct_other_hosts_use_the_proxy() {
    let rig = Rig::new();
    let proxy = http_proxy(ProxyBehavior::Tunnel).await;
    let srv = tls_server(rig.server_cfg(), ok_server_handler).await;
    let ctx = rig.ctx();
    ctx.set_proxy(ProxyConfig::manual(
        parse_proxy_url(&format!("127.0.0.1:{}", proxy.port())).unwrap(),
        split_bypass(DEFAULT_BYPASS),
    ));
    let c = rig.client(ctx, &["printer.local", "ai.corp.test"]);
    let r = c
        .get(&format!("https://printer.local:{}/a", srv.port()))
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(proxy.connect_count(), 0, "*.local goes direct");
    let r = c
        .get(&format!("https://ai.corp.test:{}/a", srv.port()))
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(
        proxy.connects.lock().unwrap()[0].target,
        format!("ai.corp.test:{}", srv.port())
    );
}

#[tokio::test]
async fn ac_027_67_ntlm_only_proxy_is_reported_and_not_retried_forever() {
    let rig = Rig::new();
    let proxy = http_proxy(ProxyBehavior::Reject407(vec!["NTLM", "Negotiate"])).await;
    let ctx = rig.ctx();
    ctx.set_proxy(ProxyConfig::manual(
        parse_proxy_url(&format!("127.0.0.1:{}", proxy.port())).unwrap(),
        vec![],
    ));
    let c = rig.client(ctx, &["allowed.test"]);
    let e = c.get("https://allowed.test:4433/a").await.unwrap_err();
    assert_eq!(e.kind, NetKind::Proxy);
    assert_eq!(e.detail, Some("auth_unsupported"));
    assert!(proxy.connect_count() <= 2, "{}", proxy.connect_count());
}

#[tokio::test]
async fn ac_027_67_basic_407_means_credentials_needed() {
    let rig = Rig::new();
    let proxy = http_proxy(ProxyBehavior::Reject407(vec!["Basic realm=\"corp\""])).await;
    let ctx = rig.ctx();
    ctx.set_proxy(ProxyConfig::manual(
        parse_proxy_url(&format!("127.0.0.1:{}", proxy.port())).unwrap(),
        vec![],
    ));
    let c = rig.client(ctx, &["allowed.test"]);
    let e = c.get("https://allowed.test:4433/a").await.unwrap_err();
    assert_eq!(e.kind, NetKind::Proxy);
    assert_eq!(e.detail, Some("auth_required"));
    assert!(proxy.connect_count() <= 2);
}

#[tokio::test]
async fn ac_027_68_new_requests_use_the_new_proxy_in_flight_ones_keep_the_old() {
    let rig = Rig::new();
    let proxy = http_proxy(ProxyBehavior::Tunnel).await;
    let srv = tls_server(rig.server_cfg(), |r| {
        if r.path == "/slow" {
            Resp::ok("slow").delayed(Duration::from_millis(700))
        } else {
            Resp::ok("fast")
        }
    })
    .await;
    let ctx = rig.ctx();
    ctx.set_proxy(ProxyConfig::none());
    let c = rig.client(ctx.clone(), &["allowed.test"]);
    let slow_url = format!("https://allowed.test:{}/slow", srv.port());
    let c2 = c.clone();
    let slow = tokio::spawn(async move { c2.get(&slow_url).await.map(|r| r.status().as_u16()) });
    tokio::time::sleep(Duration::from_millis(250)).await;
    // Save a proxy while the first request is running.
    ctx.set_proxy(ProxyConfig::manual(
        parse_proxy_url(&format!("127.0.0.1:{}", proxy.port())).unwrap(),
        vec![],
    ));
    let t = Instant::now();
    let r = c
        .get(&format!("https://allowed.test:{}/fast", srv.port()))
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert!(t.elapsed() < Duration::from_secs(1));
    assert_eq!(
        proxy.connect_count(),
        1,
        "the new request went through the new proxy"
    );
    assert_eq!(slow.await.unwrap().unwrap(), 200);
    assert_eq!(
        proxy.connect_count(),
        1,
        "the old one finished on the old path"
    );
}

#[tokio::test]
async fn ac_027_42_requests_carry_only_the_known_headers_whatever_the_proxy() {
    let rig = Rig::new();
    let proxy = http_proxy(ProxyBehavior::Tunnel).await;
    let srv = tls_server(rig.server_cfg(), ok_server_handler).await;
    let ctx = rig.ctx();
    let c = rig.client(ctx.clone(), &["allowed.test"]);
    let url = format!(
        "https://allowed.test:{}/version-policy.signed.json?platform=darwin",
        srv.port()
    );
    c.send(reqwest::Method::GET, &url, |r| {
        r.header("if-none-match", "\"x\"")
    })
    .await
    .unwrap();
    ctx.set_proxy(ProxyConfig::manual(
        parse_proxy_url(&format!("127.0.0.1:{}", proxy.port())).unwrap(),
        vec![],
    ));
    c.send(reqwest::Method::GET, &url, |r| {
        r.header("if-none-match", "\"x\"")
    })
    .await
    .unwrap();
    let reqs = srv.requests.lock().unwrap().clone();
    assert_eq!(reqs.len(), 2);
    let names = |r: &Req| {
        let mut v: Vec<String> = r
            .headers
            .iter()
            .map(|(k, _)| k.to_ascii_lowercase())
            .collect();
        v.sort();
        v
    };
    assert_eq!(names(&reqs[0]), names(&reqs[1]));
    assert_eq!(reqs[0].path, reqs[1].path);
    let allowed = [
        "host",
        "user-agent",
        "accept",
        "accept-encoding",
        "if-none-match",
        "range",
        "content-type",
        "content-length",
    ];
    for n in names(&reqs[0]) {
        assert!(allowed.contains(&n.as_str()), "{n}");
    }
}

#[tokio::test]
async fn ac_027_37_package_url_outside_the_allow_list_is_refused_before_any_request() {
    use super::updater::{check_download_url, updater_proxy};
    let evil = counter().await;
    let policy = HostPolicy::new(vec!["dl.example.org".into()], NetPolicy::default());
    let url = format!("https://evil.test:{}/pkg.tar.gz", evil.port());
    let e = check_download_url(&policy, &url).unwrap_err();
    assert!(e.is_host_not_allowed());
    assert_eq!(e.host.as_deref(), Some("evil.test"));
    let rig = Rig::new();
    assert!(updater_proxy(&rig.ctx(), &policy, &url).await.is_err());
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(evil.conns.load(Ordering::SeqCst), 0);
    assert!(check_download_url(&policy, "https://dl.example.org/a.tar.gz").is_ok());
}

fn pac_for(answer: &str) -> PacCache {
    PacCache::new(
        Arc::new(FakePac {
            calls: Arc::new(Default::default()),
            answer: Ok(answer.into()),
            delay: Duration::ZERO,
        }),
        Duration::from_secs(5),
        PAC_TTL,
    )
}

#[tokio::test]
async fn ac_027_65_updater_gets_the_proxy_resolved_for_the_package_url() {
    use super::updater::updater_proxy;
    let rig = Rig::new();
    let policy = HostPolicy::new(vec!["dl.example.org".into()], NetPolicy::default());
    let url = "https://dl.example.org/pkg.tar.gz";
    // none: no proxy
    let ctx = rig.ctx();
    ctx.set_proxy(ProxyConfig::none());
    assert_eq!(updater_proxy(&ctx, &policy, url).await.unwrap(), None);
    // manual: the user's proxy
    let mut ep = parse_proxy_url("proxy.corp:3128").unwrap();
    ep.username = Some("u".into());
    ep.password = Some("p".into());
    ctx.set_proxy(ProxyConfig::manual(ep, vec![]));
    let p = updater_proxy(&ctx, &policy, url).await.unwrap().unwrap();
    assert_eq!((p.host_str(), p.port()), (Some("proxy.corp"), Some(3128)));
    assert_eq!(p.username(), "u");
    // system + PAC: the first proxy the PAC named
    let sys = SystemProxy {
        pac_enabled: true,
        ..SystemProxy::default()
    };
    let ctx = rig.ctx_with(&[], sys.clone(), pac_for("PROXY p1:8080; DIRECT"));
    let p = updater_proxy(&ctx, &policy, url).await.unwrap().unwrap();
    assert_eq!(p.host_str(), Some("p1"));
    // PAC says DIRECT first: no proxy
    let ctx = rig.ctx_with(&[], sys, pac_for("DIRECT"));
    assert_eq!(updater_proxy(&ctx, &policy, url).await.unwrap(), None);
}

#[tokio::test]
async fn ac_027_71_connection_test_goes_through_the_draft_configuration() {
    use super::probe;
    let rig = Rig::new();
    let proxy = http_proxy(ProxyBehavior::Tunnel).await;
    let srv = tls_server(rig.server_cfg(), |r| {
        if r.path == "/version-policy.signed.json" {
            Resp::ok("ok")
        } else {
            Resp {
                status: 404,
                ..Resp::ok("")
            }
        }
    })
    .await;
    // The test runs on the allow-list of the API host (allowed.test here).
    let api = format!("https://allowed.test:{}", srv.port());
    // direct
    let ctx = rig.ctx();
    ctx.set_proxy(ProxyConfig::none());
    let r = probe::run(ctx, &api).await;
    assert!(r.ok, "{r:?}");
    assert_eq!(r.via, Some("direct"));
    assert!(r.ms.is_some());
    // via the draft proxy
    let ctx = rig.ctx();
    ctx.set_proxy(ProxyConfig::manual(
        parse_proxy_url(&format!("127.0.0.1:{}", proxy.port())).unwrap(),
        vec![],
    ));
    let r = probe::run(ctx, &api).await;
    assert!(r.ok, "{r:?}");
    assert_eq!(r.via, Some("proxy"));
    assert_eq!(
        r.proxy.as_deref(),
        Some(format!("127.0.0.1:{}", proxy.port()).as_str())
    );
    // The server saw GET /version-policy.signed.json, no body, only the usual headers.
    let reqs = srv.requests.lock().unwrap().clone();
    assert_eq!(reqs.len(), 2);
    for q in &reqs {
        assert_eq!(
            (q.method.as_str(), q.path.as_str()),
            ("GET", "/version-policy.signed.json")
        );
        assert!(q.body.is_empty());
        for (k, _) in &q.headers {
            let k = k.to_ascii_lowercase();
            assert!(
                ["host", "user-agent", "accept", "accept-encoding"].contains(&k.as_str()),
                "{k}"
            );
        }
    }
}

#[tokio::test]
async fn ac_027_71_connection_test_reports_failures_by_kind_without_raw_text() {
    use super::probe;
    let rig = Rig::new();
    // NTLM-only proxy
    let ntlm = http_proxy(ProxyBehavior::Reject407(vec!["NTLM"])).await;
    let ctx = rig.ctx();
    ctx.set_proxy(ProxyConfig::manual(
        parse_proxy_url(&format!("127.0.0.1:{}", ntlm.port())).unwrap(),
        vec![],
    ));
    let r = probe::run(ctx, "https://allowed.test:4433").await;
    assert!(!r.ok);
    assert_eq!(
        (r.kind, r.detail),
        (Some("proxy"), Some("auth_unsupported"))
    );
    // Nothing listens (offline)
    let r = probe::run(
        rig.ctx(),
        &format!("https://allowed.test:{}", closed_port()),
    )
    .await;
    assert_eq!(r.kind, Some("offline"));
    // TLS: the test CA is not trusted
    let srv = tls_server(rig.server_cfg(), ok_server_handler).await;
    let bare = NetContext::with_dns(
        ProxyResolver::new(
            Arc::new(MapEnv::default()),
            Arc::new(FakeSystem(SystemProxy::default())),
            PacCache::none(),
        ),
        TrustConfig::Platform,
        rig.dns.clone(),
    );
    let r = probe::run(bare, &format!("https://allowed.test:{}", srv.port())).await;
    assert_eq!(r.kind, Some("tls"));
    // JSON has no URL and no raw error
    let text = serde_json::to_string(&r).unwrap();
    assert!(
        !text.contains("allowed.test") && !text.contains("http"),
        "{text}"
    );
}

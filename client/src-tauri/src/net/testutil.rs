//! Test fixtures for the `net` layer: a CA (rcgen), a recording HTTPS server,
//! HTTP CONNECT and SOCKS5 proxies, a counting resolver (SPEC-027 §7).

use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

pub struct Ca {
    pub der: Vec<u8>,
    issuer: Issuer<'static, KeyPair>,
}

pub fn make_ca() -> Ca {
    let key = KeyPair::generate().expect("ca key");
    let mut params = CertificateParams::new(Vec::<String>::new()).expect("ca params");
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params
        .distinguished_name
        .push(DnType::CommonName, "FlashTransAI test CA");
    let cert = params.self_signed(&key).expect("ca cert");
    let der = cert.der().to_vec();
    Ca {
        der,
        issuer: Issuer::new(params, key),
    }
}

pub fn server_config(ca: &Ca, names: &[&str]) -> Arc<rustls::ServerConfig> {
    let key = KeyPair::generate().expect("leaf key");
    let params = CertificateParams::new(names.iter().map(|s| s.to_string()).collect::<Vec<_>>())
        .expect("leaf params");
    let leaf = params.signed_by(&key, &ca.issuer).expect("leaf cert");
    let chain = vec![leaf.der().clone()];
    let key_der = rustls::pki_types::PrivateKeyDer::Pkcs8(
        rustls::pki_types::PrivatePkcs8KeyDer::from(key.serialize_der()),
    );
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut cfg = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("versions")
        .with_no_client_auth()
        .with_single_cert(chain, key_der)
        .expect("server cert");
    cfg.alpn_protocols = vec![b"http/1.1".to_vec()];
    Arc::new(cfg)
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct Req {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Req {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Clone)]
pub struct Resp {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub delay: Duration,
}

impl Resp {
    pub fn ok(body: &str) -> Self {
        Self {
            status: 200,
            headers: Vec::new(),
            body: body.as_bytes().to_vec(),
            delay: Duration::ZERO,
        }
    }

    pub fn redirect(location: &str) -> Self {
        Self {
            status: 302,
            headers: vec![("Location".into(), location.into())],
            body: Vec::new(),
            delay: Duration::ZERO,
        }
    }

    pub fn delayed(mut self, d: Duration) -> Self {
        self.delay = d;
        self
    }
}

type Handler = Arc<dyn Fn(&Req) -> Resp + Send + Sync>;

/// Counts what reached it. `conns` = accepted TCP connections, `requests` =
/// complete HTTP requests seen after the TLS handshake.
#[derive(Clone)]
pub struct Server {
    pub addr: SocketAddr,
    pub conns: Arc<AtomicUsize>,
    pub requests: Arc<Mutex<Vec<Req>>>,
}

impl Server {
    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    pub fn request_count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }
}

async fn read_head<S: AsyncReadExt + Unpin>(s: &mut S) -> Option<(Vec<u8>, Vec<u8>)> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 2048];
    loop {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let rest = buf.split_off(pos + 4);
            return Some((buf, rest));
        }
        let n = s.read(&mut tmp).await.ok()?;
        if n == 0 || buf.len() > 64 * 1024 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
    }
}

type Head = (String, String, Vec<(String, String)>);

fn parse_head(head: &[u8]) -> Option<Head> {
    let text = String::from_utf8_lossy(head);
    let mut lines = text.split("\r\n");
    let first = lines.next()?;
    let mut it = first.split(' ');
    let method = it.next()?.to_string();
    let path = it.next()?.to_string();
    let headers = lines
        .filter(|l| !l.is_empty())
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .collect();
    Some((method, path, headers))
}

async fn serve_http<S: AsyncReadExt + AsyncWriteExt + Unpin>(
    mut s: S,
    requests: Arc<Mutex<Vec<Req>>>,
    handler: Handler,
) {
    let Some((head, mut body)) = read_head(&mut s).await else {
        return;
    };
    let Some((method, path, headers)) = parse_head(&head) else {
        return;
    };
    let want: usize = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(0);
    let mut tmp = [0u8; 2048];
    while body.len() < want {
        match s.read(&mut tmp).await {
            Ok(0) | Err(_) => break,
            Ok(n) => body.extend_from_slice(&tmp[..n]),
        }
    }
    let req = Req {
        method,
        path,
        headers,
        body,
    };
    let resp = handler(&req);
    requests.lock().unwrap().push(req);
    if !resp.delay.is_zero() {
        tokio::time::sleep(resp.delay).await;
    }
    let mut out = format!(
        "HTTP/1.1 {} X\r\nContent-Length: {}\r\nConnection: close\r\n",
        resp.status,
        resp.body.len()
    );
    for (k, v) in &resp.headers {
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    out.push_str("\r\n");
    let _ = s.write_all(out.as_bytes()).await;
    let _ = s.write_all(&resp.body).await;
    let _ = s.shutdown().await;
}

/// HTTPS server on 127.0.0.1 with a random port.
pub async fn tls_server(
    cfg: Arc<rustls::ServerConfig>,
    handler: impl Fn(&Req) -> Resp + Send + Sync + 'static,
) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let srv = Server {
        addr,
        conns: Arc::new(AtomicUsize::new(0)),
        requests: Arc::new(Mutex::new(Vec::new())),
    };
    let handler: Handler = Arc::new(handler);
    let acceptor = tokio_rustls::TlsAcceptor::from(cfg);
    let (conns, requests) = (srv.conns.clone(), srv.requests.clone());
    tokio::spawn(async move {
        loop {
            let Ok((tcp, _)) = listener.accept().await else {
                return;
            };
            conns.fetch_add(1, Ordering::SeqCst);
            let (acceptor, handler, requests) =
                (acceptor.clone(), handler.clone(), requests.clone());
            tokio::spawn(async move {
                if let Ok(tls) = acceptor.accept(tcp).await {
                    serve_http(tls, requests, handler).await;
                }
            });
        }
    });
    srv
}

/// Accepts and counts connections, answers nothing.
pub async fn counter() -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let srv = Server {
        addr,
        conns: Arc::new(AtomicUsize::new(0)),
        requests: Arc::new(Mutex::new(Vec::new())),
    };
    let conns = srv.conns.clone();
    tokio::spawn(async move {
        loop {
            let Ok((s, _)) = listener.accept().await else {
                return;
            };
            conns.fetch_add(1, Ordering::SeqCst);
            drop(s);
        }
    });
    srv
}

/// Plain HTTP server (the "sidecar" of the loopback tests).
pub async fn plain_server(handler: impl Fn(&Req) -> Resp + Send + Sync + 'static) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let srv = Server {
        addr,
        conns: Arc::new(AtomicUsize::new(0)),
        requests: Arc::new(Mutex::new(Vec::new())),
    };
    let handler: Handler = Arc::new(handler);
    let (conns, requests) = (srv.conns.clone(), srv.requests.clone());
    tokio::spawn(async move {
        loop {
            let Ok((tcp, _)) = listener.accept().await else {
                return;
            };
            conns.fetch_add(1, Ordering::SeqCst);
            tokio::spawn(serve_http(tcp, requests.clone(), handler.clone()));
        }
    });
    srv
}

#[derive(Debug, Clone)]
pub struct Connect {
    pub target: String,
    pub headers: Vec<(String, String)>,
}

impl Connect {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Clone)]
pub enum ProxyBehavior {
    /// Answer 200 and pipe to `127.0.0.1:<port of the target>`.
    Tunnel,
    /// Answer 407 with these `Proxy-Authenticate` values.
    Reject407(Vec<&'static str>),
}

#[derive(Clone)]
pub struct HttpProxy {
    pub addr: SocketAddr,
    pub conns: Arc<AtomicUsize>,
    pub connects: Arc<Mutex<Vec<Connect>>>,
}

impl HttpProxy {
    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    pub fn connect_count(&self) -> usize {
        self.connects.lock().unwrap().len()
    }
}

pub async fn http_proxy(mode: ProxyBehavior) -> HttpProxy {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let p = HttpProxy {
        addr,
        conns: Arc::new(AtomicUsize::new(0)),
        connects: Arc::new(Mutex::new(Vec::new())),
    };
    let (conns, connects) = (p.conns.clone(), p.connects.clone());
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = listener.accept().await else {
                return;
            };
            conns.fetch_add(1, Ordering::SeqCst);
            let (mode, connects) = (mode.clone(), connects.clone());
            tokio::spawn(async move {
                let Some((head, _rest)) = read_head(&mut s).await else {
                    return;
                };
                let Some((method, target, headers)) = parse_head(&head) else {
                    return;
                };
                if method != "CONNECT" {
                    let _ = s
                        .write_all(b"HTTP/1.1 400 Bad\r\nContent-Length: 0\r\n\r\n")
                        .await;
                    return;
                }
                connects.lock().unwrap().push(Connect {
                    target: target.clone(),
                    headers,
                });
                match mode {
                    ProxyBehavior::Reject407(schemes) => {
                        let mut out =
                            String::from("HTTP/1.1 407 Proxy Authentication Required\r\n");
                        for sch in schemes {
                            out.push_str(&format!("Proxy-Authenticate: {sch}\r\n"));
                        }
                        out.push_str("Content-Length: 0\r\nConnection: close\r\n\r\n");
                        let _ = s.write_all(out.as_bytes()).await;
                    }
                    ProxyBehavior::Tunnel => {
                        let port: u16 = target
                            .rsplit(':')
                            .next()
                            .and_then(|p| p.parse().ok())
                            .unwrap_or(443);
                        let Ok(mut up) = TcpStream::connect(("127.0.0.1", port)).await else {
                            let _ = s
                                .write_all(b"HTTP/1.1 502 Bad\r\nContent-Length: 0\r\n\r\n")
                                .await;
                            return;
                        };
                        let _ = s
                            .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                            .await;
                        let _ = tokio::io::copy_bidirectional(&mut s, &mut up).await;
                    }
                }
            });
        }
    });
    p
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct SocksConnect {
    pub atyp: u8,
    pub host: String,
    pub port: u16,
    pub auth: Option<(String, String)>,
}

#[derive(Clone)]
pub struct Socks5 {
    pub addr: SocketAddr,
    pub connects: Arc<Mutex<Vec<SocksConnect>>>,
}

pub async fn socks5_proxy() -> Socks5 {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let p = Socks5 {
        addr,
        connects: Arc::new(Mutex::new(Vec::new())),
    };
    let connects = p.connects.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = listener.accept().await else {
                return;
            };
            let connects = connects.clone();
            tokio::spawn(async move {
                let _ = socks_session(&mut s, connects).await;
            });
        }
    });
    p
}

async fn socks_session(s: &mut TcpStream, connects: Arc<Mutex<Vec<SocksConnect>>>) -> Option<()> {
    let mut hdr = [0u8; 2];
    s.read_exact(&mut hdr).await.ok()?;
    let mut methods = vec![0u8; hdr[1] as usize];
    s.read_exact(&mut methods).await.ok()?;
    let mut auth = None;
    if methods.contains(&2) {
        s.write_all(&[5, 2]).await.ok()?;
        let mut v = [0u8; 2];
        s.read_exact(&mut v).await.ok()?;
        let mut user = vec![0u8; v[1] as usize];
        s.read_exact(&mut user).await.ok()?;
        let mut pl = [0u8; 1];
        s.read_exact(&mut pl).await.ok()?;
        let mut pass = vec![0u8; pl[0] as usize];
        s.read_exact(&mut pass).await.ok()?;
        auth = Some((
            String::from_utf8_lossy(&user).into_owned(),
            String::from_utf8_lossy(&pass).into_owned(),
        ));
        s.write_all(&[1, 0]).await.ok()?;
    } else {
        s.write_all(&[5, 0]).await.ok()?;
    }
    let mut req = [0u8; 4];
    s.read_exact(&mut req).await.ok()?;
    let atyp = req[3];
    let host = match atyp {
        3 => {
            let mut l = [0u8; 1];
            s.read_exact(&mut l).await.ok()?;
            let mut name = vec![0u8; l[0] as usize];
            s.read_exact(&mut name).await.ok()?;
            String::from_utf8_lossy(&name).into_owned()
        }
        1 => {
            let mut ip = [0u8; 4];
            s.read_exact(&mut ip).await.ok()?;
            std::net::Ipv4Addr::from(ip).to_string()
        }
        _ => return None,
    };
    let mut port = [0u8; 2];
    s.read_exact(&mut port).await.ok()?;
    let port = u16::from_be_bytes(port);
    connects.lock().unwrap().push(SocksConnect {
        atyp,
        host,
        port,
        auth,
    });
    let mut up = TcpStream::connect(("127.0.0.1", port)).await.ok()?;
    s.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await.ok()?;
    let _ = tokio::io::copy_bidirectional(s, &mut up).await;
    Some(())
}

/// Maps every name to 127.0.0.1 and counts the lookups.
#[derive(Default)]
pub struct CountingDns {
    pub lookups: AtomicUsize,
    pub names: Mutex<Vec<String>>,
}

impl reqwest::dns::Resolve for CountingDns {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        self.lookups.fetch_add(1, Ordering::SeqCst);
        self.names.lock().unwrap().push(name.as_str().to_string());
        Box::pin(async {
            let addrs: reqwest::dns::Addrs =
                Box::new(std::iter::once(SocketAddr::from(([127, 0, 0, 1], 0))));
            Ok(addrs)
        })
    }
}

/// A port nothing listens on.
pub fn closed_port() -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    l.local_addr().expect("addr").port()
}

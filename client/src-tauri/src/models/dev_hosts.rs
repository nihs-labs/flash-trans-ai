//! Host ceiling of the model catalog for dev builds (SPEC-017 §6.8, AC-017-23, AC-017-24).

use super::catalog::NetPolicy;

/// The host a dev build adds to the built-in allow-list: the local pack server.
/// `localhost`, `::1` and LAN addresses stay refused.
const DEV_PACK_HOST: &str = "127.0.0.1";

/// Hosts the catalog may use, and the net policy to apply to them.
///
/// `debug == false` returns `builtin` unchanged (release builds keep the strict
/// rule). `debug == true` appends the loopback host (once) and allows plain
/// `http` to loopback. Pure on purpose: it never reads the environment, so
/// tests cover both branches whatever the profile of the test build.
pub fn dev_catalog_hosts(builtin: &[String], debug: bool) -> (Vec<String>, NetPolicy) {
    let mut hosts = builtin.to_vec();
    if debug && !hosts.iter().any(|h| h == DEV_PACK_HOST) {
        hosts.push(DEV_PACK_HOST.to_string());
    }
    (
        hosts,
        NetPolicy {
            allow_loopback_http: debug,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn builtin() -> Vec<String> {
        crate::models::Catalog::parse(crate::models::BUILTIN_CATALOG, NetPolicy::default())
            .unwrap()
            .0
            .hosts
            .allowed()
            .to_vec()
    }

    #[test]
    fn ac_017_23_release_keeps_the_builtin_hosts_exactly() {
        let b = builtin();
        assert_eq!(b.len(), 3, "{b:?}");
        let (hosts, net) = dev_catalog_hosts(&b, false);
        assert_eq!(hosts, b);
        assert!(!hosts.iter().any(|h| h == "127.0.0.1"));
        assert!(!net.allow_loopback_http);
    }

    #[test]
    fn ac_017_24_debug_adds_exactly_one_loopback_host() {
        let b = builtin();
        let (hosts, net) = dev_catalog_hosts(&b, true);
        assert_eq!(hosts.len(), 4);
        assert_eq!(&hosts[..3], &b[..]);
        assert_eq!(hosts[3], "127.0.0.1");
        for other in ["localhost", "::1", "[::1]"] {
            assert!(!hosts.iter().any(|h| h == other));
        }
        assert!(net.allow_loopback_http);
        // Idempotent when already present.
        let (again, _) = dev_catalog_hosts(&hosts, true);
        assert_eq!(again, hosts);
    }
}

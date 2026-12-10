//! Where `tracing` events go (SPEC-027 AC-027-61, SPEC-034).
//!
//! The app has no log file (SPEC-034): events are written to stderr next to
//! the `eprintln!("[tag] ...")` diagnostics. Default level is `warn`;
//! `FLASHTRANS_LOG` overrides it (e.g. `FLASHTRANS_LOG=debug`). Call sites
//! must never put screen content, secrets or URLs in events (ADR-004).

use std::io;

use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::MakeWriter;

/// Env var holding an `EnvFilter` directive that overrides the default level.
pub const LOG_ENV: &str = "FLASHTRANS_LOG";

fn filter() -> EnvFilter {
    EnvFilter::try_from_env(LOG_ENV).unwrap_or_else(|_| EnvFilter::new("warn"))
}

fn build<W>(writer: W, filter: EnvFilter) -> impl tracing::Subscriber + Send + Sync
where
    W: for<'a> MakeWriter<'a> + Send + Sync + 'static,
{
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(writer)
        .with_ansi(false)
        .finish()
}

/// Installs the stderr subscriber. Safe to call twice (second call is a no-op).
pub fn init() {
    let _ = tracing::subscriber::set_global_default(build(io::stderr, filter()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Buf(Arc<Mutex<Vec<u8>>>);
    impl io::Write for Buf {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.0
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    impl<'a> MakeWriter<'a> for Buf {
        type Writer = Buf;
        fn make_writer(&'a self) -> Buf {
            self.clone()
        }
    }

    #[test]
    fn ac_027_61_pac_unusable_is_logged_without_url() {
        let buf = Buf::default();
        let sub = build(buf.clone(), EnvFilter::new("warn"));
        tracing::subscriber::with_default(sub, || {
            tracing::warn!("PAC unusable");
            tracing::debug!("hidden below the default level");
        });
        let out = String::from_utf8(buf.0.lock().unwrap().clone()).unwrap();
        assert!(out.contains("WARN"), "{out}");
        assert!(out.contains("PAC unusable"), "{out}");
        assert!(!out.contains("hidden"), "{out}");
        assert!(!out.contains("http"), "{out}");
    }

    #[test]
    fn ac_027_61_pac_unusable_call_site_has_no_url_field() {
        let src = include_str!("net/proxy.rs");
        assert!(src.contains("tracing::warn!(\"PAC unusable\")"));
    }
}

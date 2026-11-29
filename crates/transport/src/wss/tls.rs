//! The link's TLS and which plain addresses may be dialled.

use std::sync::Arc;

use rustls::ClientConfig;
use rustls_platform_verifier::BuilderVerifierExt as _;

/// A client configuration over ring whose certificates are checked by the system's own verifier
/// (`rustls-platform-verifier`: Security.framework's trust on macOS, the system's store under
/// webpki on Linux), so a self-hosted service behind a private CA the machine trusts is
/// reached; there are no roots of our own beside it. TLS 1.2 and 1.3 as rustls's safe defaults;
/// no ALPN, as a WebSocket upgrade is HTTP/1.1. Made for each dial, so a change to the system's
/// store counts at the next one.
///
/// # Errors
/// rustls's, if ring offers none of the default protocol versions (it offers both), or the
/// verifier's, if the system's store cannot be used.
pub(super) fn client_config() -> Result<Arc<ClientConfig>, rustls::Error> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .with_platform_verifier()?
        .with_no_client_auth();
    Ok(Arc::new(config))
}

/// This machine, as an address names it (`localhost`, `127.x.x.x`, `[::1]`): the only hosts a
/// plain `ws://` is dialled to.
pub(super) fn loopback(host: &str) -> bool {
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    bare.eq_ignore_ascii_case("localhost")
        || bare == "::1"
        || bare
            .parse::<std::net::Ipv4Addr>()
            .is_ok_and(|address| address.is_loopback())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_this_machine_is_loopback() {
        for host in ["localhost", "LocalHost", "127.0.0.1", "127.9.8.7", "[::1]"] {
            assert!(loopback(host), "{host}");
        }
        for host in [
            "example.com",
            "10.0.0.1",
            "[::2]",
            "localhost.example",
            "128.0.0.1",
        ] {
            assert!(!loopback(host), "{host}");
        }
    }

    #[test]
    fn the_configuration_builds_over_ring() {
        assert!(client_config().is_ok());
    }
}

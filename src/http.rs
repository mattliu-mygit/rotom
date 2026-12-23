//! The HTTP client Slack's and Devin's APIs share.
//!
//! It verifies certificates with macOS's own TLS (Security.framework, through native-tls) against
//! the system trust store. Behind a corporate TLS-inspecting proxy, the proxy re-signs HTTPS for
//! hosts such as `example.slack.com` with a CA installed in that store, and a client with its own
//! root list, such as rustls with webpki roots, refuses those certificates.
//! On Linux native-tls is OpenSSL, with the system's trust store too.

use std::time::Duration;

use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

/// How long one request may take, connecting included.
const TIMEOUT: Duration = Duration::from_secs(30);

/// An agent that returns every HTTP status as a response, so callers read Slack's and Devin's
/// error bodies.
pub fn agent() -> Agent {
    Agent::config_builder()
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .timeout_global(Some(TIMEOUT))
        .http_status_as_error(false)
        .user_agent(concat!("rotom/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

/// `base`, or in a debug build the URL the environment variable `test_variable` holds, so tests
/// point Rotom at fake servers on 127.0.0.1. A release build ignores the variable.
pub fn base_url(base: &str, test_variable: &str) -> String {
    #[cfg(debug_assertions)]
    if let Ok(url) = std::env::var(test_variable) {
        return url.trim_end_matches('/').to_owned();
    }
    let _ = test_variable;
    base.trim_end_matches('/').to_owned()
}

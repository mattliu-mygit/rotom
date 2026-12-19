//! The hosts Devin's web app answers on: `app.devin.ai`, and an enterprise deployment's own
//! `<name>.devinenterprise.com`. A session link on any of them counts, whatever the `devin_url`
//! setting says, since Devin's pull requests and Slack messages hold both kinds; the setting
//! names the one Rotom's Chrome opens.

/// Devin's own host.
pub const APP: &str = "app.devin.ai";
/// What an enterprise deployment's host ends with.
const ENTERPRISE: &str = ".devinenterprise.com";

/// Whether `host` is one of Devin's: `app.devin.ai`, or `<name>.devinenterprise.com` with
/// `<name>` one label of lowercase letters, digits, and `-`, as the `devin_url` setting allows.
pub fn is_devin(host: &str) -> bool {
    host == APP
        || host.strip_suffix(ENTERPRISE).is_some_and(|name| {
            !name.is_empty()
                && name
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

/// The host that ends `text`: its last run of letters, digits, `.`, and `-`, such as
/// `app.devin.ai` for `<https://app.devin.ai`.
pub fn ending(text: &str) -> &str {
    let length = text
        .bytes()
        .rev()
        .take_while(|b| b.is_ascii_alphanumeric() || *b == b'.' || *b == b'-')
        .count();
    &text[text.len() - length..]
}

/// The host of `url` when it is a plain `https://` origin on one of Devin's hosts, a trailing `/`
/// allowed, such as `example.devinenterprise.com` for `https://example.devinenterprise.com/`.
pub fn of_origin(url: &str) -> Option<&str> {
    let host = url.strip_prefix("https://")?;
    let host = host.strip_suffix('/').unwrap_or(host);
    is_devin(host).then_some(host)
}

/// The address of Devin's API for the web app at `devin_url`: `https://api.devin.ai` for
/// app.devin.ai, `https://api.devinenterprise.com` for the shared enterprise app at
/// app.devinenterprise.com, and a dedicated deployment's own
/// `https://api.<name>.devinenterprise.com`, as Devin's enterprise quick start says to use in
/// place of api.devin.ai.
pub fn api_of(devin_url: &str) -> String {
    match of_origin(devin_url) {
        Some(APP) | None => "https://api.devin.ai".to_owned(),
        Some(SHARED_ENTERPRISE) => "https://api.devinenterprise.com".to_owned(),
        Some(host) => format!("https://api.{host}"),
    }
}

/// The enterprise web app Devin hosts for customers without a dedicated deployment.
const SHARED_ENTERPRISE: &str = "app.devinenterprise.com";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dedicated_deployment_has_its_own_api_address() {
        assert_eq!(api_of("https://app.devin.ai"), "https://api.devin.ai");
        assert_eq!(
            api_of("https://app.devinenterprise.com"),
            "https://api.devinenterprise.com"
        );
        assert_eq!(
            api_of("https://example.devinenterprise.com/"),
            "https://api.example.devinenterprise.com"
        );
    }

    #[test]
    fn devins_hosts_are_app_devin_ai_and_one_label_on_devinenterprise_com() {
        for host in [
            "app.devin.ai",
            "example.devinenterprise.com",
            "a-1.devinenterprise.com",
        ] {
            assert!(is_devin(host), "{host}");
        }
        for host in [
            "devin.ai",
            "xapp.devin.ai",
            "app.devin.ai.evil.example",
            "devinenterprise.com",
            ".devinenterprise.com",
            "a.b.devinenterprise.com",
            "Example.devinenterprise.com",
            "example.devinenterprise.com.evil.example",
            "exampledevinenterprise.com",
        ] {
            assert!(!is_devin(host), "{host}");
        }
    }

    #[test]
    fn the_host_ending_a_text_stops_at_the_first_other_character() {
        assert_eq!(ending("<https://app.devin.ai"), "app.devin.ai");
        assert_eq!(
            ending("see example.devinenterprise.com"),
            "example.devinenterprise.com"
        );
        assert_eq!(ending("é"), "");
        assert_eq!(ending(""), "");
    }

    #[test]
    fn only_a_plain_https_origin_on_a_devin_host_has_one() {
        assert_eq!(of_origin("https://app.devin.ai"), Some("app.devin.ai"));
        assert_eq!(
            of_origin("https://example.devinenterprise.com/"),
            Some("example.devinenterprise.com")
        );
        for url in [
            "http://app.devin.ai",
            "https://app.devin.ai/sessions",
            "https://app.devin.ai//",
            "https://app.devin.ai:8443",
            "https://example.devinenterprise.com\n      - https://evil.example",
            "https://evil.example",
            "",
        ] {
            assert_eq!(of_origin(url), None, "{url:?}");
        }
    }
}

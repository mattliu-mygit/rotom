//! The link swap rule: find the Devin session links in a Slack message's text, and build the text
//! with each one replaced by the GitHub pull requests its session opened, joined by `, ` when a
//! session opened several.
//!
//! A session link is `https://<host>/sessions/<id>` on any of Devin's hosts (`devin_host.rs`):
//! `app.devin.ai`, or an enterprise deployment's `<name>.devinenterprise.com`, whatever the
//! `devin_url` setting says. Slack's API gives links as `<https://app.devin.ai/sessions/abc>` or
//! `<https://app.devin.ai/sessions/abc|label>`; the rule replaces that whole token with `<pr>`, so a
//! label that described the session doesn't stay on the pull request. A bare URL, which the API
//! rarely returns, is replaced by the pull request's URL.

use std::collections::BTreeMap;
use std::ops::Range;

use crate::{devin_host, mark};

/// What comes between a Devin host and a session's ID in its link.
const SESSION_PATH: &str = "/sessions/";

/// One Devin session link in a message.
#[derive(Debug, PartialEq)]
pub struct Link {
    /// The link as written, such as `https://app.devin.ai/sessions/abc?tab=pr`.
    pub url: String,
    /// The session's ID, without Devin's `devin-` prefix, such as `abc`.
    pub session: String,
    /// The bytes of the text the swap replaces: the link, with its `<…>` around it if it has one.
    span: Range<usize>,
}

/// The Devin session links in `text`, in order; none when Rotom already edited it.
pub fn links(text: &str) -> Vec<Link> {
    if mark::has_mark(text) {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = text[from..].find(SESSION_PATH).map(|at| from + at) {
        let after_path = at + SESSION_PATH.len();
        let id_end = after_path
            + text[after_path..]
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
                .unwrap_or(text.len() - after_path);
        from = id_end;
        let host = devin_host::ending(&text[..at]);
        let session = text[after_path..id_end].trim_start_matches("devin-");
        // Devin's IDs are hex; one starting with `-` would read as a flag where a command takes it.
        if !devin_host::is_devin(host) || session.is_empty() || session.starts_with('-') {
            continue;
        }
        let host_at = at - host.len();
        let start = ["https://", "http://"]
            .into_iter()
            .find(|scheme| text[..host_at].ends_with(scheme))
            .map_or(host_at, |scheme| host_at - scheme.len());
        // The rest of the URL, such as `/`, `?tab=pr`, or `#top`, up to whitespace or Slack's `|`
        // and `>`.
        let end = id_end
            + text[id_end..]
                .find(|c: char| c.is_whitespace() || c == '|' || c == '>')
                .unwrap_or(text.len() - id_end);
        let closing = text[end..].find('>').map(|offset| end + offset + 1);
        let span = match closing {
            Some(closing) if text[..start].ends_with('<') && !text[end..closing].contains('<') => {
                start - 1..closing
            }
            _ => start..end,
        };
        from = from.max(span.end);
        found.push(Link {
            url: text[start..end].to_owned(),
            session: session.to_owned(),
            span,
        });
    }
    found
}

/// `text` with each link whose session `prs` maps to pull requests' URLs replaced by them, and the
/// Rotom AI edit mark as its last line. None when no link was replaced, such as when Rotom already
/// edited the message or no session has a pull request.
pub fn swap(text: &str, prs: &BTreeMap<String, Vec<String>>) -> Option<String> {
    let mut swapped = String::with_capacity(text.len());
    let mut copied = 0;
    for link in links(text) {
        let Some(prs) = prs.get(&link.session).filter(|prs| !prs.is_empty()) else {
            continue;
        };
        swapped.push_str(&text[copied..link.span.start]);
        let wrapped = text[link.span.clone()].starts_with('<');
        let replacement = prs
            .iter()
            .map(|pr| {
                if wrapped {
                    format!("<{pr}>")
                } else {
                    pr.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        swapped.push_str(&replacement);
        copied = link.span.end;
    }
    if copied == 0 {
        return None;
    }
    swapped.push_str(&text[copied..]);
    Some(mark::append(&swapped, mark::EDITED))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PR_7: &str = "https://github.com/example-org/widgets/pull/7";
    const PR_8: &str = "https://github.com/example-org/widgets/pull/8";

    fn prs(pairs: &[(&str, &str)]) -> BTreeMap<String, Vec<String>> {
        pairs
            .iter()
            .map(|(session, pr)| (session.to_string(), vec![pr.to_string()]))
            .collect()
    }

    fn sessions(text: &str) -> Vec<String> {
        links(text).into_iter().map(|link| link.session).collect()
    }

    #[test]
    fn several_links_are_each_swapped_and_the_mark_is_added() {
        let text = "Fixed in <https://app.devin.ai/sessions/aaa1> and \
                    <https://app.devin.ai/sessions/bbb2|the follow-up>, see both";
        assert_eq!(sessions(text), ["aaa1", "bbb2"]);
        assert_eq!(
            swap(text, &prs(&[("aaa1", PR_7), ("bbb2", PR_8)])).unwrap(),
            format!("Fixed in <{PR_7}> and <{PR_8}>, see both\n_edited by Rotom AI_")
        );
    }

    #[test]
    fn a_session_that_opened_a_stack_is_swapped_for_all_of_its_prs() {
        let stack = BTreeMap::from([("aaa1".to_owned(), vec![PR_7.to_owned(), PR_8.to_owned()])]);
        assert_eq!(
            swap("Stack: <https://app.devin.ai/sessions/aaa1>", &stack).unwrap(),
            format!("Stack: <{PR_7}>, <{PR_8}>\n_edited by Rotom AI_")
        );
        assert_eq!(
            swap("Stack: https://app.devin.ai/sessions/aaa1", &stack).unwrap(),
            format!("Stack: {PR_7}, {PR_8}\n_edited by Rotom AI_")
        );
    }

    #[test]
    fn a_trailing_slash_query_or_fragment_belongs_to_the_link() {
        for url in [
            "https://app.devin.ai/sessions/aaa1/",
            "https://app.devin.ai/sessions/aaa1?tab=pr",
            "https://app.devin.ai/sessions/devin-aaa1#top",
        ] {
            let text = format!("PR: <{url}>");
            let found = links(&text);
            assert_eq!(found.len(), 1, "{url}");
            assert_eq!(found[0].url, url);
            assert_eq!(found[0].session, "aaa1");
            assert_eq!(
                swap(&text, &prs(&[("aaa1", PR_7)])).unwrap(),
                format!("PR: <{PR_7}>\n_edited by Rotom AI_"),
                "{url}"
            );
        }
    }

    #[test]
    fn a_bare_link_is_replaced_by_the_pull_requests_url() {
        let text = "see https://app.devin.ai/sessions/aaa1 now";
        assert_eq!(
            swap(text, &prs(&[("aaa1", PR_7)])).unwrap(),
            format!("see {PR_7} now\n_edited by Rotom AI_")
        );
    }

    #[test]
    fn the_same_session_twice_is_swapped_twice() {
        let text = "<https://app.devin.ai/sessions/aaa1> <https://app.devin.ai/sessions/aaa1/>";
        assert_eq!(sessions(text), ["aaa1", "aaa1"]);
        assert_eq!(
            swap(text, &prs(&[("aaa1", PR_7)])).unwrap(),
            format!("<{PR_7}> <{PR_7}>\n_edited by Rotom AI_")
        );
    }

    #[test]
    fn a_session_with_no_pull_request_keeps_its_link() {
        let text = "<https://app.devin.ai/sessions/aaa1> <https://app.devin.ai/sessions/bbb2>";
        assert_eq!(
            swap(text, &prs(&[("bbb2", PR_8)])).unwrap(),
            format!("<https://app.devin.ai/sessions/aaa1> <{PR_8}>\n_edited by Rotom AI_")
        );
        assert_eq!(swap(text, &prs(&[])), None);
    }

    #[test]
    fn text_already_swapped_has_nothing_to_swap() {
        let swapped = swap(
            "<https://app.devin.ai/sessions/aaa1>",
            &prs(&[("aaa1", PR_7)]),
        )
        .unwrap();
        assert!(links(&swapped).is_empty());
        assert_eq!(swap(&swapped, &prs(&[("aaa1", PR_7)])), None);
        // A link Rotom left, since its session had no pull request, stays once marked.
        let partly = "<https://app.devin.ai/sessions/aaa1>\n_edited by Rotom AI_";
        assert!(links(partly).is_empty());
    }

    #[test]
    fn text_with_no_session_link_has_none() {
        assert!(links("see https://app.devin.ai/settings and app.devin.ai/sessions/").is_empty());
        assert!(links("app.devin.ai/sessions/é and app.devin.ai/sessions/").is_empty());
        assert!(links("").is_empty());
        // An ID that would read as a flag where a command takes it, such as gh's --web.
        assert!(
            links("https://app.devin.ai/sessions/--web and app.devin.ai/sessions/devin---web")
                .is_empty()
        );
    }

    #[test]
    fn an_enterprise_hosts_session_links_count_in_every_form() {
        let host = "https://example.devinenterprise.com";
        let text = format!(
            "Fixed in <{host}/sessions/aaa1|the session>, <{host}/sessions/devin-bbb2?tab=pr>, \
             and {host}/sessions/aaa1/ too"
        );
        let found = links(&text);
        assert_eq!(sessions(&text), ["aaa1", "bbb2", "aaa1"]);
        assert_eq!(found[1].url, format!("{host}/sessions/devin-bbb2?tab=pr"));
        assert_eq!(
            swap(&text, &prs(&[("aaa1", PR_7), ("bbb2", PR_8)])).unwrap(),
            format!("Fixed in <{PR_7}>, <{PR_8}>, and {PR_7} too\n_edited by Rotom AI_")
        );
        // Without a scheme, the link starts at the host.
        assert_eq!(
            links("see example.devinenterprise.com/sessions/aaa1")[0].url,
            "example.devinenterprise.com/sessions/aaa1"
        );
        // Marked text is left alone, as on app.devin.ai.
        assert!(links(&format!("<{host}/sessions/aaa1>\n_edited by Rotom AI_")).is_empty());
    }

    #[test]
    fn a_sessions_path_on_another_host_is_no_devin_link() {
        for text in [
            "https://evil.example/sessions/aaa1",
            "https://devinenterprise.com/sessions/aaa1",
            "https://a.b.devinenterprise.com/sessions/aaa1",
            "https://example.devinenterprise.com.evil.example/sessions/aaa1",
            "https://app.devin.ai.evil.example/sessions/aaa1",
            "https://example.devinenterprise.com/org/x/sessions/aaa1",
        ] {
            assert!(links(text).is_empty(), "{text}");
        }
    }
}

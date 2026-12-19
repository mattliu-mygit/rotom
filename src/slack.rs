//! Slack's Web API, called as Matt with the browser session pair from the Keychain.

pub mod activity;
pub mod client;
pub mod read;
pub mod search;
pub mod threads;
pub mod write;

use serde_json::Value;

pub use client::{Error, Slack};

use crate::tasks::Reason;

/// Something in Slack's Activity or Threads view that pinged Matt, as the view names it: which
/// message, and who pinged when the view says so. The poll reads the message's text and names.
#[derive(Debug, PartialEq)]
pub struct Ping {
    pub reason: Reason,
    pub channel: String,
    /// The message that pinged: the mention, the DM, the newest reply in a thread, or Matt's
    /// message someone reacted to.
    pub ts: String,
    /// The thread's parent `ts` when the message is a reply in a thread.
    pub thread_ts: Option<String>,
    /// The user ID of who pinged, when the view names one.
    pub author: Option<String>,
    /// A reaction's emoji name, such as `tada`.
    pub reaction: Option<String>,
}

/// The unread pings one of Slack's views lists, newest first.
pub struct Unread {
    pub pings: Vec<Ping>,
    /// Whether Rotom read the view to its end. False when it stopped at its page limit, or at a
    /// cursor that didn't move, so a ping missing from `pings` may still be unread in Slack.
    pub complete: bool,
    /// The followed threads the view showed read, as `(channel, thread_ts)`: read in Slack
    /// however far Rotom got through the view. The Activity view lists no read items.
    pub read_threads: Vec<(String, String)>,
}

/// The address of the message `ts` in `channel`, built the way Slack builds its permalinks:
/// `<workspace>/archives/<channel>/p<ts without its dot>`, with `?thread_ts=<parent>&cid=<channel>`
/// for a reply. Rotom builds it rather than asking `chat.getPermalink`, which saves a call per
/// ping and keeps every link on the workspace's own address, the only one `open` accepts.
pub fn permalink(workspace_url: &str, channel: &str, ts: &str, thread_ts: Option<&str>) -> String {
    let mut link = format!(
        "{}/archives/{channel}/p{}",
        workspace_url.trim_end_matches('/'),
        ts.replace('.', "")
    );
    if let Some(thread_ts) = thread_ts.filter(|thread_ts| *thread_ts != ts) {
        link.push_str(&format!("?thread_ts={thread_ts}&cid={channel}"));
    }
    link
}

/// `value` when it is a Slack conversation or user ID, such as `C0123ABC` or `U0123ABC`; anything
/// else, such as a missing field, is None. Rotom puts these IDs in task IDs and links.
fn id(value: &Value) -> Option<String> {
    let text = value.as_str()?;
    let ok = !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit());
    ok.then(|| text.to_owned())
}

/// `value` when it is a Slack `ts`, such as `1700000000.000100`.
fn ts(value: &Value) -> Option<String> {
    let text = value.as_str()?;
    let (seconds, fraction) = text.split_once('.')?;
    let digits = |part: &str| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit());
    (digits(seconds) && digits(fraction)).then(|| text.to_owned())
}

/// A `ts` as numbers to compare, so `1700000000.000100` sorts after `1700000000.000099`.
pub fn ts_order(ts: &str) -> Option<(u64, u64)> {
    let (seconds, fraction) = ts.split_once('.')?;
    Some((seconds.parse().ok()?, fraction.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_permalink_names_the_message_and_a_replys_thread() {
        assert_eq!(
            permalink(
                "https://example.slack.com/",
                "C1",
                "1700000000.000100",
                None
            ),
            "https://example.slack.com/archives/C1/p1700000000000100"
        );
        assert_eq!(
            permalink(
                "https://example.slack.com",
                "C1",
                "1700000000.000200",
                Some("1700000000.000100")
            ),
            "https://example.slack.com/archives/C1/p1700000000000200?thread_ts=1700000000.000100&cid=C1"
        );
    }

    #[test]
    fn ids_and_timestamps_are_checked() {
        assert_eq!(id(&json!("C0123ABC")), Some("C0123ABC".into()));
        for bad in [json!("../x"), json!(""), json!("c1"), json!(5), Value::Null] {
            assert_eq!(id(&bad), None, "{bad}");
        }
        assert_eq!(
            ts(&json!("1700000000.000100")),
            Some("1700000000.000100".into())
        );
        for bad in [json!("1700000000"), json!("17.x"), json!(".1"), json!(1.5)] {
            assert_eq!(ts(&bad), None, "{bad}");
        }
        assert!(ts_order("1700000000.000100") > ts_order("1700000000.000099"));
    }
}

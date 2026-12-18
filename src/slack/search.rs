//! Finding Matt's messages with Devin session links through `search.messages`.
//!
//! Slack's search filters by date, not time: `after:2026-12-16` keeps messages from Dec 17 on, in
//! the account's time zone. So Rotom asks from two days before `since`, which covers any time zone,
//! sorts newest first, and keeps the messages whose `ts` is at or after `since`. Slack returns one
//! match for messages "in close proximity", and its docs don't say how soon a new message becomes
//! searchable; the poll's look-back (`poll.rs`) covers the second.

use jiff::{Timestamp, ToSpan};
use serde_json::Value;

use super::{Error, Slack};

/// What Rotom searches for: Matt's messages that mention a Devin session link.
const QUERY: &str = "from:me \"app.devin.ai/sessions\"";
/// Matches per page, Slack's maximum.
const PAGE_SIZE: &str = "100";
/// At most this many pages per poll, newest first; older matches wait for the next poll.
const MAX_PAGES: u64 = 5;

/// One of Matt's messages that search found.
pub struct Message {
    pub channel: String,
    /// How a row names the conversation: `#name`, `a DM`, or `a group DM`.
    pub channel_label: String,
    pub ts: String,
    /// The thread's parent `ts` when the message is a reply in a thread.
    pub thread_ts: Option<String>,
    pub permalink: String,
    pub text: String,
}

/// Matt's messages with Devin session links sent at or after `since`, newest first.
pub fn devin_link_messages(slack: &Slack, since: Timestamp) -> Result<Vec<Message>, Error> {
    let day = (since - 48.hours())
        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .date()
        .to_string();
    let query = format!("{QUERY} after:{day}");
    let mut messages = Vec::new();
    for page in 1..=MAX_PAGES {
        let page_text = page.to_string();
        let answer = slack.call(
            "search.messages",
            &[
                ("query", &query),
                ("sort", "timestamp"),
                ("sort_dir", "desc"),
                ("count", PAGE_SIZE),
                ("page", &page_text),
            ],
        )?;
        let matches = answer["messages"]["matches"].as_array();
        let mut reached_since = false;
        for found in matches.into_iter().flatten() {
            let Some(message) = message(found) else {
                continue;
            };
            if ts_seconds(&message.ts).is_none_or(|ts| ts < since.as_second()) {
                reached_since = true;
                continue;
            }
            messages.push(message);
        }
        let pages = answer["messages"]["paging"]["pages"].as_u64().unwrap_or(1);
        if reached_since || page >= pages {
            break;
        }
    }
    Ok(messages)
}

fn message(found: &Value) -> Option<Message> {
    let channel = &found["channel"];
    let channel_label = label(channel)?;
    let ts = found["ts"].as_str()?.to_owned();
    let permalink = found["permalink"].as_str().unwrap_or_default().to_owned();
    Some(Message {
        channel: channel["id"].as_str()?.to_owned(),
        channel_label,
        thread_ts: thread_ts(&permalink).filter(|thread| *thread != ts),
        ts,
        permalink,
        text: found["text"].as_str()?.to_owned(),
    })
}

/// How a row names a conversation Slack describes as `channel`: `#name`, `a DM`, or `a group DM`.
pub(super) fn label(channel: &Value) -> Option<String> {
    if channel["is_im"] == true {
        Some("a DM".to_owned())
    } else if channel["is_mpim"] == true {
        Some("a group DM".to_owned())
    } else {
        Some(format!("#{}", channel["name"].as_str()?))
    }
}

/// The `thread_ts` of a reply's permalink, such as
/// `https://example.slack.com/archives/C1/p1700000000000200?thread_ts=1700000000.000100&cid=C1`.
fn thread_ts(permalink: &str) -> Option<String> {
    let (_, query) = permalink.split_once('?')?;
    query
        .split('&')
        .find_map(|pair| pair.strip_prefix("thread_ts="))
        .map(str::to_owned)
}

/// The whole seconds of a Slack `ts`, such as 1700000000 for `1700000000.000100`.
pub fn ts_seconds(ts: &str) -> Option<i64> {
    ts.split('.').next()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_replys_permalink_names_its_thread() {
        assert_eq!(
            thread_ts("https://x.slack.com/archives/C1/p1?thread_ts=1700000000.000100&cid=C1"),
            Some("1700000000.000100".into())
        );
        assert_eq!(thread_ts("https://x.slack.com/archives/C1/p1"), None);
    }

    #[test]
    fn ts_seconds_reads_the_whole_seconds() {
        assert_eq!(ts_seconds("1700000000.000100"), Some(1_700_000_000));
        assert_eq!(ts_seconds("soon"), None);
    }
}

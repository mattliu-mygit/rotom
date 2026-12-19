//! Slack's Threads view through `subscriptions.thread.getView`, an internal method of Slack's web
//! client that only the browser session can call. Slack doesn't document it: the request and the
//! answer's shape come from open-source clients that call it (gammons/slk's
//! `ListThreadSubscriptions`, karbassi/slack-mcp issue #60), not from a recorded answer of the
//! work workspace yet.
//!
//! The answer lists the threads Matt follows, newest reply first, each as `root_msg` (the thread's
//! parent) with `latest_reply` and `last_read`; a thread whose newest reply is after `last_read`
//! has replies he hasn't read. The next page's `current_ts` is the `latest_reply` of the last
//! thread on the page; `max_ts` is not a cursor. A thread missing a field Rotom needs is skipped.

use serde_json::Value;

use super::{Error, Ping, Slack, Unread, id, ts, ts_order};
use crate::tasks::Reason;

/// Threads per page, as Slack's web client asks.
const PAGE_SIZE: &str = "10";
/// At most this many pages per poll, newest reply first. The view lists read threads too, so
/// Matt following more than 50 threads stops it here; a thread ping it showed read still moves to
/// Done, but one past the limit stays until a poll reaches it.
const MAX_PAGES: usize = 5;

/// The followed threads with unread replies, newest reply first, and whether Rotom read every
/// followed thread.
pub fn unread(slack: &Slack) -> Result<Unread, Error> {
    let mut pings = Vec::new();
    let mut read_threads = Vec::new();
    let mut current = String::new();
    for _ in 0..MAX_PAGES {
        let mut params = vec![
            ("limit", PAGE_SIZE),
            ("priority_mode", "all"),
            ("fetch_threads_state", "true"),
        ];
        if !current.is_empty() {
            params.push(("current_ts", &current));
        }
        let answer = slack.call("subscriptions.thread.getView", &params)?;
        pings.extend(page(&answer));
        read_threads.extend(read_on(&answer));
        let last = answer["threads"]
            .as_array()
            .and_then(|threads| threads.last())
            .and_then(|thread| ts(&thread["root_msg"]["latest_reply"]));
        if answer["has_more"] != true {
            return Ok(Unread {
                pings,
                complete: true,
                read_threads,
            });
        }
        // A cursor that doesn't move older would serve the same page again.
        match last {
            Some(last) if current.is_empty() || ts_order(&last) < ts_order(&current) => {
                current = last
            }
            _ => break,
        }
    }
    Ok(Unread {
        pings,
        complete: false,
        read_threads,
    })
}

/// The followed threads one page of the answer shows read up to their newest reply, as
/// `(channel, thread_ts)`.
fn read_on(answer: &Value) -> Vec<(String, String)> {
    answer["threads"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|thread| &thread["root_msg"])
        .filter(|root| root["subscribed"] != false)
        .filter_map(|root| {
            let (latest, last_read) = (ts(&root["latest_reply"])?, ts(&root["last_read"])?);
            (ts_order(&latest) <= ts_order(&last_read)).then_some(())?;
            Some((
                id(&root["channel"])?,
                ts(&root["thread_ts"]).or_else(|| ts(&root["ts"]))?,
            ))
        })
        .collect()
}

/// The threads with unread replies on one page of the answer.
fn page(answer: &Value) -> Vec<Ping> {
    answer["threads"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|thread| unread_thread(&thread["root_msg"]))
        .collect()
}

fn unread_thread(root: &Value) -> Option<Ping> {
    if root["subscribed"] == false {
        return None;
    }
    let latest = ts(&root["latest_reply"])?;
    let last_read = ts(&root["last_read"])?;
    if ts_order(&latest) <= ts_order(&last_read) {
        return None;
    }
    Some(Ping {
        reason: Reason::Thread,
        channel: id(&root["channel"])?,
        thread_ts: Some(ts(&root["thread_ts"]).or_else(|| ts(&root["ts"]))?),
        ts: latest,
        author: None,
        reaction: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page in the shape gammons/slk's tests and karbassi/slack-mcp issue #60 show: an unread
    /// thread, a read one, an unfollowed one, broken ones, and a DM thread with no `thread_ts`;
    /// every ID and time is made up.
    const FIXTURE: &str =
        include_str!("../../tests/fixtures/slack/subscriptions.thread.getView.json");

    #[test]
    fn followed_threads_read_to_their_newest_reply_are_read() {
        let answer: Value = serde_json::from_str(FIXTURE).unwrap();
        assert_eq!(
            read_on(&answer),
            [("C0000000002".to_owned(), "1700000400.000100".to_owned())]
        );
    }

    #[test]
    fn only_followed_threads_with_unread_replies_become_pings() {
        let answer: Value = serde_json::from_str(FIXTURE).unwrap();
        let thread = |channel: &str, ts: &str, thread_ts: &str| Ping {
            reason: Reason::Thread,
            channel: channel.into(),
            ts: ts.into(),
            thread_ts: Some(thread_ts.into()),
            author: None,
            reaction: None,
        };
        assert_eq!(
            page(&answer),
            vec![
                thread("C0000000001", "1700000700.000200", "1700000500.000100"),
                thread("D0000000001", "1700000390.000100", "1700000050.000100"),
            ]
        );
    }
}

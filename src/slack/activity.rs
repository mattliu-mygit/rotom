//! Slack's Activity view through `activity.feed`, an internal method of Slack's web client that only
//! the browser session can call. Slack doesn't document it: the request and the answer's shape come
//! from open-source clients that call it (gammons/slk PR #109 and its sanitized fixture, and
//! brady-zip's slack-bridge), not from a recorded answer of the work workspace yet.
//!
//! Each item names its kind in `item.type` and points at a message without its text:
//! `item.message` for mentions and reactions, `item.bundle_info.payload.thread_entry` for thread
//! replies, `…payload.dm_entry.latest_message` for DMs. An item of a kind Rotom doesn't know, or
//! missing a field it needs, is skipped, so one odd item never fails the poll.

use serde_json::Value;

use super::{Error, Ping, Slack, Unread, id, ts};
use crate::tasks::Reason;

/// The kinds Rotom asks for; the web client asks for these and a few with no message
/// (`saved_reminder`, `list_user_mentioned`, `channel`).
const TYPES: &str = "at_user,at_user_group,at_channel,at_everyone,keyword,\
                     unjoined_channel_mention,thread_v2,message_reaction,dm,bot_dm_bundle";
/// Items per page.
const PAGE_SIZE: &str = "50";
/// At most this many pages per poll, newest first.
const MAX_PAGES: usize = 4;

/// The unread items of Matt's Activity view, newest first, and whether Rotom read them all.
pub fn unread(slack: &Slack) -> Result<Unread, Error> {
    let mut pings = Vec::new();
    let mut cursor = String::new();
    for _ in 0..MAX_PAGES {
        let mut params = vec![
            ("limit", PAGE_SIZE),
            ("types", TYPES),
            ("mode", "chrono_v1"),
            ("archive_only", "false"),
            ("unread_only", "true"),
            ("priority_only", "false"),
            ("exclude_automations", "false"),
        ];
        if !cursor.is_empty() {
            params.push(("cursor", &cursor));
        }
        let answer = slack.call("activity.feed", &params)?;
        pings.extend(page(&answer));
        // A cursor that doesn't move would serve the same page again.
        match answer["response_metadata"]["next_cursor"].as_str() {
            None | Some("") => {
                return Ok(Unread {
                    pings,
                    complete: true,
                    read_threads: Vec::new(),
                });
            }
            Some(next) if next != cursor => cursor = next.to_owned(),
            Some(_) => break,
        }
    }
    Ok(Unread {
        pings,
        complete: false,
        read_threads: Vec::new(),
    })
}

/// The pings on one page of `activity.feed`'s answer.
fn page(answer: &Value) -> Vec<Ping> {
    answer["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(item)
        .collect()
}

fn item(found: &Value) -> Option<Ping> {
    // Rotom asks for unread items only; an item Slack still marks read is skipped.
    if found["is_unread"] == false {
        return None;
    }
    let item = &found["item"];
    let payload = &item["bundle_info"]["payload"];
    match item["type"].as_str()? {
        "at_user" | "unjoined_channel_mention" => message(Reason::Mention, &item["message"]),
        "at_user_group" | "at_channel" | "at_everyone" => {
            message(Reason::GroupMention, &item["message"])
        }
        "keyword" => message(Reason::Keyword, &item["message"]),
        "message_reaction" => {
            let reaction = &item["reaction"];
            Some(Ping {
                author: id(&reaction["user"]),
                reaction: Some(reaction["name"].as_str()?.to_owned()),
                ..message(Reason::Reaction, &item["message"])?
            })
        }
        "thread_v2" => {
            let entry = &payload["thread_entry"];
            Some(Ping {
                reason: Reason::Thread,
                channel: id(&entry["channel_id"])?,
                ts: ts(&entry["latest_ts"])?,
                thread_ts: Some(ts(&entry["thread_ts"])?),
                author: None,
                reaction: None,
            })
        }
        "dm" => message(Reason::Dm, &payload["dm_entry"]["latest_message"]),
        "bot_dm_bundle" => message(Reason::Dm, &payload["message"]),
        _ => None,
    }
}

/// A ping for the message `message` points at: `{channel, ts, thread_ts?, author_user_id?}`.
fn message(reason: Reason, message: &Value) -> Option<Ping> {
    let ts = ts(&message["ts"])?;
    Some(Ping {
        reason,
        channel: id(&message["channel"])?,
        thread_ts: super::ts(&message["thread_ts"]).filter(|thread| *thread != ts),
        ts,
        author: id(&message["author_user_id"]),
        reaction: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page in the shape gammons/slk's sanitized fixture shows, with one item of each kind Rotom
    /// reads, kinds it skips, and broken items; every ID and time is made up.
    const FIXTURE: &str = include_str!("../../tests/fixtures/slack/activity.feed.json");

    fn ping(reason: Reason, channel: &str, ts: &str) -> Ping {
        Ping {
            reason,
            channel: channel.into(),
            ts: ts.into(),
            thread_ts: None,
            author: None,
            reaction: None,
        }
    }

    #[test]
    fn each_kind_rotom_knows_becomes_a_ping_and_the_rest_are_skipped() {
        let answer: Value = serde_json::from_str(FIXTURE).unwrap();
        let pings = page(&answer);
        let expected = vec![
            Ping {
                author: Some("U0000000002".into()),
                ..ping(Reason::Mention, "C0000000001", "1700000900.000100")
            },
            Ping {
                author: Some("U0000000002".into()),
                thread_ts: Some("1700000700.000100".into()),
                ..ping(Reason::Mention, "C0000000001", "1700000850.000100")
            },
            Ping {
                author: Some("U0000000003".into()),
                ..ping(Reason::GroupMention, "C0000000002", "1700000800.000100")
            },
            Ping {
                author: Some("U0000000003".into()),
                ..ping(Reason::Keyword, "C0000000002", "1700000750.000100")
            },
            Ping {
                thread_ts: Some("1700000500.000100".into()),
                ..ping(Reason::Thread, "C0000000001", "1700000700.000200")
            },
            ping(Reason::Dm, "D0000000001", "1700000650.000100"),
            ping(Reason::Dm, "D0000000002", "1700000600.000100"),
            Ping {
                author: Some("U0000000003".into()),
                reaction: Some("tada".into()),
                ..ping(Reason::Reaction, "C0000000001", "1700000400.000100")
            },
        ];
        assert_eq!(pings, expected);
    }

    #[test]
    fn an_answer_with_no_items_has_no_pings() {
        assert_eq!(page(&serde_json::json!({"ok": true})), vec![]);
        assert_eq!(page(&serde_json::json!({"ok": true, "items": {}})), vec![]);
    }
}

//! Reading one message as Slack has it now, which `send` builds its request from and the poll
//! reads a ping's text from, and the names of the people and conversations pings come from.

use std::collections::HashMap;

use serde_json::Value;

use super::{Error, Slack, search};

/// A message as Slack has it now.
pub struct Message {
    /// Who sent it; None for a bot's message without a user.
    pub user: Option<String>,
    pub text: String,
}

/// The text of the message `ts` in `channel` (a reply in the thread `thread_ts`), as Slack has it
/// now; None when Slack no longer has it, such as after Matt deleted it.
pub fn text(
    slack: &Slack,
    channel: &str,
    ts: &str,
    thread_ts: Option<&str>,
) -> Result<Option<String>, Error> {
    Ok(message(slack, channel, ts, thread_ts)?.map(|message| message.text))
}

/// The message `ts` in `channel` (a reply in the thread `thread_ts`), as Slack has it now; None
/// when Slack no longer has it.
pub fn message(
    slack: &Slack,
    channel: &str,
    ts: &str,
    thread_ts: Option<&str>,
) -> Result<Option<Message>, Error> {
    // conversations.history holds only a channel's top-level messages, so a reply is read from
    // its thread.
    let answer = match thread_ts {
        None => slack.call(
            "conversations.history",
            &[
                ("channel", channel),
                ("oldest", ts),
                ("latest", ts),
                ("inclusive", "true"),
                ("limit", "1"),
            ],
        )?,
        Some(thread_ts) => slack.call(
            "conversations.replies",
            &[
                ("channel", channel),
                ("ts", thread_ts),
                ("oldest", ts),
                ("latest", ts),
                ("inclusive", "true"),
                ("limit", "2"),
            ],
        )?,
    };
    let Some(found) = answer["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|message| message["ts"] == ts)
    else {
        return Ok(None);
    };
    Ok(found["text"].as_str().map(|text| Message {
        user: found["user"].as_str().map(str::to_owned),
        text: text.to_owned(),
    }))
}

/// The most messages `conversation` reads for a draft: a thread's first ones, or a DM's newest.
const CONVERSATION_LIMIT: usize = 50;

/// A message of a conversation a draft reads.
pub struct Said {
    /// Who sent it; None for a bot's message without a user.
    pub user: Option<String>,
    pub ts: String,
    pub text: String,
}

/// What a reply to the message `ts` in `channel` answers, oldest first: the thread under
/// `thread_ts`, or under `ts` when it has replies, its first `CONVERSATION_LIMIT` messages; for a
/// DM's message outside a thread, `dm`, the DM's newest messages up to it instead.
pub fn conversation(
    slack: &Slack,
    channel: &str,
    ts: &str,
    thread_ts: Option<&str>,
    dm: bool,
) -> Result<Vec<Said>, Error> {
    let limit = CONVERSATION_LIMIT.to_string();
    let answer = if dm && thread_ts.is_none() {
        slack.call(
            "conversations.history",
            &[
                ("channel", channel),
                ("latest", ts),
                ("inclusive", "true"),
                ("limit", &limit),
            ],
        )?
    } else {
        slack.call(
            "conversations.replies",
            &[
                ("channel", channel),
                ("ts", thread_ts.unwrap_or(ts)),
                ("limit", &limit),
            ],
        )?
    };
    let mut said: Vec<Said> = answer["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|message| {
            Some(Said {
                user: message["user"].as_str().map(str::to_owned),
                ts: message["ts"].as_str()?.to_owned(),
                text: message["text"].as_str()?.to_owned(),
            })
        })
        .collect();
    said.sort_by_key(|message| super::ts_order(&message.ts));
    Ok(said)
}

/// The names of people (`users.info`) and conversations (`conversations.info`), each asked once
/// per poll. When Slack can't say, for a reason other than the session, the name is the ID, so one
/// failed lookup doesn't drop a ping.
#[derive(Default)]
pub struct Names {
    people: HashMap<String, String>,
    places: HashMap<String, String>,
}

impl Names {
    /// The person's name as Slack shows it: their display name, else their full name, else their
    /// user name.
    pub fn person(&mut self, slack: &Slack, user: &str) -> Result<String, Error> {
        if let Some(name) = self.people.get(user) {
            return Ok(name.clone());
        }
        let name = match slack.call("users.info", &[("user", user)]) {
            Ok(answer) => {
                let person = &answer["user"];
                [
                    &person["profile"]["display_name"],
                    &person["real_name"],
                    &person["name"],
                ]
                .into_iter()
                .filter_map(Value::as_str)
                .find(|name| !name.trim().is_empty())
                .unwrap_or(user)
                .to_owned()
            }
            Err(Error::Failed(_)) => user.to_owned(),
            Err(error) => return Err(error),
        };
        self.people.insert(user.to_owned(), name.clone());
        Ok(name)
    }

    /// How a row names the conversation: `#name`, `a DM`, or `a group DM`.
    pub fn place(&mut self, slack: &Slack, channel: &str) -> Result<String, Error> {
        if let Some(label) = self.places.get(channel) {
            return Ok(label.clone());
        }
        let label = match slack.call("conversations.info", &[("channel", channel)]) {
            Ok(answer) => search::label(&answer["channel"]).unwrap_or_else(|| channel.to_owned()),
            Err(Error::Failed(_)) => channel.to_owned(),
            Err(error) => return Err(error),
        };
        self.places.insert(channel.to_owned(), label.clone());
        Ok(label)
    }
}

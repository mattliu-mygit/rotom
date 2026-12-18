//! Reading one message's current text, which `send` builds its request from.

use super::{Error, Slack};

/// The text of the message `ts` in `channel` (a reply in the thread `thread_ts`), as Slack has it
/// now; None when Slack no longer has it, such as after Matt deleted it.
pub fn text(
    slack: &Slack,
    channel: &str,
    ts: &str,
    thread_ts: Option<&str>,
) -> Result<Option<String>, Error> {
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
    Ok(answer["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|message| message["ts"] == ts)
        .and_then(|message| message["text"].as_str())
        .map(str::to_owned))
}

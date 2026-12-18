//! Changing Slack: only `send` calls these, after Matt confirms the request.

use super::{Error, Slack};

/// Replaces the text of Matt's message `ts` in `channel` with `text`.
pub fn update(slack: &Slack, channel: &str, ts: &str, text: &str) -> Result<(), Error> {
    slack.call(
        "chat.update",
        &[("channel", channel), ("ts", ts), ("text", text)],
    )?;
    Ok(())
}

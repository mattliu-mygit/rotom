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

/// Posts `text` as Matt in `channel`, in the thread under `thread_ts` when there is one, and
/// returns the new message's `ts`.
pub fn post(
    slack: &Slack,
    channel: &str,
    thread_ts: Option<&str>,
    text: &str,
) -> Result<String, Error> {
    let mut params = vec![("channel", channel), ("text", text)];
    if let Some(thread_ts) = thread_ts {
        params.push(("thread_ts", thread_ts));
    }
    let answer = slack.call("chat.postMessage", &params)?;
    Ok(answer["ts"].as_str().unwrap_or_default().to_owned())
}

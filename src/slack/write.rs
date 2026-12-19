//! Changing Slack: only `send` calls these, after Matt confirms the request.

use super::{Error, Slack};

/// Replaces the text of Matt's message `ts` in `channel` with `text`. Passing `text` without
/// `blocks` is what makes Slack show the new text: per chat.update's docs, "If the `text` argument
/// is provided and `blocks` are not provided, the `blocks` will be removed, and the provided `text`
/// will be used for message rendering"; previous blocks stay only when `text` is left out.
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

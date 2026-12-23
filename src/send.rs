//! `send --item <id> (--print | --expect <fingerprint>)`: the confirm action that edits Matt's
//! Slack message, swapping its Devin session links for their pull requests, or posts a ping's
//! drafted reply.
//!
//! A link swap's request is rebuilt from the message's text as Slack has it now, never from the
//! task file, so an edit Matt makes after `--print` changes the fingerprint, and `--expect` exits
//! 13 instead of overwriting his edit; Prompting Time then shows the new request and asks again.
//! A reply's request is built from the draft as the task file has it at each call, so a draft
//! edited on the page after `--print` exits 13 the same way, and only the text Matt saw is sent:
//! `chat.postMessage` in the ping's thread (`Task::reply_thread`), the draft with the last line
//! "sent by Rotom AI".

use std::collections::BTreeMap;
use std::path::Path;

use jiff::Timestamp;
use prompting_time_plugin::confirm::{self, Mode, Outcome, Refusal};
use serde_json::json;

use crate::slack::{self, Slack};
use crate::tasks::{self, Kind, State, Task};
use crate::{log, mark, rules, settings, signin, state};

/// `--print` or `--expect <fingerprint>`, one of which Prompting Time always passes, spelled out in
/// full.
#[derive(clap::Args)]
#[group(required = true, multiple = false)]
pub struct ConfirmFlags {
    /// Save the request for Prompting Time's confirmation and print its fingerprint; send nothing.
    #[arg(long)]
    print: bool,
    /// Send, if the request built now has this fingerprint.
    #[arg(long, value_name = "FINGERPRINT")]
    expect: Option<String>,
}

impl ConfirmFlags {
    /// Refuses `--expect` in a process a request's agent started, such as from its shell: Matt
    /// confirms these actions on the page, and the agent running one would confirm it itself, as
    /// answering its own approval or posting in Slack. This stops an agent that runs it by mistake
    /// or because text it read told it to; one that unsets the variable first isn't stopped
    /// (`eevee_chat::started_by_agent` says why).
    pub fn mode(self) -> crate::Result<Mode> {
        match self.expect {
            Some(_) if eevee_chat::started_by_agent() => Err(format!(
                "a request's agent started this ({} is set), and only you confirm this action, on \
                 Rotom's page; nothing was done",
                eevee_chat::AGENT_VAR
            )),
            Some(fingerprint) => Ok(Mode::Expect(fingerprint)),
            None => Ok(Mode::Print),
        }
    }
}

pub enum Error {
    Refused(String),
    /// The request changed after Matt confirmed it; exit with `confirm::CHANGED_EXIT`.
    Changed,
}

impl From<String> for Error {
    fn from(reason: String) -> Self {
        Error::Refused(reason)
    }
}

impl From<slack::Error> for Error {
    fn from(error: slack::Error) -> Self {
        Error::Refused(error.into())
    }
}

pub fn send(id: &str, mode: &Mode) -> Result<(), Error> {
    let state = state::dir()?;
    let mut task = tasks::read(&state, id)?;
    if crate::draft::acting_state(&task) != State::Ready {
        return Err(Error::Refused(format!(
            "task {id} is {}, not ready to send",
            task.state.name()
        )));
    }
    let settings = settings::load(&state)?;
    let Some(slack) = Slack::from_keychain(&settings)? else {
        signin::needed(&state, &signin::Why::Missing);
        return Err(Error::Refused(
            "Rotom finds no Slack session in the Keychain; see the Sign in to Slack blocker".into(),
        ));
    };
    let outgoing = match task.kind {
        Kind::LinkSwap => Outgoing::Edit(new_text(&state, &slack, &task)?),
        Kind::Ping => Outgoing::Reply(reply_text(&task)?),
    };
    let text = request(&task, &outgoing);
    // The kit's confirm writes the file but doesn't make its folder.
    let folder = state.join(state::REQUESTS);
    std::fs::create_dir_all(&folder)
        .map_err(|error| format!("can't make {}: {error}", folder.display()))?;
    let file = folder.join(format!("send-{id}.json"));
    match confirm::confirm(&file, &text, mode, &mut std::io::stdout()) {
        Ok(Outcome::Printed) => Ok(()),
        Ok(Outcome::Confirmed) => match &outgoing {
            Outgoing::Edit(new_text) => post(&state, &slack, &mut task, new_text),
            Outgoing::Reply(text) => post_reply(&state, &slack, &mut task, text),
        },
        Err(Refusal::Changed) => Err(Error::Changed),
        Err(Refusal::TooLarge { bytes }) => Err(Error::Refused(format!(
            "the request is {bytes} bytes, more than the 1 MiB Prompting Time shows; nothing was sent"
        ))),
        Err(Refusal::Io(error)) => Err(Error::Refused(format!(
            "can't save {}: {error}",
            file.display()
        ))),
    }
}

/// The message's text with its links swapped, built from its text as Slack has it now.
fn new_text(state: &Path, slack: &Slack, task: &Task) -> Result<String, Error> {
    let current = slack::read::text(slack, &task.channel, &task.ts, task.thread_ts.as_deref())
        .map_err(|error| sign_in_if_refused(state, error))?
        .ok_or_else(|| {
            format!(
                "Slack no longer has the message in {} ({}); nothing to swap",
                task.channel_label, task.permalink
            )
        })?;
    let prs: BTreeMap<String, Vec<String>> = task
        .links
        .iter()
        .filter(|link| !link.prs.is_empty())
        .map(|link| (link.session.clone(), link.prs.clone()))
        .collect();
    Ok(rules::swap(&current, &prs).ok_or_else(|| {
        format!(
            "the message in {} has no Devin link left to swap; it may be swapped already",
            task.channel_label
        )
    })?)
}

/// What `send` sends: a link swap's edit of Matt's message, or a ping's reply, each its whole
/// text with the mark.
enum Outgoing {
    Edit(String),
    Reply(String),
}

/// The reply's text: the draft as the task file has it now, with the mark as its last line.
fn reply_text(task: &Task) -> Result<String, Error> {
    match task.draft.as_deref().map(str::trim) {
        Some(draft) if !draft.is_empty() => Ok(mark::append(draft, mark::SENT)),
        _ => Err(Error::Refused(format!(
            "task {} has no draft to send; choose Reply first",
            task.id
        ))),
    }
}

/// The request Matt confirms, as indented JSON: `chat.update` for an edit, `chat.postMessage` for
/// a reply.
fn request(task: &Task, outgoing: &Outgoing) -> String {
    let request = match outgoing {
        Outgoing::Edit(new_text) => json!({
            "method": "chat.update",
            "channel": task.channel,
            "ts": task.ts,
            "text": new_text,
        }),
        Outgoing::Reply(text) => {
            let mut request = json!({"method": "chat.postMessage", "channel": task.channel});
            if let Some(thread_ts) = task.reply_thread() {
                request["thread_ts"] = thread_ts.into();
            }
            request["text"] = text.as_str().into();
            request
        }
    };
    serde_json::to_string_pretty(&request).expect("a request is JSON") + "\n"
}

/// Sends the confirmed edit, marks the task done, and logs it.
fn post(state: &Path, slack: &Slack, task: &mut Task, new_text: &str) -> Result<(), Error> {
    let _ = prompting_time_plugin::progress::report("Editing the message in Slack");
    if let Err(error) = slack::write::update(slack, &task.channel, &task.ts, new_text) {
        let error = sign_in_if_refused(state, error);
        log::append(
            state,
            json!({"action": "send", "task": task.id, "ok": false, "error": error.to_string()}),
        );
        return Err(error.into());
    }
    task.state = State::Done;
    task.updated_at = Timestamp::now().to_string();
    tasks::write(state, task)?;
    log::append(
        state,
        json!({"action": "send", "task": task.id, "ok": true}),
    );
    println!("Edited your message in {}.", task.channel_label);
    Ok(())
}

/// Posts the confirmed reply, marks the ping done, and logs it.
fn post_reply(state: &Path, slack: &Slack, task: &mut Task, text: &str) -> Result<(), Error> {
    let _ = prompting_time_plugin::progress::report("Posting the reply in Slack");
    let posted = slack::write::post(slack, &task.channel, task.reply_thread(), text);
    let reply_ts = match posted {
        Ok(reply_ts) => reply_ts,
        Err(error) => {
            let error = sign_in_if_refused(state, error);
            log::append(
                state,
                json!({"action": "send", "task": task.id, "ok": false, "error": error.to_string()}),
            );
            return Err(error.into());
        }
    };
    task.state = State::Done;
    task.reply_ts = Some(reply_ts);
    task.updated_at = Timestamp::now().to_string();
    tasks::write(state, task)?;
    log::append(
        state,
        json!({"action": "send", "task": task.id, "ok": true}),
    );
    println!("Replied in {}.", task.channel_label);
    Ok(())
}

/// `error`, after recording that Slack needs a new sign-in when it refused the session.
fn sign_in_if_refused(state: &Path, error: slack::Error) -> slack::Error {
    if let slack::Error::SignedOut(code) = &error {
        signin::needed(state, &signin::Why::Refused(code.clone()));
    }
    error
}

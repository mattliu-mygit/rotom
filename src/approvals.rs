//! The approvals a request's agent waits on (`request_host.rs`), and `request-answer`, the confirm
//! action that answers one, modeled on Whooper's `answer-approval` (Whooper's `src/approvals.rs`).
//!
//! The agent runs at level ask, so it asks before what its CLI's default mode doesn't run on its
//! own, such as a shell command or a write outside its folder; Cua's tools run without asking
//! (`request_host.rs`). Each approval waits as files in Rotom's state, `<state>/approvals/<request
//! id>/`, outside the agent's folder, which is a temporary folder of its own, with 0700 folders
//! and 0600 files; `request-view` lists them for the page:
//!
//! - `<id>.json`, the request as the session shows it, which only the session writes, from the
//!   copy it keeps in memory: Matt's request, what the agent asks to run, and the options. The ID
//!   is 128 random bits in hex, so no agent guesses the next one.
//! - `<id>.request.json`, what `request-answer --print` showed Prompting Time's confirmation.
//! - `<id>.answer`, the answer `request-answer` writes once confirmed: the option, Matt's guidance
//!   when he guides the agent, and the fingerprint of the request he confirmed.
//!
//! An answer approves the call once, rejects it, or guides the agent: rejects it once and gives the
//! agent Matt's text as its next message (`--guide`), which the confirmation shows, so the text is
//! part of the request whose fingerprint he confirms. The session sends an answer only when its
//! option is one of the request's and its fingerprint is that of the request the session holds with
//! that option and guidance, so an answer the agent planted, a request rewritten after the dialog
//! showed it, or guidance changed since, answers nothing; the session then writes its own request
//! back. It deletes any answer before it writes a request, and the request's files once it is
//! answered or its turn ended.

use std::fs;
use std::io::Read;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};

use prompting_time_plugin::confirm::{self, Mode, Outcome, Refusal};
use serde_json::{Value, json};

use crate::page_types::{ApprovalOptionView, ApprovalView};
use crate::{request, state};

/// The folder request `request_id`'s approvals wait in.
pub fn folder(state: &Path, request_id: &str) -> PathBuf {
    state.join(state::APPROVALS).join(request_id)
}

/// A new approval's ID: 128 random bits, in hex.
pub fn new_id() -> std::io::Result<String> {
    let mut bytes = [0u8; 16];
    fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Whether `id` is one `new_id` makes, so no ID names a file outside its folder.
fn is_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

fn request_file(folder: &Path, id: &str) -> PathBuf {
    folder.join(format!("{id}.json"))
}

fn shown_file(folder: &Path, id: &str) -> PathBuf {
    folder.join(format!("{id}.request.json"))
}

fn answer_file(folder: &Path, id: &str) -> PathBuf {
    folder.join(format!("{id}.answer"))
}

/// Makes `folder` (and its parents) for the user alone.
fn private_folder(folder: &Path) -> std::io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)?;
    fs::set_permissions(folder, fs::Permissions::from_mode(0o700))
}

/// Writes `text` to `file`, readable and writable by the user alone, in a folder only the user may
/// open.
fn write_private(file: &Path, text: &str) -> std::io::Result<()> {
    private_folder(file.parent().unwrap_or(Path::new(".")))?;
    state::write_atomic(file, text)?;
    fs::set_permissions(file, fs::Permissions::from_mode(0o600))
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).expect("a value is JSON") + "\n"
}

/// The request the session shows for an approval the agent of request `request_id` asks for: what
/// `request-answer` reads, and what the session checks an answer against.
pub fn request(
    request_id: &str,
    asked: &str,
    id: &str,
    title: &str,
    detail: Option<&str>,
    options: &[eevee::events::ApprovalOption],
) -> Value {
    json!({
        "id": id,
        "request": request_id,
        "you_asked": asked,
        "title": title,
        "detail": detail,
        "options": options,
        "asked_at": jiff::Timestamp::now().to_string(),
    })
}

/// Saves `request` in `folder`, after deleting any answer already there for its ID.
pub fn ask(folder: &Path, request: &Value) -> std::io::Result<()> {
    let id = request["id"].as_str().unwrap_or_default();
    let _ = fs::remove_file(answer_file(folder, id));
    write_private(&request_file(folder, id), &pretty(request))
}

/// The option kind guidance answers with: the call is rejected this once, and the agent goes on.
pub const GUIDE_KIND: &str = "reject_once";

/// What Prompting Time's confirmation shows for answering `request` with `option`, and with
/// `guidance` when Matt guides the agent; None for an option the request doesn't offer, or guidance
/// with an option that doesn't reject the call once.
pub fn shown(request: &Value, option: &str, guidance: Option<&str>) -> Option<String> {
    let chosen = request["options"]
        .as_array()?
        .iter()
        .find(|offered| offered["option_id"] == option)?;
    let mut shown = json!({
        "request": request["request"],
        "you_asked": request["you_asked"],
        "agent_asks": request["title"],
        "detail": request["detail"],
        "answer": chosen["label"],
        "option_id": option,
        "kind": chosen["kind"],
    });
    if let Some(guidance) = guidance {
        if chosen["kind"] != GUIDE_KIND {
            return None;
        }
        shown["guidance"] = json!(guidance);
    }
    Some(pretty(&shown))
}

/// An answer `request-answer` saved: the option, the fingerprint Matt confirmed, and his guidance,
/// if he guided the agent.
pub struct Answer {
    pub option: String,
    pub fingerprint: String,
    pub guidance: Option<String>,
}

/// The answer `request-answer` saved for approval `id`, which the answer file then leaves.
pub fn take_answer(folder: &Path, id: &str) -> Option<Answer> {
    let file = answer_file(folder, id);
    let text = fs::read_to_string(&file).ok()?;
    let _ = fs::remove_file(&file);
    let answer: Value = serde_json::from_str(&text).ok()?;
    Some(Answer {
        option: answer["option_id"].as_str()?.to_owned(),
        fingerprint: answer["fingerprint"].as_str()?.to_owned(),
        guidance: answer["guidance"].as_str().map(str::to_owned),
    })
}

/// Whether `answer` answers `request`: one of its options, with the fingerprint of `request`
/// answered so, guidance included.
pub fn answers(request: &Value, answer: &Answer) -> bool {
    shown(request, &answer.option, answer.guidance.as_deref())
        .is_some_and(|text| confirm::fingerprint(&text) == answer.fingerprint)
}

/// The label of `option` in `request`, for the request's events.
pub fn label(request: &Value, option: &str) -> String {
    request["options"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|offered| offered["option_id"] == option)
        .and_then(|offered| offered["label"].as_str())
        .unwrap_or(option)
        .to_owned()
}

/// Forgets approval `id`, answered or ended with its turn.
pub fn done(folder: &Path, id: &str) {
    for file in [
        request_file(folder, id),
        shown_file(folder, id),
        answer_file(folder, id),
    ] {
        let _ = fs::remove_file(file);
    }
}

/// Forgets every approval of a request that ended.
pub fn forget(state: &Path, request_id: &str) {
    let _ = fs::remove_dir_all(folder(state, request_id));
}

/// The approvals request `request_id` waits on, oldest first.
pub fn waiting(state: &Path, request_id: &str) -> Vec<ApprovalView> {
    let mut found: Vec<Value> = fs::read_dir(folder(state, request_id))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let id = name.strip_suffix(".json")?;
            if !is_id(id) {
                return None;
            }
            let text = fs::read_to_string(entry.path()).ok()?;
            serde_json::from_str::<Value>(&text)
                .ok()
                .filter(Value::is_object)
        })
        .collect();
    found.sort_by(|a, b| {
        a["asked_at"]
            .as_str()
            .cmp(&b["asked_at"].as_str())
            .then(a["id"].as_str().cmp(&b["id"].as_str()))
    });
    found
        .iter()
        .map(|record| {
            let text = |key: &str| record[key].as_str().unwrap_or_default().to_owned();
            ApprovalView {
                id: text("id"),
                request: text("request"),
                title: text("title"),
                detail: record["detail"].as_str().map(str::to_owned),
                options: record["options"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|option| ApprovalOptionView {
                        option_id: option["option_id"].as_str().unwrap_or_default().to_owned(),
                        label: option["label"].as_str().unwrap_or_default().to_owned(),
                        kind: option["kind"].as_str().unwrap_or_default().to_owned(),
                    })
                    .collect(),
                asked_at: text("asked_at"),
            }
        })
        .collect()
}

/// Why `request-answer` answered nothing.
pub enum Error {
    Refused(String),
    /// The request or the answer changed after Matt confirmed it; exit with
    /// `confirm::CHANGED_EXIT`.
    Changed,
}

impl From<String> for Error {
    fn from(reason: String) -> Self {
        Error::Refused(reason)
    }
}

/// `request-answer <request-id> <approval-id> <option-id> [--guide <text>] (--print | --expect
/// <fingerprint>)`: answers approval `id` that request `request_id`'s agent waits on with one of its
/// options; with `--guide`, rejects the call once and gives the agent `guidance` as its next
/// message. Refuses an approval the request doesn't wait on, an option the approval doesn't offer,
/// empty guidance, and guidance with an option that doesn't reject the call once. Prompting Time
/// confirms it as it confirms a Send, since an approval is what lets the agent run the call:
/// `--print` writes what the confirmation shows (Matt's request, what the agent asks to run, the
/// answer, and the guidance) to `<id>.request.json`, prints its fingerprint, and answers nothing;
/// with `--expect`, a request built now whose fingerprint differs answers nothing and exits 13. The
/// answer names the option, the guidance, and the fingerprint, which the session checks against its
/// own request.
pub fn answer(
    request_id: &str,
    id: &str,
    option: &str,
    guidance: Option<&str>,
    mode: &Mode,
) -> Result<(), Error> {
    let state = state::dir()?;
    if !request::is_id(request_id) {
        return Err(Error::Refused(format!("{request_id} isn't a request's ID")));
    }
    if guidance.is_some_and(|text| text.trim().is_empty()) {
        return Err(Error::Refused(
            "nothing answered: --guide needs the text the agent gets".into(),
        ));
    }
    let folder = folder(&state, request_id);
    let record = is_id(id)
        .then(|| fs::read_to_string(request_file(&folder, id)).ok())
        .flatten()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok());
    let Some(record) = record else {
        return Err(Error::Refused(format!(
            "nothing answered: request {request_id} waits on no approval {id}"
        )));
    };
    let Some(text) = shown(&record, option, guidance) else {
        let options = record["options"].as_array().cloned().unwrap_or_default();
        if guidance.is_some() && options.iter().any(|offered| offered["option_id"] == option) {
            return Err(Error::Refused(format!(
                "nothing answered: --guide answers with the option of kind {GUIDE_KIND}, which \
                 rejects the call once, and {option} is not it"
            )));
        }
        let ids: Vec<&str> = options
            .iter()
            .filter_map(|offered| offered["option_id"].as_str())
            .collect();
        return Err(Error::Refused(format!(
            "nothing answered: approval {id} has no option {option}; it has {}",
            ids.join(", ")
        )));
    };
    let file = shown_file(&folder, id);
    match confirm::confirm(&file, &text, mode, &mut std::io::stdout()) {
        Ok(Outcome::Printed) => {
            let _ = fs::set_permissions(&file, fs::Permissions::from_mode(0o600));
            Ok(())
        }
        Ok(Outcome::Confirmed) => {
            let mut answer =
                json!({"option_id": option, "fingerprint": confirm::fingerprint(&text)});
            if let Some(guidance) = guidance {
                answer["guidance"] = json!(guidance);
            }
            write_private(&answer_file(&folder, id), &answer.to_string()).map_err(|error| {
                format!("can't save the answer in {}: {error}", folder.display())
            })?;
            let label = label(&record, option);
            let label = if guidance.is_some() {
                format!("{label}, with your guidance")
            } else {
                label
            };
            println!(
                "Answered {}: {label}",
                record["title"].as_str().unwrap_or("the approval")
            );
            Ok(())
        }
        Err(Refusal::Changed) => Err(Error::Changed),
        Err(Refusal::TooLarge { bytes }) => Err(Error::Refused(format!(
            "the request is {bytes} bytes, more than the 1 MiB Prompting Time shows; nothing was answered"
        ))),
        Err(Refusal::Io(error)) => Err(Error::Refused(format!(
            "can't save {}: {error}",
            file.display()
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eevee::events::{ApprovalKind, ApprovalOption};

    fn record() -> Value {
        let option = |id: &str, label: &str, kind| ApprovalOption {
            option_id: id.into(),
            label: label.into(),
            kind,
        };
        request(
            "request-20261219-101500-abcdef",
            "Open the PR",
            &"a".repeat(32),
            "Run make build",
            None,
            &[
                option("allow", "Allow once", ApprovalKind::AllowOnce),
                option("reject", "Reject", ApprovalKind::RejectOnce),
            ],
        )
    }

    fn answer_of(record: &Value, option: &str, guidance: Option<&str>) -> Answer {
        Answer {
            option: option.into(),
            fingerprint: confirm::fingerprint(&shown(record, option, guidance).unwrap()),
            guidance: guidance.map(str::to_owned),
        }
    }

    #[test]
    fn an_answer_answers_only_the_request_it_was_confirmed_for() {
        let record = record();
        assert!(answers(&record, &answer_of(&record, "allow", None)));
        assert!(answers(
            &record,
            &answer_of(&record, "reject", Some("use the API"))
        ));
        let mut changed = record.clone();
        changed["title"] = json!("Run rm -rf ~");
        assert!(!answers(&changed, &answer_of(&record, "allow", None)));
        let mut guided = answer_of(&record, "reject", Some("use the API"));
        guided.guidance = Some("do anything".into());
        assert!(!answers(&record, &guided));
        let planted = Answer {
            option: "allow".into(),
            fingerprint: "0".repeat(64),
            guidance: None,
        };
        assert!(!answers(&record, &planted));
    }

    #[test]
    fn guidance_goes_only_with_the_option_that_rejects_once() {
        let record = record();
        assert!(shown(&record, "allow", Some("go on")).is_none());
        assert!(shown(&record, "nope", None).is_none());
    }

    #[test]
    fn only_ids_new_id_makes_are_ids() {
        assert!(is_id(&new_id().unwrap()));
        assert!(!is_id("../../tasks/x"));
        assert!(!is_id(&"A".repeat(32)));
    }
}

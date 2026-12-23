//! `sign-in`, and the "Sign in to Slack" blocker.
//!
//! Rotom has no login window: Matt copies his Slack browser session into the Keychain by hand, or
//! off macOS into Rotom's secret files (the `xoxc-` token and the `d` cookie, `secrets.rs`). `sign-in` checks that session with Slack's
//! `auth.test` and says who it belongs to. When a poll finds no session, or Slack refuses it,
//! Rotom writes `<state>/slack-sign-in`, which `status` shows as a blocker whose action is
//! `sign-in`; a poll or `sign-in` that Slack accepts removes it.

use std::fs;
use std::path::Path;

use prompting_time_plugin::status::{Blocker, Dot};
use serde_json::{Value, json};

use crate::slack::{self, Slack};
use crate::{Result, secrets, settings, state};

/// Why Slack needs Matt to sign in again.
pub enum Why {
    /// The Keychain, or the secret files, hold no token or no cookie.
    Missing,
    /// Slack refused the session, with Slack's error, such as `invalid_auth`.
    Refused(String),
}

/// How Matt copies a session into the Keychain, or the secret files.
fn how_to_copy() -> String {
    let token = secrets::how_to_add(secrets::SLACK_TOKEN, "the xoxc- token");
    let mut first = token.chars();
    let token: String = first
        .next()
        .map(|c| c.to_ascii_uppercase())
        .into_iter()
        .chain(first)
        .collect();
    format!(
        "Sign in to Slack in Safari or Firefox, not Chrome or Edge: those tie the session to the \
         browser, so Slack refuses a copy of it (dbsc_cookie_invalid). {token}, then {}. Then run \
         Sign in to Slack.",
        secrets::how_to_add(secrets::SLACK_COOKIE, "the d cookie (xoxd-…)")
    )
}

fn words(why: &Why) -> String {
    match why {
        Why::Missing => format!(
            "Sign in to Slack: Rotom finds no Slack session in {}. {}",
            secrets::kept_in(),
            how_to_copy()
        ),
        Why::Refused(error) => format!(
            "Slack sign-in expired: Slack refused the session in {} ({error}). {}",
            secrets::kept_in(),
            how_to_copy()
        ),
    }
}

/// Records that Slack needs Matt to sign in, for `status`.
pub fn needed(state: &Path, why: &Why) {
    let record = match why {
        Why::Missing => json!({"reason": "missing"}),
        Why::Refused(error) => json!({"reason": "refused", "error": error}),
    };
    let path = state.join(state::SLACK_SIGN_IN);
    if let Err(error) = eevee_os::fs::write_atomic(&path, format!("{record}\n").as_bytes(), 0o600) {
        eprintln!("can't write {}: {error}", path.display());
    }
}

/// Records that Slack accepted the session.
pub fn clear(state: &Path) {
    let _ = fs::remove_file(state.join(state::SLACK_SIGN_IN));
}

/// The "Sign in to Slack" blocker, while a poll or `sign-in` found the session missing or refused.
pub fn blocker(state: &Path) -> Option<Blocker> {
    let text = fs::read_to_string(state.join(state::SLACK_SIGN_IN)).ok()?;
    let record: Value = serde_json::from_str(&text).unwrap_or_default();
    let why = match record["reason"].as_str() {
        Some("refused") => Why::Refused(record["error"].as_str().unwrap_or("refused").to_owned()),
        _ => Why::Missing,
    };
    Some(Blocker {
        id: "slack-sign-in".into(),
        title: words(&why),
        dot: Dot::Error,
        route: "/".into(),
        action: Some("sign-in".into()),
    })
}

/// `sign-in`: checks the session in the Keychain, or the secret files, with `auth.test` and says who it is signed in as,
/// or refuses with how to copy one in.
pub fn sign_in() -> Result<()> {
    let state = state::dir()?;
    let settings = settings::load(&state)?;
    let Some(slack) = Slack::from_keychain(&settings)? else {
        needed(&state, &Why::Missing);
        return Err(words(&Why::Missing));
    };
    let answer = match slack.call("auth.test", &[]) {
        Ok(answer) => answer,
        Err(slack::Error::SignedOut(error)) => {
            let why = Why::Refused(error);
            needed(&state, &why);
            return Err(words(&why));
        }
        Err(error) => return Err(error.into()),
    };
    clear(&state);
    println!(
        "Signed in to Slack as {} on {}",
        answer["user"].as_str().unwrap_or("someone"),
        answer["url"].as_str().unwrap_or(&settings.workspace_url)
    );
    Ok(())
}

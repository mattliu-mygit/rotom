//! Rotom's fixed steps in Chrome through its Cua daemon (`cua.rs`): reading the pull request off a
//! Devin session's page, and `devin-sign-in`, which opens that page's Chrome profile for Matt to
//! sign in.
//!
//! Both run a Chrome of Rotom's own, on its isolated profile `rotom` (Cua's `isolated_named`),
//! which keeps its Devin sign-in between runs; the process ends with the Cua session. Rotom never
//! clicks or types in it: it only navigates to app.devin.ai and reads the page, and the daemon's
//! manifest refuses every other site.
//!
//! Each step goes: `start_session`; `browser_prepare`, which launches that Chrome; `list_windows`
//! and `get_browser_state` on a window to bind its tab (only the main window binds, and a "Restore
//! pages?" bubble is a second window, so Rotom tries the largest first, and again briefly, since
//! binding right after launch can race); `browser_navigate`; reads of the page; and
//! `end_session`, which closes that Chrome, when the `Browser` drops. A refusal from Cua fails the
//! step with Cua's code.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::cua::{self, Daemon, StartError};
use crate::{Result, signals, state};

/// Rotom's Cua session and Chrome profile.
const SESSION: &str = "rotom";
const PROFILE: &str = "rotom";
const DEVIN: &str = "https://app.devin.ai";
/// How many times Rotom lists Chrome's windows to bind one, a tick apart.
const BIND_TRIES: usize = 5;
/// How many times Rotom reads a session's page for its pull request, a tick apart, while Devin's
/// app loads it.
const PAGE_LOOKS: usize = 10;
/// How long `devin-sign-in` waits for Matt to sign in; the action's time limit, 900 s, leaves room
/// to start and stop the daemon.
const SIGN_IN_LIMIT: Duration = Duration::from_secs(10 * 60);

/// What a Devin session's page shows.
#[derive(Debug, PartialEq)]
pub enum Page {
    /// The distinct GitHub pull requests it links, in page order; none when it links none.
    PullRequests(Vec<String>),
    /// Devin's "Unauthorized" page: the profile isn't signed in, or its account can't see the
    /// session.
    SignedOut,
}

/// Rotom's Chrome, bound to its tab, on Rotom's daemon; closed when it drops.
pub struct Browser {
    daemon: Daemon,
    target: String,
    tab: String,
}

impl Browser {
    /// Starts the daemon and Rotom's Chrome, and binds its tab.
    pub fn open(state: &std::path::Path) -> std::result::Result<Browser, StartError> {
        let daemon = Daemon::start(state, &cua::LOOKUP)?;
        let started = checked(
            "start_session",
            daemon.call("start_session", &json!({"session": SESSION})),
        );
        // From here, dropping the browser ends the session.
        let mut browser = Browser {
            daemon,
            target: String::new(),
            tab: String::new(),
        };
        started
            .and_then(|_| browser.bind())
            .map_err(StartError::Failed)?;
        Ok(browser)
    }

    fn bind(&mut self) -> Result<()> {
        let prepared = checked(
            "browser_prepare",
            self.daemon.call(
                "browser_prepare",
                &json!({
                    "session": SESSION,
                    "allow_launch": true,
                    "profile": {"mode": "isolated_named", "name": PROFILE},
                }),
            ),
        )?;
        let pid = prepared["prepared_pid"]
            .as_u64()
            .ok_or("Cua's browser_prepare named no Chrome process")?;
        let mut why = "Chrome showed no window".to_owned();
        for _ in 0..BIND_TRIES {
            let listed = checked(
                "list_windows",
                self.daemon
                    .call("list_windows", &json!({"session": SESSION, "pid": pid})),
            )?;
            let mut windows: Vec<&Value> =
                listed["windows"].as_array().into_iter().flatten().collect();
            windows.sort_by(|a, b| area(b).total_cmp(&area(a)));
            for window in windows {
                let Some(window_id) = window["window_id"].as_u64() else {
                    continue;
                };
                let bound = self.daemon.call(
                    "get_browser_state",
                    &json!({"session": SESSION, "pid": pid, "window_id": window_id}),
                )?;
                if let Some(refusal) = refusal(&bound) {
                    why = format!("Cua refused get_browser_state ({refusal})");
                    continue;
                }
                let tabs = bound["tabs"].as_array().into_iter().flatten();
                let tab = tabs
                    .clone()
                    .find(|tab| tab["active"] == true)
                    .or_else(|| tabs.clone().next());
                if let (Some(target), Some(tab)) = (
                    bound["target_id"].as_str(),
                    tab.and_then(|tab| tab["tab_id"].as_str()),
                ) {
                    self.target = target.to_owned();
                    self.tab = tab.to_owned();
                    return Ok(());
                }
            }
            std::thread::sleep(cua::tick());
        }
        Err(format!("Rotom couldn't bind Chrome's window: {why}"))
    }

    fn navigate(&self, url: &str) -> Result<()> {
        checked(
            "browser_navigate",
            self.daemon.call(
                "browser_navigate",
                &json!({"session": SESSION, "target_id": self.target, "tab_id": self.tab, "url": url}),
            ),
        )
        .map(|_| ())
    }

    /// The tab's page as `format` (`dom_refs_v1` or `semantic_v2`), a refusal included.
    fn read(&self, format: &str) -> Result<Value> {
        self.daemon.call(
            "get_browser_state",
            &json!({
                "session": SESSION,
                "target_id": self.target,
                "tab_id": self.tab,
                "snapshot_format": format,
            }),
        )
    }

    /// Opens Devin's page of `session` and reads the pull requests it links, waiting while it
    /// loads. `dom_refs_v1` lists each `<a>` with its `href`, which `semantic_v2` drops; a
    /// page with more refs than Cua returns (`truncated`) may hide a link past the cut.
    pub fn devin_page(&self, session: &str) -> Result<Page> {
        self.navigate(&format!("{DEVIN}/sessions/{session}"))?;
        for _ in 0..PAGE_LOOKS {
            std::thread::sleep(cua::tick());
            let refs = checked("get_browser_state", self.read("dom_refs_v1"))?;
            let prs = pull_requests(&refs);
            if !prs.is_empty() {
                return Ok(Page::PullRequests(prs));
            }
            let page = checked("get_browser_state", self.read("semantic_v2"))?;
            if signed_out(&page) {
                return Ok(Page::SignedOut);
            }
        }
        Ok(Page::PullRequests(Vec::new()))
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        if let Err(error) = self
            .daemon
            .cleanup_call("end_session", &json!({"session": SESSION}))
        {
            eprintln!("can't end Rotom's Cua session: {error}");
        }
    }
}

/// `devin-sign-in`: opens app.devin.ai in Rotom's Chrome profile and waits, up to
/// `SIGN_IN_LIMIT`, until the page there is no longer signed out, then closes that Chrome. While
/// Matt signs in on another site, such as Google's, Cua refuses to read the page, which is
/// expected.
pub fn sign_in() -> Result<()> {
    signals::catch();
    let state = state::dir()?;
    let _ = prompting_time_plugin::progress::report("Opening Rotom's Chrome on app.devin.ai");
    let browser = Browser::open(&state).map_err(|error| match error {
        StartError::Busy => {
            "Rotom is reading a Devin page in its Chrome now; try again once the poll ends".into()
        }
        StartError::Failed(why) => format!("Rotom couldn't open its Chrome: {why}"),
    })?;
    browser.navigate(DEVIN)?;
    let _ = prompting_time_plugin::progress::report(
        "Waiting for you to sign in to Devin in the Chrome window Rotom opened",
    );
    let started = Instant::now();
    // Signed in on two looks in a row, so a page still loading, or about to send Matt to the
    // sign-in site, doesn't count.
    let mut signed_in = 0;
    while signed_in < 2 {
        if signals::stopping() {
            return Err("Rotom was stopped before you signed in to Devin".into());
        }
        if started.elapsed() > SIGN_IN_LIMIT {
            return Err(format!(
                "you didn't sign in to Devin within {} minutes; run Sign in to Devin again",
                SIGN_IN_LIMIT.as_secs() / 60
            ));
        }
        std::thread::sleep(cua::tick() * 2);
        signed_in = match browser.read("semantic_v2") {
            Ok(page) if refusal(&page).is_none() && on_devin(&page) && !signed_out(&page) => {
                signed_in + 1
            }
            _ => 0,
        };
    }
    // The next poll reads the pages that were signed out again, rather than an hour later.
    let _ = std::fs::remove_file(state.join(state::DEVIN_PAGES));
    drop(browser);
    println!("Signed in to Devin in Rotom's Chrome; the next poll reads Devin's pages with it.");
    Ok(())
}

/// `answer` from `tool`, or why Cua refused it.
fn checked(tool: &str, answer: Result<Value>) -> Result<Value> {
    let answer = answer?;
    match refusal(&answer) {
        Some(refusal) => Err(format!("Cua refused {tool} ({refusal})")),
        None => Ok(answer),
    }
}

/// A refused answer's code and message, such as `browser_wrong_target_refused: no CDP target …`;
/// None for any other answer.
fn refusal(answer: &Value) -> Option<String> {
    if answer["status"] != "refused" {
        return None;
    }
    let code = answer["refusal"]["code"].as_str().unwrap_or("no code");
    Some(match answer["refusal"]["message"].as_str() {
        Some(message) => format!("{code}: {message}"),
        None => code.to_owned(),
    })
}

fn area(window: &Value) -> f64 {
    let bounds = &window["bounds"];
    bounds["width"].as_f64().unwrap_or(0.0) * bounds["height"].as_f64().unwrap_or(0.0)
}

/// The distinct GitHub pull requests a `dom_refs_v1` snapshot links, such as
/// `https://github.com/example-org/widgets/pull/7` from a ref labelled
/// `href=https://github.com/example-org/widgets/pull/7/files`.
fn pull_requests(snapshot: &Value) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let labels = snapshot["refs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|reference| reference["label"].as_str());
    for label in labels {
        for word in label.split_whitespace() {
            if let Some(pr) = word.strip_prefix("href=").and_then(pull_request)
                && !found.contains(&pr)
            {
                found.push(pr);
            }
        }
    }
    found
}

/// `url` as `https://github.com/<owner>/<repo>/pull/<n>` when it is a pull request's page or one
/// of its tabs.
pub fn pull_request(url: &str) -> Option<String> {
    let mut parts = url.strip_prefix("https://github.com/")?.split('/');
    let (owner, repo, pull, number) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    let number = number.split(['?', '#']).next()?;
    let name = |part: &str| {
        !part.is_empty()
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    (name(owner)
        && name(repo)
        && pull == "pull"
        && !number.is_empty()
        && number.chars().all(|c| c.is_ascii_digit()))
    .then(|| format!("https://github.com/{owner}/{repo}/pull/{number}"))
}

/// Whether a `semantic_v2` snapshot is Devin's signed-out page: its "Unauthorized" heading, or
/// its "Log in" button.
fn signed_out(snapshot: &Value) -> bool {
    let outline = snapshot["outline"].as_str().unwrap_or_default();
    outline.contains("heading \"Unauthorized\"")
        || outline.contains("permission to access this session")
        || outline.contains("button \"Log in\"")
}

/// Whether a `semantic_v2` snapshot is a loaded page on app.devin.ai, not its login page.
fn on_devin(snapshot: &Value) -> bool {
    let url = snapshot["page"]["url"].as_str().unwrap_or_default();
    let path = url.strip_prefix(DEVIN).unwrap_or("/login");
    let outline = snapshot["outline"].as_str().unwrap_or_default();
    (path.is_empty() || path.starts_with(['/', '?', '#']))
        && !path.starts_with("/login")
        && !path.starts_with("/signup")
        && !outline.trim().is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pull_request_links_are_read_from_hrefs() {
        let snapshot = json!({"refs": [
            {"node": "a", "label": "aria-label=Home href=/", "ref": "p1:1"},
            {"node": "div", "label": null, "ref": "p1:2"},
            {"node": "a", "label": "href=https://github.com/example-org/widgets/pull/7", "ref": "p1:3"},
            {"node": "a", "label": "href=https://github.com/example-org/widgets/pull/7/files?w=1", "ref": "p1:4"},
            {"node": "a", "label": "href=https://github.com/example-org/widgets/issues/9", "ref": "p1:5"},
            {"node": "a", "label": "href=https://github.com.evil.example/o/r/pull/1", "ref": "p1:6"},
            {"node": "a", "label": "href=https://github.com/o/r/pull/12#top", "ref": "p1:7"},
        ]});
        assert_eq!(
            pull_requests(&snapshot),
            [
                "https://github.com/example-org/widgets/pull/7",
                "https://github.com/o/r/pull/12"
            ]
        );
        for url in [
            "https://github.com/o/r/pull/",
            "https://github.com/o/r/pull/7x",
            "https://github.com//r/pull/7",
            "http://github.com/o/r/pull/7",
        ] {
            assert_eq!(pull_request(url), None, "{url}");
        }
    }

    #[test]
    fn devins_unauthorized_page_is_signed_out() {
        // As Cua 0.73.7 shows Devin's session page to a profile that isn't signed in.
        let unauthorized = json!({"outline": "- banner\n- button \"Log in\" [focusable=true]\n- heading \"Unauthorized\"\n- paragraph\n  - statictext \"You don't have permission to access this session.\""});
        assert!(signed_out(&unauthorized));
        // Either sign alone is enough, in case Devin changes the other.
        assert!(signed_out(
            &json!({"outline": "- heading \"Unauthorized\""})
        ));
        assert!(signed_out(
            &json!({"outline": "- button \"Log in\" [focusable=true]"})
        ));
        let session =
            json!({"outline": "- banner\n- heading \"Fix the flaky test\"\n- link \"PR #7\""});
        assert!(!signed_out(&session));
    }

    #[test]
    fn only_a_loaded_page_on_devin_counts_as_signed_in() {
        let page = |url: &str, outline: &str| json!({"page": {"url": url}, "outline": outline});
        assert!(on_devin(&page(
            "https://app.devin.ai/",
            "- heading \"Home\""
        )));
        assert!(on_devin(&page(
            "https://app.devin.ai",
            "- heading \"Home\""
        )));
        assert!(!on_devin(&page(
            "https://app.devin.ai/login",
            "- heading \"Log in\""
        )));
        assert!(!on_devin(&page(
            "https://app.devin.ai.evil.example/",
            "- x"
        )));
        assert!(!on_devin(&page("https://app.devin.ai/", "")));
        assert!(!on_devin(&page("https://accounts.google.com/", "- x")));
    }
}

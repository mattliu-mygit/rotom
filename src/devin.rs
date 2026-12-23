//! The GitHub pull request a Devin session opened, from three sources in turn (`Lookup`):
//!
//! 1. Devin's v3 API, when the Keychain holds a token, at the address `devin_url` names
//!    (`devin_host::api_of`):
//!    `GET /v3/organizations/{org}/sessions/devin-<id>` returns `pull_requests: [{pr_url}]`. The
//!    token must have created the session, hold `session.view` on it, or have `ViewOrgSessions`.
//! 2. GitHub's search through Matt's `gh` login: `gh search prs <id>`, keeping only the pull
//!    requests whose description holds the session's exact URL on any of Devin's hosts
//!    (`devin_host.rs`), which Devin writes as "Link to Devin session:
//!    https://app.devin.ai/sessions/<id>", or on an enterprise deployment
//!    "https://example.devinenterprise.com/sessions/<id>".
//! 3. Devin's session page at the `devin_url` setting's address, read in Rotom's own Chrome
//!    through its Cua daemon (`cua_steps.rs`), when neither found one, and at most once an hour per session: `devin-pages.json` in the
//!    state folder keeps each session's last read and what it found, which later lookups within
//!    the hour reuse.
//!
//! The first source that names pull requests decides. A session that opened several, such as a
//! stack, stands for all of them, oldest first.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use eevee_os::signals;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};
use ureq::Agent;

use crate::cua::StartError;
use crate::cua_steps::{Browser, Page};
use crate::settings::Settings;
use crate::{child, devin_host, http, secrets, state};

/// How many of GitHub's search results Rotom reads; Devin's own pull requests for a session come
/// first, since their descriptions hold its ID.
const GH_LIMIT: &str = "30";
const GH_TIME_LIMIT: Duration = Duration::from_secs(60);
/// The GitHub app that opens Devin's pull requests. `gh search prs --app` filters by it; its
/// answers name the author `devin-ai-integration[bot]` today, and `app/devin-ai-integration` as
/// `gh pr list` does, which Rotom takes too.
const DEVIN_APP: &str = "devin-ai-integration";
const DEVIN_APP_LOGINS: [&str; 2] = ["devin-ai-integration[bot]", "app/devin-ai-integration"];
/// How long a read of a session's page in Chrome stands before Rotom reads it again.
const PAGE_AGAIN_AFTER: SignedDuration = SignedDuration::from_hours(1);

/// Devin's API with Matt's token. It has no Debug, so the token can't reach a log by accident.
pub struct Devin {
    base: String,
    org: String,
    token: String,
    agent: Agent,
}

/// Looks up the pull requests of Devin sessions, each session once. It starts Rotom's Cua daemon
/// for the first session that needs Chrome, and stops it when it drops, so one poll's pass, or
/// one draft's facts, starts it at most once.
pub struct Lookup<'a> {
    state: &'a Path,
    /// The address Rotom's Chrome reads session pages at, the `devin_url` setting.
    devin_url: String,
    /// Devin's API; None without a token, which skips it.
    api: crate::Result<Option<Devin>>,
    /// Rotom's Chrome once a lookup needed it, or why it couldn't start.
    browser: Option<Result<Browser, String>>,
    answers: BTreeMap<String, crate::Result<Vec<String>>>,
}

impl<'a> Lookup<'a> {
    pub fn new(state: &'a Path, settings: &Settings) -> Lookup<'a> {
        Lookup {
            state,
            devin_url: settings.devin_url.clone(),
            api: Devin::from_keychain(settings),
            browser: None,
            answers: BTreeMap::new(),
        }
    }

    /// The URLs of the pull requests `session` opened, oldest first; none when no source found
    /// one, or what each source that failed said.
    pub fn prs_for(&mut self, session: &str) -> crate::Result<Vec<String>> {
        if let Some(answer) = self.answers.get(session) {
            return answer.clone();
        }
        let answer = self.find(session);
        self.answers.insert(session.to_owned(), answer.clone());
        answer
    }

    fn find(&mut self, session: &str) -> crate::Result<Vec<String>> {
        let mut failures = Vec::new();
        let api = match &self.api {
            Ok(Some(devin)) => Some(devin.pr_for(session)),
            Ok(None) => None,
            Err(why) => Some(Err(why.clone())),
        };
        if let Some(found) = api.and_then(|prs| decide(prs, &mut failures)) {
            return found;
        }
        if let Some(found) = decide(github(session), &mut failures) {
            return found;
        }
        let chrome = self.chrome(session);
        if let Some(found) = decide(chrome, &mut failures) {
            return found;
        }
        if failures.is_empty() {
            Ok(Vec::new())
        } else {
            Err(failures.join("; "))
        }
    }

    /// The pull requests Devin's page of `session` links, read in Chrome, or what an earlier read
    /// within the hour found.
    fn chrome(&mut self, session: &str) -> crate::Result<Vec<String>> {
        if let Some(why) = crate::cua::unavailable() {
            return Err(format!("Devin's page in Chrome: {why}"));
        }
        let now = Timestamp::now();
        let mut pages = page_reads();
        if let Some(read) = pages.get(session)
            && let Some(at) = read["at"]
                .as_str()
                .and_then(|at| at.parse::<Timestamp>().ok())
            && now.duration_since(at) < PAGE_AGAIN_AFTER
        {
            return match read["problem"].as_str() {
                Some(problem) => Err(format!(
                    "{problem} (at {}; Rotom reads the page again an hour later)",
                    at.to_zoned_datetime(TimeZone::system())
                        .strftime("%-I:%M %p")
                )),
                None => Ok(read["prs"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|pr| pr.as_str().map(str::to_owned))
                    .collect()),
            };
        }
        if signals::stopping() {
            return Err("Rotom was stopped before it read Devin's page in Chrome".into());
        }
        if self.browser.is_none() {
            self.browser = match Browser::open(self.state, &self.devin_url) {
                Ok(browser) => Some(Ok(browser)),
                Err(StartError::Busy) => {
                    return Err(
                        "Devin's page in Chrome: Rotom's Chrome is busy with another \
                         Devin lookup or Sign in to Devin; a later poll reads it"
                            .into(),
                    );
                }
                Err(StartError::Failed(why)) => Some(Err(why)),
            };
        }
        let read = match self.browser.as_ref().expect("opened above") {
            Ok(browser) => browser.devin_page(session),
            Err(why) => Err(format!("Rotom couldn't open its Chrome: {why}")),
        };
        let answer = match read {
            Ok(Page::PullRequests(prs)) => Ok(prs),
            Ok(Page::SignedOut) => Err(format!(
                "Devin's page in Chrome says Unauthorized: Rotom's Chrome isn't signed in to \
                 Devin, or its account can't see session {session}. Run Sign in to Devin, then \
                 Poll now"
            )),
            Err(why) => Err(format!("Devin's page in Chrome: {why}")),
        };
        // A read SIGTERM cut short says nothing about the page, so it doesn't count.
        if !signals::stopping() {
            let record = match &answer {
                Ok(prs) => json!({"at": now.to_string(), "prs": prs}),
                Err(problem) => json!({"at": now.to_string(), "problem": problem}),
            };
            pages.retain(|_, read| {
                read["at"]
                    .as_str()
                    .and_then(|at| at.parse::<Timestamp>().ok())
                    .is_some_and(|at| now.duration_since(at) < PAGE_AGAIN_AFTER)
            });
            pages.insert(session.to_owned(), record);
            let text = serde_json::to_string_pretty(&pages).expect("a map is JSON");
            match pages_file() {
                Ok(path) => {
                    if let Err(error) =
                        eevee_os::fs::write_atomic(&path, format!("{text}\n").as_bytes(), 0o600)
                    {
                        eprintln!("can't write {}: {error}", path.display());
                    }
                }
                Err(error) => eprintln!("can't keep Devin's page reads: {error}"),
            }
        }
        answer
    }
}

/// What one source's answer, `prs`, decides: its pull requests, oldest first; None to ask the
/// next source, with the source's failure added to `failures`.
fn decide(
    prs: crate::Result<Vec<String>>,
    failures: &mut Vec<String>,
) -> Option<crate::Result<Vec<String>>> {
    match prs {
        Ok(prs) if prs.is_empty() => None,
        Ok(prs) => Some(Ok(oldest_first(prs))),
        Err(why) => {
            failures.push(why);
            None
        }
    }
}

/// `prs` without repeats, by repository and then number, so a stack reads bottom to top.
fn oldest_first(mut prs: Vec<String>) -> Vec<String> {
    fn key(pr: &str) -> (&str, u64) {
        match pr.rsplit_once("/pull/") {
            Some((repo, number)) => (repo, number.parse().unwrap_or(u64::MAX)),
            None => (pr, u64::MAX),
        }
    }
    prs.sort_by(|a, b| key(a).cmp(&key(b)).then_with(|| a.cmp(b)));
    prs.dedup();
    prs
}

/// Where the page reads are kept: `<cache>/devin-pages.json`.
fn pages_file() -> crate::Result<std::path::PathBuf> {
    Ok(state::cache()?.join(state::DEVIN_PAGES))
}

/// Each session's last read of its page in Chrome: `{"<session>": {"at", "prs" | "problem"}}`.
fn page_reads() -> BTreeMap<String, Value> {
    pages_file()
        .ok()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// The pull requests GitHub's search finds that Devin's app opened for `session`, through Matt's
/// `gh` login.
fn github(session: &str) -> crate::Result<Vec<String>> {
    let ended = child::run(
        // The session ID comes from a Slack message, so it goes last, after "--", where gh
        // takes it as the query even when it looks like a flag.
        Command::new("gh").args([
            "search",
            "prs",
            "--app",
            DEVIN_APP,
            "--json",
            "url,body,author",
            "--limit",
            GH_LIMIT,
            "--",
            session,
        ]),
        GH_TIME_LIMIT,
        true,
    )
    .map_err(|why| format!("GitHub search: {why}"))?;
    if !ended.status.success() {
        return Err(format!("GitHub search: gh failed: {}", ended.why()));
    }
    let found: Vec<Value> = serde_json::from_str(&ended.stdout).map_err(|_| {
        "GitHub search: gh answered with something other than a JSON list".to_owned()
    })?;
    let mut prs: Vec<String> = Vec::new();
    for pr in &found {
        let (Some(url), Some(body)) = (pr["url"].as_str(), pr["body"].as_str()) else {
            continue;
        };
        // Anyone can copy Devin's line into a pull request of their own; only Devin's app opens
        // its pull requests, under a name GitHub keeps for that app.
        if pr["author"]["login"]
            .as_str()
            .is_some_and(|login| DEVIN_APP_LOGINS.contains(&login))
            && opened_by_session(body, session)
            && !prs.iter().any(|known| known == url)
        {
            prs.push(url.to_owned());
        }
    }
    Ok(prs)
}

/// Whether a pull request's description `body` says `session` opened it: Devin's own line
/// "Link to Devin session: <its URL>". A teammate's pull request that only mentions the session,
/// such as "Follow-up to <its URL>", doesn't count.
fn opened_by_session(body: &str, session: &str) -> bool {
    body.lines().any(|line| {
        line.trim_start()
            .strip_prefix("Link to Devin session:")
            .is_some_and(|rest| links_session(rest, session))
    })
}

/// Whether `text` holds `session`'s URL, `<host>/sessions/<session>` on one of Devin's hosts,
/// such as `app.devin.ai` or `example.devinenterprise.com`, not followed by more of an ID, so
/// `abc` isn't found in a link to `abcdef`.
fn links_session(text: &str, session: &str) -> bool {
    let path = format!("/sessions/{session}");
    text.match_indices(&path).any(|(at, _)| {
        devin_host::is_devin(devin_host::ending(&text[..at]))
            && !text[at + path.len()..]
                .starts_with(|c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    })
}

impl Devin {
    /// Devin's API; None when the Keychain has no Devin token, or why Rotom can't ask it with
    /// the one it has.
    pub fn from_keychain(settings: &Settings) -> crate::Result<Option<Devin>> {
        let Some(token) = secrets::read(secrets::DEVIN_TOKEN)? else {
            return Ok(None);
        };
        let Some(org) = settings.devin_org.clone() else {
            return Err(
                "Rotom has a Devin API token, but its Devin organization setting is empty; set \
                 Devin organization (org-…) in Rotom's settings"
                    .into(),
            );
        };
        Ok(Some(Devin {
            base: http::base_url(
                &devin_host::api_of(&settings.devin_url),
                "ROTOM_TEST_DEVIN_URL",
            ),
            org,
            token,
            agent: http::agent(),
        }))
    }

    /// The URLs of the pull requests `session` opened, or why Devin couldn't say.
    fn pr_for(&self, session: &str) -> crate::Result<Vec<String>> {
        let url = format!(
            "{}/v3/organizations/{}/sessions/devin-{session}",
            self.base, self.org
        );
        let mut response = self
            .agent
            .get(&url)
            .header("Authorization", &format!("Bearer {}", self.token))
            .call()
            .map_err(|error| format!("Devin's API failed for session {session}: {error}"))?;
        let status = response.status().as_u16();
        match status {
            200 => {}
            401 | 403 => {
                return Err(format!(
                    "Devin refused the token for session {session} (HTTP {status}); it must \
                     belong to {} and be able to view the session",
                    self.org
                ));
            }
            404 => return Err(format!("Devin has no session {session} in {}", self.org)),
            _ => {
                return Err(format!(
                    "Devin answered HTTP {status} for session {session}"
                ));
            }
        }
        let body = response
            .body_mut()
            .read_to_string()
            .map_err(|error| format!("can't read Devin's answer for session {session}: {error}"))?;
        let answer: Value = serde_json::from_str(&body)
            .map_err(|_| format!("Devin's answer for session {session} is not JSON"))?;
        Ok(answer["pull_requests"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|pr| pr["pr_url"].as_str().map(str::to_owned))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stack_reads_bottom_to_top_by_repository_then_number() {
        let pr = |repo: &str, n: u32| format!("https://github.com/example-org/{repo}/pull/{n}");
        assert_eq!(
            oldest_first(vec![
                pr("widgets", 10),
                pr("gadgets", 3),
                pr("widgets", 9),
                pr("widgets", 10),
            ]),
            [pr("gadgets", 3), pr("widgets", 9), pr("widgets", 10)]
        );
    }

    #[test]
    fn only_the_exact_session_url_links_a_session() {
        let id = "0123456789abcdef0123456789abcdef";
        let body = format!(
            "Link to Devin session: https://app.devin.ai/sessions/{id}\nRequested by: someone"
        );
        assert!(links_session(&body, id));
        assert!(links_session(
            &format!("(https://app.devin.ai/sessions/{id})"),
            id
        ));
        assert!(!links_session(
            &format!("https://app.devin.ai/sessions/{id}ff"),
            id
        ));
        assert!(!links_session(
            &format!("https://app.devin.ai/sessions/{id}-2"),
            id
        ));
        assert!(!links_session(&format!("mentions {id} in passing"), id));
        assert!(!links_session(
            &format!("https://evil.example/sessions/{id}"),
            id
        ));
        assert!(!links_session(
            "https://app.devin.ai/sessions/0123456789abcdef",
            id
        ));
    }

    #[test]
    fn only_devins_own_line_says_the_session_opened_the_pull_request() {
        let id = "0123456789abcdef0123456789abcdef";
        let url = format!("https://example.devinenterprise.com/sessions/{id}");
        assert!(opened_by_session(
            &format!("Fixes it.\n\nLink to Devin session: {url}\nRequested by: someone"),
            id
        ));
        assert!(!opened_by_session(&format!("Follow-up to {url}"), id));
        assert!(!opened_by_session(
            &format!("Link to Devin session: {url}ff"),
            id
        ));
    }

    #[test]
    fn the_exact_session_url_on_an_enterprise_host_links_a_session() {
        let id = "0123456789abcdef0123456789abcdef";
        let host = "https://example.devinenterprise.com";
        assert!(links_session(
            &format!("Link to Devin session: {host}/sessions/{id}\nRequested by: someone"),
            id
        ));
        assert!(!links_session(&format!("{host}/sessions/{id}ff"), id));
        for other in [
            "https://devinenterprise.com",
            "https://a.b.devinenterprise.com",
            "https://example.devinenterprise.com.evil.example",
        ] {
            assert!(
                !links_session(&format!("{other}/sessions/{id}"), id),
                "{other}"
            );
        }
    }
}

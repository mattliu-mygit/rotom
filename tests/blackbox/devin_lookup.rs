//! How a poll finds a Devin session's pull request when Devin's API can't say: GitHub's search
//! through the stand-in `gh`, then Devin's page in Rotom's own Chrome through the stand-in
//! `cua-driver`, on a daemon Rotom starts with the stand-in `open` and stops after the pass; and
//! `devin-sign-in`, which opens that Chrome for Matt to sign in.

use std::fs;
use std::process::{Output, Stdio};
use std::time::{Duration, Instant};

use eevee_os::spawn::Spawn;
use serde_json::{Value, json};

use crate::common::*;
use crate::fake_devin::{self, FakeDevin};
use crate::fake_slack::{self, FakeSlack, TEAM};

const SESSION: &str = "0123456789abcdef0123456789abcdef";
const PR_7: &str = "https://github.com/example-org/widgets/pull/7";
const PR_8: &str = "https://github.com/example-org/widgets/pull/8";
const DEVIN_APP: &str = "devin-ai-integration[bot]";
/// An enterprise deployment's Devin address, made up.
const ENTERPRISE: &str = "https://example.devinenterprise.com";

/// The fake Slack serves on its own threads, so the world needn't keep it.
struct World {
    rotom: Rotom,
    devin: FakeDevin,
}

/// A Rotom signed in to the fake Slack, with a Devin token whose API lists no pull request for
/// `SESSION`, and a message of Matt's linking `SESSION`.
fn world() -> World {
    let slack = FakeSlack::start();
    let devin = FakeDevin::start();
    let rotom = Rotom::new().with_apis(&slack.url, &devin.url);
    rotom.secrets(json!({
        "slack-token": fake_slack::TOKEN,
        "slack-cookie": fake_slack::COOKIE,
        "devin-token": fake_devin::TOKEN,
    }));
    rotom.ok(&[
        "save-settings",
        &json!({"devin_org": fake_devin::ORG}).to_string(),
    ]);
    devin.session(SESSION, &[]);
    slack.post(
        &TEAM,
        1,
        &format!("Fixed in <https://app.devin.ai/sessions/{SESSION}>"),
    );
    World { rotom, devin }
}

fn row(rotom: &Rotom) -> Value {
    let status = rotom.checked_status();
    let items = status["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{status}");
    items[0].clone()
}

/// A `dom_refs_v1` snapshot whose refs link `hrefs`.
fn page_linking(hrefs: &[&str]) -> Value {
    let refs: Vec<Value> = hrefs
        .iter()
        .enumerate()
        .map(|(at, href)| {
            // Devin's page links each of the session's pull requests from an "Open in GitHub"
            // button; other links, such as ones in the chat, are plain.
            let label = if href.starts_with("https://github.com/") {
                format!("aria-label=Open in GitHub href={href} role=button")
            } else {
                format!("href={href}")
            };
            json!({"node": "a", "label": label, "ref": format!("p1:{at}"), "frame": "main"})
        })
        .collect();
    json!({"status": "ok", "truncated": false, "url": format!("https://app.devin.ai/sessions/{SESSION}"), "refs": refs})
}

/// Each command the stand-ins ran, shortened to its program or Cua tool: `open`, `status`,
/// `stop`, or the tool a `call` named.
fn steps(rotom: &Rotom) -> Vec<String> {
    rotom
        .cua_calls()
        .iter()
        .map(|line| {
            let words: Vec<&str> = line.split(' ').collect();
            match words[0] {
                "call" => words[3].to_owned(),
                other => other.to_owned(),
            }
        })
        .collect()
}

#[test]
fn gh_finds_the_pr_whose_description_holds_the_exact_session_url() {
    let World { rotom, devin, .. } = world();
    rotom.gh_answer(
        SESSION,
        json!([
            {"url": PR_8, "author": {"login": DEVIN_APP}, "body": format!("Follows up on https://app.devin.ai/sessions/{SESSION}0 and {SESSION}")},
            {"url": PR_8, "author": {"login": DEVIN_APP}, "body": format!("A teammate's follow-up to https://app.devin.ai/sessions/{SESSION}")},
            {"url": "https://github.com/stranger/unrelated/pull/1", "author": {"login": "stranger"}, "body": format!("Link to Devin session: https://app.devin.ai/sessions/{SESSION}")},
            {"url": PR_7, "author": {"login": DEVIN_APP}, "body": format!("Fixes it.\n\nLink to Devin session: https://app.devin.ai/sessions/{SESSION}\nRequested by: Matt")},
        ]),
    );
    assert_eq!(rotom.poll_once()["added"], 1);
    let row = row(&rotom);
    assert_eq!(row["group"], "ready", "{row}");
    assert_eq!(
        row["detail"],
        format!("https://app.devin.ai/sessions/{SESSION} → {PR_7}").as_str()
    );
    assert_eq!(devin.calls().len(), 1);
    assert_eq!(
        rotom.gh_calls(),
        [format!(
            "search prs --app devin-ai-integration --json url,body,author --limit 30 -- {SESSION}"
        )]
    );
    // GitHub found it, so Rotom never started Cua.
    assert!(rotom.cua_calls().is_empty());
}

#[test]
fn gh_accepts_the_exact_session_url_on_an_enterprise_host() {
    let World { rotom, .. } = world();
    rotom.gh_answer(
        SESSION,
        json!([
            {"url": PR_8, "author": {"login": DEVIN_APP}, "body": format!("Copied from https://evil.example/sessions/{SESSION}")},
            {"url": PR_7, "author": {"login": "app/devin-ai-integration"}, "body": format!("Fixes it.\n\nLink to Devin session: {ENTERPRISE}/sessions/{SESSION}\nRequested by: Matt")},
        ]),
    );
    rotom.poll_once();
    let row = row(&rotom);
    assert_eq!(row["group"], "ready", "{row}");
    assert!(
        row["detail"]
            .as_str()
            .unwrap()
            .ends_with(&format!("{SESSION} → {PR_7}")),
        "{row}"
    );
    assert!(rotom.cua_calls().is_empty());
}

#[test]
fn chrome_reads_the_session_page_at_the_devin_address_and_its_manifest_allows_only_that() {
    let World { rotom, .. } = world();
    rotom.ok(&[
        "save-settings",
        &json!({"devin_url": format!("{ENTERPRISE}/")}).to_string(),
    ]);
    rotom.cua_answer("get_browser_state.dom", page_linking(&[PR_7]));
    rotom.poll_once();
    assert_eq!(row(&rotom)["group"], "ready");
    let calls = rotom.cua_calls();
    let navigate = calls
        .iter()
        .find(|line| line.contains("browser_navigate"))
        .unwrap();
    assert!(
        navigate.ends_with(&format!("\"url\":\"{ENTERPRISE}/sessions/{SESSION}\"}}")),
        "{navigate}"
    );
    let manifest = fs::read_to_string(rotom.state.join("cua-manifest.yaml")).unwrap();
    assert!(
        manifest.contains(&format!(
            "    origins:\n      - {ENTERPRISE}\n      - about:blank\n"
        )),
        "{manifest}"
    );
    assert!(!manifest.contains("app.devin.ai"), "{manifest}");
}

#[test]
fn gh_finding_a_stack_for_a_session_swaps_in_all_of_it_oldest_first_without_chrome() {
    let World { rotom, .. } = world();
    let body = format!("Link to Devin session: https://app.devin.ai/sessions/{SESSION}");
    rotom.gh_answer(
        SESSION,
        json!([{"url": PR_8, "author": {"login": DEVIN_APP}, "body": body}, {"url": PR_7, "author": {"login": DEVIN_APP}, "body": body}, {"url": PR_8, "author": {"login": DEVIN_APP}, "body": body}]),
    );
    rotom.poll_once();
    let row = row(&rotom);
    assert_eq!(row["group"], "ready", "{row}");
    assert!(
        row["detail"]
            .as_str()
            .unwrap()
            .ends_with(&format!("{SESSION} → {PR_7}, {PR_8}")),
        "{row}"
    );
    assert!(rotom.cua_calls().is_empty());
}

#[test]
fn with_nothing_from_the_api_or_gh_rotom_reads_the_pr_off_devins_page_in_its_own_chrome() {
    let World { rotom, .. } = world();
    rotom.cua_answer(
        "get_browser_state.dom",
        page_linking(&["/", &format!("{PR_7}/files"), "https://docs.devin.ai/"]),
    );
    assert_eq!(rotom.poll_once()["added"], 1);
    let row = row(&rotom);
    assert_eq!(row["group"], "ready", "{row}");
    assert_eq!(
        row["detail"],
        format!("https://app.devin.ai/sessions/{SESSION} → {PR_7}").as_str()
    );

    let state = rotom.state.display().to_string();
    let socket = format!("{state}/cua.sock");
    let calls = rotom.cua_calls();
    assert_eq!(
        calls[1],
        format!(
            "open -n -g {} --args serve --socket {socket} --pid-file {state}/cua.pid \
             --permission-mode bounded --capability-manifest {state}/cua-manifest.yaml \
             --approve-capability-manifest --no-overlay",
            rotom.cua_app().display()
        )
    );
    assert_eq!(
        steps(&rotom),
        [
            "status",
            "open",
            "status",
            "start_session",
            "browser_prepare",
            "list_windows",
            // The larger window first: the main one, which binds.
            "get_browser_state",
            "browser_navigate",
            "get_browser_state",
            "end_session",
            "stop",
        ]
    );
    for line in calls.iter().filter(|line| !line.starts_with("open ")) {
        assert!(
            line.contains(&format!(" --socket {socket}")),
            "{line} names Rotom's socket"
        );
    }
    let call = |at: usize| -> Value {
        let line = &calls[at];
        serde_json::from_str(&line[line.find('{').unwrap()..]).unwrap()
    };
    assert_eq!(
        call(4),
        json!({"session": "rotom", "allow_launch": true, "profile": {"mode": "isolated_named", "name": "rotom"}})
    );
    assert_eq!(
        call(6),
        json!({"session": "rotom", "pid": 4242, "window_id": 1})
    );
    assert_eq!(
        call(7),
        json!({"session": "rotom", "target_id": "bt-1", "tab_id": "tab-1",
            "url": format!("https://app.devin.ai/sessions/{SESSION}")})
    );
    assert_eq!(
        call(8),
        json!({"session": "rotom", "target_id": "bt-1", "tab_id": "tab-1", "snapshot_format": "dom_refs_v1"})
    );
    assert!(!rotom.cua_running(), "the daemon stops after the pass");
    let manifest = fs::read_to_string(rotom.state.join("cua-manifest.yaml")).unwrap();
    for line in [
        "version: 3",
        "expires_after: 1h",
        "idle_timeout: 10m",
        "  tools: [start_session, end_session, list_windows, browser_prepare, get_browser_state, browser_navigate]",
        "    - bundle_id: com.google.Chrome",
        "      - kind: isolated",
        "      - https://app.devin.ai",
        "      - about:blank",
        "    display: false",
    ] {
        assert!(manifest.lines().any(|l| l == line), "{line}\n{manifest}");
    }
}

#[test]
fn only_the_main_window_binds_and_a_race_is_tried_again() {
    let World { rotom, .. } = world();
    // Right after launch the main window refuses once, then binds.
    rotom.cua_answer(
        "get_browser_state.bind-1.0",
        json!({"status": "refused", "refusal": {"code": "browser_wrong_target_refused"}}),
    );
    rotom.cua_answer("get_browser_state.dom", page_linking(&[PR_7]));
    rotom.poll_once();
    assert_eq!(row(&rotom)["group"], "ready");
    let binds: Vec<String> = rotom
        .cua_calls()
        .into_iter()
        .filter(|line| line.contains("\"window_id\""))
        .map(|line| line[line.find("\"window_id\"").unwrap()..].to_owned())
        .collect();
    assert_eq!(
        binds,
        ["\"window_id\":1}", "\"window_id\":2}", "\"window_id\":1}"]
    );
}

#[test]
fn a_refusal_gives_a_failed_row_with_cuas_code_and_still_closes_chrome() {
    let World { rotom, .. } = world();
    rotom.cua_answer(
        "browser_navigate",
        json!({"status": "refused", "refusal": {"code": "browser_origin_outside_scope",
            "message": "the live browser origin is outside the capability manifest"}}),
    );
    rotom.poll_once();
    let row = row(&rotom);
    assert_eq!(row["group"], "failed");
    let detail = row["detail"].as_str().unwrap();
    assert!(
        detail.starts_with(
            "Devin's page in Chrome: Cua refused browser_navigate (browser_origin_outside_scope: \
             the live browser origin is outside the capability manifest)"
        ),
        "{detail}"
    );
    let steps = steps(&rotom);
    assert_eq!(steps[steps.len() - 2..], ["end_session", "stop"]);
    assert!(!rotom.cua_running());
}

#[test]
fn devins_unauthorized_page_fails_pointing_at_sign_in_and_is_read_again_only_after_an_hour() {
    let World { rotom, .. } = world();
    rotom.cua_answer(
        "get_browser_state.semantic",
        json!({"status": "ok", "page": {"url": format!("https://app.devin.ai/sessions/{SESSION}")},
            "outline": "- button \"Log in\" [focusable=true]\n- heading \"Unauthorized\"\n- paragraph\n  - statictext \"You don't have permission to access this session.\""}),
    );
    rotom.poll_once();
    let detail = row(&rotom)["detail"].as_str().unwrap().to_owned();
    assert_eq!(
        detail,
        format!(
            "Devin's page in Chrome says Unauthorized: Rotom's Chrome isn't signed in to Devin, \
             or its account can't see session {SESSION}. Run Sign in to Devin, then Poll now"
        )
    );
    let first = rotom.cua_calls().len();
    assert_eq!(rotom.gh_calls().len(), 1);

    // The next poll within the hour asks the API and GitHub again, but not Chrome.
    rotom.poll_once();
    assert_eq!(rotom.cua_calls().len(), first, "{:#?}", rotom.cua_calls());
    assert_eq!(rotom.gh_calls().len(), 2);
    let detail = row(&rotom)["detail"].as_str().unwrap().to_owned();
    assert!(
        detail.starts_with("Devin's page in Chrome says Unauthorized"),
        "{detail}"
    );
    assert!(
        detail.ends_with("; Rotom reads the page again an hour later)"),
        "{detail}"
    );

    // An hour later it reads the page again.
    let path = rotom.cache.join("devin-pages.json");
    let mut pages: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    let earlier = jiff::Timestamp::now() - jiff::SignedDuration::from_mins(61);
    pages[SESSION]["at"] = earlier.to_string().into();
    fs::write(&path, pages.to_string()).unwrap();
    rotom.poll_once();
    assert!(rotom.cua_calls().len() > first);
}

#[test]
fn sigterm_during_a_chrome_step_closes_chrome_and_stops_the_daemon() {
    let World { rotom, .. } = world();
    rotom.cua_hang("get_browser_state.dom");
    let mut running = rotom.start();
    wait_for("the page read to start", || {
        rotom.root.join("fake-cua/sleeping").exists()
    });
    running.signal(libc::SIGTERM);
    running.wait_ended(Duration::from_secs(5));
    let steps = steps(&rotom);
    assert_eq!(
        steps[steps.len() - 3..],
        ["get_browser_state", "end_session", "stop"],
        "{steps:?}"
    );
    assert_eq!(
        rotom.cua_calls().last().unwrap(),
        &format!("stop --socket {}/cua.sock", rotom.state.display())
    );
    assert!(!rotom.cua_running());
    // A read cut short says nothing about the page, so the next poll reads it.
    assert!(!rotom.cache.join("devin-pages.json").exists());
}

#[test]
fn a_stale_daemon_on_rotoms_socket_is_stopped_before_the_start() {
    let World { rotom, .. } = world();
    rotom.cua_leave_running();
    rotom.poll_once();
    assert_eq!(
        steps(&rotom)[..5],
        ["status", "stop", "status", "open", "status"]
    );
    assert!(!rotom.cua_running());
}

#[test]
fn devin_sign_in_waits_until_devins_page_is_signed_in() {
    let rotom = Rotom::new();
    fs::create_dir_all(&rotom.cache).unwrap();
    fs::write(rotom.cache.join("devin-pages.json"), "{}").unwrap();
    // On Google's sign-in page Cua refuses to read; then Devin's login page; then signed in.
    rotom.cua_answer(
        "get_browser_state.semantic.0",
        json!({"status": "refused", "refusal": {"code": "browser_origin_outside_scope"}}),
    );
    rotom.cua_answer(
        "get_browser_state.semantic.1",
        json!({"status": "ok", "page": {"url": "https://app.devin.ai/login"}, "outline": "- button \"Log in\""}),
    );
    let out = rotom.ok(&["devin-sign-in"]);
    assert_eq!(
        out,
        "Signed in to Devin in Rotom's Chrome; the next poll reads Devin's pages with it.\n"
    );
    let calls = rotom.cua_calls();
    let navigate = calls
        .iter()
        .find(|line| line.contains("browser_navigate"))
        .unwrap();
    assert!(
        navigate.ends_with("\"url\":\"https://app.devin.ai\"}"),
        "{navigate}"
    );
    let steps = steps(&rotom);
    assert_eq!(
        steps
            .iter()
            .filter(|step| *step == "get_browser_state")
            .count(),
        1 + 4,
        "one bind, then refused, login, and signed in twice: {steps:?}"
    );
    assert_eq!(steps[steps.len() - 2..], ["end_session", "stop"]);
    assert!(!rotom.cua_running());
    assert!(!rotom.cache.join("devin-pages.json").exists());
}

#[test]
fn devin_sign_in_refuses_while_another_rotom_process_uses_the_daemon() {
    let rotom = Rotom::new();
    fs::create_dir_all(&rotom.state).unwrap();
    let lock = fs::File::create(rotom.state.join("cua.lock")).unwrap();
    lock.try_lock().unwrap();
    let out = rotom.run(&["devin-sign-in"]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("Rotom is reading a Devin page in its Chrome now"),
        "{stderr}"
    );
    assert!(rotom.cua_calls().is_empty());
}

/// Runs `devin-sign-in`, failing the test when it still runs after 10 seconds.
fn sign_in(rotom: &Rotom) -> Output {
    let mut child = rotom
        .command(&["devin-sign-in"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn_locked()
        .unwrap();
    let started = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if started.elapsed() > Duration::from_secs(10) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("devin-sign-in still runs after 10 s");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    child.wait_with_output().unwrap()
}

/// A `semantic_v2` snapshot of a loaded page at `url`.
fn page_at(url: &str) -> Value {
    json!({"status": "ok", "page": {"url": url}, "outline": "- heading \"Devin\""})
}

/// The `window_id` of each bind of Chrome's window, oldest first.
fn binds(rotom: &Rotom) -> Vec<u64> {
    rotom
        .cua_calls()
        .iter()
        .filter_map(|line| {
            let args: Value = serde_json::from_str(&line[line.find('{')?..]).ok()?;
            args["window_id"].as_u64()
        })
        .collect()
}

/// The `get_browser_state` reads of the page, each as its arguments.
fn reads(rotom: &Rotom) -> Vec<Value> {
    rotom
        .cua_calls()
        .iter()
        .filter(|line| line.contains("semantic_v2"))
        .map(|line| serde_json::from_str(&line[line.find('{').unwrap()..]).unwrap())
        .collect()
}

#[test]
fn devin_sign_in_on_an_enterprise_host_waits_past_its_auth_pages_until_its_org_page() {
    let rotom = Rotom::new();
    rotom.ok(&[
        "save-settings",
        &json!({"devin_url": format!("{ENTERPRISE}/")}).to_string(),
    ]);
    // Devin's sign-in page, the company's identity provider (which Cua refuses to read), Devin's
    // callback, its home page, and then its organization's page.
    rotom.cua_answer(
        "get_browser_state.semantic.0",
        page_at(&format!("{ENTERPRISE}/auth/login?state=x")),
    );
    rotom.cua_answer(
        "get_browser_state.semantic.1",
        json!({"status": "refused", "refusal": {"code": "browser_origin_outside_scope"}}),
    );
    rotom.cua_answer(
        "get_browser_state.semantic.2",
        page_at(&format!("{ENTERPRISE}/auth/callback?code=x")),
    );
    rotom.cua_answer(
        "get_browser_state.semantic.3",
        page_at(&format!("{ENTERPRISE}/")),
    );
    rotom.cua_answer(
        "get_browser_state.semantic",
        page_at(&format!("{ENTERPRISE}/org/example-org")),
    );
    let out = sign_in(&rotom);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "Signed in to Devin in Rotom's Chrome; the next poll reads Devin's pages with it.\n"
    );
    assert_eq!(reads(&rotom).len(), 5, "the auth pages didn't count");
    let calls = rotom.cua_calls();
    let navigate = calls
        .iter()
        .find(|line| line.contains("browser_navigate"))
        .unwrap();
    assert!(
        navigate.ends_with(&format!("\"url\":\"{ENTERPRISE}\"}}")),
        "{navigate}"
    );
    let manifest = fs::read_to_string(rotom.state.join("cua-manifest.yaml")).unwrap();
    assert!(
        manifest.contains(&format!("      - {ENTERPRISE}\n")),
        "{manifest}"
    );
    assert!(!manifest.contains("app.devin.ai"), "{manifest}");
    // The identity provider's refusal looked for Chrome's windows but bound none again.
    assert_eq!(binds(&rotom), [1]);
    assert!(
        stderr.contains(&format!(
            "Waiting for you to sign in to Devin at {ENTERPRISE} in the Chrome window Rotom \
             opened (10 min left)"
        )),
        "{stderr}"
    );
}

#[test]
fn devin_sign_in_fails_at_once_when_matt_closed_its_chrome_window() {
    let rotom = Rotom::new();
    rotom.cua_answer(
        "get_browser_state.semantic",
        json!({"status": "refused", "refusal": {"code": "browser_wrong_target_refused",
            "message": "no CDP target correlates"}}),
    );
    rotom.cua_answer("list_windows.1", json!({"windows": []}));
    let out = sign_in(&rotom);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(
            "You closed Rotom's Chrome window before Rotom saw you signed in; run Sign in to \
             Devin again"
        ),
        "{stderr}"
    );
    assert_eq!(reads(&rotom).len(), 1);
    let steps = steps(&rotom);
    assert_eq!(steps[steps.len() - 2..], ["end_session", "stop"]);
    assert!(!rotom.cua_running());
}

#[test]
fn devin_sign_in_closed_right_after_a_signed_in_look_counts_as_signed_in() {
    let rotom = Rotom::new();
    fs::create_dir_all(&rotom.cache).unwrap();
    fs::write(rotom.cache.join("devin-pages.json"), "{}").unwrap();
    rotom.cua_answer(
        "get_browser_state.semantic.1",
        json!({"status": "refused", "refusal": {"code": "browser_wrong_target_refused"}}),
    );
    rotom.cua_answer("list_windows.1", json!({"windows": []}));
    let out = sign_in(&rotom);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(reads(&rotom).len(), 2);
    assert!(!rotom.cache.join("devin-pages.json").exists());
}

#[test]
fn devin_sign_in_binds_chromes_window_again_after_a_stale_tab_refusal() {
    let rotom = Rotom::new();
    rotom.cua_answer(
        "get_browser_state.semantic.0",
        json!({"status": "refused", "refusal": {"code": "browser_wrong_target_refused",
            "message": "no CDP target correlates"}}),
    );
    // After the page moved between sites, the main window's tab has a new target.
    rotom.cua_answer(
        "get_browser_state.bind-1.1",
        json!({"status": "ok", "target_id": "bt-2",
            "tabs": [{"tab_id": "tab-2", "url": "https://app.devin.ai/", "active": true}]}),
    );
    let out = sign_in(&rotom);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert_eq!(binds(&rotom), [1, 1], "the larger window, both times");
    let reads = reads(&rotom);
    assert_eq!(reads.len(), 3, "{reads:?}");
    assert_eq!(reads[0]["target_id"], "bt-1");
    for read in &reads[1..] {
        assert_eq!(read["target_id"], "bt-2", "{read}");
        assert_eq!(read["tab_id"], "tab-2", "{read}");
    }
    assert!(
        stderr.contains("Finding the Chrome window Rotom opened again"),
        "{stderr}"
    );
}

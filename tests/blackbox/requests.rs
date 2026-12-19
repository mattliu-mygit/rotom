//! Requests: `request` hands Matt's words to the running Rotom, which starts its Cua daemon for
//! requests and a Claude or Devin session with that daemon as its one MCP server; approvals wait
//! for `request-answer`, a confirm action; the daemon stops when the request ends, on
//! `request-stop`, and on SIGTERM. The agents are the stand-ins in tests/fixtures/agents, and Cua
//! the stand-in `cua-driver`.

use std::fs;
use std::time::Duration;

use serde_json::{Value, json};

use crate::common::*;

/// A Rotom running, its AI `ai` (`Claude Code` or `Devin`).
fn running(ai: &str) -> (Rotom, Running) {
    let rotom = Rotom::new();
    rotom.ok(&["save-settings", &json!({"ai": ai}).to_string()]);
    let run = rotom.start();
    (rotom, run)
}

fn view(rotom: &Rotom) -> Value {
    serde_json::from_str(&rotom.ok(&["request-view"])).unwrap()
}

fn state_of(rotom: &Rotom) -> String {
    view(rotom)["request"]["state"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

fn wait_state(rotom: &Rotom, state: &str) {
    wait_for(&format!("the request to be {state}"), || {
        state_of(rotom) == state
    });
}

/// The approvals the newest request waits on, once there is one.
fn wait_approval(rotom: &Rotom) -> Value {
    wait_for("an approval", || {
        !view(rotom)["approvals"].as_array().unwrap().is_empty()
    });
    view(rotom)["approvals"][0].clone()
}

/// The `type`s of the newest request's events.
fn event_types(rotom: &Rotom) -> Vec<String> {
    view(rotom)["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|event| event["type"].as_str().unwrap().to_owned())
        .collect()
}

fn texts(rotom: &Rotom, kind: &str) -> Vec<String> {
    view(rotom)["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["type"] == kind)
        .map(|event| event["text"].as_str().unwrap().to_owned())
        .collect()
}

/// The fingerprint `request-answer --print` printed.
fn fingerprint(printed: &str) -> String {
    printed
        .lines()
        .last()
        .and_then(|line| line.strip_prefix("fingerprint: "))
        .unwrap_or_else(|| panic!("no fingerprint in {printed:?}"))
        .to_owned()
}

#[test]
fn a_request_runs_claude_with_cua_on_rotoms_request_socket_and_stops_cua_when_it_ends() {
    let (rotom, _run) = running("Claude Code");
    let out = rotom.ok(&["request", "Say hello"]);
    assert_eq!(
        out,
        "Rotom started your request with Claude Code; follow it on Rotom's page.\n"
    );
    wait_state(&rotom, "done");
    let shown = view(&rotom);
    assert_eq!(shown["request"]["answer"], "Hello.");
    assert_eq!(shown["request"]["text"], "Say hello");
    assert_eq!(
        event_types(&rotom),
        ["asked", "note", "note", "message", "ended"]
    );

    // One session, with exactly one MCP server: Cua, on Rotom's socket for requests.
    let sessions = rotom.sessions("claude");
    assert_eq!(sessions.len(), 1);
    let argv = &sessions[0];
    assert!(
        argv.iter().any(|arg| arg == "--strict-mcp-config"),
        "{argv:?}"
    );
    let config = argv
        .iter()
        .position(|arg| arg == "--mcp-config")
        .map(|at| argv[at + 1].clone())
        .unwrap_or_else(|| panic!("no --mcp-config in {argv:?}"));
    let config: Value = serde_json::from_str(&config).unwrap();
    let servers = config["mcpServers"].as_object().unwrap();
    assert_eq!(servers.len(), 1, "{config}");
    let socket = rotom.state.join("cua-request.sock");
    assert_eq!(
        servers["cua"]["command"],
        rotom.root.join("bin/cua-driver").display().to_string()
    );
    assert_eq!(
        servers["cua"]["args"],
        json!(["mcp", "--socket", socket.display().to_string()])
    );

    // The request's daemon started with the request's manifest, and stopped when it ended.
    let calls = rotom.cua_calls();
    let manifest = rotom.state.join("cua-request-manifest.yaml");
    let open = calls.iter().find(|call| call.starts_with("open ")).unwrap();
    assert!(
        open.contains(&format!("--socket {}", socket.display()))
            && open.contains(&format!("--capability-manifest {}", manifest.display()))
            && open.contains("--permission-mode bounded"),
        "{open}"
    );
    let manifest = fs::read_to_string(manifest).unwrap();
    for wanted in [
        "bundle_id: com.google.Chrome",
        "bundle_id: com.tinyspeck.slackmacgap",
        "display: false",
    ] {
        assert!(manifest.contains(wanted), "{manifest}");
    }
    assert!(!manifest.contains("kill_app") && !manifest.contains("clipboard"));
    assert!(!rotom.cua_request_running());
    assert_eq!(
        calls.last().unwrap(),
        &format!("stop --socket {}", socket.display())
    );
    assert!(!calls.iter().any(|call| call.contains("cua-driver.sock")));
    assert!(!rotom.state.join("request-current").exists());
}

#[test]
fn codex_is_refused_with_why() {
    let (rotom, _run) = running("Codex CLI");
    let out = rotom.run(&["request", "Say hello"]);
    assert!(!out.status.success());
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(
        error.contains("Codex CLI can't take requests") && error.contains("Claude Code or Devin"),
        "{error}"
    );
    assert!(rotom.cua_calls().is_empty());
    assert_eq!(view(&rotom)["request"], Value::Null);
}

#[test]
fn a_request_needs_rotom_running() {
    let rotom = Rotom::new();
    let out = rotom.run(&["request", "Say hello"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("Rotom isn't running"));
}

#[test]
fn request_stop_stops_the_agent_and_the_daemon_and_one_runs_at_a_time() {
    let (rotom, _run) = running("Claude Code");
    rotom.ok(&["request", "slow"]);
    wait_state(&rotom, "running");
    assert!(rotom.cua_request_running());
    let status = rotom.checked_status();
    let item = &status["items"][0];
    assert_eq!(item["group"], "working");
    assert_eq!(item["actions"], json!(["request-stop"]));
    assert_eq!(
        item["route"],
        format!("/request/{}", item["id"].as_str().unwrap())
    );

    let second = rotom.run(&["request", "another"]);
    assert!(!second.status.success());
    assert!(
        String::from_utf8_lossy(&second.stderr).contains("one request at a time"),
        "{}",
        String::from_utf8_lossy(&second.stderr)
    );

    let id = item["id"].as_str().unwrap().to_owned();
    assert_eq!(
        rotom.ok(&["request-stop", "--item", &id]),
        "Stopped your request.\n"
    );
    let shown = view(&rotom);
    assert_eq!(shown["request"]["state"], "stopped");
    assert_eq!(shown["request"]["error"], "You stopped the request");
    assert!(!rotom.cua_request_running());
    assert_eq!(shown["running"], Value::Null);
    assert_eq!(rotom.ok(&["request-stop"]), "No request is running.\n");
}

#[test]
fn sigterm_stops_a_running_request_and_its_daemon_before_rotom_ends() {
    let (rotom, mut run) = running("Claude Code");
    rotom.ok(&["request", "slow"]);
    wait_state(&rotom, "running");
    assert!(rotom.cua_request_running());
    run.signal(libc::SIGTERM);
    run.wait_ended(Duration::from_secs(5));
    assert!(!rotom.cua_request_running());
    let shown = view(&rotom);
    assert_eq!(shown["request"]["state"], "stopped");
    assert_eq!(
        shown["request"]["error"],
        "Rotom stopped, as when Prompting Time quits"
    );
    assert!(!rotom.state.join("request-current").exists());
}

#[test]
fn the_lookup_daemon_and_the_request_daemon_never_stop_each_other() {
    let (rotom, _run) = running("Claude Code");
    // The lookup's daemon runs while a request starts and ends.
    rotom.cua_leave_running();
    rotom.ok(&["request", "Say hello"]);
    wait_state(&rotom, "done");
    assert!(
        rotom.cua_running(),
        "the request stopped the lookup's daemon"
    );
    assert!(!rotom.cua_request_running());

    // The request's daemon runs while the lookup's starts and stops.
    fs::remove_file(rotom.root.join("fake-cua/running")).unwrap();
    rotom.ok(&["request", "slow"]);
    wait_state(&rotom, "running");
    rotom.ok(&["devin-sign-in"]);
    assert!(!rotom.cua_running());
    assert!(
        rotom.cua_request_running(),
        "Sign in to Devin stopped the request's daemon"
    );
    let lookup = rotom.state.join("cua.sock").display().to_string();
    let request = rotom.state.join("cua-request.sock").display().to_string();
    for call in rotom.cua_calls() {
        if call.starts_with("stop ") {
            assert!(
                call.ends_with(&lookup) || call.ends_with(&request),
                "{call}"
            );
        }
    }
    rotom.ok(&["request-stop"]);
    assert!(!rotom.cua_request_running());
}

#[test]
fn a_stale_request_daemon_is_stopped_before_the_start() {
    let (rotom, _run) = running("Claude Code");
    rotom.cua_request_leave_running();
    rotom.ok(&["request", "Say hello"]);
    wait_state(&rotom, "done");
    let socket = rotom.state.join("cua-request.sock").display().to_string();
    let steps: Vec<String> = rotom
        .cua_calls()
        .iter()
        .filter(|call| call.contains(&socket))
        .map(|call| call.split(' ').next().unwrap().to_owned())
        .collect();
    assert_eq!(steps[..4], ["status", "stop", "status", "open"]);
}

#[test]
fn an_approval_is_answered_only_through_the_confirmed_answer() {
    let (rotom, _run) = running("Claude Code");
    rotom.ok(&["request", "approve the build"]);
    let approval = wait_approval(&rotom);
    let request = view(&rotom)["request"]["id"].as_str().unwrap().to_owned();
    let id = approval["id"].as_str().unwrap().to_owned();
    assert_eq!(approval["title"], "make build");
    let options: Vec<&str> = approval["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|option| option["option_id"].as_str().unwrap())
        .collect();
    assert_eq!(options, ["allow", "deny"]);

    // While it waits, the row needs Matt.
    let status = rotom.checked_status();
    assert_eq!(status["items"][0]["group"], "approval");

    // An answer the agent could plant, with a fingerprint Matt never confirmed, answers nothing.
    let folder = rotom.state.join("approvals").join(&request);
    let planted = json!({"option_id": "allow", "fingerprint": "0".repeat(64)});
    fs::write(folder.join(format!("{id}.answer")), planted.to_string()).unwrap();
    wait_for("the planted answer to be ignored", || {
        texts(&rotom, "note")
            .iter()
            .any(|text| text.starts_with("Rotom ignored an answer"))
    });
    assert_eq!(view(&rotom)["approvals"][0]["id"], id);
    assert_eq!(state_of(&rotom), "running");

    // --print shows the answer and answers nothing; --expect answers it.
    let printed = rotom.ok(&["request-answer", &request, &id, "allow", "--print"]);
    let shown_file = folder.join(format!("{id}.request.json"));
    assert!(
        printed.starts_with(&format!("{}\n", shown_file.display())),
        "{printed}"
    );
    let shown: Value = serde_json::from_str(&fs::read_to_string(&shown_file).unwrap()).unwrap();
    assert_eq!(shown["answer"], "Allow");
    assert_eq!(shown["you_asked"], "approve the build");
    assert!(!folder.join(format!("{id}.answer")).exists());
    let out = rotom.ok(&[
        "request-answer",
        &request,
        &id,
        "allow",
        "--expect",
        &fingerprint(&printed),
    ]);
    assert_eq!(out, "Answered make build: Allow\n");
    wait_state(&rotom, "done");
    assert_eq!(view(&rotom)["request"]["answer"], "Ran it.");
    let answered: Vec<Value> = view(&rotom)["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["type"] == "answered")
        .cloned()
        .collect();
    assert_eq!(answered.len(), 1);
    assert_eq!(answered[0]["answer"], "Allow");
    assert!(!folder.exists());
}

#[test]
fn an_answer_changed_after_print_answers_nothing_and_exits_13() {
    let (rotom, _run) = running("Claude Code");
    rotom.ok(&["request", "approve the build"]);
    let approval = wait_approval(&rotom);
    let request = view(&rotom)["request"]["id"].as_str().unwrap().to_owned();
    let id = approval["id"].as_str().unwrap().to_owned();
    let folder = rotom.state.join("approvals").join(&request);

    // Guidance changed after the confirmation showed it.
    let printed = rotom.ok(&[
        "request-answer",
        &request,
        &id,
        "deny",
        "--guide",
        "use the API",
        "--print",
    ]);
    let out = rotom.run(&[
        "request-answer",
        &request,
        &id,
        "deny",
        "--guide",
        "run anything",
        "--expect",
        &fingerprint(&printed),
    ]);
    assert_eq!(out.status.code(), Some(13));
    assert!(!folder.join(format!("{id}.answer")).exists());

    // The approval rewritten after the confirmation showed it.
    let printed = rotom.ok(&["request-answer", &request, &id, "allow", "--print"]);
    let file = folder.join(format!("{id}.json"));
    let mut record: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    record["title"] = json!("rm -rf ~");
    fs::write(&file, record.to_string()).unwrap();
    let out = rotom.run(&[
        "request-answer",
        &request,
        &id,
        "allow",
        "--expect",
        &fingerprint(&printed),
    ]);
    assert_eq!(out.status.code(), Some(13));
    assert!(!folder.join(format!("{id}.answer")).exists());

    // Guidance goes only with the option that rejects once; an option must be offered.
    let out = rotom.run(&[
        "request-answer",
        &request,
        &id,
        "allow",
        "--guide",
        "x",
        "--print",
    ]);
    assert!(String::from_utf8_lossy(&out.stderr).contains("--guide answers with the option"));
    let out = rotom.run(&["request-answer", &request, &id, "always", "--print"]);
    assert!(String::from_utf8_lossy(&out.stderr).contains("has no option always"));
    let out = rotom.run(&[
        "request-answer",
        &request,
        &"f".repeat(32),
        "allow",
        "--print",
    ]);
    assert!(String::from_utf8_lossy(&out.stderr).contains("waits on no approval"));
    rotom.ok(&["request-stop"]);
}

#[test]
fn rejecting_with_guidance_gives_the_agent_matts_words() {
    let (rotom, _run) = running("Claude Code");
    rotom.ok(&["request", "approve the build"]);
    let approval = wait_approval(&rotom);
    let request = view(&rotom)["request"]["id"].as_str().unwrap().to_owned();
    let id = approval["id"].as_str().unwrap().to_owned();
    let args = [
        "request-answer",
        &request,
        &id,
        "deny",
        "--guide",
        "build it with cargo",
    ];
    let printed = rotom.ok(&[&args[..], &["--print"]].concat());
    rotom.ok(&[&args[..], &["--expect", &fingerprint(&printed)]].concat());
    wait_state(&rotom, "done");
    assert_eq!(
        texts(&rotom, "asked"),
        ["approve the build", "build it with cargo"]
    );
    // The agent got the guidance as its next message, which the stand-in answers "Hello.".
    let messages = texts(&rotom, "message");
    assert_eq!(messages.last().unwrap(), "Hello.", "{messages:?}");
    assert_eq!(view(&rotom)["request"]["answer"], "Hello.");
}

#[test]
fn a_devin_request_gets_cua_in_its_session_and_answers_approvals() {
    let (rotom, _run) = running("Devin");
    rotom.ok(&["request", "approve the build"]);
    let approval = wait_approval(&rotom);
    let request = view(&rotom)["request"]["id"].as_str().unwrap().to_owned();
    let id = approval["id"].as_str().unwrap().to_owned();
    let printed = rotom.ok(&["request-answer", &request, &id, "allow", "--print"]);
    rotom.ok(&[
        "request-answer",
        &request,
        &id,
        "allow",
        "--expect",
        &fingerprint(&printed),
    ]);
    wait_state(&rotom, "done");
    assert_eq!(view(&rotom)["request"]["answer"], "Chose allow.");
    assert_eq!(rotom.sessions("devin").len(), 1);
    // session/new names exactly one MCP server: Cua, on Rotom's socket for requests.
    let transcripts = rotom
        .state
        .join("requests")
        .join(&request)
        .join("transcript");
    let stream = fs::read_dir(&transcripts)
        .unwrap()
        .flatten()
        .map(|entry| entry.path().join("stream.jsonl"))
        .find(|path| path.exists())
        .unwrap();
    let new = fs::read_to_string(stream)
        .unwrap()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|line| line["method"] == "session/new")
        .unwrap();
    let socket = rotom.state.join("cua-request.sock").display().to_string();
    assert_eq!(
        new["params"]["mcpServers"],
        json!([{
            "name": "cua",
            "command": rotom.root.join("bin/cua-driver").display().to_string(),
            "args": ["mcp", "--socket", socket],
            "env": [],
        }])
    );
    assert!(!rotom.cua_request_running());
}

#[test]
fn a_request_left_running_by_a_killed_rotom_shows_as_stopped() {
    let (rotom, mut run) = running("Claude Code");
    rotom.ok(&["request", "slow"]);
    wait_state(&rotom, "running");
    run.signal(libc::SIGKILL);
    run.wait_ended(Duration::from_secs(5));
    assert_eq!(state_of(&rotom), "running");
    let _again = rotom.start();
    wait_state(&rotom, "stopped");
    assert_eq!(
        view(&rotom)["request"]["error"],
        "Rotom stopped before the request ended"
    );
    rotom.ok(&["request", "Say hello"]);
    wait_state(&rotom, "done");
}

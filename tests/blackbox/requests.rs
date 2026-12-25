//! Requests: `request` hands Matt's words to the running Rotom as a new chat in eevee-chat's store,
//! whose host starts Rotom's Cua daemon for requests and a Claude, Devin, or Codex session with
//! that daemon as its one MCP server; approvals wait for `request-answer`, a confirm action; the
//! daemon stops when the request ends, on `request-stop`, and on SIGTERM. The agents are eevee's
//! stand-ins (`eevee::fake`), and Cua the stand-in `cua-driver`.

use std::fs;
use std::time::Duration;

use serde_json::{Value, json};

use crate::common::*;

/// The note eevee-chat adds to a turn its host's stop, or a crash, cut off.
const STOPPED: &str = "The plugin stopped during this turn, so it stopped.";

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

/// The first page of `request-list`.
fn request_list(rotom: &Rotom) -> Value {
    serde_json::from_str(&rotom.ok(&["request-list"])).unwrap()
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

/// The newest request's chat items.
fn items(rotom: &Rotom) -> Vec<Value> {
    view(rotom)["chat"]["items"].as_array().unwrap().clone()
}

/// The `kind`s of the newest request's items.
fn kinds(rotom: &Rotom) -> Vec<String> {
    items(rotom)
        .iter()
        .map(|item| item["kind"].as_str().unwrap().to_owned())
        .collect()
}

/// The texts of the newest request's items of `kind`.
fn texts(rotom: &Rotom, kind: &str) -> Vec<String> {
    items(rotom)
        .iter()
        .filter(|item| item["kind"] == kind)
        .map(|item| item["text"].as_str().unwrap().to_owned())
        .collect()
}

/// The agent's last message in the newest request.
fn answer(rotom: &Rotom) -> String {
    texts(rotom, "assistant").pop().unwrap_or_default()
}

/// The approval the newest request waits on, once there is one, and the request's ID.
fn wait_approval(rotom: &Rotom) -> (String, Value) {
    let waiting = |rotom: &Rotom| {
        items(rotom)
            .into_iter()
            .find(|item| item["kind"] == "approval" && item["status"] == "waiting")
    };
    wait_for("an approval", || waiting(rotom).is_some());
    let request = view(rotom)["request"]["id"].as_str().unwrap().to_owned();
    (request, waiting(rotom).unwrap())
}

fn wait_daemon_stopped(rotom: &Rotom) {
    wait_for("the request's daemon to stop", || {
        !rotom.cua_request_running()
    });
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
    assert_eq!(shown["request"]["text"], "Say hello");
    assert_eq!(shown["request"]["ai"], "Claude Code");
    assert_eq!(shown["chat"]["format"], 1);
    assert_eq!(answer(&rotom), "Hello.");
    assert_eq!(
        kinds(&rotom),
        ["user", "note", "note", "assistant", "ended"]
    );
    // The notes say what started as the request's session opened.
    assert_eq!(
        texts(&rotom, "note"),
        [
            "Started Cua Driver for Chrome and Slack",
            "Starting Claude Code"
        ]
    );
    let id = shown["request"]["id"].as_str().unwrap();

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

    // The request's daemon started with the request's manifest, and stopped once it ended.
    wait_daemon_stopped(&rotom);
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
    assert_eq!(
        calls.last().unwrap(),
        &format!("stop --socket {}", socket.display())
    );
    assert!(!calls.iter().any(|call| call.contains("cua-driver.sock")));

    // The action log says how it ended.
    wait_for("the request's log entry", || {
        fs::read_to_string(rotom.state.join("log.jsonl"))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .any(|entry| {
                entry["action"] == "request" && entry["request"] == id && entry["ok"] == true
            })
    });
}

#[test]
fn claude_and_devin_call_cuas_tools_without_asking() {
    for ai in ["Claude Code", "Devin"] {
        let (rotom, _run) = running(ai);
        rotom.cua_answer("get_guide", json!({"guide": "Cua"}));
        rotom.ok(&["request", r#"mcp cua get_guide {}"#]);
        wait_state(&rotom, "done");
        assert_eq!(answer(&rotom), r#"The tool said: {"guide":"Cua"}"#, "{ai}");
        assert!(!kinds(&rotom).contains(&"approval".to_owned()), "{ai}");
        assert!(
            rotom.cua_calls().contains(&"mcp-call get_guide".to_owned()),
            "{ai}"
        );
        wait_daemon_stopped(&rotom);
    }
}

#[test]
fn a_codex_request_calls_cuas_tools_without_asking_and_asks_before_a_command() {
    let (rotom, _run) = running("Codex CLI");
    rotom.cua_answer("get_guide", json!({"guide": "Cua"}));
    rotom.ok(&["request", r#"mcp cua get_guide {}"#]);
    wait_state(&rotom, "done");
    // The stand-in asks before a tool call of a server its thread didn't approve, as Codex does
    // at ask; Cua's are approved, so the call ran without asking.
    assert_eq!(answer(&rotom), r#"The tool said: {"guide":"Cua"}"#);
    assert!(!kinds(&rotom).contains(&"approval".to_owned()));
    assert!(rotom.cua_calls().contains(&"mcp-call get_guide".to_owned()));
    let request = view(&rotom)["request"]["id"].as_str().unwrap().to_owned();
    // thread/start names exactly one MCP server: Cua, on Rotom's socket for requests, approved.
    let transcripts = rotom.state.join("chats").join(&request).join("transcript");
    let stream = fs::read_dir(&transcripts)
        .unwrap()
        .flatten()
        .map(|entry| entry.path().join("stream.jsonl"))
        .find(|path| path.exists())
        .unwrap();
    let start = fs::read_to_string(stream)
        .unwrap()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|line| line["method"] == "thread/start")
        .unwrap();
    assert_eq!(start["params"]["approvalPolicy"], "untrusted");
    let socket = rotom.state.join("cua-request.sock").display().to_string();
    assert_eq!(
        start["params"]["config"],
        json!({"mcp_servers.cua": {
            "command": rotom.root.join("bin/cua-driver").display().to_string(),
            "args": ["mcp", "--socket", socket],
            "env": {"EEVEE_CHAT_ID": request},
            "default_tools_approval_mode": "approve",
        }})
    );
    wait_daemon_stopped(&rotom);

    // A command still waits for Matt's confirmed answer.
    rotom.ok(&["request", "approve the note"]);
    let (request, approval) = wait_approval(&rotom);
    let id = approval["id"].as_str().unwrap().to_owned();
    let printed = rotom.ok(&["request-answer", &request, &id, "decline", "--print"]);
    rotom.ok(&[
        "request-answer",
        &request,
        &id,
        "decline",
        "--expect",
        &fingerprint(&printed),
    ]);
    wait_state(&rotom, "done");
    assert_eq!(answer(&rotom), "decline");
    assert_eq!(rotom.sessions("codex").len(), 2);
    wait_daemon_stopped(&rotom);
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
    wait_for("the request's daemon to start", || {
        rotom.cua_request_running()
    });
    let status = rotom.checked_status();
    let item = &status["items"][0];
    assert_eq!(item["group"], "working");
    assert_eq!(item["actions"], json!(["request-stop"]));
    assert_eq!(
        item["route"],
        format!("/request/{}", item["id"].as_str().unwrap())
    );
    assert_eq!(view(&rotom)["running"], item["id"]);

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
    // It returns once the agent and the daemon have stopped.
    assert!(!rotom.cua_request_running());
    let shown = view(&rotom);
    assert_eq!(shown["request"]["state"], "stopped");
    assert_eq!(shown["chat"]["status"], "idle");
    assert_eq!(items(&rotom).last().unwrap()["reason"], "interrupted");
    assert_eq!(shown["running"], Value::Null);
    assert_eq!(request_list(&rotom)["chats"].as_array().unwrap().len(), 1);
    assert_eq!(rotom.ok(&["request-stop"]), "No request is running.\n");
}

#[test]
fn sigterm_stops_a_running_request_and_its_daemon_before_rotom_ends() {
    let (rotom, mut run) = running("Claude Code");
    rotom.ok(&["request", "slow"]);
    wait_state(&rotom, "running");
    wait_for("the request's daemon to start", || {
        rotom.cua_request_running()
    });
    run.signal(libc::SIGTERM);
    run.wait_ended(Duration::from_secs(5));
    assert!(!rotom.cua_request_running());
    assert_eq!(state_of(&rotom), "stopped");
    assert!(texts(&rotom, "note").contains(&STOPPED.to_owned()));
}

#[test]
fn the_lookup_daemon_and_the_request_daemon_never_stop_each_other() {
    let (rotom, _run) = running("Claude Code");
    // The lookup's daemon runs while a request starts and ends.
    rotom.cua_leave_running();
    rotom.ok(&["request", "Say hello"]);
    wait_state(&rotom, "done");
    wait_daemon_stopped(&rotom);
    assert!(
        rotom.cua_running(),
        "the request stopped the lookup's daemon"
    );

    // The request's daemon runs while the lookup's starts and stops.
    fs::remove_file(rotom.root.join("fake-cua/running")).unwrap();
    rotom.ok(&["request", "slow"]);
    wait_state(&rotom, "running");
    wait_for("the request's daemon to start", || {
        rotom.cua_request_running()
    });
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
    rotom.ok(&["request", "approve the note"]);
    let (request, approval) = wait_approval(&rotom);
    let id = approval["id"].as_str().unwrap().to_owned();
    assert_eq!(approval["title"], "Write notes.txt");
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
    assert_eq!(
        status["items"][0]["detail"],
        "Claude Code asks: Write notes.txt"
    );
    // Its time is the approval's, after Matt asked, so Prompting Time shows the row again if he
    // hid it before.
    let time = |value: &Value| value.as_str().unwrap().parse::<jiff::Timestamp>().unwrap();
    assert!(
        time(&status["items"][0]["updated_at"]) > time(&view(&rotom)["request"]["created_at"]),
        "{status}"
    );

    // An answer the agent could plant in the store, with a fingerprint Matt never confirmed,
    // answers nothing.
    let chats = rotom.state.join("chats");
    let head = chats.join(&request).join("chat.json");
    let mut stored: Value = serde_json::from_str(&fs::read_to_string(&head).unwrap()).unwrap();
    stored["waiting"][0]["answer"] = json!({
        "reply": {"option": {"option": "allow", "guidance": null}},
        "fingerprint": "0".repeat(64),
    });
    fs::write(&head, stored.to_string()).unwrap();
    fs::write(chats.join(".changes"), "1000000").unwrap();
    wait_for("the planted answer to be ignored", || {
        texts(&rotom, "note")
            .iter()
            .any(|text| text.starts_with("An answer wasn't the one you confirmed"))
    });
    assert_eq!(view(&rotom)["chat"]["status"], "needs_you");

    // --print shows the answer and answers nothing; --expect answers it.
    let printed = rotom.ok(&["request-answer", &request, &id, "allow", "--print"]);
    let shown_file = rotom
        .state
        .join("requests")
        .join(format!("answer-{id}.json"));
    assert!(
        printed.starts_with(&format!("{}\n", shown_file.display())),
        "{printed}"
    );
    let shown: Value = serde_json::from_str(&fs::read_to_string(&shown_file).unwrap()).unwrap();
    assert_eq!(shown["answer"], "Allow");
    assert_eq!(shown["agent_asks"], "Write notes.txt");
    assert_eq!(shown["context"], "Rotom request: approve the note");
    assert_eq!(view(&rotom)["chat"]["status"], "needs_you");
    let confirmed = [
        "request-answer",
        &request,
        &id,
        "allow",
        "--expect",
        &fingerprint(&printed),
    ];
    // The agent, running the confirmed answer from its shell, answers nothing.
    let (code, error) = rotom.as_agent(&confirmed);
    assert_eq!(code, Some(1), "{error}");
    assert!(
        error.contains("an agent started this (EEVEE_CHAT_AGENT is set)"),
        "{error}"
    );
    assert_eq!(view(&rotom)["chat"]["status"], "needs_you");
    let out = rotom.ok(&confirmed);
    assert_eq!(out, "Answered Write notes.txt: Allow\n");
    wait_state(&rotom, "done");
    assert_eq!(answer(&rotom), "Wrote it.");
    // The agent's call shows as its step, done once it ran.
    let steps: Vec<Value> = items(&rotom)
        .into_iter()
        .filter(|item| item["kind"] == "step")
        .collect();
    assert_eq!(steps.len(), 1, "{steps:?}");
    assert_eq!(
        (&steps[0]["title"], &steps[0]["tool"], &steps[0]["status"]),
        (
            &json!("Write notes.txt"),
            &json!("edit"),
            &json!("completed")
        )
    );
    let answered: Vec<Value> = items(&rotom)
        .into_iter()
        .filter(|item| item["kind"] == "approval")
        .collect();
    assert_eq!(answered.len(), 1);
    assert_eq!(answered[0]["status"], "answered");
    assert_eq!(answered[0]["answer"], "allow");
}

#[test]
fn an_answer_changed_after_print_answers_nothing_and_exits_13() {
    let (rotom, _run) = running("Claude Code");
    rotom.ok(&["request", "approve the note"]);
    let (request, approval) = wait_approval(&rotom);
    let id = approval["id"].as_str().unwrap().to_owned();
    let waits = || view(&rotom)["chat"]["status"] == "needs_you";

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
    assert!(waits());

    // The approval rewritten in the store after the confirmation showed it.
    let printed = rotom.ok(&["request-answer", &request, &id, "allow", "--print"]);
    let mut rewritten = approval.clone();
    rewritten["title"] = json!("rm -rf ~");
    let lines = rotom.state.join("chats").join(&request).join("items.jsonl");
    let text = fs::read_to_string(&lines).unwrap() + &format!("{rewritten}\n");
    fs::write(&lines, text).unwrap();
    let out = rotom.run(&[
        "request-answer",
        &request,
        &id,
        "allow",
        "--expect",
        &fingerprint(&printed),
    ]);
    assert_eq!(out.status.code(), Some(13));
    assert!(waits());

    // Guidance goes only with the option that rejects once; an option must be offered.
    let refusal = |args: &[&str]| String::from_utf8_lossy(&rotom.run(args).stderr).into_owned();
    let error = refusal(&[
        "request-answer",
        &request,
        &id,
        "allow",
        "--guide",
        "x",
        "--print",
    ]);
    assert!(
        error.contains("guidance goes with the option that rejects"),
        "{error}"
    );
    let error = refusal(&["request-answer", &request, &id, "always", "--print"]);
    assert!(error.contains("always isn't one of allow, deny"), "{error}");
    let other = "f".repeat(32);
    let error = refusal(&["request-answer", &request, &other, "allow", "--print"]);
    assert!(error.contains("nothing answered: no request"), "{error}");
    rotom.ok(&["request-stop"]);
}

#[test]
fn rejecting_with_guidance_gives_the_agent_matts_words() {
    let (rotom, _run) = running("Claude Code");
    rotom.ok(&["request", "approve the note"]);
    let (request, approval) = wait_approval(&rotom);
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
    assert_eq!(
        rotom.ok(&[&args[..], &["--expect", &fingerprint(&printed)]].concat()),
        "Answered Write notes.txt: Deny, with your guidance\n"
    );
    wait_for("the guidance's turn to end", || {
        state_of(&rotom) == "done" && texts(&rotom, "user").len() == 2
    });
    let asked = texts(&rotom, "user");
    assert_eq!(asked[0], "approve the note");
    assert!(
        asked[1].ends_with("My guidance: build it with cargo"),
        "{asked:?}"
    );
    // The agent got the guidance as its next message, which the stand-in answers "Hello.".
    assert_eq!(answer(&rotom), "Hello.");
    // One request, on one session.
    assert_eq!(request_list(&rotom)["chats"].as_array().unwrap().len(), 1);
}

#[test]
fn the_agents_question_is_answered_through_the_confirmed_answer() {
    let (rotom, _run) = running("Claude Code");
    rotom.ok(&["request", "ask me a question"]);
    let question = |rotom: &Rotom| {
        items(rotom)
            .into_iter()
            .find(|item| item["kind"] == "question" && item["status"] == "waiting")
    };
    wait_for("a question", || question(&rotom).is_some());
    let request = view(&rotom)["request"]["id"].as_str().unwrap().to_owned();
    let id = question(&rotom).unwrap()["id"].as_str().unwrap().to_owned();
    assert_eq!(rotom.checked_status()["items"][0]["group"], "approval");
    let args = ["request-answer", &request, &id, "--answer", "BLUE"];
    let printed = rotom.ok(&[&args[..], &["--print"]].concat());
    assert_eq!(
        rotom.ok(&[&args[..], &["--expect", &fingerprint(&printed)]].concat()),
        "Answered the agent's question.\n"
    );
    wait_state(&rotom, "done");
    assert_eq!(answer(&rotom), "Chose BLUE.");
}

#[test]
fn a_devin_request_gets_cua_in_its_session_answers_approvals_and_stops_devin_when_it_ends() {
    let (rotom, _run) = running("Devin");
    rotom.ok(&["request", "approve the note"]);
    let (request, approval) = wait_approval(&rotom);
    assert_eq!(rotom.sessions_running("devin").len(), 1);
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
    assert_eq!(answer(&rotom), "Chose allow.");
    assert_eq!(rotom.sessions("devin").len(), 1);
    // `devin acp`, with Matt's Devin settings and MCP servers loaded, ends with the request
    // rather than waiting, idle, in the request's removed folder.
    wait_for("the request's devin acp to end", || {
        rotom.sessions_running("devin").is_empty()
    });
    // session/new names exactly one MCP server: Cua, on Rotom's socket for requests.
    let transcripts = rotom.state.join("chats").join(&request).join("transcript");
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
            "env": [{"name": "EEVEE_CHAT_ID", "value": request}],
        }])
    );
    wait_daemon_stopped(&rotom);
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
    assert!(texts(&rotom, "note").contains(&STOPPED.to_owned()));
    rotom.ok(&["request", "Say hello"]);
    wait_state(&rotom, "done");
}

#[test]
fn request_list_pages_the_requests_newest_first_and_searches_their_titles() {
    let (rotom, _run) = running("Claude Code");
    let list = |args: &[&str]| -> Value {
        serde_json::from_str(&rotom.ok(&[&["request-list"][..], args].concat())).unwrap()
    };
    assert_eq!(list(&[]), json!({"chats": [], "next": null}));
    for text in ["Say hello", "Say hello again"] {
        rotom.ok(&["request", text]);
        wait_state(&rotom, "done");
    }
    let all = list(&[]);
    let titles: Vec<&str> = (all["chats"].as_array().unwrap().iter())
        .map(|chat| chat["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, ["Say hello again", "Say hello"]);
    assert_eq!(all["chats"][0]["ai"], "claude");
    assert_eq!(all["chats"][0]["status"], "idle");
    assert_eq!(all["chats"][0]["messages"], 1);
    assert_eq!(all["next"], Value::Null);

    let first = list(&["--limit", "1"]);
    assert_eq!(first["chats"][0]["title"], "Say hello again");
    let cursor = first["next"].as_str().unwrap();
    let second = list(&["--limit", "1", "--before", cursor]);
    assert_eq!(second["chats"][0]["title"], "Say hello");
    assert_eq!(second["next"], Value::Null);

    let found = list(&["--query", "AGAIN"]);
    assert_eq!(found["chats"].as_array().unwrap().len(), 1);
    assert_eq!(found["chats"][0]["title"], "Say hello again");
    assert_eq!(
        rotom.run(&["request-list", "--limit", "0"]).status.code(),
        Some(2)
    );
}

#[test]
fn the_next_request_runs_the_model_and_context_size_request_choose_chose() {
    let (rotom, _run) = running("Claude Code");
    // Before a choice, the next request runs the settings' AI at its CLI's default.
    assert_eq!(view(&rotom)["next"], json!({"ai": "claude"}));
    let choices: Value = serde_json::from_str(&rotom.ok(&["request-choices", "claude"])).unwrap();
    assert!(
        choices["families"]
            .as_array()
            .is_some_and(|families| !families.is_empty()),
        "{choices}"
    );

    // Refused: an effort on Devin, a size Claude doesn't take, and a model the kept list lacks.
    for (choice, why) in [
        (
            json!({"ai": "devin", "effort": "high"}),
            "Devin takes no effort",
        ),
        (
            json!({"ai": "claude", "context_budget": 250_000}),
            "nothing chosen",
        ),
        (
            json!({"ai": "claude", "model": "no-such-model"}),
            "nothing chosen",
        ),
    ] {
        let out = rotom.run(&["request-choose", &choice.to_string()]);
        assert_eq!(out.status.code(), Some(1), "{choice}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains(why), "{choice}: {stderr}");
    }
    assert_eq!(view(&rotom)["next"], json!({"ai": "claude"}));

    let chosen = json!({"ai": "claude", "model": "opus", "context_budget": 300_000});
    let printed: Value =
        serde_json::from_str(&rotom.ok(&["request-choose", &chosen.to_string()])).unwrap();
    assert_eq!(printed, chosen);
    assert_eq!(view(&rotom)["next"], chosen);
    rotom.ok(&["request", "Say hello"]);
    wait_state(&rotom, "done");
    let shown = view(&rotom);
    assert_eq!(shown["request"]["ai"], "Claude Code");
    assert_eq!(shown["request"]["model"], "opus");
    let argv = rotom.sessions("claude").pop().unwrap();
    assert!(argv.iter().any(|arg| arg == "--model=opus"), "{argv:?}");
    assert!(
        argv.iter()
            .any(|arg| arg.contains("\"autoCompactWindow\":300000")),
        "{argv:?}"
    );

    // Choosing only another AI keeps that AI's last choice; the settings' AI no longer decides.
    rotom.ok(&["request-choose", r#"{"ai": "devin"}"#]);
    rotom.ok(&["request-choose", r#"{"ai": "claude"}"#]);
    assert_eq!(view(&rotom)["next"], chosen);
    rotom.ok(&["save-settings", r#"{"ai": "Devin"}"#]);
    assert_eq!(view(&rotom)["next"]["ai"], "claude");
}

/// A long request is read a window at a time: `request-view --limit` gives its chat's newest
/// items and `--before` the ones before a seq, each with its first seq, whether older or newer
/// ones remain, and the total; the request's words and state are the same as the whole read's.
#[test]
fn a_long_request_is_read_a_window_at_a_time() {
    let (rotom, run) = running("Claude Code");
    rotom.ok(&["request", "Say hello"]);
    wait_state(&rotom, "done");
    drop(run);
    let id = view(&rotom)["request"]["id"].as_str().unwrap().to_owned();
    // Matt's words, 98 of the agent's messages, and the turn's end: 100 items, seq 0 to 99.
    let mut lines =
        vec![json!({"kind": "user", "id": "u0", "text": "Say hello", "at": 1_797_675_300_000_u64})];
    lines.extend((1..99).map(|seq| {
        json!({"kind": "assistant", "id": format!("a{seq}"), "text": format!("message {seq}"), "streaming": false})
    }));
    lines.push(json!({"kind": "ended", "id": "e99", "reason": "completed"}));
    let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
    fs::write(rotom.state.join(format!("chats/{id}/items.jsonl")), text).unwrap();
    let read = |args: &[&str]| -> Value {
        serde_json::from_str(&rotom.ok(&[&["request-view"][..], args].concat())).unwrap()
    };
    let window = |view: &Value| {
        let chat = &view["chat"];
        let ids: Vec<&str> = (chat["items"].as_array().unwrap().iter())
            .map(|item| item["id"].as_str().unwrap())
            .collect();
        (
            ids.join(" "),
            chat["first_seq"].clone(),
            chat["has_older"].clone(),
            chat["has_newer"].clone(),
            chat["total"].clone(),
        )
    };

    let whole = read(&[]);
    let newest = read(&["--limit", "3"]);
    assert_eq!(
        window(&newest),
        (
            "a97 a98 e99".into(),
            json!(97),
            json!(true),
            json!(false),
            json!(100)
        )
    );
    assert_eq!(newest["request"], whole["request"]);
    assert_eq!(newest["request"]["text"], "Say hello");
    assert_eq!(newest["request"]["state"], "done");
    let older = read(&["--id", &id, "--before", "97", "--limit", "2"]);
    assert_eq!(
        window(&older),
        (
            "a95 a96".into(),
            json!(95),
            json!(true),
            json!(true),
            json!(100)
        )
    );
    // An older window's request says how the last turn ended too, though its items don't.
    assert_eq!(older["request"], whole["request"]);
    assert_eq!(whole["chat"]["items"].as_array().unwrap().len(), 100);
    assert_eq!(window(&whole).1, json!(0));
    assert!(
        !rotom
            .run(&["request-view", "--before", "5", "--after", "1"])
            .status
            .success()
    );
}

/// Each path in the state folder with its mode, size, and last change and write, to the
/// nanosecond, so a mode set again, as by a store opened for a read, shows as a change.
fn state_files(rotom: &Rotom) -> Vec<(String, u32, u64, i64, i64, i64, i64)> {
    use std::os::unix::fs::MetadataExt;
    let mut found = Vec::new();
    let mut folders = vec![rotom.state.clone()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            let meta = fs::symlink_metadata(&path).unwrap();
            if meta.is_dir() {
                folders.push(path.clone());
            }
            found.push((
                path.display().to_string(),
                meta.mode(),
                meta.size(),
                meta.mtime(),
                meta.mtime_nsec(),
                meta.ctime(),
                meta.ctime_nsec(),
            ));
        }
    }
    found.sort();
    found
}

/// Prompting Time reads Rotom's page and status again when a file in its state folder changes,
/// so an action that only reads writes nothing there, not even a folder's mode, or they would read
/// again and again.
#[test]
fn reading_actions_change_nothing_in_the_state_folder() {
    let (rotom, run) = running("Claude Code");
    rotom.ok(&["request", "Say hello"]);
    wait_state(&rotom, "done");
    drop(run);
    let id = view(&rotom)["request"]["id"].as_str().unwrap().to_owned();
    let before = state_files(&rotom);
    for args in [
        &["status"][..],
        &["tasks"],
        &["log"],
        &["request-view"],
        &["request-view", "--id", &id, "--limit", "1"],
        &["request-list"],
        &["get-settings"],
    ] {
        rotom.ok(args);
        assert_eq!(
            state_files(&rotom),
            before,
            "{args:?} changed the state folder"
        );
    }
}

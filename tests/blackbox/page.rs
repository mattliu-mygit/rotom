//! The page's read actions: `tasks` lists every task newest first with its row, `task --item`
//! gives one with its history from the action log, and `log` the log's newest 500 entries. Rows'
//! routes open a task's page.

use std::fs;

use serde_json::{Value, json};

use crate::common::*;

/// Writes a task file the way a poll would.
fn write_task(rotom: &Rotom, task: Value) {
    let folder = rotom.state.join("tasks");
    fs::create_dir_all(&folder).unwrap();
    let id = task["id"].as_str().unwrap();
    fs::write(folder.join(format!("{id}.json")), task.to_string()).unwrap();
}

fn ping(id: &str, updated_at: &str) -> Value {
    json!({
        "id": id, "kind": "ping", "state": "open", "channel": "C1", "channel_label": "#team",
        "ts": "1700000000.000100", "permalink": "https://example.slack.com/archives/C1/p1700000000000100",
        "reason": "mention", "from": "Ana", "text": "<b>not markup</b> can you look?",
        "created_at": updated_at, "updated_at": updated_at,
    })
}

fn link_swap(id: &str) -> Value {
    json!({
        "id": id, "kind": "link_swap", "state": "ready", "channel": "C2", "channel_label": "a DM",
        "ts": "1700000100.000200", "permalink": "https://example.slack.com/archives/C2/p1700000100000200",
        "links": [
            {"url": "https://app.devin.ai/sessions/abc", "session": "abc", "prs": ["https://github.com/o/r/pull/7"]},
            {"url": "https://app.devin.ai/sessions/def", "session": "def", "prs": []},
        ],
        "created_at": "2026-12-18T10:00:00Z", "updated_at": "2026-12-18T10:00:00Z",
    })
}

fn json_of(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

#[test]
fn tasks_lists_every_task_newest_first_with_its_row() {
    let rotom = Rotom::new();
    assert_eq!(
        json_of(&rotom.ok(&["tasks"])),
        json!({"format": 1, "tasks": []})
    );
    for minute in 0..60 {
        let id = format!("ping-C1-{minute:02}");
        write_task(&rotom, ping(&id, &format!("2026-12-18T11:{minute:02}:00Z")));
    }
    write_task(&rotom, link_swap("swap-C2-1"));

    let tasks = json_of(&rotom.ok(&["tasks"]));
    let tasks = tasks["tasks"].as_array().unwrap();
    assert_eq!(tasks.len(), 61, "every task, past status's 50");
    assert_eq!(tasks[0]["id"], "ping-C1-59");
    assert_eq!(tasks[59]["id"], "ping-C1-00");
    assert_eq!(tasks[60]["id"], "swap-C2-1");
    let first = &tasks[0];
    assert_eq!(first["text"], "<b>not markup</b> can you look?");
    assert_eq!(first["thread_ts"], Value::Null);
    assert_eq!(first["row"]["group"], "pings");
    assert_eq!(first["row"]["dot"], "idle");
    assert_eq!(
        first["row"]["actions"],
        json!(["open", "reply", "done", "skip"])
    );
    assert!(
        first["row"]["title"]
            .as_str()
            .unwrap()
            .starts_with("Ana mentioned you in #team")
    );
    assert_eq!(tasks[60]["row"]["group"], "ready");
    assert_eq!(tasks[60]["row"]["actions"], json!(["send", "skip"]));

    // Status still gives Prompting Time 50 rows, each opening its task's page.
    let status = rotom.checked_status();
    assert_eq!(status["items"].as_array().unwrap().len(), 50);
    for item in status["items"].as_array().unwrap() {
        assert_eq!(
            item["route"],
            format!("/tasks/{}", item["id"].as_str().unwrap())
        );
    }
}

#[test]
fn task_gives_one_task_with_its_history_oldest_first() {
    let rotom = Rotom::new();
    write_task(&rotom, link_swap("swap-C2-1"));
    write_task(&rotom, ping("ping-C1-1", "2026-12-18T11:00:00Z"));
    fs::write(
        rotom.state.join("log.jsonl"),
        [
            json!({"at": "2026-12-18T10:01:00Z", "action": "send", "task": "swap-C2-1", "ok": false, "error": "Slack said ratelimited"}),
            json!({"at": "2026-12-18T10:02:00Z", "action": "done", "task": "ping-C1-1", "ok": true}),
        ]
        .map(|line| format!("{line}\n"))
        .concat(),
    )
    .unwrap();
    rotom.ok(&["skip", "--item", "swap-C2-1"]);

    let answer = json_of(&rotom.ok(&["task", "--item", "swap-C2-1"]));
    assert_eq!(answer["format"], 1);
    let task = &answer["task"];
    assert_eq!(task["state"], "skipped");
    assert_eq!(task["row"]["group"], "done");
    assert_eq!(
        task["links"][0]["prs"],
        json!(["https://github.com/o/r/pull/7"])
    );
    assert_eq!(task["links"][1]["prs"], json!([]));
    let history = answer["history"].as_array().unwrap();
    let actions: Vec<_> = history.iter().map(|entry| &entry["action"]).collect();
    assert_eq!(actions, ["send", "skip"]);
    assert_eq!(history[0]["error"], "Slack said ratelimited");
    assert_eq!(history[1]["ok"], true);
    assert_eq!(history[1]["error"], Value::Null);

    for (id, reason) in [
        ("swap-C9-9", "Rotom has no task swap-C9-9"),
        ("../x", "Rotom has no task \"../x\""),
    ] {
        let out = rotom.run(&["task", "--item", id]);
        assert_eq!(out.status.code(), Some(1));
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains(reason), "{stderr}");
    }
}

#[test]
fn log_gives_the_newest_500_entries_newest_first_and_counts_them_all() {
    let rotom = Rotom::new();
    assert_eq!(
        json_of(&rotom.ok(&["log"])),
        json!({"format": 1, "entries": [], "total": 0})
    );
    fs::create_dir_all(&rotom.state).unwrap();
    let mut lines: String = (0..501)
        .map(|n| format!("{}\n", json!({"at": format!("2026-12-18T10:00:{n:03}Z"), "action": "done", "task": format!("ping-{n}"), "ok": true})))
        .collect();
    // A line cut short is left out.
    lines.push_str("{\"at\": \"2026-12-18T11:00:00Z\", \"act\n");
    fs::write(rotom.state.join("log.jsonl"), lines).unwrap();

    let log = json_of(&rotom.ok(&["log"]));
    let entries = log["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 500);
    assert_eq!(log["total"], 501);
    assert_eq!(entries[0]["task"], "ping-500");
    assert_eq!(entries[499]["task"], "ping-1");
}

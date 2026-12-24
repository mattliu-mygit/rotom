//! `status`, `pause`, and `resume`: the words on Rotom's row, `paused`, and skipped polls; every
//! status fits Prompting Time's status format 2.

use std::fs;

use crate::common::*;

#[test]
fn status_says_whether_rotom_runs_and_how_often_it_polls() {
    let rotom = Rotom::new();
    let stopped = rotom.checked_status();
    assert_eq!(stopped["agent"]["words"], "Not running");
    assert_eq!(stopped.get("paused"), None);
    assert_eq!(stopped["items"], serde_json::json!([]));

    let _running = rotom.start();
    wait_for("the next poll's time", || {
        rotom.state.join("next-poll").exists()
    });
    let running = rotom.checked_status();
    let words = running["agent"]["words"].as_str().unwrap();
    // Such as "Polling every 10 min · next 1:40 PM".
    let next = words
        .strip_prefix("Polling every 10 min · next ")
        .unwrap_or_else(|| panic!("{words}"));
    assert!(next.ends_with(" AM") || next.ends_with(" PM"), "{words}");
    assert_eq!(running["agent"]["dot"], "idle");
}

#[test]
fn pause_skips_scheduled_polls_but_not_round_and_resume_ends_it() {
    let rotom = Rotom::new();
    rotom.ok(&["pause"]);
    let paused = rotom.checked_status();
    assert_eq!(paused["paused"], true);
    assert_eq!(paused["agent"]["words"], "Paused");

    // The poll due as run starts is skipped.
    let _running = rotom.start();
    wait_for("the skipped poll", || {
        rotom.log().contains("skipped a poll: Rotom is paused")
    });
    assert!(rotom.last_poll().is_none());
    assert_eq!(rotom.checked_status()["paused"], true);

    // Poll now still polls.
    rotom.ok(&["round"]);
    wait_for("round's poll", || rotom.last_poll().is_some());
    assert_eq!(rotom.last_poll().unwrap()["trigger"], "round");

    rotom.ok(&["resume"]);
    assert!(!rotom.state.join("paused").exists());
    let resumed = rotom.checked_status();
    assert_eq!(resumed.get("paused"), None);
    assert!(
        resumed["agent"]["words"]
            .as_str()
            .unwrap()
            .starts_with("Polling every 10 min")
    );
    // Resuming twice is fine.
    rotom.ok(&["resume"]);
}

#[test]
fn unreadable_settings_show_as_a_blocker() {
    let rotom = Rotom::new();
    fs::create_dir_all(&rotom.state).unwrap();
    fs::write(rotom.state.join("settings.toml"), "poll_minutes = 2\n").unwrap();
    let status = rotom.checked_status();
    let blocker = &status["blockers"][0];
    assert_eq!(blocker["id"], "settings");
    assert_eq!(blocker["dot"], "error");
    assert!(
        blocker["title"]
            .as_str()
            .unwrap()
            .contains("poll_minutes: 2 is less than the minimum of 5"),
        "{blocker}"
    );
}

#[test]
fn a_task_file_rotom_cant_parse_shows_as_a_blocker() {
    let rotom = Rotom::new();
    let tasks = rotom.state.join("tasks");
    fs::create_dir_all(&tasks).unwrap();
    fs::write(tasks.join("ping-C1-1700000000-000100.json"), "{").unwrap();
    let status = rotom.checked_status();
    let blocker = &status["blockers"][0];
    assert_eq!(blocker["id"], "tasks");
    assert_eq!(blocker["dot"], "error");
    assert!(
        blocker["title"]
            .as_str()
            .unwrap()
            .contains("ping-C1-1700000000-000100.json is not a task"),
        "{blocker}"
    );

    let out = rotom.run(&["tasks"]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("is not a task"), "{stderr}");
}

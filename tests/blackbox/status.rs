//! `status`, `pause`, and `resume`: the words on Rotom's row, `paused`, and skipped polls; every
//! status fits Prompting Time's status format 2.

use std::fs;

use serde_json::Value;

use crate::common::*;

fn checked_status(rotom: &Rotom) -> Value {
    let status = rotom.status();
    let errors = schema_errors(prompting_time_plugin::schemas::STATUS_V2, &status);
    assert!(errors.is_empty(), "{status}: {errors:#?}");
    status
}

#[test]
fn status_says_whether_rotom_runs_and_how_often_it_polls() {
    let rotom = Rotom::new();
    let stopped = checked_status(&rotom);
    assert_eq!(stopped["agent"]["words"], "Not running");
    assert_eq!(stopped["paused"], false);
    assert_eq!(stopped["items"], serde_json::json!([]));

    let _running = rotom.start();
    wait_for("the next poll's time", || {
        rotom.state.join("next-poll").exists()
    });
    let running = checked_status(&rotom);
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
    let paused = checked_status(&rotom);
    assert_eq!(paused["paused"], true);
    assert_eq!(paused["agent"]["words"], "Paused");

    // The poll due as run starts is skipped.
    let _running = rotom.start();
    wait_for("the skipped poll", || {
        rotom.log().contains("skipped a poll: Rotom is paused")
    });
    assert!(rotom.last_poll().is_none());
    assert_eq!(checked_status(&rotom)["paused"], true);

    // Poll now still polls.
    rotom.ok(&["round"]);
    wait_for("round's poll", || rotom.last_poll().is_some());
    assert_eq!(rotom.last_poll().unwrap()["trigger"], "round");

    rotom.ok(&["resume"]);
    assert!(!rotom.state.join("paused").exists());
    let resumed = checked_status(&rotom);
    assert_eq!(resumed["paused"], false);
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
    let status = checked_status(&rotom);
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

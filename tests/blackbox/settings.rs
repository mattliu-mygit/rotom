//! `get-settings` and `save-settings`: the schema's range, comments kept, and a save applying to
//! the running Rotom.

use std::fs;

use serde_json::json;

use crate::common::*;

#[test]
fn get_settings_prints_the_defaults_before_any_save() {
    let rotom = Rotom::new();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&rotom.ok(&["get-settings"])).unwrap(),
        json!({
            "poll_minutes": 10,
            "workspace_url": "",
            "devin_url": "https://app.devin.ai",
            "devin_org": "",
            "ai": "Claude Code",
            "judge_model": "",
            "draft_model": "",
        })
    );
}

#[test]
fn save_settings_refuses_values_outside_the_schema_and_leaves_the_file_alone() {
    let rotom = Rotom::new();
    fs::create_dir_all(&rotom.state).unwrap();
    let file = rotom.state.join("settings.toml");
    let text = "# Matt's note\npoll_minutes = 15\n";
    fs::write(&file, text).unwrap();
    for (changes, reason) in [
        (
            r#"{"poll_minutes": 2}"#,
            "poll_minutes: 2 is less than the minimum of 5",
        ),
        (
            r#"{"poll_minutes": 61}"#,
            "poll_minutes: 61 is greater than the maximum of 60",
        ),
        (
            r#"{"poll_minutes": 7.5}"#,
            "poll_minutes: 7.5 is not of type \"integer\"",
        ),
        (r#"{"poll_minute": 7}"#, "'poll_minute' was unexpected"),
        (
            r#"{"workspace_url": "http://example.slack.com"}"#,
            "workspace_url: \"http://example.slack.com\" does not match",
        ),
        (
            r#"{"devin_url": "http://app.devin.ai"}"#,
            "devin_url: \"http://app.devin.ai\" does not match",
        ),
        (
            r#"{"devin_url": "https://devin.ai"}"#,
            "devin_url: \"https://devin.ai\" does not match",
        ),
        (
            r#"{"devin_url": "https://example.devinenterprise.com/org/example-org"}"#,
            "does not match",
        ),
        (
            r#"{"devin_url": "https://a.b.devinenterprise.com"}"#,
            "does not match",
        ),
        (r#"{"devin_url": ""}"#, "devin_url: \"\" does not match"),
        (
            r#"{"devin_org": "abc"}"#,
            "devin_org: \"abc\" does not match",
        ),
        (r#"{"ai": "Cursor"}"#, "ai: \"Cursor\" is not one of"),
        (
            r#"{"judge_model": "--dangerously-skip-permissions"}"#,
            "judge_model: \"--dangerously-skip-permissions\" does not match",
        ),
        (
            r#"{"draft_model": "a model"}"#,
            "draft_model: \"a model\" does not match",
        ),
        ("[]", "the settings must be one JSON object"),
    ] {
        let out = rotom.run(&["save-settings", changes]);
        assert!(!out.status.success(), "{changes}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains(reason), "{changes}: {stderr}");
        assert_eq!(fs::read_to_string(&file).unwrap(), text);
    }
}

#[test]
fn the_devin_address_takes_app_devin_ai_or_an_enterprise_host() {
    let rotom = Rotom::new();
    for url in [
        "https://example.devinenterprise.com",
        "https://example.devinenterprise.com/",
        "https://app.devin.ai/",
        "https://app.devin.ai",
    ] {
        let saved = rotom.ok(&["save-settings", &json!({"devin_url": url}).to_string()]);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&saved).unwrap()["devin_url"],
            url
        );
    }
}

#[test]
fn save_settings_keeps_comments_in_settings_toml() {
    let rotom = Rotom::new();
    fs::create_dir_all(&rotom.state).unwrap();
    let file = rotom.state.join("settings.toml");
    fs::write(
        &file,
        "# Rotom, slower on busy days\npoll_minutes = 15 # was 10\n# the end\n",
    )
    .unwrap();
    let saved = rotom.ok(&["save-settings", r#"{"poll_minutes": 30}"#]);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&saved).unwrap()["poll_minutes"],
        30
    );
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "# Rotom, slower on busy days\npoll_minutes = 30 # was 10\n# the end\n"
    );
    let read: serde_json::Value = serde_json::from_str(&rotom.ok(&["get-settings"])).unwrap();
    assert_eq!(read["poll_minutes"], 30);
}

#[test]
fn the_first_save_writes_a_file_that_says_what_it_is() {
    let rotom = Rotom::new();
    rotom.ok(&["save-settings", r#"{"poll_minutes": 5}"#]);
    let text = fs::read_to_string(rotom.state.join("settings.toml")).unwrap();
    assert!(text.starts_with("# Rotom's settings."), "{text}");
    assert!(text.ends_with("\npoll_minutes = 5\n"), "{text}");
}

#[test]
fn a_save_applies_to_the_running_rotom_at_once() {
    let rotom = Rotom::new();
    let _running = rotom.start();
    rotom.ok(&["save-settings", r#"{"poll_minutes": 45}"#]);
    wait_for("status to show the new interval", || {
        rotom.status()["agent"]["words"]
            .as_str()
            .unwrap()
            .starts_with("Polling every 45 min · next ")
    });
}

/// `get-settings` reads the file through the schema too: a value outside it is an error naming
/// the file, and a whole number written with a fraction, which the schema counts as an integer,
/// reads as that integer.
#[test]
fn get_settings_checks_the_file_against_the_schema() {
    let rotom = Rotom::new();
    fs::create_dir_all(&rotom.state).unwrap();
    let file = rotom.state.join("settings.toml");
    fs::write(&file, "poll_minutes = 61\n").unwrap();
    let out = rotom.run(&["get-settings"]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("settings.toml: poll_minutes: 61 is greater than the maximum of 60"),
        "{stderr}"
    );

    fs::write(&file, "poll_minutes = 15.0\n").unwrap();
    let read: serde_json::Value = serde_json::from_str(&rotom.ok(&["get-settings"])).unwrap();
    assert_eq!(read["poll_minutes"], json!(15));
}

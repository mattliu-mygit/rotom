//! Rotom on Linux, such as Prompting Time's cloud instance (`Rotom::on_linux`): its secrets come
//! from files only its user may read, and what needs a Mac (Cua Driver, macOS's `open`) refuses,
//! saying why, without starting anything.

use std::fs;
use std::os::unix::fs::PermissionsExt;

use serde_json::json;

use crate::common::*;
use crate::fake_slack::{self, FakeSlack};

#[test]
fn the_slack_session_comes_from_files_only_rotoms_user_may_read() {
    let slack = FakeSlack::start();
    let rotom = Rotom::new()
        .with_apis(&slack.url, "http://127.0.0.1:9")
        .on_linux();
    // The test secrets a Mac's tests use are there, and ignored.
    rotom.secrets(json!({
        "slack-token": fake_slack::TOKEN,
        "slack-cookie": fake_slack::COOKIE,
    }));
    let folder = rotom.state.join("secrets");
    let out = rotom.run(&["sign-in"]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    for words in [
        format!("Rotom finds no Slack session in {}.", folder.display()),
        format!(
            "Write the xoxc- token to the file {}, which Rotom's user alone may read (mode 600), \
             then write the d cookie (xoxd-…) to the file {}",
            folder.join("slack-token").display(),
            folder.join("slack-cookie").display()
        ),
    ] {
        assert!(stderr.contains(&words), "{words}: {stderr}");
    }
    assert!(!stderr.contains("security"), "{stderr}");
    assert_eq!(rotom.checked_status()["blockers"][0]["id"], "slack-sign-in");

    // A file other users may read is refused, not read.
    fs::create_dir_all(&folder).unwrap();
    for (account, value) in [
        ("slack-token", fake_slack::TOKEN),
        ("slack-cookie", fake_slack::COOKIE),
    ] {
        let path = folder.join(account);
        fs::write(&path, format!("{value}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    }
    let out = rotom.run(&["sign-in"]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr
            .contains("slack-token is open to other users, so Rotom won't read it; run chmod 600"),
        "{stderr}"
    );
    assert!(slack.calls("auth.test").is_empty());

    // So is a link.
    let token = folder.join("slack-token");
    fs::set_permissions(&token, fs::Permissions::from_mode(0o600)).unwrap();
    let cookie = folder.join("slack-cookie");
    fs::rename(&cookie, rotom.root.join("cookie")).unwrap();
    std::os::unix::fs::symlink(rotom.root.join("cookie"), &cookie).unwrap();
    let out = rotom.run(&["sign-in"]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("slack-cookie is not a regular file"),
        "{stderr}"
    );

    // Both files Rotom's alone: sign-in checks the session and the blocker goes.
    fs::remove_file(&cookie).unwrap();
    fs::rename(rotom.root.join("cookie"), &cookie).unwrap();
    fs::set_permissions(&cookie, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(
        rotom.ok(&["sign-in"]),
        "Signed in to Slack as example.user on https://example-team.slack.com/\n"
    );
    assert_eq!(slack.calls("auth.test").len(), 1);
    assert_eq!(rotom.checked_status()["blockers"], json!([]));
}

#[test]
fn sign_in_to_devin_and_requests_say_they_need_a_mac_and_start_no_cua() {
    let rotom = Rotom::new().on_linux();
    let out = rotom.run(&["devin-sign-in"]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(
            "Cua Driver, which Rotom drives Chrome and Slack with, is a macOS app, and Rotom runs \
             on Linux here"
        ),
        "{stderr}"
    );

    let _running = rotom.start();
    let out = rotom.run(&["request", "say hello in #general"]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("Rotom can't run requests here: Cua Driver"),
        "{stderr}"
    );
    assert!(rotom.cua_calls().is_empty(), "{:?}", rotom.cua_calls());
    assert!(!rotom.root.join("opened").exists());
}

#[test]
fn rotom_run_removes_what_an_older_rotom_cached_in_the_state_folder() {
    let rotom = Rotom::new();
    fs::create_dir_all(rotom.state.join("choices")).unwrap();
    fs::write(rotom.state.join("choices/claude.json"), "{}").unwrap();
    fs::write(rotom.state.join("devin-pages.json"), "{}").unwrap();
    let _running = rotom.start();
    wait_for("the old cache to go", || {
        !rotom.state.join("choices").exists() && !rotom.state.join("devin-pages.json").exists()
    });
}

//! `rotom run` and `round`: the run lock, stopping on SIGTERM, Poll now, and bin/rotom, the start
//! program Prompting Time runs.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use eevee_os::spawn::Spawn;
use prompting_time_plugin::{RUN_LOCK, run_lock};

use crate::common::*;

#[test]
fn a_second_run_refuses_and_names_the_process_that_holds_the_lock() {
    let rotom = Rotom::new();
    let first = rotom.start();
    let second = rotom.run(&["run"]);
    assert!(!second.status.success());
    let stderr = String::from_utf8_lossy(&second.stderr);
    assert!(
        stderr.contains(&format!(
            "process {} is already running Rotom",
            first.child.id()
        )),
        "{stderr}"
    );
    assert_eq!(rotom.lock_pid(), Some(first.child.id()));
}

#[test]
fn sigterm_ends_run_within_a_second_and_releases_the_lock() {
    let rotom = Rotom::new();
    let mut running = rotom.start();
    running.signal(libc::SIGTERM);
    let took = running.wait_ended(Duration::from_secs(1));
    assert!(took < Duration::from_secs(1), "{took:?}");
    assert!(!rotom.state.join("run.lock").exists());
    assert!(running.child.wait().unwrap().success(), "{}", rotom.log());
}

#[test]
fn run_polls_when_it_starts_and_round_polls_again_at_once() {
    let rotom = Rotom::new();
    let _running = rotom.start();
    wait_for("the first poll", || rotom.last_poll().is_some());
    assert_eq!(rotom.last_poll().unwrap()["trigger"], "schedule");
    let out = rotom.ok(&["round"]);
    assert_eq!(out, "Rotom is polling now.\n");
    wait_for("round's poll", || {
        rotom
            .last_poll()
            .is_some_and(|poll| poll["trigger"] == "round")
    });
    assert!(!rotom.state.join("poll-now").exists());
}

#[test]
fn round_refuses_while_rotom_is_not_running() {
    let rotom = Rotom::new();
    let out = rotom.run(&["round"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("Rotom isn't running"));
    assert!(!rotom.state.join("poll-now").exists());
}

/// A plugin folder in `rotom`'s root holding bin/rotom, and libexec/rotom when `built`.
fn plugin_folder(rotom: &Rotom, built: bool) -> std::path::PathBuf {
    let folder = rotom.root.join("plugin");
    fs::create_dir_all(folder.join("bin")).unwrap();
    let script = folder.join("bin/rotom");
    fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/bin/rotom"), &script).unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    if built {
        fs::create_dir_all(folder.join("libexec")).unwrap();
        fs::copy(env!("CARGO_BIN_EXE_rotom"), folder.join("libexec/rotom")).unwrap();
    }
    folder
}

#[test]
fn bin_rotom_runs_as_a_process_the_run_lock_rule_counts_as_rotom() {
    let rotom = Rotom::new();
    let folder = plugin_folder(&rotom, true);
    let running = rotom.start_command(rotom.command_of(&folder.join("bin/rotom"), &["run"]));
    // Prompting Time and `rotom run` both count the lock as held only when the process's command
    // line, as ps prints it, names the start program's file name, rotom.
    assert_eq!(
        run_lock::holder(&rotom.state, RUN_LOCK, "rotom"),
        Some(running.child.id())
    );
}

#[test]
fn bin_rotom_says_how_to_build_the_binary_when_it_is_missing() {
    let rotom = Rotom::new();
    let folder = plugin_folder(&rotom, false);
    let out = rotom
        .command_of(&folder.join("bin/rotom"), &["status"])
        .output_locked()
        .unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("libexec/rotom is missing")
            && stderr.contains("cargo build --release && mkdir -p libexec"),
        "{stderr}"
    );
}

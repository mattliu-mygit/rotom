//! `prompting-time-plugin.json`: it fits Prompting Time's manifest schema, each action has a time
//! limit, and each command it names runs.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use serde_json::Value;

use crate::common::*;

const MANIFEST: &str = include_str!("../../prompting-time-plugin.json");

fn manifest() -> Value {
    serde_json::from_str(MANIFEST).unwrap()
}

fn actions() -> Vec<Value> {
    manifest()["actions"].as_array().unwrap().clone()
}

#[test]
fn the_manifest_fits_prompting_times_schema() {
    let errors = schema_errors(prompting_time_plugin::schemas::MANIFEST, &manifest());
    assert!(errors.is_empty(), "{errors:#?}");
}

#[test]
fn each_action_declares_a_time_limit() {
    for action in actions() {
        assert!(
            action["timeout_seconds"].is_u64(),
            "{} declares timeout_seconds",
            action["name"]
        );
    }
}

#[test]
fn the_start_command_and_each_action_run_bin_rotom_with_a_subcommand_it_has() {
    let manifest = manifest();
    assert_eq!(manifest["start"], serde_json::json!(["bin/rotom", "run"]));
    let rotom = Rotom::new();
    let commands = std::iter::once(manifest["start"].clone()).chain(
        actions()
            .into_iter()
            .map(|action| action["command"].clone()),
    );
    for command in commands {
        let words: Vec<&str> = command
            .as_array()
            .unwrap()
            .iter()
            .map(|word| word.as_str().unwrap())
            .collect();
        assert_eq!(words[0], "bin/rotom", "{command}");
        rotom.ok(&[&["help"], &words[1..]].concat());
    }
}

#[test]
fn a_confirm_action_refuses_arguments_that_dont_end_with_print_or_expect() {
    let rotom = Rotom::new();
    for args in [
        &["send", "--item", "t1"][..],
        &["send", "--print", "--item", "t1"],
        &["send", "--item", "t1", "--expect", "abc"],
        &["request-answer", "--print", "r", "a", "allow", "--print"],
    ] {
        let out = rotom.run(args);
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("; nothing ran"), "{args:?}: {stderr}");
    }
}

#[test]
fn the_files_the_manifest_names_are_there() {
    let manifest = manifest();
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    let start = fs::metadata(folder.join("bin/rotom")).unwrap();
    assert!(
        start.permissions().mode() & 0o111 != 0,
        "bin/rotom is executable"
    );
    // The page is built into page/dist, which git ignores, as libexec/rotom is: `npm ci && npm run
    // build` in page/ makes it from page/index.html.
    assert_eq!(manifest["page"]["entry"], "page/dist/index.html");
    assert!(folder.join("page/index.html").is_file());
    assert!(folder.join("page/package.json").is_file());
    let settings = fs::read_to_string(folder.join(manifest["settings"].as_str().unwrap())).unwrap();
    assert!(
        serde_json::from_str::<Value>(&settings)
            .unwrap()
            .is_object()
    );
}

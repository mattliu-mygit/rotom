//! A throwaway Rotom: a temporary folder for `XDG_STATE_HOME` and `HOME`, so no test reads or
//! writes the real state folder, and `rotom run` copies that tests start and stop. Its secrets come
//! from `<root>/secrets.json` (`ROTOM_TEST_SECRETS`), never the Keychain, and its Slack and Devin
//! APIs are fakes on 127.0.0.1, or a closed port when a test sets none.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

pub struct Rotom {
    /// Kept so the folder is deleted when the test drops the Rotom.
    _folder: tempfile::TempDir,
    pub root: PathBuf,
    /// `<root>/rotom`, the state folder.
    pub state: PathBuf,
    slack_url: String,
    devin_url: String,
}

/// A port nothing listens on, so a call that reaches it fails at once.
const NOWHERE: &str = "http://127.0.0.1:9";

impl Rotom {
    pub fn new() -> Rotom {
        let folder = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(folder.path()).unwrap();
        Rotom {
            _folder: folder,
            state: root.join("rotom"),
            root,
            slack_url: NOWHERE.into(),
            devin_url: NOWHERE.into(),
        }
    }

    /// This Rotom with its Slack and Devin APIs at `slack_url` and `devin_url`.
    pub fn with_apis(mut self, slack_url: &str, devin_url: &str) -> Rotom {
        self.slack_url = slack_url.into();
        self.devin_url = devin_url.into();
        self
    }

    /// Writes the secrets the Keychain would hold, such as `{"slack-token": "xoxc-…"}`.
    pub fn secrets(&self, secrets: Value) {
        fs::write(self.root.join("secrets.json"), secrets.to_string()).unwrap();
    }

    /// Starts `rotom run`, waits for its first poll to end, stops it, and returns `last-poll`.
    pub fn poll_once(&self) -> Value {
        let _ = fs::remove_file(self.state.join("last-poll"));
        let _running = self.start();
        wait_for("a poll", || self.last_poll().is_some());
        self.last_poll().unwrap()
    }

    /// `program` with `args` in this Rotom's environment.
    pub fn command_of(&self, program: &Path, args: &[&str]) -> Command {
        let mut command = Command::new(program);
        command
            .args(args)
            .env("XDG_STATE_HOME", &self.root)
            .env("HOME", self.root.join("home"))
            .env_remove("PROMPTING_TIME_PROGRESS")
            .env("ROTOM_TEST_SECRETS", self.root.join("secrets.json"))
            .env("ROTOM_TEST_SLACK_URL", &self.slack_url)
            .env("ROTOM_TEST_DEVIN_URL", &self.devin_url)
            .stdin(Stdio::null());
        command
    }

    pub fn command(&self, args: &[&str]) -> Command {
        self.command_of(Path::new(env!("CARGO_BIN_EXE_rotom")), args)
    }

    pub fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    /// Runs `args` and returns stdout, failing the test unless it exits 0.
    pub fn ok(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    pub fn status(&self) -> Value {
        serde_json::from_str(&self.ok(&["status"])).unwrap()
    }

    /// `status`, failing the test unless it fits Prompting Time's status format 2.
    pub fn checked_status(&self) -> Value {
        let status = self.status();
        let errors = schema_errors(prompting_time_plugin::schemas::STATUS_V2, &status);
        assert!(errors.is_empty(), "{status}: {errors:#?}");
        status
    }

    /// Starts `rotom run`, its output in `<root>/run.log`, and waits until it holds the run lock.
    pub fn start(&self) -> Running {
        self.start_command(self.command(&["run"]))
    }

    pub fn start_command(&self, mut command: Command) -> Running {
        let log = fs::File::create(self.root.join("run.log")).unwrap();
        let child = command
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .spawn()
            .unwrap();
        let pid = child.id();
        let running = Running { child };
        wait_for("rotom run to take the run lock", || {
            self.lock_pid() == Some(pid)
        });
        running
    }

    pub fn lock_pid(&self) -> Option<u32> {
        fs::read_to_string(self.state.join("run.lock/pid"))
            .ok()?
            .trim()
            .parse()
            .ok()
    }

    pub fn log(&self) -> String {
        fs::read_to_string(self.root.join("run.log")).unwrap_or_default()
    }

    /// The `last-poll` record, or None before the first poll.
    pub fn last_poll(&self) -> Option<Value> {
        let text = fs::read_to_string(self.state.join("last-poll")).ok()?;
        Some(serde_json::from_str(&text).unwrap())
    }
}

/// A running `rotom run`, killed when the test drops it.
pub struct Running {
    pub child: Child,
}

impl Running {
    pub fn signal(&self, signal: i32) {
        // SAFETY: kill sends a signal to the child this test started.
        assert_eq!(unsafe { libc::kill(self.child.id() as i32, signal) }, 0);
    }

    /// Waits up to `limit` for the process to end, and returns how long it took.
    pub fn wait_ended(&mut self, limit: Duration) -> Duration {
        let started = Instant::now();
        while self.child.try_wait().unwrap().is_none() {
            assert!(
                started.elapsed() < limit,
                "rotom run still runs after {limit:?}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        started.elapsed()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Waits up to 10 seconds for `done`, failing the test with `what` after that.
pub fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "timed out waiting for {what}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

pub fn schema_errors(schema: &str, instance: &Value) -> Vec<String> {
    let schema: Value = serde_json::from_str(schema).unwrap();
    jsonschema::validator_for(&schema)
        .unwrap()
        .iter_errors(instance)
        .map(|error| format!("{error} at {}", error.instance_path()))
        .collect()
}

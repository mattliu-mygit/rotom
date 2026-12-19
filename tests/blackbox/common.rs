//! A throwaway Rotom: a temporary folder for `XDG_STATE_HOME` and `HOME`, so no test reads or
//! writes the real state folder, and `rotom run` copies that tests start and stop. Its secrets come
//! from `<root>/secrets.json` (`ROTOM_TEST_SECRETS`), never the Keychain, and its Slack and Devin
//! APIs are fakes on 127.0.0.1, or a closed port when a test sets none. Its `PATH` starts with
//! `<root>/bin`, which holds stand-ins for the agent CLIs (`claude`, `devin`, `codex`), so no
//! test runs a real one: `claude` records each run and answers the judge with no suggestions and a
//! draft with an error, until a test gives it answers (`Rotom::answer_judge`, `answer_draft`).

use std::fs;
use std::os::unix::fs::PermissionsExt;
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
        fake_agents(&root);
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
            .env("PATH", self.path())
            .stdin(Stdio::null());
        command
    }

    /// The `PATH` Rotom runs with: the stand-ins first, then the system's own programs.
    pub fn path(&self) -> String {
        format!("{}:/usr/bin:/bin", self.root.join("bin").display())
    }

    /// Has the stand-in `claude` answer the judge with `answer`, the model's text.
    pub fn answer_judge(&self, answer: &str) {
        write_answer(&self.root, "judge", answer);
    }

    /// Has the stand-in `claude` answer a draft with `answer`, the model's text.
    pub fn answer_draft(&self, answer: &str) {
        write_answer(&self.root, "draft", answer);
    }

    /// Each run of the stand-in `claude`, oldest first.
    pub fn agent_runs(&self) -> Vec<AgentRun> {
        let folder = self.root.join("fake-claude/runs");
        let mut runs: Vec<(u32, AgentRun)> = fs::read_dir(&folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| {
                let path = entry.path();
                let read = |name: &str| fs::read_to_string(path.join(name)).unwrap_or_default();
                let number = entry.file_name().to_string_lossy().parse().unwrap();
                let run = AgentRun {
                    kind: read("kind").trim().to_owned(),
                    argv: read("argv")
                        .split_terminator('\0')
                        .map(str::to_owned)
                        .collect(),
                    stdin: read("stdin"),
                    env: read("env"),
                };
                (number, run)
            })
            .collect();
        runs.sort_by_key(|(number, _)| *number);
        runs.into_iter().map(|(_, run)| run).collect()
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

/// One run of the stand-in `claude`: `judge` or `draft`, by its prompt, and how it was started.
pub struct AgentRun {
    pub kind: String,
    pub argv: Vec<String>,
    pub stdin: String,
    /// Its environment, as `env` prints it.
    pub env: String,
}

impl AgentRun {
    /// The value of `flag` in its command line, given after it or after `=`.
    pub fn flag(&self, flag: &str) -> Option<&str> {
        let prefix = format!("{flag}=");
        self.argv.iter().enumerate().find_map(|(at, arg)| {
            if arg == flag {
                self.argv.get(at + 1).map(String::as_str)
            } else {
                arg.strip_prefix(&prefix)
            }
        })
    }
}

/// What each agent CLI prints for `--version`, as the real one does, at the version eevee was last
/// tested with; eevee reads it before every run.
const VERSIONS: [(&str, &str); 3] = [
    ("claude", "2.1.314 (Claude Code)"),
    ("codex", "codex-cli 0.162.1"),
    ("devin", "devin 3000.11.234 (0123abc)"),
];

/// Writes the agent CLIs' stand-ins into `<root>/bin`. `claude` records each run in
/// `<root>/fake-claude/runs/<n>/` and prints the answer file for its kind, a judge's when its
/// prompt holds `<pings>`, else a draft's; with none it fails. `devin` and `codex` always fail.
fn fake_agents(root: &Path) {
    let bin = root.join("bin");
    let fake = root.join("fake-claude");
    fs::create_dir_all(fake.join("runs")).unwrap();
    for (name, version) in VERSIONS {
        let body = match name {
            "claude" => format!(
                "fake='{}'\n\
                 n=$(ls \"$fake/runs\" | wc -l | tr -d ' ')\n\
                 run=\"$fake/runs/$n\"\n\
                 mkdir -p \"$run\"\n\
                 printf '%s\\0' \"$@\" > \"$run/argv\"\n\
                 /usr/bin/env > \"$run/env\"\n\
                 cat > \"$run/stdin\"\n\
                 if grep -q '<pings>' \"$run/stdin\"; then kind=judge; else kind=draft; fi\n\
                 echo $kind > \"$run/kind\"\n\
                 if [ -f \"$fake/$kind.jsonl\" ]; then cat \"$fake/$kind.jsonl\"; else echo \"fake claude has no $kind answer\" >&2; exit 1; fi",
                fake.display()
            ),
            _ => format!("echo 'fake {name}: not used in these tests' >&2\nexit 1"),
        };
        let script = bin.join(name);
        fs::create_dir_all(&bin).unwrap();
        fs::write(
            &script,
            format!(
                "#!/bin/sh\nif [ \"$1\" = --version ]; then echo '{version}'; exit 0; fi\n{body}\n"
            ),
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    }
    write_answer(root, "judge", "[]");
}

/// Has the stand-in `claude` answer runs of `kind` with `answer`, as Claude Code's stream-json
/// result line.
fn write_answer(root: &Path, kind: &str, answer: &str) {
    let line = serde_json::json!({
        "type": "result", "subtype": "success", "is_error": false, "result": answer,
        "session_id": "s-fake", "num_turns": 1, "duration_ms": 0, "total_cost_usd": 0,
    });
    fs::write(
        root.join(format!("fake-claude/{kind}.jsonl")),
        format!("{line}\n"),
    )
    .unwrap();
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

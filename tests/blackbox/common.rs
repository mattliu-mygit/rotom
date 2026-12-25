//! A throwaway Rotom: a temporary folder for `XDG_STATE_HOME`, `XDG_CACHE_HOME`, and `HOME`, so no
//! test reads or writes the real state or cache folder, and `rotom run` copies that tests start and
//! stop. Its secrets come from `<root>/secrets.json` (`ROTOM_TEST_SECRETS`), never the Keychain,
//! and its Slack and Devin APIs are fakes on 127.0.0.1, or a closed port when a test sets none. Its
//! `PATH` starts with `<root>/bin`, which holds stand-ins for the agent CLIs (`claude`, `devin`,
//! `codex`), so no test runs a real one: `claude` records each run and answers the judge with no
//! suggestions and a draft with an error, until a test gives it answers (`Rotom::answer_judge`,
//! `answer_draft`).
//!
//! `<root>/bin` also holds stand-ins for `open`, `cua-driver`, and `gh`, so no test launches an app,
//! drives Chrome, or searches GitHub: `open` records its arguments in `<root>/opened`; `cua-driver`
//! records each command in `<root>/fake-cua/calls` and answers tool calls with canned JSON
//! (`Rotom::cua_answer`), as does `cua-driver mcp` (tests/fixtures/cua-mcp), its daemon "running"
//! while `<root>/fake-cua/running` exists, which the stand-in `open` makes when it launches the
//! app (`running-<socket name>` for a daemon on another socket, such as the one for requests);
//! `gh` records its arguments in `<root>/fake-gh/calls` and answers a search for a session with
//! `<root>/fake-gh/<session>.json`, else `[]`. A debug build of Rotom takes its CuaDriver.app path
//! from `ROTOM_TEST_CUA_APP`, here a path that doesn't exist, and its wait between looks at Chrome
//! from `ROTOM_TEST_CUA_TICK_MS`.
//!
//! Rotom runs as on a Mac (`ROTOM_TEST_PLATFORM=macos`), whatever system runs the tests, unless a
//! test asks for Linux (`Rotom::on_linux`): then it reads its secrets from its files in
//! `<root>/rotom/secrets`, not `ROTOM_TEST_SECRETS`, and has no Cua or `open`.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use eevee::registry::Cli;
use eevee_os::agent::AGENT_VAR;
use eevee_os::spawn::Spawn;
use prompting_time_plugin::confirm::TEST_CONFIRM_VAR;
use serde_json::Value;

pub struct Rotom {
    /// Kept so the folder is deleted when the test drops the Rotom.
    _folder: tempfile::TempDir,
    pub root: PathBuf,
    /// `<root>/rotom`, the state folder.
    pub state: PathBuf,
    /// `<root>/cache/rotom`, the cache folder.
    pub cache: PathBuf,
    slack_url: String,
    devin_url: String,
    /// `macos`, or `linux` after `on_linux`.
    platform: &'static str,
}

/// A port nothing listens on, so a call that reaches it fails at once.
const NOWHERE: &str = "http://127.0.0.1:9";

impl Rotom {
    pub fn new() -> Rotom {
        let folder = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(folder.path()).unwrap();
        fake_agents(&root);
        fake_tools(&root);
        Rotom {
            _folder: folder,
            state: root.join("rotom"),
            cache: root.join("cache/rotom"),
            root,
            slack_url: NOWHERE.into(),
            devin_url: NOWHERE.into(),
            platform: "macos",
        }
    }

    /// This Rotom as on Linux, such as Prompting Time's cloud instance.
    pub fn on_linux(mut self) -> Rotom {
        self.platform = "linux";
        self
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
            .env("XDG_CACHE_HOME", self.root.join("cache"))
            .env("HOME", self.root.join("home"))
            .env("ROTOM_TEST_PLATFORM", self.platform)
            .env_remove("PROMPTING_TIME_PROGRESS")
            // Set when an agent in an eevee chat runs these tests; `as_agent` sets it.
            .env_remove(AGENT_VAR)
            // Lets a confirm action's `--expect` run with the test as its parent, where Prompting
            // Time would be; `in_a_shell` removes it.
            .env(TEST_CONFIRM_VAR, "1")
            .env("ROTOM_TEST_SECRETS", self.root.join("secrets.json"))
            .env("ROTOM_TEST_SLACK_URL", &self.slack_url)
            .env("ROTOM_TEST_DEVIN_URL", &self.devin_url)
            .env("ROTOM_TEST_CUA_APP", self.cua_app())
            .env("ROTOM_TEST_CUA_TICK_MS", "5")
            .env("PATH", self.path())
            .stdin(Stdio::null());
        if self.platform == "linux" {
            command.env_remove("ROTOM_TEST_SECRETS");
        }
        command
    }

    /// The `PATH` Rotom runs with: the stand-ins first, then the system's own programs.
    pub fn path(&self) -> String {
        format!("{}:/usr/bin:/bin", self.root.join("bin").display())
    }

    /// The CuaDriver.app path Rotom launches in tests, which doesn't exist.
    pub fn cua_app(&self) -> PathBuf {
        self.root.join("Applications/CuaDriver.app")
    }

    /// Has the stand-in `cua-driver` answer the calls `key` names with `answer`: a tool's name, or
    /// for `get_browser_state` `get_browser_state.bind-<window id>`, `get_browser_state.dom`
    /// (`dom_refs_v1`), or `get_browser_state.semantic` (`semantic_v2`). `key.<n>` answers only the
    /// n-th such call, from 0.
    pub fn cua_answer(&self, key: &str, answer: Value) {
        fs::write(
            self.root.join(format!("fake-cua/answers/{key}.json")),
            answer.to_string(),
        )
        .unwrap();
    }

    /// Has the stand-in `cua-driver` hang on the calls `key` names, as `cua_answer`'s keys, after
    /// it makes `<root>/fake-cua/sleeping`.
    pub fn cua_hang(&self, key: &str) {
        fs::write(self.root.join(format!("fake-cua/hang.{key}")), "").unwrap();
    }

    /// The commands the stand-in `cua-driver` and the stand-in `open` ran, oldest first, each as its
    /// arguments joined by spaces, `open`'s starting with `open`.
    pub fn cua_calls(&self) -> Vec<String> {
        fs::read_to_string(self.root.join("fake-cua/calls"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// Whether the stand-in Cua daemon runs.
    pub fn cua_running(&self) -> bool {
        self.root.join("fake-cua/running").exists()
    }

    /// Whether the stand-in Cua daemon for requests (on `cua-request.sock`) runs.
    pub fn cua_request_running(&self) -> bool {
        self.root.join("fake-cua/running-cua-request.sock").exists()
    }

    /// Makes the stand-in Cua daemon for requests run, as one a killed Rotom left behind.
    pub fn cua_request_leave_running(&self) {
        fs::write(self.root.join("fake-cua/running-cua-request.sock"), "").unwrap();
    }

    /// The command lines of the sessions the stand-in `name` (`claude`, `devin`, or `codex`) ran, oldest
    /// first.
    pub fn sessions(&self, name: &str) -> Vec<Vec<String>> {
        let folder = self.root.join(format!("fake-{name}/sessions"));
        let mut found: Vec<(u32, Vec<String>)> = fs::read_dir(&folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                let number = name.trim_end_matches(".argv").parse().unwrap();
                let argv = fs::read_to_string(entry.path()).unwrap();
                (
                    number,
                    argv.split_terminator('\0').map(str::to_owned).collect(),
                )
            })
            .collect();
        found.sort_by_key(|(number, _)| *number);
        found.into_iter().map(|(_, argv)| argv).collect()
    }

    /// The process ids of the sessions the stand-in `name` (`claude`, `devin`, or `codex`) ran whose
    /// process still runs.
    pub fn sessions_running(&self, name: &str) -> Vec<u32> {
        let folder = self.root.join(format!("fake-{name}/pids"));
        fs::read_dir(&folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| fs::read_to_string(entry.path()).ok()?.trim().parse().ok())
            // Signal 0 checks only that the process exists.
            .filter(|&pid: &u32| unsafe { libc::kill(pid as i32, 0) } == 0)
            .collect()
    }

    /// Makes the stand-in Cua daemon run, as one a killed Rotom left behind.
    pub fn cua_leave_running(&self) {
        fs::write(self.root.join("fake-cua/running"), "").unwrap();
    }

    /// Has the stand-in `gh` find `prs`, each `{"url", "body"}`, when searching for `session`.
    pub fn gh_answer(&self, session: &str, prs: Value) {
        fs::write(
            self.root.join(format!("fake-gh/{session}.json")),
            prs.to_string(),
        )
        .unwrap();
    }

    /// The stand-in `gh`'s runs, oldest first, each as its arguments joined by spaces.
    pub fn gh_calls(&self) -> Vec<String> {
        fs::read_to_string(self.root.join("fake-gh/calls"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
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
        self.command(args).output_locked().unwrap()
    }

    /// Runs `args` as a request's agent would from its shell, with eevee-chat's variable marking
    /// the agent set, and returns its exit code and stderr.
    pub fn as_agent(&self, args: &[&str]) -> (Option<i32>, String) {
        let out = (self
            .command(args)
            .env(AGENT_VAR, "0123456789abcdef0123456789abcdef"))
        .output_locked()
        .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        (out.status.code(), stderr)
    }

    /// Runs `args` as an agent in a terminal would from its shell: not under Prompting Time and
    /// without eevee-chat's variable. Returns its exit code and stderr.
    pub fn in_a_shell(&self, args: &[&str]) -> (Option<i32>, String) {
        let out = (self.command(args).env_remove(TEST_CONFIRM_VAR))
            .output_locked()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        (out.status.code(), stderr)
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
            .spawn_locked()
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

    /// Sets task `id`'s time `field`, such as `updated_at`, `days` ago, as if that long had passed.
    pub fn age_task(&self, id: &str, field: &str, days: i64) {
        let path = self.state.join(format!("tasks/{id}.json"));
        let mut file: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let at = jiff::Timestamp::now() - jiff::SignedDuration::from_hours(days * 24);
        file[field] = at.to_string().into();
        fs::write(path, serde_json::to_string_pretty(&file).unwrap()).unwrap();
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

/// Writes the agent CLIs' stand-ins into `<root>/bin`, each answering `--version` as eevee's own
/// stand-ins do (`eevee::fake`). `claude` records each run in `<root>/fake-claude/runs/<n>/` and
/// prints the answer file for its kind, a judge's when its prompt holds `<pings>`, else a draft's;
/// with none it fails. `devin` and `codex` run only sessions.
fn fake_agents(root: &Path) {
    let bin = root.join("bin");
    let fake = root.join("fake-claude");
    fs::create_dir_all(fake.join("runs")).unwrap();
    let stand_ins = eevee::fake::stand_ins(&root.join("stand-ins")).unwrap();
    for cli in [Cli::Claude, Cli::Codex, Cli::Devin] {
        let name = cli.binary();
        // A session (Claude's `--permission-prompt-tool stdio`, Devin's `acp`, Codex's
        // `app-server`) records its command line in `<root>/fake-<name>/sessions/<n>.argv` and
        // its process id in `<root>/fake-<name>/pids/<n>`, and becomes eevee's stand-in.
        let session = |stand_in: &Path, marker: &str| {
            format!(
                "for arg in \"$@\"; do if [ \"$arg\" = {marker} ]; then\n\
                 sessions='{root}/fake-{name}/sessions'; mkdir -p \"$sessions\"\n\
                 pids='{root}/fake-{name}/pids'; mkdir -p \"$pids\"\n\
                 n=$(ls \"$sessions\" | wc -l | tr -d ' ')\n\
                 printf '%s\\0' \"$@\" > \"$sessions/$n.argv\"\n\
                 echo $$ > \"$pids/$n\"\n\
                 exec /usr/bin/python3 '{stand_in}' \"$@\"\n\
                 fi; done\n",
                root = root.display(),
                stand_in = stand_in.display(),
            )
        };
        let body = match cli {
            Cli::Claude => format!(
                "{}fake='{}'\n\
                 n=$(ls \"$fake/runs\" | wc -l | tr -d ' ')\n\
                 run=\"$fake/runs/$n\"\n\
                 mkdir -p \"$run\"\n\
                 printf '%s\\0' \"$@\" > \"$run/argv\"\n\
                 /usr/bin/env > \"$run/env\"\n\
                 cat > \"$run/stdin\"\n\
                 if grep -q '<pings>' \"$run/stdin\"; then kind=judge; else kind=draft; fi\n\
                 echo $kind > \"$run/kind\"\n\
                 if [ -f \"$fake/$kind.jsonl\" ]; then cat \"$fake/$kind.jsonl\"; else echo \"fake claude has no $kind answer\" >&2; exit 1; fi",
                session(&stand_ins.claude_session, "--permission-prompt-tool"),
                fake.display()
            ),
            Cli::Devin => format!(
                "{}echo 'fake devin: only sessions are used in these tests' >&2\nexit 1",
                session(&stand_ins.acp_agent, "acp")
            ),
            _ => format!(
                "{}echo 'fake {name}: only sessions are used in these tests' >&2\nexit 1",
                session(&stand_ins.codex_app_server, "app-server")
            ),
        };
        let script = bin.join(name);
        fs::create_dir_all(&bin).unwrap();
        fs::write(
            &script,
            format!(
                "#!/bin/sh\nif [ \"$1\" = --version ]; then echo '{}'; exit 0; fi\n{body}\n",
                eevee::fake::version_line(cli)
            ),
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    }
    write_answer(root, "judge", "[]");
}

/// The stand-in Cua daemon's answers when a test gives none: a Chrome whose "Restore pages?"
/// bubble (window 2) refuses to bind and whose main window (1) binds, and a session page that
/// links no pull request and is signed in.
fn default_cua_answers() -> Vec<(&'static str, Value)> {
    let window = |id: u64, title: &str, width: f64, height: f64| {
        serde_json::json!({"app_name": "Google Chrome", "pid": 4242, "title": title, "window_id": id,
            "bounds": {"x": 0.0, "y": 0.0, "width": width, "height": height}})
    };
    vec![
        (
            "start_session",
            serde_json::json!({"active": true, "session": "rotom"}),
        ),
        (
            "browser_prepare",
            serde_json::json!({"status": "ok", "prepared": true, "prepared_pid": 4242,
            "action": "launched_isolated_browser"}),
        ),
        (
            "list_windows",
            serde_json::json!({"windows": [
                window(2, "Restore pages?", 320.0, 238.0),
                window(1, "about:blank", 1200.0, 950.0),
            ]}),
        ),
        (
            "get_browser_state.bind-1",
            serde_json::json!({"status": "ok", "target_id": "bt-1",
            "tabs": [{"tab_id": "tab-1", "url": "about:blank", "active": true}]}),
        ),
        (
            "get_browser_state.bind-2",
            serde_json::json!({"status": "refused",
            "refusal": {"code": "browser_wrong_target_refused", "message": "no CDP target correlates"}}),
        ),
        (
            "browser_navigate",
            serde_json::json!({"status": "ok", "target_id": "bt-1", "tab_id": "tab-1"}),
        ),
        (
            "get_browser_state.dom",
            serde_json::json!({"status": "ok", "truncated": false,
            "url": "https://app.devin.ai/sessions/x", "refs": [
                {"node": "a", "label": "aria-label=Home href=/", "ref": "p1:1", "frame": "main"},
                {"node": "div", "label": null, "ref": "p1:2", "frame": "main"},
            ]}),
        ),
        (
            "get_browser_state.semantic",
            serde_json::json!({"status": "ok",
            "page": {"title": "Session - Devin", "url": "https://app.devin.ai/"},
            "outline": "- banner\n- heading \"Example session\""}),
        ),
        (
            "end_session",
            serde_json::json!({"active": false, "session": "rotom"}),
        ),
    ]
}

/// Writes the stand-ins for `open`, `cua-driver`, and `gh` into `<root>/bin` (see the module's
/// documentation).
fn fake_tools(root: &Path) {
    let bin = root.join("bin");
    let cua = root.join("fake-cua");
    let gh = root.join("fake-gh");
    fs::create_dir_all(cua.join("answers")).unwrap();
    fs::create_dir_all(&gh).unwrap();
    for (key, answer) in default_cua_answers() {
        fs::write(cua.join(format!("answers/{key}.json")), answer.to_string()).unwrap();
    }
    let scripts = [
        (
            "open",
            format!(
                "echo \"$*\" >> '{opened}'\n\
                 sock=''; prev=''; for arg in \"$@\"; do [ \"$prev\" = --socket ] && sock=\"$arg\"; prev=\"$arg\"; done\n\
                 case \"${{sock##*/}}\" in cua.sock) marker=running;; *) marker=\"running-${{sock##*/}}\";; esac\n\
                 case \"$*\" in *' --args serve '*) echo \"open $*\" >> '{cua}/calls'; : > \"{cua}/$marker\";; esac",
                opened = root.join("opened").display(),
                cua = cua.display()
            ),
        ),
        (
            "cua-driver",
            format!(
                "fake='{}'\n\
                 echo \"$*\" >> \"$fake/calls\"\n\
                 case \"${{3##*/}}\" in cua.sock) running=\"$fake/running\";; *) running=\"$fake/running-${{3##*/}}\";; esac\n\
                 case \"$1\" in\n\
                 status) if [ -f \"$running\" ]; then echo 'Cua Driver daemon is running'; exit 0; fi; echo 'Cua Driver daemon is not running'; exit 1;;\n\
                 stop) if [ -f \"$running\" ]; then rm \"$running\"; exit 0; fi; echo 'Cua Driver daemon is not running'; exit 1;;\n\
                 call) ;;\n\
                 mcp) exec /usr/bin/python3 '{fixtures}/cua-mcp' \"$fake\";;\n\
                 *) echo \"fake cua-driver: no $1\" >&2; exit 2;;\n\
                 esac\n\
                 [ -f \"$running\" ] || {{ echo 'Cua Driver daemon is not running' >&2; exit 1; }}\n\
                 key=\"$4\"\n\
                 case \"$5\" in\n\
                 *dom_refs_v1*) key=\"$4.dom\";;\n\
                 *semantic_v2*) key=\"$4.semantic\";;\n\
                 *window_id*) key=\"$4.bind-$(echo \"$5\" | sed -n 's/.*\"window_id\":\\([0-9]*\\).*/\\1/p')\";;\n\
                 esac\n\
                 n=$(cat \"$fake/count.$key\" 2>/dev/null || echo 0)\n\
                 echo $((n + 1)) > \"$fake/count.$key\"\n\
                 if [ -f \"$fake/hang.$key\" ]; then : > \"$fake/sleeping\"; sleep 30; fi\n\
                 if [ -f \"$fake/answers/$key.$n.json\" ]; then cat \"$fake/answers/$key.$n.json\"; exit 0; fi\n\
                 if [ -f \"$fake/answers/$key.json\" ]; then cat \"$fake/answers/$key.json\"; exit 0; fi\n\
                 echo \"fake cua-driver has no answer for $key\" >&2; exit 1",
                cua.display(),
                fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures"),
            ),
        ),
        (
            "gh",
            format!(
                "fake='{}'\n\
                 echo \"$*\" >> \"$fake/calls\"\n\
                 for query in \"$@\"; do :; done\n\
                 if [ -f \"$fake/$query.json\" ]; then cat \"$fake/$query.json\"; else echo '[]'; fi",
                gh.display()
            ),
        ),
    ];
    for (name, body) in scripts {
        let script = bin.join(name);
        fs::write(&script, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    }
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

/// `command` run with a umask of 022, the usual one, under which a file made without a mode of
/// its own is readable by every user.
pub fn with_umask_022(mut command: Command) -> Command {
    use std::os::unix::process::CommandExt;
    // SAFETY: umask(2) is async-signal-safe and changes only the child.
    unsafe {
        command.pre_exec(|| {
            libc::umask(0o022);
            Ok(())
        });
    }
    command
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

//! Rotom's own Cua Driver daemon, which it starts only for a step that needs Chrome and stops when
//! the step's pass ends, on SIGTERM, and when the `Daemon` drops.
//!
//! Rotom launches `CuaDriver.app` through LaunchServices (`open -n -g … --args serve`), so macOS
//! checks the app's own Accessibility and Screen Recording grants, on Rotom's socket in its state
//! folder, in `bounded` mode with a capability manifest Rotom writes fresh at each start
//! (`MANIFEST`): Chrome alone, on Rotom's isolated profile, on app.devin.ai alone, with only the
//! tools `cua_steps.rs` calls. The daemon's parent is launchd, not Rotom, so Prompting Time's
//! SIGTERM doesn't reach it; Rotom stops it with `cua-driver stop --socket`. Rotom never names the
//! shared daemon's socket (`~/Library/Caches/cua-driver/cua-driver.sock`), which other tools use.
//!
//! One process at a time uses the daemon: it holds `<state>/cua.lock`, so a poll and Sign in to
//! Devin never stop each other's daemon as a stale one. A daemon still answering on Rotom's socket
//! when the lock is free was left by a Rotom that was killed, and is stopped before the start.

use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::{Result, child, signals, state};

/// The app Rotom launches; a debug build takes `ROTOM_TEST_CUA_APP` instead, so tests never
/// launch it.
const APP: &str = "/Applications/CuaDriver.app";
/// What the daemon may do. `expires_after` and `idle_timeout` are required in bounded mode; Chrome
/// must be listed under `apps` for `get_browser_state` to bind its window, and `about:blank`
/// under `origins` for the first navigation from a new tab.
const MANIFEST: &str = "\
version: 3
expires_after: 1h
idle_timeout: 10m
allow:
  tools: [start_session, end_session, list_windows, browser_prepare, get_browser_state, browser_navigate]
resources:
  apps:
    - bundle_id: com.google.Chrome
      windows: all
  browser:
    profiles:
      - kind: isolated
    origins:
      - https://app.devin.ai
      - about:blank
  desktop:
    display: false
";
/// How long the daemon may take to answer after `open`, and to go after `stop`.
const START_LIMIT: Duration = Duration::from_secs(30);
const STOP_LIMIT: Duration = Duration::from_secs(10);
/// How long one tool call may take; `browser_prepare` launches Chrome.
const CALL_LIMIT: Duration = Duration::from_secs(60);
/// How long a call that cleans up may take, short enough to finish within the 5 seconds Prompting
/// Time leaves between SIGTERM and SIGKILL.
const CLEANUP_LIMIT: Duration = Duration::from_secs(2);

/// Why Rotom couldn't start its daemon.
pub enum StartError {
    /// Another Rotom process holds the daemon, such as Sign in to Devin during a poll.
    Busy,
    Failed(String),
}

/// Rotom's running daemon, stopped when this drops.
pub struct Daemon {
    driver: PathBuf,
    socket: PathBuf,
    /// Held while the daemon runs; the lock goes with the file when the process ends.
    _lock: File,
}

impl Daemon {
    /// Starts Rotom's daemon with a fresh manifest, once a stale one on its socket is stopped.
    pub fn start(state: &Path) -> std::result::Result<Daemon, StartError> {
        let failed = StartError::Failed;
        fs::create_dir_all(state)
            .map_err(|error| failed(format!("can't make {}: {error}", state.display())))?;
        let lock_path = state.join(state::CUA_LOCK);
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&lock_path)
            .map_err(|error| failed(format!("can't open {}: {error}", lock_path.display())))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(fs::TryLockError::WouldBlock) => return Err(StartError::Busy),
            Err(fs::TryLockError::Error(error)) => {
                return Err(failed(format!(
                    "can't lock {}: {error}",
                    lock_path.display()
                )));
            }
        }
        let socket = state.join(state::CUA_SOCKET);
        let daemon = Daemon {
            driver: driver(),
            socket,
            _lock: lock,
        };
        if daemon.answers() {
            daemon.stop_and_wait().map_err(failed)?;
        }
        let manifest = state.join(state::CUA_MANIFEST);
        state::write_atomic(&manifest, MANIFEST)
            .map_err(|error| failed(format!("can't write {}: {error}", manifest.display())))?;
        let app = app();
        let launched = child::run(
            Command::new("open")
                .args(["-n", "-g"])
                .arg(&app)
                .args(["--args", "serve", "--socket"])
                .arg(&daemon.socket)
                .arg("--pid-file")
                .arg(state.join(state::CUA_PID))
                .args(["--permission-mode", "bounded", "--capability-manifest"])
                .arg(&manifest)
                .args(["--approve-capability-manifest", "--no-overlay"]),
            START_LIMIT,
            true,
        )
        .map_err(failed)?;
        if !launched.status.success() {
            return Err(failed(format!(
                "open {} failed: {}",
                app.display(),
                launched.why()
            )));
        }
        // From here, dropping `daemon` stops it, also when it comes up after the wait.
        let started = Instant::now();
        while !daemon.answers() {
            if signals::stopping() {
                return Err(failed("Rotom was stopped".into()));
            }
            if started.elapsed() > START_LIMIT {
                return Err(failed(format!(
                    "Cua Driver didn't answer on {} within {} s of starting",
                    daemon.socket.display(),
                    START_LIMIT.as_secs()
                )));
            }
            thread::sleep(tick());
        }
        Ok(daemon)
    }

    /// Calls `tool` with `args` and returns its JSON answer, a refusal included. The call is
    /// killed when Rotom is stopping.
    pub fn call(&self, tool: &str, args: &Value) -> Result<Value> {
        self.call_within(tool, args, CALL_LIMIT, true)
    }

    /// Calls `tool` to clean up, such as `end_session`: briefly, also while Rotom is stopping.
    pub fn cleanup_call(&self, tool: &str, args: &Value) -> Result<Value> {
        self.call_within(tool, args, CLEANUP_LIMIT, false)
    }

    fn call_within(
        &self,
        tool: &str,
        args: &Value,
        limit: Duration,
        stops_on_signal: bool,
    ) -> Result<Value> {
        let ended = child::run(
            Command::new(&self.driver)
                .arg("call")
                .arg("--socket")
                .arg(&self.socket)
                .arg(tool)
                .arg(args.to_string()),
            limit,
            stops_on_signal,
        )
        .map_err(|error| format!("Cua's {tool}: {error}"))?;
        if !ended.status.success() {
            return Err(format!("Cua's {tool} failed: {}", ended.why()));
        }
        serde_json::from_str(&ended.stdout)
            .map_err(|_| format!("Cua's {tool} answered with something other than JSON"))
    }

    /// Whether a daemon answers on Rotom's socket.
    fn answers(&self) -> bool {
        self.driver_command("status", STOP_LIMIT)
            .is_ok_and(|ended| ended.status.success())
    }

    /// Asks the daemon on Rotom's socket to exit, and waits until it no longer answers.
    fn stop_and_wait(&self) -> Result<()> {
        let _ = self.driver_command("stop", STOP_LIMIT);
        let started = Instant::now();
        while self.answers() {
            if started.elapsed() > STOP_LIMIT {
                return Err(format!(
                    "the Cua Driver daemon on {} didn't stop within {} s",
                    self.socket.display(),
                    STOP_LIMIT.as_secs()
                ));
            }
            thread::sleep(tick());
        }
        Ok(())
    }

    /// `cua-driver <command> --socket <Rotom's socket>`, which runs also while Rotom is stopping.
    fn driver_command(&self, command: &str, limit: Duration) -> Result<child::Ended> {
        child::run(
            Command::new(&self.driver)
                .arg(command)
                .arg("--socket")
                .arg(&self.socket),
            limit,
            false,
        )
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        if let Err(error) = self.driver_command("stop", STOP_LIMIT) {
            eprintln!("can't stop Rotom's Cua Driver daemon: {error}");
        }
    }
}

/// How long to wait between looks at something Cua or Chrome does; a debug build takes
/// `ROTOM_TEST_CUA_TICK_MS`, so tests don't wait.
pub fn tick() -> Duration {
    #[cfg(debug_assertions)]
    if let Some(ms) = std::env::var("ROTOM_TEST_CUA_TICK_MS")
        .ok()
        .and_then(|ms| ms.parse().ok())
    {
        return Duration::from_millis(ms);
    }
    Duration::from_secs(1)
}

fn app() -> PathBuf {
    #[cfg(debug_assertions)]
    if let Some(app) = std::env::var_os("ROTOM_TEST_CUA_APP") {
        return PathBuf::from(app);
    }
    PathBuf::from(APP)
}

/// `cua-driver` from `PATH`, else the one inside the app.
fn driver() -> PathBuf {
    std::env::var_os("PATH")
        .into_iter()
        .flat_map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
        .map(|folder| folder.join("cua-driver"))
        .find(|path| path.is_file())
        .unwrap_or_else(|| app().join("Contents/MacOS/cua-driver"))
}

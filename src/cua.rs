//! Rotom's own Cua Driver daemons, which it starts only while something needs them and stops when
//! that ends, on SIGTERM, and when the `Daemon` drops. There are two, each a `Place` with its own
//! socket, pid file, capability manifest, and lock in Rotom's state folder:
//!
//! - `LOOKUP`, for the fixed steps in `cua_steps.rs`: Chrome alone, on Rotom's isolated profile,
//!   on the `devin_url` setting's origin alone (`lookup_manifest`), with only the browser tools
//!   those steps call. Cua lets a manifest that
//!   lists `browser.origins` use only `browser_*` tools.
//! - `REQUEST`, for an agent session Matt starts with a request (`chat.rs`): Chrome and
//!   Slack desktop, with the desktop tools that read and act on their windows, and the browser
//!   tools on an isolated profile (no origins list, so not Matt's own profile). Matt accepted that
//!   an agent he starts this way can act in Chrome and Slack, posting included, without Prompting
//!   Time's confirmation.
//!
//! Rotom launches `CuaDriver.app` through LaunchServices (`open -n -g … --args serve`), so macOS
//! checks the app's own Accessibility and Screen Recording grants, on the place's socket in its
//! state folder, in `bounded` mode with the place's manifest, which Rotom writes fresh at each
//! start. The daemon's parent is launchd, not Rotom, so Prompting Time's SIGTERM doesn't reach it;
//! Rotom stops it with `cua-driver stop --socket`. Rotom never names the shared daemon's socket
//! (`~/Library/Caches/cua-driver/cua-driver.sock`), which other tools use.
//!
//! Cua Driver is a macOS app, so off macOS, as on Prompting Time's cloud instance, no daemon
//! starts ([`unavailable`]), and what needs one says why.
//!
//! One process at a time uses each daemon: it holds the place's lock, so a poll and Sign in to
//! Devin never stop each other's daemon as a stale one. A daemon still answering on a place's
//! socket when its lock is free was left by a Rotom that was killed, and is stopped before the
//! start. Each place touches only its own socket, so the two daemons never stop each other.

use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use eevee_os::signals;
use serde_json::Value;

use crate::{Result, child, devin_host, platform, state};

/// The app Rotom launches; a debug build takes `ROTOM_TEST_CUA_APP` instead, so tests never
/// launch it.
const APP: &str = "/Applications/CuaDriver.app";

/// Where one of Rotom's daemons lives in its state folder; its capability manifest, YAML
/// `version: 3`, comes with each start (`lookup_manifest`, `REQUEST_MANIFEST`).
pub struct Place {
    /// What the daemon is for, in an error message, such as `Rotom's Cua Driver daemon`.
    pub what: &'static str,
    pub socket: &'static str,
    pub pid: &'static str,
    pub manifest_file: &'static str,
    pub lock: &'static str,
}

/// The daemon `cua_steps.rs` reads Devin's pages with, on `lookup_manifest`.
pub const LOOKUP: Place = Place {
    what: "Rotom's Cua Driver daemon",
    socket: state::CUA_SOCKET,
    pid: state::CUA_PID,
    manifest_file: state::CUA_MANIFEST,
    lock: state::CUA_LOCK,
};

/// The manifest of `LOOKUP`, which allows Chrome on `devin_url`'s origin alone, such as
/// `https://app.devin.ai`. `expires_after` and `idle_timeout` are required in bounded mode; Chrome
/// must be listed under `apps` for `get_browser_state` to bind its window, and `about:blank` under
/// `origins` for the first navigation from a new tab. The settings' schema allows only Devin's
/// hosts; anything else is refused here too, before it reaches the YAML.
pub fn lookup_manifest(devin_url: &str) -> Result<String> {
    let host = devin_host::of_origin(devin_url).ok_or_else(|| {
        format!(
            "the Devin address {devin_url:?} isn't https://app.devin.ai or \
             https://<name>.devinenterprise.com; fix it in Rotom's settings"
        )
    })?;
    Ok(format!(
        "\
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
      - https://{host}
      - about:blank
  desktop:
    display: false
"
    ))
}

/// The daemon a request's agent drives Chrome and Slack with, as its MCP server
/// (`cua-driver mcp --socket`). Cua 0.73.7 accepted it (2026-12-19): it listed Chrome's and
/// Slack's windows, refused Terminal's (`bounded_resource_outside_manifest`), and with
/// `desktop.display: false` refused the tools that look at the whole desktop (`list_apps`, and
/// `list_windows` without a `pid`), so those are left out or need a pid. Left out on purpose:
/// killing apps, the clipboard, files, downloads, recordings, scripts (`run_script`), settings,
/// installs, and updates. `cua-driver mcp` still lists every tool to the agent; the daemon refuses
/// a call to one the manifest leaves out ("outside the capability manifest"). It expires after 2
/// hours, past a request's 90 minutes, and idles out after 30 minutes, past a long wait for Matt's
/// approval.
pub const REQUEST: Place = Place {
    what: "Rotom's Cua Driver daemon for requests",
    socket: state::CUA_REQUEST_SOCKET,
    pid: state::CUA_REQUEST_PID,
    manifest_file: state::CUA_REQUEST_MANIFEST,
    lock: state::CUA_REQUEST_LOCK,
};

/// The manifest of `REQUEST`.
pub const REQUEST_MANIFEST: &str = "\
version: 3
expires_after: 2h
idle_timeout: 30m
allow:
  tools: [check_permissions, start_session, end_session, get_guide, list_windows, launch_app, get_window_state, zoom, click, double_click, right_click, type_text, set_value, press_key, hotkey, scroll, run_steps, browser_prepare, get_browser_state, browser_navigate, browser_click, browser_type, browser_pointer, browser_select]
resources:
  apps:
    - bundle_id: com.google.Chrome
      windows: all
      launch: true
    - bundle_id: com.tinyspeck.slackmacgap
      windows: all
      launch: true
  browser:
    profiles:
      - kind: isolated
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

/// Why no daemon can start here, or None on a Mac.
pub fn unavailable() -> Option<&'static str> {
    (!platform::mac()).then_some(
        "Cua Driver, which Rotom drives Chrome and Slack with, is a macOS app, and Rotom runs on \
         Linux here",
    )
}

/// Why Rotom couldn't start a daemon.
pub enum StartError {
    /// Another Rotom process holds the daemon: a poll's or a Reply's Devin lookup, or Sign in to Devin.
    Busy,
    Failed(String),
}

/// Whether a Rotom process holds the daemon at `place`, which it stops before it lets go.
pub fn held(state: &Path, place: &Place) -> bool {
    OpenOptions::new()
        .write(true)
        .open(state.join(place.lock))
        .is_ok_and(|lock| matches!(lock.try_lock(), Err(fs::TryLockError::WouldBlock)))
}

/// One of Rotom's running daemons, stopped when this drops.
pub struct Daemon {
    what: &'static str,
    driver: PathBuf,
    socket: PathBuf,
    /// Held while the daemon runs; the lock goes with the file when the process ends.
    _lock: File,
}

impl Daemon {
    /// Starts the daemon at `place` with `manifest` written fresh, once a stale one on its socket
    /// is stopped.
    pub fn start(
        state: &Path,
        place: &Place,
        manifest_text: &str,
    ) -> std::result::Result<Daemon, StartError> {
        let failed = StartError::Failed;
        if let Some(why) = unavailable() {
            return Err(failed(why.into()));
        }
        fs::create_dir_all(state)
            .map_err(|error| failed(format!("can't make {}: {error}", state.display())))?;
        let lock_path = state.join(place.lock);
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
        let socket = state.join(place.socket);
        let daemon = Daemon {
            what: place.what,
            driver: driver(),
            socket,
            _lock: lock,
        };
        if daemon.answers() {
            daemon.stop_and_wait().map_err(failed)?;
        }
        let manifest = state.join(place.manifest_file);
        eevee_os::fs::write_atomic(&manifest, manifest_text.as_bytes(), 0o600)
            .map_err(|error| failed(format!("can't write {}: {error}", manifest.display())))?;
        let app = app();
        let launched = child::run(
            Command::new("open")
                .args(["-n", "-g"])
                .arg(&app)
                .args(["--args", "serve", "--socket"])
                .arg(&daemon.socket)
                .arg("--pid-file")
                .arg(state.join(place.pid))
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

    /// Whether a daemon answers on its socket.
    fn answers(&self) -> bool {
        self.driver_command("status", STOP_LIMIT)
            .is_ok_and(|ended| ended.status.success())
    }

    /// Asks the daemon on its socket to exit, and waits until it no longer answers.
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

    /// `cua-driver <command> --socket <its socket>`, which runs also while Rotom is stopping.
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
            eprintln!("can't stop {}: {error}", self.what);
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
pub fn driver() -> PathBuf {
    std::env::var_os("PATH")
        .into_iter()
        .flat_map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
        .map(|folder| folder.join("cua-driver"))
        .find(|path| path.is_file())
        .unwrap_or_else(|| app().join("Contents/MacOS/cua-driver"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lookup_manifest_allows_the_devin_address_alone() {
        let manifest = lookup_manifest("https://example.devinenterprise.com/").unwrap();
        assert!(
            manifest.contains(
                "    origins:\n      - https://example.devinenterprise.com\n      - about:blank\n"
            ),
            "{manifest}"
        );
        assert!(!manifest.contains("app.devin.ai"), "{manifest}");
        for url in [
            "http://app.devin.ai",
            "https://evil.example",
            "https://app.devin.ai\n      - https://evil.example",
            "https://app.devin.ai/sessions",
        ] {
            assert!(lookup_manifest(url).is_err(), "{url:?}");
        }
    }
}

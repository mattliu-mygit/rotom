//! `rotom run`, Prompting Time's start command, and `round`, which asks it to poll now. It also runs
//! Matt's requests on a thread of their own (`chat.rs`).
//!
//! `rotom run` holds `<state>/run.lock` and polls once when it starts, then `poll_minutes` after
//! each poll, and at once when `round` writes `poll-now`. While `paused` exists it skips the
//! scheduled polls but not `round`'s. It writes when the next poll is due to `next-poll`, for
//! `status`. Each poll reads Slack for chores (`poll.rs`).

use std::path::Path;
use std::time::{Duration, Instant};
use std::{fs, thread};

use eevee_os::signals;
use jiff::Timestamp;
use prompting_time_plugin::{RUN_LOCK, progress, run_lock};
use serde_json::json;

use crate::settings::{self, Settings};
use crate::{Result, state};

/// How often the loop looks at the clock, the stop flag, and `poll-now`. It compares wall-clock
/// times, so a poll that came due while the Mac slept starts within a tick of waking.
const TICK: Duration = Duration::from_millis(200);
/// How long `round` waits for `rotom run` to take its request.
const ROUND_WAIT: Duration = Duration::from_secs(10);

pub fn run() -> Result<()> {
    let state = state::dir()?;
    signals::catch();
    let _lock = match run_lock::take(&state, RUN_LOCK, state::NAME, |_| Ok(())) {
        Ok(lock) => lock,
        Err(run_lock::Taken::Held { pid }) => {
            return Err(format!(
                "process {pid} is already running Rotom; see {}",
                state.join(RUN_LOCK).join("pid").display()
            ));
        }
        Err(run_lock::Taken::Io(error)) => {
            return Err(format!(
                "can't take {}: {error}",
                state.join(RUN_LOCK).display()
            ));
        }
    };
    println!("{} running, state in {}", Timestamp::now(), state.display());
    state::forget_moved(&state);
    // Matt's requests run beside the polls (chat.rs), and end with this loop.
    let requests = {
        let state = state.clone();
        thread::Builder::new()
            .name("requests".into())
            .spawn(move || crate::chat::serve(state))
            .map_err(|error| format!("can't start the thread that runs requests: {error}"))?
    };
    let mut settings = settings::Settings::default();
    let mut settings_error: Option<String> = None;
    // When the last poll ended, or a paused one was skipped, in seconds; None polls at once.
    let mut last: Option<i64> = None;
    let mut next_written: Option<i64> = None;
    while !signals::stopping() {
        // Read on every tick, a small file, so a saved poll_minutes applies at once. Bad settings
        // keep the last good value, logged once.
        match settings::load(&state) {
            Ok(loaded) => {
                settings = loaded;
                settings_error = None;
            }
            Err(error) => {
                if settings_error.as_ref() != Some(&error) {
                    eprintln!(
                        "{} {error}; keeping the last good settings",
                        Timestamp::now()
                    );
                }
                settings_error = Some(error);
            }
        }
        let minutes = settings.poll_minutes;
        let now = Timestamp::now().as_second();
        if fs::remove_file(state.join(state::POLL_NOW)).is_ok() {
            poll(&state, &settings, "round");
            last = Some(Timestamp::now().as_second());
        } else if last.is_none_or(|last| now >= last + minutes * 60) {
            if state.join(state::PAUSED).exists() {
                println!("{} skipped a poll: Rotom is paused", Timestamp::now());
            } else {
                poll(&state, &settings, "schedule");
            }
            last = Some(Timestamp::now().as_second());
        }
        let next = last.unwrap_or(now) + minutes * 60;
        if next_written != Some(next) {
            let path = state.join(state::NEXT_POLL);
            let at = Timestamp::from_second(next).expect("a time near now is a valid timestamp");
            let text = format!("{at}\n");
            match eevee_os::fs::write_atomic(&path, text.as_bytes(), 0o600) {
                Ok(()) => next_written = Some(next),
                Err(error) => eprintln!("can't write {}: {error}", path.display()),
            }
        }
        thread::sleep(TICK);
    }
    // It ends a running request, its agent, and its Cua daemon before the run lock goes.
    if requests.join().is_err() {
        eprintln!("{} the thread that runs requests failed", Timestamp::now());
    }
    println!("{} stopped", Timestamp::now());
    Ok(())
}

/// One poll (`poll.rs`), recorded in `last-poll`: `{"at", "trigger", "added"}`, plus `"error"`
/// naming what failed; a poll that couldn't read Slack at all has `"error"` alone. A failed poll is
/// logged and the schedule goes on.
fn poll(state: &Path, settings: &Settings, trigger: &str) {
    let at = Timestamp::now();
    let mut record = json!({"at": at.to_string(), "trigger": trigger});
    match crate::poll::poll(state, settings) {
        Ok(report) => {
            println!("{at} polled ({trigger}): {} new tasks", report.added);
            record["added"] = report.added.into();
            if !report.problems.is_empty() {
                let error = report.problems.join("; ");
                eprintln!("{at} poll ({trigger}) partly failed: {error}");
                record["error"] = error.into();
            }
        }
        Err(error) => {
            eprintln!("{at} poll ({trigger}) failed: {error}");
            record["error"] = error.into();
        }
    }
    let path = state.join(state::LAST_POLL);
    if let Err(error) = eevee_os::fs::write_atomic(&path, format!("{record}\n").as_bytes(), 0o600) {
        eprintln!("{at} can't write {}: {error}", path.display());
    }
}

/// `round`: writes `poll-now` for the running `rotom run`, and returns once it takes it, so a poll
/// is under way. Refuses when Rotom isn't running, since nothing would poll.
pub fn round() -> Result<()> {
    let state = state::dir()?;
    let Some(pid) = run_lock::holder(&state, RUN_LOCK, state::NAME) else {
        return Err("Rotom isn't running, so nothing can poll; start it in Prompting Time".into());
    };
    let _ = progress::report("Asking Rotom to poll");
    let path = state.join(state::POLL_NOW);
    eevee_os::fs::write_atomic(&path, format!("{}\n", Timestamp::now()).as_bytes(), 0o600)
        .map_err(|error| format!("can't write {}: {error}", path.display()))?;
    let started = Instant::now();
    while path.exists() {
        if started.elapsed() > ROUND_WAIT {
            return Err(format!(
                "Rotom (process {pid}) didn't take the poll request within {} s; it polls once it does",
                ROUND_WAIT.as_secs()
            ));
        }
        thread::sleep(Duration::from_millis(50));
    }
    println!("Rotom is polling now.");
    Ok(())
}

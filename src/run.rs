//! `rotom run`, Prompting Time's start command, and `round`, which asks it to poll now.
//!
//! `rotom run` holds `<state>/run.lock` and polls once when it starts, then `poll_minutes` after
//! each poll, and at once when `round` writes `poll-now`. While `paused` exists it skips the
//! scheduled polls but not `round`'s. It writes when the next poll is due to `next-poll`, for
//! `status`.

use std::path::Path;
use std::time::{Duration, Instant};
use std::{fs, thread};

use jiff::Timestamp;
use prompting_time_plugin::{progress, run_lock};
use serde_json::json;

use crate::{Result, settings, signals, state};

/// How often the loop looks at the clock, the stop flag, and `poll-now`. It compares wall-clock
/// times, so a poll that came due while the Mac slept starts within a tick of waking.
const TICK: Duration = Duration::from_millis(200);
/// How long `round` waits for `rotom run` to take its request.
const ROUND_WAIT: Duration = Duration::from_secs(10);

pub fn run() -> Result<()> {
    let state = state::dir()?;
    signals::catch();
    let _lock = match run_lock::take(&state, state::NAME) {
        Ok(lock) => lock,
        Err(run_lock::TakeError::Held(pid)) => {
            return Err(format!(
                "process {pid} is already running Rotom; see {}",
                state.join("run.lock/pid").display()
            ));
        }
        Err(run_lock::TakeError::Raced) => {
            return Err("another copy of Rotom took the run lock first".into());
        }
        Err(run_lock::TakeError::Io(error)) => {
            return Err(format!(
                "can't take {}: {error}",
                state.join("run.lock").display()
            ));
        }
    };
    println!("{} running, state in {}", Timestamp::now(), state.display());
    let mut minutes = settings::DEFAULT_POLL_MINUTES;
    let mut settings_error: Option<String> = None;
    // When the last poll ended, or a paused one was skipped, in seconds; None polls at once.
    let mut last: Option<i64> = None;
    let mut next_written: Option<i64> = None;
    while !signals::stopping() {
        // Read on every tick, a small file, so a saved poll_minutes applies at once. Bad settings
        // keep the last good value, logged once.
        match settings::load(&state) {
            Ok(settings) => {
                minutes = settings.poll_minutes;
                settings_error = None;
            }
            Err(error) => {
                if settings_error.as_ref() != Some(&error) {
                    eprintln!("{} {error}; polling every {minutes} min", Timestamp::now());
                }
                settings_error = Some(error);
            }
        }
        let now = Timestamp::now().as_second();
        if fs::remove_file(state.join(state::POLL_NOW)).is_ok() {
            poll(&state, "round");
            last = Some(Timestamp::now().as_second());
        } else if last.is_none_or(|last| now >= last + minutes * 60) {
            if state.join(state::PAUSED).exists() {
                println!("{} skipped a poll: Rotom is paused", Timestamp::now());
            } else {
                poll(&state, "schedule");
            }
            last = Some(Timestamp::now().as_second());
        }
        let next = last.unwrap_or(now) + minutes * 60;
        if next_written != Some(next) {
            let path = state.join(state::NEXT_POLL);
            let at = Timestamp::from_second(next).expect("a time near now is a valid timestamp");
            let text = format!("{at}\n");
            match state::write_atomic(&path, &text) {
                Ok(()) => next_written = Some(next),
                Err(error) => eprintln!("can't write {}: {error}", path.display()),
            }
        }
        thread::sleep(TICK);
    }
    println!("{} stopped", Timestamp::now());
    Ok(())
}

/// One poll of Rotom's sources, which reads none yet: it records that it ran, in `last-poll` and
/// the log. Reading Slack and finding chores goes here. A failed poll is logged and the schedule
/// goes on.
fn poll(state: &Path, trigger: &str) {
    let at = Timestamp::now();
    let path = state.join(state::LAST_POLL);
    let record = json!({"at": at.to_string(), "trigger": trigger});
    match state::write_atomic(&path, &format!("{record}\n")) {
        Ok(()) => println!("{at} polled ({trigger})"),
        Err(error) => eprintln!("{at} can't write {}: {error}", path.display()),
    }
}

/// `round`: writes `poll-now` for the running `rotom run`, and returns once it takes it, so a poll
/// is under way. Refuses when Rotom isn't running, since nothing would poll.
pub fn round() -> Result<()> {
    let state = state::dir()?;
    let Some(pid) = run_lock::holder(&state, state::NAME) else {
        return Err("Rotom isn't running, so nothing can poll; start it in Prompting Time".into());
    };
    let _ = progress::report("Asking Rotom to poll");
    let path = state.join(state::POLL_NOW);
    state::write_atomic(&path, &format!("{}\n", Timestamp::now()))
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

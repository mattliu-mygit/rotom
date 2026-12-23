//! Runs a program Rotom starts for one step, such as `gh` or `cua-driver`, with a time limit, on
//! eevee-os's runner: in a process group of its own, under the spawn lock, its output in temporary
//! files rather than pipes, so a helper it leaves holding them can't keep Rotom waiting. When it
//! runs past its limit, or, for a step that may be cut short, once SIGTERM, SIGINT, or SIGHUP sets
//! the stop flag (`eevee_os::signals`), such as Prompting Time's SIGTERM when it quits, it is
//! stopped with everything it started; so is what it leaves running when it exits.

use std::path::Path;
use std::process::{Command, ExitStatus};
use std::time::Duration;

use eevee_os::process::{self, Limits, RunError};
use eevee_os::signals;

use crate::Result;

/// The most of each of a program's outputs Rotom reads: far more than `cua-driver call` prints.
const MOST: usize = 64 << 20;

/// How a program ended.
pub struct Ended {
    pub status: ExitStatus,
    pub stdout: String,
    pub stderr: String,
}

/// Runs `command` for up to `limit`, stopping it, and what it started, after that, or as soon as
/// the stop flag is set when `stops_on_signal`. A program that ends, whatever its exit status, is
/// `Ok`.
pub fn run(command: &mut Command, limit: Duration, stops_on_signal: bool) -> Result<Ended> {
    let name = Path::new(command.get_program())
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let stopping: &dyn Fn() -> bool = &signals::stopping;
    let limits = Limits {
        limit: Some(limit),
        stop: stops_on_signal.then_some(stopping),
    };
    let ran = process::run(command, None, MOST, limits).map_err(|error| match error {
        RunError::TimedOut => format!("{name} didn't finish within {} s", limit.as_secs()),
        RunError::Stopped => format!("{name} was stopped"),
        RunError::Spawn(error) if error.kind() == std::io::ErrorKind::NotFound => {
            format!("{name} isn't installed or isn't on PATH")
        }
        RunError::Spawn(error) => format!("can't run {name}: {error}"),
        RunError::Output(error) => format!("can't keep {name}'s output: {error}"),
    })?;
    Ok(Ended {
        status: ran.status,
        stdout: String::from_utf8_lossy(&ran.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&ran.stderr).into_owned(),
    })
}

impl Ended {
    /// The first line of its error output, or its exit status, for a reason.
    pub fn why(&self) -> String {
        match self.stderr.lines().find(|line| !line.trim().is_empty()) {
            Some(line) => line.trim().to_owned(),
            None => self.status.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::thread;
    use std::time::Instant;

    use super::*;

    /// A program that starts a helper which keeps its output open, as `gh` or `cua-driver` may,
    /// ends its run when it exits, within its limit, and the helper goes with it.
    #[test]
    fn a_program_that_leaves_a_process_holding_its_output_returns_within_its_limit() {
        let started = Instant::now();
        let ended = run(
            Command::new("/bin/sh").args(["-c", "sleep 10 & echo $!"]),
            Duration::from_secs(2),
            false,
        );
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_secs(4),
            "returned after {elapsed:?}"
        );
        let ended = ended.unwrap();
        assert!(ended.status.success());
        let helper: i32 = ended.stdout.trim().parse().unwrap();
        let gone = Instant::now();
        // SAFETY: signal 0 only asks whether the process exists.
        while unsafe { libc::kill(helper, 0) } == 0 {
            assert!(
                gone.elapsed() < Duration::from_secs(2),
                "the helper still runs"
            );
            thread::sleep(Duration::from_millis(20));
        }
    }
}

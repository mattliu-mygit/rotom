//! Runs a program Rotom starts for one step, such as `gh` or `cua-driver`, with a time limit.
//!
//! The program gets a process group of its own, so the group can be killed whole: when it runs
//! past its time limit, and, for a step that may be cut short, when SIGTERM, SIGINT, or SIGHUP sets
//! the stop flag (`signals.rs`), such as Prompting Time's SIGTERM when it quits. Its output is read
//! on threads while it runs, since `cua-driver call` can print more than the 64 KB a pipe holds.

use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::{Result, signals};

/// How a program ended.
pub struct Ended {
    pub status: ExitStatus,
    pub stdout: String,
    pub stderr: String,
}

/// Runs `command` for up to `limit`, killing its process group after that, or as soon as the stop
/// flag is set when `stops_on_signal`. A program that ends, whatever its exit status, is `Ok`.
pub fn run(command: &mut Command, limit: Duration, stops_on_signal: bool) -> Result<Ended> {
    let name = Path::new(command.get_program())
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => format!("{name} isn't installed or isn't on PATH"),
            _ => format!("can't run {name}: {error}"),
        })?;
    let stdout = read_all(child.stdout.take());
    let stderr = read_all(child.stderr.take());
    let started = Instant::now();
    let ended = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => {}
            Err(error) => break Err(format!("can't wait for {name}: {error}")),
        }
        if stops_on_signal && signals::stopping() {
            break Err(format!("{name} was stopped"));
        }
        if started.elapsed() > limit {
            break Err(format!("{name} didn't finish within {} s", limit.as_secs()));
        }
        thread::sleep(Duration::from_millis(10));
    };
    if ended.is_err() {
        // SAFETY: kill sends SIGKILL to the process group this function started; a negative pid
        // names the group.
        unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL) };
        let _ = child.wait();
    }
    let stdout = stdout.join().unwrap_or_default();
    let stderr = stderr.join().unwrap_or_default();
    ended.map(|status| Ended {
        status,
        stdout,
        stderr,
    })
}

/// Reads `pipe` to its end on a thread, as lossy UTF-8.
fn read_all(pipe: Option<impl Read + Send + 'static>) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut bytes);
        }
        String::from_utf8_lossy(&bytes).into_owned()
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

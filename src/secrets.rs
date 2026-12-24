//! The secrets Rotom reads, by account: on a Mac, generic passwords in the macOS Keychain under
//! the service `rotom`, which you copy in with the command `add_command` gives (it pipes the value
//! from the clipboard into `security -i`, so it never sits on a command line), read back through
//! `/usr/bin/security`, which made the item and so is the program its access list trusts: a read
//! never asks for the user's password, however often Rotom is rebuilt, where an in-process read
//! asked again for each new build. The value comes back over a pipe. Off macOS, such as
//! on Prompting Time's cloud instance, there is no Keychain: each secret is the file
//! `<state>/secrets/<account>`, which only Rotom's user may read (mode 600). Rotom never writes a
//! secret to a file, an argument, or a log.
//!
//! Tests can't use the Keychain, so a debug build reads `ROTOM_TEST_SECRETS`, the path of a JSON
//! object from account to value, instead whenever it is set; a release build ignores it.

use std::fs;
use std::io::{ErrorKind, Read};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::PathBuf;

use crate::{Result, platform, state};

const SERVICE: &str = "rotom";
/// The Slack session's token, `xoxc-…`, from Slack's web app.
pub const SLACK_TOKEN: &str = "slack-token";
/// The Slack session's `d` cookie, `xoxd-…`, URL-encoded as the browser shows it.
pub const SLACK_COOKIE: &str = "slack-cookie";
/// A Devin API token (personal access token or service user) for Devin's v3 API.
pub const DEVIN_TOKEN: &str = "devin-token";

/// The command that copies the clipboard into `account`. It pipes the value into `security -i`
/// because the prompt of `security add-generic-password -w` keeps only the first 128 characters,
/// and Slack's `d` cookie is longer.
pub fn add_command(account: &str) -> String {
    format!(
        "printf 'add-generic-password -U -s {SERVICE} -a {account} -w \"%s\"\\n' \"$(pbpaste)\" \
         | security -i"
    )
}

/// Where the secrets are, for a message: `the Keychain`, or the folder of secret files.
pub fn kept_in() -> String {
    if platform::mac() {
        return "the Keychain".into();
    }
    match folder() {
        Ok(folder) => folder.display().to_string(),
        Err(_) => "Rotom's secrets folder".into(),
    }
}

/// How to put `what`, the value of `account`, where Rotom reads it: on a Mac, copy it and run the
/// command that copies the clipboard into the Keychain; elsewhere, write it to its file.
pub fn how_to_add(account: &str, what: &str) -> String {
    if platform::mac() {
        return format!("copy {what} and run `{}`", add_command(account));
    }
    let file = folder().map_or_else(|_| PathBuf::from(account), |folder| folder.join(account));
    format!(
        "write {what} to the file {}, which Rotom's user alone may read (mode 600)",
        file.display()
    )
}

/// The secret `account` holds, or None when the Keychain, or its file, has no such item or it is
/// empty.
pub fn read(account: &str) -> Result<Option<String>> {
    #[cfg(debug_assertions)]
    if let Some(path) = std::env::var_os("ROTOM_TEST_SECRETS") {
        return test_secret(std::path::Path::new(&path), account);
    }
    if platform::mac() {
        keychain(account)
    } else {
        file(account)
    }
}

/// The folder of secret files off macOS: `<state>/secrets`.
fn folder() -> Result<PathBuf> {
    Ok(state::dir()?.join(state::SECRETS))
}

/// `account`'s file in [`folder`]: None when it is missing or empty. A file another user may read
/// or write, or anything but a regular file, such as a link, is refused rather than read.
fn file(account: &str) -> Result<Option<String>> {
    let path = folder()?.join(account);
    let meta = match fs::symlink_metadata(&path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("can't read {}: {error}", path.display())),
    };
    if !meta.file_type().is_file() {
        return Err(format!("{} is not a regular file", path.display()));
    }
    if meta.permissions().mode() & 0o077 != 0 {
        return Err(format!(
            "{} is open to other users, so Rotom won't read it; run chmod 600 on it",
            path.display()
        ));
    }
    // The file opened is the one checked above, not a link put in its place since.
    let mut text = String::new();
    let mut opened =
        fs::File::open(&path).map_err(|error| format!("can't read {}: {error}", path.display()))?;
    let same = opened
        .metadata()
        .is_ok_and(|now| (now.dev(), now.ino()) == (meta.dev(), meta.ino()));
    if !same {
        return Err(format!("{} changed while Rotom read it", path.display()));
    }
    opened
        .read_to_string(&mut text)
        .map_err(|error| format!("can't read {}: {error}", path.display()))?;
    let text = text.trim();
    Ok((!text.is_empty()).then(|| text.to_owned()))
}

#[cfg(target_os = "macos")]
fn keychain(account: &str) -> Result<Option<String>> {
    use eevee_os::spawn::Spawn;
    /// `security`'s exit status when the Keychain has no such item.
    const ITEM_NOT_FOUND: i32 = 44;
    let output = std::process::Command::new("/usr/bin/security")
        .args(["find-generic-password", "-s", SERVICE, "-a", account, "-w"])
        .stdin(std::process::Stdio::null())
        .output_locked()
        .map_err(|error| {
            format!("can't run security for the Keychain item {SERVICE}/{account}: {error}")
        })?;
    match output.status.code() {
        Some(0) => {
            let text = String::from_utf8(output.stdout)
                .map_err(|_| format!("the Keychain item {SERVICE}/{account} is not UTF-8 text"))?;
            let text = text.trim();
            Ok((!text.is_empty()).then(|| text.to_owned()))
        }
        Some(ITEM_NOT_FOUND) => Ok(None),
        _ => Err(format!(
            "can't read the Keychain item {SERVICE}/{account}: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )),
    }
}

/// A build for another system has no Keychain to read, which only a debug build that
/// `ROTOM_TEST_PLATFORM` calls a Mac asks for: every secret is an error, never a missing one.
#[cfg(not(target_os = "macos"))]
fn keychain(account: &str) -> Result<Option<String>> {
    Err(format!(
        "can't read the Keychain item {SERVICE}/{account}: secrets need macOS's Keychain"
    ))
}

/// `account`'s value in the JSON file at `path`; a missing file holds no secrets.
#[cfg(debug_assertions)]
fn test_secret(path: &std::path::Path, account: &str) -> Result<Option<String>> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("can't read {}: {error}", path.display())),
    };
    let secrets: serde_json::Value = serde_json::from_str(&text)
        .map_err(|error| format!("{} is not JSON: {error}", path.display()))?;
    Ok(secrets[account].as_str().map(str::to_owned))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// examples/README.md, which says how to set up the secrets, names the Keychain service and
    /// each account Rotom reads, and the command that adds one.
    #[test]
    fn the_examples_name_every_secret_rotom_reads() {
        let readme = include_str!("../examples/README.md");
        for account in [SLACK_TOKEN, SLACK_COOKIE, DEVIN_TOKEN] {
            assert!(readme.contains(&format!("| `{account}` |")), "{account}");
        }
        assert!(readme.contains(&add_command(SLACK_TOKEN)));
        assert!(readme.contains(&format!("<state>/{}/", state::SECRETS)));
    }
}

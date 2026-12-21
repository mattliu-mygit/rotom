//! The secrets Rotom reads: generic passwords in the macOS Keychain under the service `rotom`,
//! which Matt copies in by hand with `security add-generic-password -U -s rotom -a <account> -w`
//! (which prompts for the value, so it never sits on a command line). Rotom reads them in-process
//! through Security.framework and never writes them to a file, an argument, or a log.
//!
//! Tests can't use the Keychain, so a debug build reads `ROTOM_TEST_SECRETS`, the path of a JSON
//! object from account to value, instead whenever it is set; a release build ignores it. Off macOS
//! there is no Keychain, so Rotom builds there (for its tests, which review sandboxes run on Linux)
//! with a stand-in that says secrets need macOS.

use crate::Result;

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

/// The secret `account` holds, or None when the Keychain has no such item or it is empty.
pub fn read(account: &str) -> Result<Option<String>> {
    #[cfg(debug_assertions)]
    if let Some(path) = std::env::var_os("ROTOM_TEST_SECRETS") {
        return test_secret(std::path::Path::new(&path), account);
    }
    keychain(account)
}

#[cfg(target_os = "macos")]
fn keychain(account: &str) -> Result<Option<String>> {
    /// Security.framework's errSecItemNotFound.
    const ITEM_NOT_FOUND: i32 = -25300;
    match security_framework::passwords::get_generic_password(SERVICE, account) {
        Ok(bytes) => {
            let text = String::from_utf8(bytes)
                .map_err(|_| format!("the Keychain item {SERVICE}/{account} is not UTF-8 text"))?;
            let text = text.trim();
            Ok((!text.is_empty()).then(|| text.to_owned()))
        }
        Err(error) if error.code() == ITEM_NOT_FOUND => Ok(None),
        Err(error) => Err(format!(
            "can't read the Keychain item {SERVICE}/{account}: {error}"
        )),
    }
}

/// Off macOS there is no Keychain to read: every secret is an error, never a missing one, so a
/// Slack or Devin call says why instead of asking Matt to add a secret he already added.
#[cfg(not(target_os = "macos"))]
fn keychain(account: &str) -> Result<Option<String>> {
    Err(format!(
        "can't read the Keychain item {SERVICE}/{account}: secrets need macOS's Keychain"
    ))
}

/// `account`'s value in the JSON file at `path`; a missing file holds no secrets.
#[cfg(debug_assertions)]
fn test_secret(path: &std::path::Path, account: &str) -> Result<Option<String>> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("can't read {}: {error}", path.display())),
    };
    let secrets: serde_json::Value = serde_json::from_str(&text)
        .map_err(|error| format!("{} is not JSON: {error}", path.display()))?;
    Ok(secrets[account].as_str().map(str::to_owned))
}

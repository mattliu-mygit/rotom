//! Calls to Slack's Web API with Matt's browser session: the `xoxc-` token as the `token` form
//! field and the `d` cookie as `Cookie: d=<value>`, posted to `<workspace>/api/<method>`.

use std::fmt;

use serde_json::Value;
use ureq::Agent;

use crate::settings::Settings;
use crate::{http, secrets};

/// Slack's errors that mean the session no longer works, so Matt must copy in a new one.
const SIGNED_OUT: &[&str] = &[
    "invalid_auth",
    "not_authed",
    "token_revoked",
    "token_expired",
    "account_inactive",
];

pub enum Error {
    /// Slack refused the session, with Slack's error, such as `invalid_auth`.
    SignedOut(String),
    /// Any other failure: the network, a rate limit, or another Slack error.
    Failed(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::SignedOut(error) => {
                write!(f, "Slack refused the session in the Keychain ({error})")
            }
            Error::Failed(reason) => f.write_str(reason),
        }
    }
}

impl From<Error> for String {
    fn from(error: Error) -> String {
        error.to_string()
    }
}

/// A signed-in Slack session. It has no Debug, so the token can't reach a log by accident.
pub struct Slack {
    base: String,
    token: String,
    cookie: String,
    agent: Agent,
}

impl Slack {
    /// The session in the Keychain, or None when the token or the cookie is missing.
    pub fn from_keychain(settings: &Settings) -> crate::Result<Option<Slack>> {
        let token = secrets::read(secrets::SLACK_TOKEN)?;
        let cookie = secrets::read(secrets::SLACK_COOKIE)?;
        let (Some(token), Some(cookie)) = (token, cookie) else {
            return Ok(None);
        };
        Ok(Some(Slack {
            base: http::base_url(&settings.workspace_url, "ROTOM_TEST_SLACK_URL"),
            token,
            cookie,
            agent: http::agent(),
        }))
    }

    /// Calls `method` with `params` and returns Slack's answer, whose `ok` is true.
    pub fn call(&self, method: &str, params: &[(&str, &str)]) -> Result<Value, Error> {
        let url = format!("{}/api/{method}", self.base);
        let form = std::iter::once(("token", self.token.as_str())).chain(params.iter().copied());
        let mut response = self
            .agent
            .post(&url)
            .header("Cookie", &format!("d={}", self.cookie))
            .send_form(form)
            .map_err(|error| Error::Failed(format!("Slack's {method} failed: {error}")))?;
        let status = response.status().as_u16();
        if status == 429 {
            let wait = response
                .headers()
                .get("Retry-After")
                .and_then(|value| value.to_str().ok())
                .unwrap_or("a while");
            return Err(Error::Failed(format!(
                "Slack is rate-limiting {method}; it asks to wait {wait} s"
            )));
        }
        let body = response.body_mut().read_to_string().map_err(|error| {
            Error::Failed(format!("can't read Slack's {method} answer: {error}"))
        })?;
        let answer: Value = serde_json::from_str(&body).map_err(|_| {
            Error::Failed(format!(
                "Slack answered {method} with HTTP {status} and no JSON"
            ))
        })?;
        if answer["ok"] == true {
            return Ok(answer);
        }
        let error = answer["error"]
            .as_str()
            .unwrap_or("no error named")
            .to_owned();
        if SIGNED_OUT.contains(&error.as_str()) {
            Err(Error::SignedOut(error))
        } else {
            Err(Error::Failed(format!("Slack refused {method}: {error}")))
        }
    }
}

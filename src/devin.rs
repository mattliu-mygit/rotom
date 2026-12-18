//! The GitHub pull request a Devin session opened, from Devin's v3 API:
//! `GET /v3/organizations/{org}/sessions/devin-<id>` returns `pull_requests: [{pr_url, pr_state}]`.
//! It needs a token that created the session, holds `session.view` on it, or has
//! `ViewOrgSessions`.

use serde_json::Value;
use ureq::Agent;

use crate::settings::Settings;
use crate::{http, secrets};

const API: &str = "https://api.devin.ai";

/// Devin's API with Matt's token. It has no Debug, so the token can't reach a log by accident.
pub struct Devin {
    base: String,
    org: String,
    token: String,
    agent: Agent,
}

impl Devin {
    /// Devin's API, or why Rotom can't ask it: no token in the Keychain or no organization set.
    pub fn from_keychain(settings: &Settings) -> crate::Result<Devin> {
        let token = secrets::read(secrets::DEVIN_TOKEN)?;
        let missing = match (token, settings.devin_org.clone()) {
            (Some(token), Some(org)) => {
                return Ok(Devin {
                    base: http::base_url(API, "ROTOM_TEST_DEVIN_URL"),
                    org,
                    token,
                    agent: http::agent(),
                });
            }
            (None, Some(_)) => "Rotom has no Devin API token",
            (Some(_), None) => "Rotom's Devin organization setting is empty",
            (None, None) => "Rotom has no Devin API token or Devin organization",
        };
        Err(format!(
            "{missing}, so it can't look up the pull requests. Add the token with `{}` and set \
             Devin organization (org-…) in Rotom's settings, then Poll now.",
            secrets::add_command(secrets::DEVIN_TOKEN)
        ))
    }

    /// The URL of the pull request `session` opened, None when it opened none yet, or why Devin
    /// couldn't say. A session that opened several refuses, since Rotom can't tell which one the
    /// link stands for.
    pub fn pr_for(&self, session: &str) -> crate::Result<Option<String>> {
        let url = format!(
            "{}/v3/organizations/{}/sessions/devin-{session}",
            self.base, self.org
        );
        let mut response = self
            .agent
            .get(&url)
            .header("Authorization", &format!("Bearer {}", self.token))
            .call()
            .map_err(|error| format!("Devin's API failed for session {session}: {error}"))?;
        let status = response.status().as_u16();
        match status {
            200 => {}
            401 | 403 => {
                return Err(format!(
                    "Devin refused the token for session {session} (HTTP {status}); it must \
                     belong to {} and be able to view the session",
                    self.org
                ));
            }
            404 => return Err(format!("Devin has no session {session} in {}", self.org)),
            _ => {
                return Err(format!(
                    "Devin answered HTTP {status} for session {session}"
                ));
            }
        }
        let body = response
            .body_mut()
            .read_to_string()
            .map_err(|error| format!("can't read Devin's answer for session {session}: {error}"))?;
        let answer: Value = serde_json::from_str(&body)
            .map_err(|_| format!("Devin's answer for session {session} is not JSON"))?;
        let prs: Vec<&str> = answer["pull_requests"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|pr| pr["pr_url"].as_str())
            .collect();
        match prs[..] {
            [] => Ok(None),
            [pr] => Ok(Some(pr.to_owned())),
            _ => Err(format!(
                "session {session} opened {} pull requests ({}); Rotom can't tell which one the \
                 link stands for",
                prs.len(),
                prs.join(", ")
            )),
        }
    }
}

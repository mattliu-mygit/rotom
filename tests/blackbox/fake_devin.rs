//! A fake of Devin's v3 Get Session API, on 127.0.0.1. Its answers are written from Devin's public
//! API reference (`GET /v3/organizations/{org_id}/sessions/{devin_id}`), not recorded: replace them
//! with recorded, scrubbed answers once the live check runs. Every ID here is made up.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use serde_json::json;

use crate::fake_http::{self, Request};

pub const TOKEN: &str = "devin-fake-api-token";
pub const ORG: &str = "org-example0001";

#[derive(Default)]
struct Sessions {
    prs: BTreeMap<String, Vec<String>>,
    calls: Vec<String>,
}

pub struct FakeDevin {
    pub url: String,
    sessions: Arc<Mutex<Sessions>>,
}

impl FakeDevin {
    pub fn start() -> FakeDevin {
        let sessions = Arc::new(Mutex::new(Sessions::default()));
        let shared = sessions.clone();
        let url = fake_http::serve(Arc::new(move |request: &Request| {
            answer(&mut shared.lock().unwrap(), request)
        }));
        FakeDevin { url, sessions }
    }

    /// Says `session` (without `devin-`) opened `prs`.
    pub fn session(&self, session: &str, prs: &[&str]) {
        self.sessions.lock().unwrap().prs.insert(
            session.to_owned(),
            prs.iter().map(|pr| pr.to_string()).collect(),
        );
    }

    /// The paths of the requests so far.
    pub fn calls(&self) -> Vec<String> {
        self.sessions.lock().unwrap().calls.clone()
    }
}

fn problem(status: u16, title: &str, path: &str) -> (u16, String) {
    let body = json!({"type": "about:blank", "title": title, "status": status, "detail": title, "instance": path});
    (status, body.to_string())
}

fn answer(sessions: &mut Sessions, request: &Request) -> (u16, String) {
    sessions.calls.push(request.path.clone());
    if request.header("authorization") != Some(&format!("Bearer {TOKEN}")) {
        return problem(401, "Unauthorized", &request.path);
    }
    let prefix = format!("/v3/organizations/{ORG}/sessions/devin-");
    let Some(session) = request.path.strip_prefix(&prefix) else {
        return problem(404, "Not Found", &request.path);
    };
    let Some(prs) = sessions.prs.get(session) else {
        return problem(404, "Not Found", &request.path);
    };
    let body = json!({
        "session_id": format!("devin-{session}"),
        "url": format!("https://app.devin.ai/sessions/{session}"),
        "status": "exit",
        "status_detail": "finished",
        "tags": [],
        "org_id": ORG,
        "created_at": 1_700_000_000,
        "updated_at": 1_700_000_600,
        "acus_consumed": 1.5,
        "title": "Example session",
        "is_archived": false,
        "pull_requests": prs
            .iter()
            .map(|pr| json!({"pr_url": pr, "pr_state": "open"}))
            .collect::<Vec<_>>(),
    });
    (200, body.to_string())
}

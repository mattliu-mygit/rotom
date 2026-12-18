//! A fake of the Slack Web API methods Rotom calls, on 127.0.0.1.
//!
//! The answers' shapes are written from Slack's public docs (auth.test, search.messages,
//! conversations.history, conversations.replies, chat.update on docs.slack.dev), not recorded:
//! replace them with recorded, scrubbed answers once the live check against the work workspace
//! runs. Every name, ID, and text here is made up.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::fake_http::{self, Request};

/// The session pair the fake accepts.
pub const TOKEN: &str = "xoxc-0000000000-fake-session-token";
/// A `d` cookie as the browser shows it, URL-encoded.
pub const COOKIE: &str = "xoxd-fake%2Bcookie%3D%3D";
/// The signed-in user, who `from:me` means.
pub const ME: &str = "U0000000001";
pub const OTHER: &str = "U0000000002";

/// A conversation a message is in.
pub struct Place {
    pub id: &'static str,
    pub name: &'static str,
    pub is_im: bool,
}

pub const TEAM: Place = Place {
    id: "C0000000001",
    name: "example-team",
    is_im: false,
};
pub const DM: Place = Place {
    id: "D0000000001",
    name: "U0000000003",
    is_im: true,
};

struct Message {
    channel: &'static str,
    channel_name: &'static str,
    is_im: bool,
    user: &'static str,
    ts: String,
    thread_ts: Option<String>,
    text: String,
}

#[derive(Default)]
struct Workspace {
    messages: Vec<Message>,
    /// Each call's method and form, the token taken out, plus the Cookie header as `cookie`.
    calls: Vec<(String, BTreeMap<String, String>)>,
    refuse: bool,
    next: u32,
}

pub struct FakeSlack {
    pub url: String,
    workspace: Arc<Mutex<Workspace>>,
}

impl FakeSlack {
    pub fn start() -> FakeSlack {
        let workspace = Arc::new(Mutex::new(Workspace::default()));
        let shared = workspace.clone();
        let url = fake_http::serve(Arc::new(move |request: &Request| {
            (
                200,
                answer(&mut shared.lock().unwrap(), request).to_string(),
            )
        }));
        FakeSlack { url, workspace }
    }

    /// Posts `text` as `user` in `place`, `minutes_ago` minutes ago, and returns its `ts`.
    pub fn post_as(
        &self,
        user: &'static str,
        place: &Place,
        minutes_ago: u64,
        text: &str,
    ) -> String {
        self.add(user, place, minutes_ago, None, text)
    }

    /// Posts `text` as Matt in `place`, `minutes_ago` minutes ago, and returns its `ts`.
    pub fn post(&self, place: &Place, minutes_ago: u64, text: &str) -> String {
        self.add(ME, place, minutes_ago, None, text)
    }

    /// Replies as Matt in the thread under `thread_ts`.
    pub fn reply(&self, place: &Place, thread_ts: &str, text: &str) -> String {
        self.add(ME, place, 0, Some(thread_ts.to_owned()), text)
    }

    fn add(
        &self,
        user: &'static str,
        place: &Place,
        minutes_ago: u64,
        thread_ts: Option<String>,
        text: &str,
    ) -> String {
        let mut workspace = self.workspace.lock().unwrap();
        workspace.next += 1;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let ts = format!("{}.{:06}", now - minutes_ago * 60, workspace.next);
        workspace.messages.push(Message {
            channel: place.id,
            channel_name: place.name,
            is_im: place.is_im,
            user,
            ts: ts.clone(),
            thread_ts,
            text: text.to_owned(),
        });
        ts
    }

    /// Changes a message's text, as Matt editing it in Slack.
    pub fn edit(&self, ts: &str, text: &str) {
        let mut workspace = self.workspace.lock().unwrap();
        let message = workspace.messages.iter_mut().find(|m| m.ts == ts).unwrap();
        message.text = text.to_owned();
    }

    pub fn text(&self, ts: &str) -> String {
        let workspace = self.workspace.lock().unwrap();
        workspace
            .messages
            .iter()
            .find(|m| m.ts == ts)
            .unwrap()
            .text
            .clone()
    }

    /// The forms of the calls to `method`, in order.
    pub fn calls(&self, method: &str) -> Vec<BTreeMap<String, String>> {
        let workspace = self.workspace.lock().unwrap();
        workspace
            .calls
            .iter()
            .filter(|(called, _)| called == method)
            .map(|(_, form)| form.clone())
            .collect()
    }

    /// Refuses the session from now on, as Slack does once it expires.
    pub fn expire(&self) {
        self.workspace.lock().unwrap().refuse = true;
    }
}

fn answer(workspace: &mut Workspace, request: &Request) -> Value {
    let Some(method) = request.path.strip_prefix("/api/") else {
        return json!({"ok": false, "error": "unknown_method"});
    };
    let mut form = request.form();
    let token = form.remove("token");
    let cookie = request.header("cookie").map(str::to_owned);
    let mut recorded = form.clone();
    recorded.insert("cookie".into(), cookie.clone().unwrap_or_default());
    workspace.calls.push((method.to_owned(), recorded));
    if request.method != "POST"
        || workspace.refuse
        || token.as_deref() != Some(TOKEN)
        || cookie.as_deref() != Some(&format!("d={COOKIE}"))
    {
        return json!({"ok": false, "error": "invalid_auth"});
    }
    let field = |key: &str| form.get(key).cloned().unwrap_or_default();
    match method {
        "auth.test" => json!({
            "ok": true,
            "url": "https://example-team.slack.com/",
            "team": "Example Team",
            "user": "example.user",
            "team_id": "T0000000001",
            "user_id": ME,
        }),
        "search.messages" => search(workspace, &field("query"), &field("count"), &field("page")),
        "conversations.history" => {
            let (oldest, latest) = (field("oldest"), field("latest"));
            let mut found: Vec<Value> = workspace
                .messages
                .iter()
                .filter(|m| m.channel == field("channel") && m.thread_ts.is_none())
                .filter(|m| in_range(&m.ts, &oldest, &latest))
                .map(history_message)
                .collect();
            found.reverse();
            found.truncate(field("limit").parse().unwrap_or(100));
            json!({"ok": true, "messages": found, "has_more": false, "pin_count": 0})
        }
        "conversations.replies" => {
            let thread = field("ts");
            let (oldest, latest) = (field("oldest"), field("latest"));
            // Slack lists the thread's parent first, then the replies in range.
            let found: Vec<Value> = workspace
                .messages
                .iter()
                .filter(|m| m.channel == field("channel"))
                .filter(|m| {
                    m.ts == thread
                        || (m.thread_ts.as_deref() == Some(thread.as_str())
                            && in_range(&m.ts, &oldest, &latest))
                })
                .map(history_message)
                .collect();
            json!({"ok": true, "messages": found, "has_more": false})
        }
        "chat.update" => {
            let (channel, ts) = (field("channel"), field("ts"));
            let Some(message) = workspace
                .messages
                .iter_mut()
                .find(|m| m.channel == channel && m.ts == ts)
            else {
                return json!({"ok": false, "error": "message_not_found"});
            };
            if message.user != ME {
                return json!({"ok": false, "error": "cant_update_message"});
            }
            message.text = field("text");
            json!({"ok": true, "channel": channel, "ts": ts, "text": message.text})
        }
        _ => json!({"ok": false, "error": "unknown_method"}),
    }
}

fn in_range(ts: &str, oldest: &str, latest: &str) -> bool {
    let at = |text: &str| text.parse::<f64>().ok();
    let ts = at(ts).unwrap();
    at(oldest).is_none_or(|oldest| ts >= oldest) && at(latest).is_none_or(|latest| ts <= latest)
}

fn history_message(message: &Message) -> Value {
    let mut found = json!({
        "type": "message",
        "user": message.user,
        "text": message.text,
        "ts": message.ts,
    });
    if let Some(thread_ts) = &message.thread_ts {
        found["thread_ts"] = thread_ts.clone().into();
    }
    found
}

/// Matt's messages with the query's quoted phrase, newest first, as `from:me "<phrase>"` asks.
fn search(workspace: &Workspace, query: &str, count: &str, page: &str) -> Value {
    let phrase = query.split('"').nth(1).unwrap_or_default();
    let mut matches: Vec<&Message> = workspace
        .messages
        .iter()
        .filter(|m| query.contains("from:me") && m.user == ME && m.text.contains(phrase))
        .collect();
    matches.sort_by(|a, b| b.ts.cmp(&a.ts));
    let count: usize = count.parse().unwrap_or(20);
    let page: usize = page.parse().unwrap_or(1);
    let total = matches.len();
    let pages = total.div_ceil(count).max(1);
    let shown: Vec<Value> = matches
        .iter()
        .skip((page - 1) * count)
        .take(count)
        .map(|m| {
            let mut permalink = format!(
                "https://example-team.slack.com/archives/{}/p{}",
                m.channel,
                m.ts.replace('.', "")
            );
            if let Some(thread_ts) = &m.thread_ts {
                permalink.push_str(&format!("?thread_ts={thread_ts}&cid={}", m.channel));
            }
            json!({
                "iid": format!("iid-{}", m.ts),
                "team": "T0000000001",
                "type": "message",
                "user": m.user,
                "username": "example.user",
                "ts": m.ts,
                "text": m.text,
                "permalink": permalink,
                "channel": {
                    "id": m.channel,
                    "name": m.channel_name,
                    "is_channel": !m.is_im,
                    "is_group": false,
                    "is_im": m.is_im,
                    "is_mpim": false,
                    "is_private": m.is_im,
                    "is_shared": false,
                },
            })
        })
        .collect();
    json!({
        "ok": true,
        "query": query,
        "messages": {
            "total": total,
            "pagination": {
                "total_count": total,
                "page": page,
                "per_page": count,
                "page_count": pages,
                "first": (page - 1) * count + 1,
                "last": ((page - 1) * count + shown.len()),
            },
            "paging": {"count": count, "total": total, "page": page, "pages": pages},
            "matches": shown,
        },
    })
}

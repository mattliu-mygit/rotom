//! A fake of the Slack Web API methods Rotom calls, on 127.0.0.1.
//!
//! The answers' shapes are written from Slack's public docs (auth.test, search.messages,
//! conversations.history, conversations.replies, conversations.info, users.info, chat.update,
//! chat.postMessage on docs.slack.dev), not recorded. `activity.feed` and `subscriptions.thread.getView` are internal
//! methods of Slack's web client with no docs; their shapes come from open-source clients that call
//! them: gammons/slk PR #109 and its sanitized `activity_feed.json`, gammons/slk's
//! `ListThreadSubscriptions` and its tests, brady-zip's slack-bridge, and karbassi/slack-mcp issue
//! #60. Replace all of them with recorded, scrubbed answers once the live check against the work
//! workspace runs. Every name, ID, and text here is made up.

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
pub const THIRD: &str = "U0000000003";

/// The name `users.info` gives each user: a display name for Matt and the third user, only a full
/// name for the other, as when someone never set a display name.
fn person(user: &str) -> Value {
    let (display, real) = match user {
        ME => ("example.user", "Example User"),
        OTHER => ("", "Example Other"),
        THIRD => ("example.third", "Example Third"),
        _ => return Value::Null,
    };
    json!({
        "id": user,
        "name": real.to_lowercase().replace(' ', "."),
        "real_name": real,
        "profile": {"display_name": display, "real_name": real},
    })
}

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

/// A thread Matt follows, for the Threads view.
struct Followed {
    channel: &'static str,
    thread_ts: String,
    last_read: String,
}

#[derive(Default)]
struct Workspace {
    messages: Vec<Message>,
    /// The Activity view's items, as `activity.feed` answers them.
    activity: Vec<Value>,
    followed: Vec<Followed>,
    /// Each call's method and form, the token taken out, plus the Cookie header as `cookie`.
    calls: Vec<(String, BTreeMap<String, String>)>,
    refuse: bool,
    /// Methods that answer with an error, such as `activity.feed` with `unknown_method`.
    failing: BTreeMap<String, String>,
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

    /// Replies as `user` in the thread under `thread_ts`, `minutes_ago` minutes ago.
    pub fn reply_at(
        &self,
        user: &'static str,
        place: &Place,
        thread_ts: &str,
        minutes_ago: u64,
        text: &str,
    ) -> String {
        self.add(user, place, minutes_ago, Some(thread_ts.to_owned()), text)
    }

    /// Replies as `user` in the thread under `thread_ts`.
    pub fn reply_as(
        &self,
        user: &'static str,
        place: &Place,
        thread_ts: &str,
        text: &str,
    ) -> String {
        self.add(user, place, 0, Some(thread_ts.to_owned()), text)
    }

    /// Adds an unread Activity item of `kind` for the message `ts`, in the shape gammons/slk's
    /// fixture shows: a mention kind (`at_user`, `at_channel`, `keyword`, …) points at the message,
    /// `thread_v2` at a reply's thread, `dm` at a DM's newest message.
    pub fn ping(&self, kind: &str, ts: &str) {
        let mut workspace = self.workspace.lock().unwrap();
        let message = workspace.messages.iter().find(|m| m.ts == ts).unwrap();
        let channel = message.channel;
        let (key, item) = match kind {
            "thread_v2" => {
                let thread_ts = message.thread_ts.clone().expect("a reply");
                (
                    format!("thread_v2-{channel}-{thread_ts}"),
                    json!({"type": kind, "bundle_info": {"payload": {"thread_entry": {
                        "channel_id": channel,
                        "latest_ts": ts,
                        "thread_ts": thread_ts,
                        "unread_msg_count": 1,
                    }}}}),
                )
            }
            "dm" => (
                format!("dm-{channel}"),
                json!({"type": kind, "bundle_info": {"payload": {"dm_entry": {
                    "latest_message": {"ts": ts, "channel": channel},
                }}}}),
            ),
            _ => {
                let mut pointer = json!({
                    "ts": ts,
                    "channel": channel,
                    "is_broadcast": false,
                    "author_user_id": message.user,
                });
                if let Some(thread_ts) = &message.thread_ts {
                    pointer["thread_ts"] = thread_ts.clone().into();
                }
                (
                    format!("{kind}-{channel}-{ts}"),
                    json!({"type": kind, "message": pointer}),
                )
            }
        };
        workspace.activity.push(json!({
            "is_unread": true,
            "feed_ts": ts,
            "key": key,
            "item": item,
            "is_archived": false,
            "is_bot": false,
            "version": "0000",
        }));
    }

    /// Adds an unread Activity item for `user` reacting with `emoji` to Matt's message `ts`.
    pub fn react(&self, ts: &str, user: &'static str, emoji: &str) {
        let mut workspace = self.workspace.lock().unwrap();
        let channel = workspace
            .messages
            .iter()
            .find(|m| m.ts == ts)
            .unwrap()
            .channel;
        workspace.activity.push(json!({
            "is_unread": true,
            "feed_ts": ts,
            "key": format!("message_reaction-{channel}-{ts}"),
            "item": {
                "type": "message_reaction",
                "message": {"ts": ts, "channel": channel},
                "reaction": {"user": user, "name": emoji},
            },
            "is_archived": false,
            "version": "0000",
        }));
    }

    /// Adds `item` to the Activity view as it is, such as a kind Rotom doesn't read.
    pub fn activity_item(&self, item: Value) {
        self.workspace.lock().unwrap().activity.push(item);
    }

    /// Follows the thread under `thread_ts`, with its replies unread, or read up to the newest.
    pub fn follow(&self, place: &Place, thread_ts: &str, read: bool) {
        let mut workspace = self.workspace.lock().unwrap();
        let last_read = if read {
            latest_reply(&workspace, thread_ts)
        } else {
            thread_ts.to_owned()
        };
        workspace.followed.push(Followed {
            channel: place.id,
            thread_ts: thread_ts.to_owned(),
            last_read,
        });
    }

    /// Takes the Activity items whose `feed_ts` is `ts` out of the view, as Slack does once Matt
    /// reads that message there.
    pub fn read(&self, ts: &str) {
        let mut workspace = self.workspace.lock().unwrap();
        workspace.activity.retain(|item| item["feed_ts"] != ts);
    }

    /// Marks the followed thread under `thread_ts` read up to its newest reply, as Matt opening it
    /// in Slack does.
    pub fn read_thread(&self, thread_ts: &str) {
        let mut workspace = self.workspace.lock().unwrap();
        let latest = latest_reply(&workspace, thread_ts);
        for followed in &mut workspace.followed {
            if followed.thread_ts == thread_ts {
                followed.last_read.clone_from(&latest);
            }
        }
    }

    /// Answers `method` with Slack's error `error` from now on, such as `unknown_method`; None
    /// answers it again.
    pub fn fail(&self, method: &str, error: Option<&str>) {
        let mut workspace = self.workspace.lock().unwrap();
        match error {
            Some(error) => workspace.failing.insert(method.into(), error.into()),
            None => workspace.failing.remove(method),
        };
    }

    /// Every method called, in order, with repeats.
    pub fn methods(&self) -> Vec<String> {
        let workspace = self.workspace.lock().unwrap();
        workspace
            .calls
            .iter()
            .map(|(method, _)| method.clone())
            .collect()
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

    /// The `ts` and text of each message in `place`'s thread under `thread_ts`, or at its top
    /// level when None, oldest first.
    pub fn messages_in(&self, place: &Place, thread_ts: Option<&str>) -> Vec<(String, String)> {
        let workspace = self.workspace.lock().unwrap();
        workspace
            .messages
            .iter()
            .filter(|m| m.channel == place.id && m.thread_ts.as_deref() == thread_ts)
            .map(|m| (m.ts.clone(), m.text.clone()))
            .collect()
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
    if let Some(error) = workspace.failing.get(method) {
        return json!({"ok": false, "error": error});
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
            // Slack lists the thread oldest first, `limit` at a time, with its parent first on
            // each page; the cursor here is how many replies came before the page.
            let in_thread = |m: &&Message| m.channel == field("channel");
            let parent: Vec<Value> = workspace
                .messages
                .iter()
                .filter(in_thread)
                .filter(|m| m.ts == thread)
                .map(history_message)
                .collect();
            let mut replies: Vec<&Message> = workspace
                .messages
                .iter()
                .filter(in_thread)
                .filter(|m| {
                    m.ts != thread
                        && m.thread_ts.as_deref() == Some(thread.as_str())
                        && in_range(&m.ts, &oldest, &latest)
                })
                .collect();
            replies.sort_by(|a, b| {
                a.ts.parse::<f64>()
                    .unwrap()
                    .total_cmp(&b.ts.parse().unwrap())
            });
            let from: usize = field("cursor").parse().unwrap_or(0);
            let limit: usize = field("limit").parse().unwrap_or(1000);
            let to = (from + limit).min(replies.len());
            let page = replies[from.min(to)..to].iter().map(|m| history_message(m));
            let next = if to < replies.len() {
                to.to_string()
            } else {
                String::new()
            };
            json!({
                "ok": true,
                "messages": parent.into_iter().chain(page).collect::<Vec<_>>(),
                "has_more": !next.is_empty(),
                "response_metadata": {"next_cursor": next},
            })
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
        "chat.postMessage" => {
            let channel = field("channel");
            let Some(place) = workspace.messages.iter().find(|m| m.channel == channel) else {
                return json!({"ok": false, "error": "channel_not_found"});
            };
            let (channel, channel_name, is_im) = (place.channel, place.channel_name, place.is_im);
            workspace.next += 1;
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_secs();
            let ts = format!("{now}.{:06}", workspace.next);
            let thread_ts = form.get("thread_ts").cloned();
            workspace.messages.push(Message {
                channel,
                channel_name,
                is_im,
                user: ME,
                ts: ts.clone(),
                thread_ts,
                text: field("text"),
            });
            json!({"ok": true, "channel": channel, "ts": ts, "message": {"text": field("text"), "user": ME, "ts": ts}})
        }
        "conversations.info" => {
            let channel = field("channel");
            let Some(message) = workspace.messages.iter().find(|m| m.channel == channel) else {
                return json!({"ok": false, "error": "channel_not_found"});
            };
            let mut found = json!({
                "id": channel,
                "is_channel": !message.is_im,
                "is_group": false,
                "is_im": message.is_im,
                "is_mpim": false,
                "is_private": message.is_im,
            });
            if message.is_im {
                found["user"] = message.channel_name.into();
            } else {
                found["name"] = message.channel_name.into();
            }
            json!({"ok": true, "channel": found})
        }
        "users.info" => match person(&field("user")) {
            Value::Null => json!({"ok": false, "error": "user_not_found"}),
            user => json!({"ok": true, "user": user}),
        },
        "activity.feed" => activity(workspace, &field("limit"), &field("cursor")),
        "subscriptions.thread.getView" => threads(workspace, &field("limit"), &field("current_ts")),
        _ => json!({"ok": false, "error": "unknown_method"}),
    }
}

/// The newest reply in the thread under `thread_ts`, or `thread_ts` when it has none.
fn latest_reply(workspace: &Workspace, thread_ts: &str) -> String {
    workspace
        .messages
        .iter()
        .filter(|m| m.thread_ts.as_deref() == Some(thread_ts))
        .map(|m| m.ts.clone())
        .max()
        .unwrap_or_else(|| thread_ts.to_owned())
}

/// One page of the Activity view, newest first; the cursor is an offset, opaque to Rotom.
fn activity(workspace: &Workspace, limit: &str, cursor: &str) -> Value {
    let mut items = workspace.activity.clone();
    items.sort_by(|a, b| b["feed_ts"].as_str().cmp(&a["feed_ts"].as_str()));
    let limit: usize = limit.parse().unwrap_or(20);
    let from: usize = cursor
        .strip_prefix("offset-")
        .and_then(|offset| offset.parse().ok())
        .unwrap_or(0);
    let page: Vec<Value> = items.iter().skip(from).take(limit).cloned().collect();
    let next = if from + limit < items.len() {
        format!("offset-{}", from + limit)
    } else {
        String::new()
    };
    json!({"ok": true, "items": page, "response_metadata": {"next_cursor": next}})
}

/// One page of the Threads view: the followed threads, newest reply first, older than
/// `current_ts` when it is set. `max_ts` on the first page is a time in the future, as Slack's is,
/// so a client that pages by it would loop.
fn threads(workspace: &Workspace, limit: &str, current_ts: &str) -> Value {
    let mut threads: Vec<(String, Value)> = workspace
        .followed
        .iter()
        .map(|followed| {
            let parent = workspace
                .messages
                .iter()
                .find(|m| m.ts == followed.thread_ts)
                .unwrap();
            let latest = latest_reply(workspace, &followed.thread_ts);
            let root = json!({
                "type": "message",
                "channel": followed.channel,
                "user": parent.user,
                "text": parent.text,
                "ts": parent.ts,
                "thread_ts": parent.ts,
                "reply_count": workspace.messages.iter()
                    .filter(|m| m.thread_ts.as_deref() == Some(parent.ts.as_str())).count(),
                "latest_reply": latest,
                "last_read": followed.last_read,
                "subscribed": true,
            });
            (
                latest,
                json!({"root_msg": root, "unread_replies": [], "latest_replies": []}),
            )
        })
        .filter(|(latest, _)| current_ts.is_empty() || latest.as_str() < current_ts)
        .collect();
    threads.sort_by(|a, b| b.0.cmp(&a.0));
    let limit: usize = limit.parse().unwrap_or(10);
    let has_more = threads.len() > limit;
    let page: Vec<Value> = threads
        .into_iter()
        .take(limit)
        .map(|(_, thread)| thread)
        .collect();
    let max_ts = if current_ts.is_empty() {
        "9999999999.000000"
    } else {
        current_ts
    };
    json!({
        "ok": true,
        "threads": page,
        "total_unread_replies": 0,
        "new_threads_count": 0,
        "has_more": has_more,
        "max_ts": max_ts,
    })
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

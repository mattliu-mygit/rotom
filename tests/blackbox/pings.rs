//! The pings digest against the fake Slack: a poll turns the Activity view's unread items and the
//! followed threads with unread replies into rows in Pings, a ping Slack lists again is skipped, a
//! thread or DM moves to its newest unread message, a ping read in Slack moves to Done, Done and
//! Skip change only Rotom's files, and Open hands the message's link to macOS's `open`.

use std::fs;
use std::os::unix::fs::PermissionsExt;

use eevee_os::spawn::Spawn;
use serde_json::{Value, json};

use crate::common::*;
use crate::fake_devin::{self, FakeDevin};
use crate::fake_slack::{self, DM, FakeSlack, ME, OTHER, TEAM, THIRD};

const WORKSPACE: &str = "https://example-team.slack.com";

struct World {
    rotom: Rotom,
    slack: FakeSlack,
    devin: FakeDevin,
}

/// A Rotom signed in to the fake Slack on the workspace `WORKSPACE`, with a Devin token.
fn world() -> World {
    let slack = FakeSlack::start();
    let devin = FakeDevin::start();
    let rotom = Rotom::new().with_apis(&slack.url, &devin.url);
    rotom.secrets(json!({
        "slack-token": fake_slack::TOKEN,
        "slack-cookie": fake_slack::COOKIE,
        "devin-token": fake_devin::TOKEN,
    }));
    rotom.ok(&[
        "save-settings",
        &json!({"devin_org": fake_devin::ORG, "workspace_url": WORKSPACE}).to_string(),
    ]);
    World {
        rotom,
        slack,
        devin,
    }
}

fn rows(rotom: &Rotom) -> Vec<Value> {
    rotom.checked_status()["items"].as_array().unwrap().clone()
}

fn row(rotom: &Rotom, id: &str) -> Value {
    rows(rotom)
        .into_iter()
        .find(|row| row["id"] == id)
        .unwrap_or_else(|| panic!("no row {id}: {:#?}", rows(rotom)))
}

fn id(prefix: &str, channel: &str, ts: &str) -> String {
    format!("{prefix}-{channel}-{}", ts.replace('.', "-"))
}

/// The ID of the DM `DM`'s row.
fn dm_id() -> String {
    format!("dm-{}", DM.id)
}

/// Task `id`'s file.
fn task(rotom: &Rotom, id: &str) -> Value {
    let file = rotom.state.join(format!("tasks/{id}.json"));
    serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap()
}

/// The log's lines whose action is `action`.
fn logged(rotom: &Rotom, action: &str) -> Vec<Value> {
    let log = fs::read_to_string(rotom.state.join("log.jsonl")).unwrap_or_default();
    log.lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|entry| entry["action"] == action)
        .collect()
}

/// Asserts `title` starts with `start` and ends with a time in parentheses.
fn assert_title(row: &Value, start: &str) {
    let title = row["title"].as_str().unwrap();
    assert!(title.starts_with(&format!("{start} (")), "{title}");
    assert!(
        title.ends_with(" AM)") || title.ends_with(" PM)"),
        "{title}"
    );
}

#[test]
fn a_poll_lists_each_kind_of_ping_in_pings() {
    let World { rotom, slack, .. } = world();
    let mention = slack.post_as(OTHER, &TEAM, 9, "<@U0000000001> can you look?");
    slack.ping("at_user", &mention);
    let broadcast = slack.post_as(THIRD, &TEAM, 8, "<!channel> deploy at 3");
    slack.ping("at_channel", &broadcast);
    let parent = slack.post(&TEAM, 7, "my question");
    let reply = slack.reply_as(OTHER, &TEAM, &parent, "an answer");
    slack.ping("thread_v2", &reply);
    // The same thread in the Threads view gives no second ping.
    slack.follow(&TEAM, &parent, false);
    let dm = slack.post_as(OTHER, &DM, 6, "lunch?");
    slack.ping("dm", &dm);
    let mine = slack.post(&TEAM, 5, "shipped");
    slack.react(&mine, THIRD, "tada");
    // A thread only the Threads view lists, and one with no unread replies.
    let followed = slack.post_as(THIRD, &TEAM, 4, "a followed thread");
    slack.reply_as(THIRD, &TEAM, &followed, "a newer reply");
    slack.follow(&TEAM, &followed, false);
    let read = slack.post_as(OTHER, &TEAM, 3, "a read thread");
    slack.reply_as(OTHER, &TEAM, &read, "read already");
    slack.follow(&TEAM, &read, true);
    // Kinds Rotom doesn't read, and an item missing its message.
    slack.activity_item(json!({
        "is_unread": true, "feed_ts": "1700000000.000000", "key": "saved_reminder.1.1.0",
        "item": {"type": "saved_reminder", "saved_reminder_payload": {"item_type": "reminder"}},
    }));
    slack.activity_item(json!({
        "is_unread": true, "feed_ts": "1700000001.000000", "key": "at_user-broken",
        "item": {"type": "at_user", "message": false},
    }));

    let poll = rotom.poll_once();
    assert_eq!(poll["added"], 6, "{poll} {}", rotom.log());
    assert!(poll.get("error").is_none(), "{poll}");
    let feed = &slack.calls("activity.feed")[0];
    assert_eq!(feed["unread_only"], "true");
    assert_eq!(feed["mode"], "chrono_v1");
    assert!(
        feed["types"].split(',').any(|kind| kind == "thread_v2"),
        "{feed:?}"
    );
    let view = &slack.calls("subscriptions.thread.getView")[0];
    assert_eq!(view["limit"], "10");

    let all = rows(&rotom);
    assert_eq!(all.len(), 6, "{all:#?}");
    for row in &all {
        assert_eq!(row["group"], "pings", "{row}");
        assert_eq!(row["dot"], "idle", "{row}");
        // Reply on each but the reaction, which has nothing to reply to.
        let actions = if row["title"].as_str().unwrap().contains(" reacted :") {
            json!(["open", "done", "skip"])
        } else {
            json!(["open", "reply", "done", "skip"])
        };
        assert_eq!(row["actions"], actions, "{row}");
    }
    // Newest first.
    let ids: Vec<&str> = all.iter().map(|row| row["id"].as_str().unwrap()).collect();
    assert_eq!(
        ids,
        [
            id("thread", TEAM.id, &followed).as_str(),
            &id("thread", TEAM.id, &parent),
            &id("ping", TEAM.id, &mine),
            &dm_id(),
            &id("ping", TEAM.id, &broadcast),
            &id("ping", TEAM.id, &mention),
        ]
    );

    let mention_row = row(&rotom, &id("ping", TEAM.id, &mention));
    assert_title(&mention_row, "Example Other mentioned you in #example-team");
    assert_eq!(mention_row["detail"], "<@U0000000001> can you look?");
    assert_title(
        &row(&rotom, &id("ping", TEAM.id, &broadcast)),
        "example.third mentioned a group you're in, in #example-team",
    );
    let thread_row = row(&rotom, &id("thread", TEAM.id, &parent));
    assert_title(
        &thread_row,
        "Example Other replied in a thread you follow in #example-team",
    );
    assert_eq!(thread_row["detail"], "an answer");
    assert_title(&row(&rotom, &dm_id()), "Example Other messaged you in a DM");
    let reaction = row(&rotom, &id("ping", TEAM.id, &mine));
    assert_title(
        &reaction,
        "example.third reacted :tada: to your message in #example-team",
    );
    assert_eq!(reaction["detail"], "shipped");
    let followed_row = row(&rotom, &id("thread", TEAM.id, &followed));
    assert_title(
        &followed_row,
        "example.third replied in a thread you follow in #example-team",
    );
    assert_eq!(followed_row["detail"], "a newer reply");

    // The task files hold the links Open uses.
    let task: Value = serde_json::from_str(
        &fs::read_to_string(
            rotom
                .state
                .join(format!("tasks/{}.json", id("thread", TEAM.id, &parent))),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(task["kind"], "ping");
    assert_eq!(task["state"], "open");
    assert_eq!(task["reason"], "thread");
    assert_eq!(
        task["permalink"],
        format!(
            "{WORKSPACE}/archives/{}/p{}?thread_ts={parent}&cid={}",
            TEAM.id,
            reply.replace('.', ""),
            TEAM.id
        )
        .as_str()
    );
    // Names are asked once per poll, however many pings name them.
    let methods = slack.methods();
    let asked = |method: &str| methods.iter().filter(|m| *m == method).count();
    assert_eq!(asked("users.info"), 2, "{methods:?}");
    assert_eq!(asked("conversations.info"), 2, "{methods:?}");
}

#[test]
fn the_settings_and_a_pings_task_are_matts_alone_under_a_umask_of_022() {
    let slack = FakeSlack::start();
    let devin = FakeDevin::start();
    let rotom = Rotom::new().with_apis(&slack.url, &devin.url);
    rotom.secrets(json!({
        "slack-token": fake_slack::TOKEN,
        "slack-cookie": fake_slack::COOKIE,
        "devin-token": fake_devin::TOKEN,
    }));
    let changes = json!({"devin_org": fake_devin::ORG, "workspace_url": WORKSPACE}).to_string();
    let saved = with_umask_022(rotom.command(&["save-settings", &changes]))
        .output_locked()
        .unwrap();
    assert!(saved.status.success(), "{saved:?}");
    let ping = slack.post_as(OTHER, &TEAM, 1, "<@U0000000001> a private question");
    slack.ping("at_user", &ping);

    let _running = rotom.start_command(with_umask_022(rotom.command(&["run"])));
    wait_for("a poll", || rotom.last_poll().is_some());
    assert_eq!(rotom.last_poll().unwrap()["added"], 1, "{}", rotom.log());
    let mode = |path: &str| {
        fs::metadata(rotom.state.join(path))
            .unwrap()
            .permissions()
            .mode()
            & 0o777
    };
    assert_eq!(mode("settings.toml"), 0o600);
    assert_eq!(
        mode(&format!("tasks/{}.json", id("ping", TEAM.id, &ping))),
        0o600
    );
}

#[test]
fn a_ping_listed_again_is_skipped_and_done_and_skip_stay_after_the_next_poll() {
    let World { rotom, slack, .. } = world();
    let first = slack.post_as(OTHER, &TEAM, 3, "<@U0000000001> one");
    slack.ping("at_user", &first);
    let second = slack.post_as(OTHER, &TEAM, 2, "<@U0000000001> two");
    slack.ping("at_user", &second);
    let third = slack.post_as(OTHER, &TEAM, 1, "<@U0000000001> three");
    slack.ping("at_user", &third);
    assert_eq!(rotom.poll_once()["added"], 3);
    let reads = slack.calls("conversations.history").len();

    let (first, second) = (id("ping", TEAM.id, &first), id("ping", TEAM.id, &second));
    assert_eq!(
        rotom.ok(&["done", "--item", &first]),
        "Done; Slack is unchanged.\n"
    );
    assert_eq!(
        rotom.ok(&["skip", "--item", &second]),
        "Skipped; Slack is unchanged.\n"
    );
    let done = row(&rotom, &first);
    assert_eq!(done["group"], "done");
    assert_eq!(done["dot"], "success");
    assert_eq!(done["actions"], json!(["open"]));
    let skipped = row(&rotom, &second);
    assert_eq!(skipped["group"], "done");
    assert_eq!(skipped["dot"], "idle");

    // Slack still lists all three as unread; none comes back, and nothing new is read.
    let poll = rotom.poll_once();
    assert_eq!(poll["added"], 0, "{poll}");
    assert_eq!(slack.calls("conversations.history").len(), reads);
    assert_eq!(row(&rotom, &first)["group"], "done");
    assert_eq!(row(&rotom, &second)["group"], "done");
    assert_eq!(row(&rotom, &id("ping", TEAM.id, &third))["group"], "pings");
    // The open ping comes first, then the done ones.
    assert_eq!(rows(&rotom)[0]["id"], id("ping", TEAM.id, &third).as_str());

    // Rotom never marks anything read in Slack.
    for method in slack.methods() {
        assert!(
            !method.contains("mark") && !method.starts_with("chat."),
            "{method}"
        );
    }
    // Done twice, or Done on a link swap, is refused.
    let again = rotom.run(&["done", "--item", &first]);
    assert!(!again.status.success());
    assert!(String::from_utf8_lossy(&again.stderr).contains("already done"));
    let log = fs::read_to_string(rotom.state.join("log.jsonl")).unwrap();
    let entries: Vec<Value> = log
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let done: Vec<&Value> = entries
        .iter()
        .filter(|entry| entry["action"] == "done")
        .collect();
    assert_eq!(done.len(), 1, "{log}");
    assert_eq!(done[0]["task"], first.as_str());
    assert_eq!(done[0]["ok"], true);
}

#[test]
fn done_refuses_a_link_swap() {
    let World {
        rotom,
        slack,
        devin,
    } = world();
    devin.session("aaa111", &["https://github.com/example-org/widgets/pull/7"]);
    let ts = slack.post(&TEAM, 1, "<https://app.devin.ai/sessions/aaa111>");
    assert_eq!(rotom.poll_once()["added"], 1);
    let swap = id("swap", TEAM.id, &ts);
    let out = rotom.run(&["done", "--item", &swap]);
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("is a link swap"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(row(&rotom, &swap)["group"], "ready");
}

#[test]
fn open_hands_the_link_to_open_and_refuses_one_off_the_workspace() {
    let World { rotom, slack, .. } = world();
    let parent = slack.post(&TEAM, 2, "my question");
    let reply = slack.reply_as(OTHER, &TEAM, &parent, "<@U0000000001> see here");
    slack.ping("at_user", &reply);
    assert_eq!(rotom.poll_once()["added"], 1);
    let ping = id("ping", TEAM.id, &reply);

    // The stand-in `open` on PATH records its arguments.
    let opened = rotom.root.join("opened");
    let open = |id: &str| rotom.run(&["open", "--item", id]);

    let out = open(&ping);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let link = format!(
        "{WORKSPACE}/archives/{}/p{}?thread_ts={parent}&cid={}",
        TEAM.id,
        reply.replace('.', ""),
        TEAM.id
    );
    assert_eq!(fs::read_to_string(&opened).unwrap(), format!("{link}\n"));
    assert_eq!(row(&rotom, &ping)["group"], "pings");

    // A task whose link leaves the workspace is refused, and `open` never runs.
    fs::remove_file(&opened).unwrap();
    let file = rotom.state.join(format!("tasks/{ping}.json"));
    let mut task: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    task["permalink"] = "https://example-team.slack.com.evil.example/archives/C1/p1".into();
    fs::write(&file, task.to_string()).unwrap();
    let out = open(&ping);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("Rotom opens only links to messages on https://example-team.slack.com"),
        "{stderr}"
    );
    assert!(!opened.exists());

    // On Linux there is no app to hand a link to: Open refuses, naming the link.
    task["permalink"] = link.as_str().into();
    fs::write(&file, task.to_string()).unwrap();
    let out = rotom
        .command(&["open", "--item", &ping])
        .env("ROTOM_TEST_PLATFORM", "linux")
        .output_locked()
        .unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(&format!(
            "Open hands the message to macOS's open command, and Rotom runs on Linux here; the \
             message is at {link}"
        )),
        "{stderr}"
    );
    assert!(!opened.exists());
}

#[test]
fn sixty_pings_give_fifty_rows_and_truncated() {
    let World { rotom, slack, .. } = world();
    for minute in 0..60 {
        let ts = slack.post_as(OTHER, &TEAM, 60 - minute, &format!("<@{ME}> ping {minute}"));
        slack.ping("at_user", &ts);
    }
    // At most 50 new pings per poll; the rest come at the next.
    assert_eq!(rotom.poll_once()["added"], 50);
    assert_eq!(rotom.poll_once()["added"], 10);
    let status = rotom.checked_status();
    assert_eq!(status["items"].as_array().unwrap().len(), 50);
    assert_eq!(status["truncated"], true);
    let files = fs::read_dir(rotom.state.join("tasks")).unwrap().count();
    assert_eq!(files, 60);
}

#[test]
fn a_view_slack_refuses_shows_a_blocker_and_keeps_the_link_swap_and_the_other_view() {
    let World {
        rotom,
        slack,
        devin,
    } = world();
    slack.fail("activity.feed", Some("unknown_method"));
    devin.session("aaa111", &["https://github.com/example-org/widgets/pull/7"]);
    let swap = slack.post(&TEAM, 2, "<https://app.devin.ai/sessions/aaa111>");
    let parent = slack.post(&TEAM, 3, "my question");
    slack.reply_as(OTHER, &TEAM, &parent, "an answer");
    slack.follow(&TEAM, &parent, false);

    let poll = rotom.poll_once();
    assert_eq!(poll["added"], 2, "{poll} {}", rotom.log());
    let error = poll["error"].as_str().unwrap();
    assert!(
        error.contains("the Activity view: Slack refused activity.feed: unknown_method"),
        "{error}"
    );
    assert_eq!(row(&rotom, &id("swap", TEAM.id, &swap))["group"], "ready");
    assert_eq!(
        row(&rotom, &id("thread", TEAM.id, &parent))["group"],
        "pings"
    );
    assert!(rotom.state.join("slack-cursor").exists());
    let status = rotom.checked_status();
    let blocker = &status["blockers"][0];
    assert_eq!(blocker["id"], "slack-pings");
    assert_eq!(blocker["dot"], "error");
    assert_eq!(
        blocker["title"],
        "Rotom can't read your Slack pings: the Activity view: Slack refused activity.feed: \
         unknown_method"
    );

    // Once Slack answers again, the blocker goes.
    slack.fail("activity.feed", None);
    let poll = rotom.poll_once();
    assert!(poll.get("error").is_none(), "{poll}");
    assert_eq!(rotom.checked_status()["blockers"], json!([]));
}

#[test]
fn a_ping_read_in_slack_moves_to_done_at_the_next_poll() {
    let World { rotom, slack, .. } = world();
    let mention = slack.post_as(OTHER, &TEAM, 3, "<@U0000000001> can you look?");
    slack.ping("at_user", &mention);
    let dm = slack.post_as(OTHER, &DM, 2, "lunch?");
    slack.ping("dm", &dm);
    let parent = slack.post(&TEAM, 1, "my question");
    let reply = slack.reply_as(OTHER, &TEAM, &parent, "an answer");
    slack.ping("thread_v2", &reply);
    slack.follow(&TEAM, &parent, false);
    assert_eq!(rotom.poll_once()["added"], 3);
    let (mention_id, thread) = (
        id("ping", TEAM.id, &mention),
        id("thread", TEAM.id, &parent),
    );

    // Matt reads the mention in Slack, and the thread's Activity item goes, but the Threads view
    // still lists the thread as unread.
    slack.read(&mention);
    slack.read(&reply);
    let poll = rotom.poll_once();
    assert!(poll.get("error").is_none(), "{poll}");
    let done = row(&rotom, &mention_id);
    assert_eq!(done["group"], "done");
    assert_eq!(done["dot"], "success");
    let file = task(&rotom, &mention_id);
    assert_eq!(file["state"], "done");
    assert_eq!(file["closed"], "read_in_slack");
    assert_eq!(row(&rotom, &thread)["group"], "pings");
    assert_eq!(row(&rotom, &dm_id())["group"], "pings");
    let closed = logged(&rotom, "read_in_slack");
    assert_eq!(closed.len(), 1, "{closed:?}");
    assert_eq!(closed[0]["task"], mention_id.as_str());
    assert_eq!(closed[0]["ok"], true);

    // Once the Threads view has it read too, the thread goes.
    slack.read_thread(&parent);
    rotom.poll_once();
    assert_eq!(row(&rotom, &thread)["group"], "done");
    assert_eq!(task(&rotom, &thread)["closed"], "read_in_slack");
    assert_eq!(logged(&rotom, "read_in_slack").len(), 2);
    // Rotom never marks anything read in Slack.
    for method in slack.methods() {
        assert!(
            !method.contains("mark") && !method.starts_with("chat."),
            "{method}"
        );
    }
}

#[test]
fn a_ping_stays_open_while_a_view_that_could_list_it_fails() {
    let World { rotom, slack, .. } = world();
    let mention = slack.post_as(OTHER, &TEAM, 2, "<@U0000000001> can you look?");
    slack.ping("at_user", &mention);
    let parent = slack.post(&TEAM, 1, "my question");
    slack.reply_as(OTHER, &TEAM, &parent, "an answer");
    slack.follow(&TEAM, &parent, false);
    assert_eq!(rotom.poll_once()["added"], 2);
    let (mention_id, thread) = (
        id("ping", TEAM.id, &mention),
        id("thread", TEAM.id, &parent),
    );
    slack.read(&mention);
    slack.read_thread(&parent);

    // Without the Activity view, the mention can't be ruled out; the Threads view showing the
    // thread read is enough for the thread.
    slack.fail("activity.feed", Some("ratelimited"));
    assert!(rotom.poll_once()["error"].is_string());
    assert_eq!(row(&rotom, &mention_id)["group"], "pings");
    assert_eq!(row(&rotom, &thread)["group"], "done");

    // Without the Threads view, the mention can: the Threads view never lists it.
    slack.fail("activity.feed", None);
    slack.fail("subscriptions.thread.getView", Some("ratelimited"));
    assert!(rotom.poll_once()["error"].is_string());
    assert_eq!(row(&rotom, &mention_id)["group"], "done");
}

#[test]
fn a_ping_stays_open_while_a_view_that_could_list_it_runs_past_its_page_limit() {
    let World { rotom, slack, .. } = world();
    let mention = slack.post_as(OTHER, &TEAM, 2, "<@U0000000001> can you look?");
    slack.ping("at_user", &mention);
    let parent = slack.post(&TEAM, 1, "my question");
    slack.reply_as(OTHER, &TEAM, &parent, "an answer");
    slack.follow(&TEAM, &parent, false);
    // A thread whose newest reply is older than the 50 threads below.
    let deep = slack.post(&TEAM, 400, "an older question");
    slack.reply_at(OTHER, &TEAM, &deep, 300, "an older answer");
    slack.follow(&TEAM, &deep, false);
    assert_eq!(rotom.poll_once()["added"], 3);
    let (mention_id, thread, deep_id) = (
        id("ping", TEAM.id, &mention),
        id("thread", TEAM.id, &parent),
        id("thread", TEAM.id, &deep),
    );
    slack.read(&mention);
    slack.read_thread(&parent);

    // 201 Activity items Rotom doesn't read: more than its 4 pages of 50.
    let junk = "1600000000.000000";
    for n in 0..201 {
        slack.activity_item(json!({
            "is_unread": true, "feed_ts": junk, "key": format!("saved_reminder.{n}"),
            "item": {"type": "saved_reminder", "saved_reminder_payload": {"item_type": "reminder"}},
        }));
    }
    let pages = slack.calls("activity.feed").len();
    let poll = rotom.poll_once();
    assert!(poll.get("error").is_none(), "{poll}");
    assert_eq!(slack.calls("activity.feed").len(), pages + 4);
    assert_eq!(row(&rotom, &mention_id)["group"], "pings");
    // The Threads view showed the thread read, which is enough for a thread's ping.
    assert_eq!(row(&rotom, &thread)["group"], "done");
    assert_eq!(row(&rotom, &deep_id)["group"], "pings");

    // 50 more followed threads, all read, push the older thread past the Threads view's 5 pages
    // of 10, so Rotom never sees it read.
    slack.read(junk);
    slack.read_thread(&deep);
    for minute in 0..50 {
        let old = slack.post_as(THIRD, &TEAM, 100 + minute, "an old thread");
        slack.follow(&TEAM, &old, true);
    }
    let pages = slack.calls("subscriptions.thread.getView").len();
    rotom.poll_once();
    assert_eq!(slack.calls("subscriptions.thread.getView").len(), pages + 5);
    assert_eq!(row(&rotom, &mention_id)["group"], "done");
    assert_eq!(row(&rotom, &deep_id)["group"], "pings");
}

#[test]
fn a_newer_reply_brings_a_done_thread_back_with_its_text() {
    let World { rotom, slack, .. } = world();
    let parent = slack.post(&TEAM, 5, "my question");
    slack.reply_as(OTHER, &TEAM, &parent, "an answer");
    slack.follow(&TEAM, &parent, false);
    assert_eq!(rotom.poll_once()["added"], 1);
    let thread = id("thread", TEAM.id, &parent);
    let created = task(&rotom, &thread)["created_at"].clone();
    rotom.ok(&["done", "--item", &thread]);
    rotom.poll_once();
    assert_eq!(row(&rotom, &thread)["group"], "done");

    let newer = slack.reply_as(THIRD, &TEAM, &parent, "one more thing");
    let poll = rotom.poll_once();
    assert_eq!(poll["added"], 0, "{poll}");
    let back = row(&rotom, &thread);
    assert_eq!(back["group"], "pings");
    assert_eq!(back["detail"], "one more thing");
    assert_title(
        &back,
        "example.third replied in a thread you follow in #example-team",
    );
    let file = task(&rotom, &thread);
    assert_eq!(file["state"], "open");
    assert_eq!(file["ts"], newer.as_str());
    assert_eq!(file["created_at"], created);
    assert_eq!(
        file["permalink"],
        format!(
            "{WORKSPACE}/archives/{}/p{}?thread_ts={parent}&cid={}",
            TEAM.id,
            newer.replace('.', ""),
            TEAM.id
        )
        .as_str()
    );

    // A thread moved to Done as read in Slack comes back the same way.
    slack.read_thread(&parent);
    rotom.poll_once();
    assert_eq!(task(&rotom, &thread)["closed"], "read_in_slack");
    slack.reply_as(OTHER, &TEAM, &parent, "and another");
    rotom.poll_once();
    let file = task(&rotom, &thread);
    assert_eq!(file["state"], "open");
    assert_eq!(file["text"], "and another");
    assert!(file.get("closed").is_none(), "{file}");
}

#[test]
fn a_skipped_thread_stays_skipped_when_a_newer_reply_arrives() {
    let World { rotom, slack, .. } = world();
    let parent = slack.post(&TEAM, 5, "my question");
    slack.reply_as(OTHER, &TEAM, &parent, "an answer");
    slack.follow(&TEAM, &parent, false);
    assert_eq!(rotom.poll_once()["added"], 1);
    let thread = id("thread", TEAM.id, &parent);
    rotom.ok(&["skip", "--item", &thread]);
    let reads = slack.calls("conversations.replies").len();

    slack.reply_as(THIRD, &TEAM, &parent, "one more thing");
    rotom.poll_once();
    let file = task(&rotom, &thread);
    assert_eq!(file["state"], "skipped");
    assert_eq!(file["text"], "an answer");
    assert_eq!(row(&rotom, &thread)["group"], "done");
    // Rotom doesn't read the new reply's text.
    assert_eq!(slack.calls("conversations.replies").len(), reads);
}

#[test]
fn two_unread_messages_in_one_dm_give_one_row_with_the_newer() {
    let World { rotom, slack, .. } = world();
    let older = slack.post_as(OTHER, &DM, 3, "lunch?");
    slack.ping("dm", &older);
    let newer = slack.post_as(OTHER, &DM, 2, "or coffee?");
    slack.ping("dm", &newer);

    assert_eq!(rotom.poll_once()["added"], 1);
    let dms: Vec<Value> = rows(&rotom)
        .into_iter()
        .filter(|row| row["id"].as_str().unwrap().contains(DM.id))
        .collect();
    assert_eq!(dms.len(), 1, "{dms:#?}");
    assert_eq!(dms[0]["id"], dm_id().as_str());
    assert_eq!(dms[0]["detail"], "or coffee?");
    assert_eq!(task(&rotom, &dm_id())["ts"], newer.as_str());
    // Only the newer message is read.
    assert_eq!(slack.calls("conversations.history").len(), 1);
}

#[test]
fn a_newer_dm_message_brings_a_done_dm_back() {
    let World { rotom, slack, .. } = world();
    let older = slack.post_as(OTHER, &DM, 3, "lunch?");
    slack.ping("dm", &older);
    assert_eq!(rotom.poll_once()["added"], 1);
    rotom.ok(&["done", "--item", &dm_id()]);
    rotom.poll_once();
    assert_eq!(row(&rotom, &dm_id())["group"], "done");

    // Slack's DM item now points at the newer message.
    slack.read(&older);
    let newer = slack.post_as(OTHER, &DM, 1, "or coffee?");
    slack.ping("dm", &newer);
    assert_eq!(rotom.poll_once()["added"], 0);
    let back = row(&rotom, &dm_id());
    assert_eq!(back["group"], "pings");
    assert_eq!(back["detail"], "or coffee?");
    assert_eq!(rows(&rotom).len(), 1);
}

/// A poll deletes a ping it closed as read in Slack over a week ago, which Slack no longer lists,
/// and keeps one Matt marked Done over a week ago that Slack still lists as unread, which would
/// come back without its file.
#[test]
fn a_poll_deletes_pings_read_in_slack_over_a_week_ago_and_keeps_those_matt_marked_done() {
    let World { rotom, slack, .. } = world();
    let first = slack.post_as(OTHER, &TEAM, 2, "<@U0000000001> one");
    slack.ping("at_user", &first);
    let second = slack.post_as(OTHER, &TEAM, 1, "<@U0000000001> two");
    slack.ping("at_user", &second);
    assert_eq!(rotom.poll_once()["added"], 2);
    let (read, marked) = (id("ping", TEAM.id, &first), id("ping", TEAM.id, &second));
    rotom.ok(&["done", "--item", &marked]);
    slack.read(&first);
    rotom.poll_once();
    assert_eq!(task(&rotom, &read)["closed"], "read_in_slack");
    assert!(task(&rotom, &read).get("seen_at").is_none());

    // Done, and last seen in Slack's unread lists, 8 days ago: the next poll deletes the one read
    // in Slack.
    rotom.age_task(&read, "updated_at", 8);
    rotom.age_task(&marked, "updated_at", 8);
    rotom.age_task(&marked, "seen_at", 8);
    let poll = rotom.poll_once();
    assert!(poll.get("error").is_none(), "{poll}");
    assert!(!rotom.state.join(format!("tasks/{read}.json")).exists());
    assert!(rows(&rotom).iter().all(|row| row["id"] != read.as_str()));
    // Slack still lists the one Matt marked Done, which the poll records; its file keeps it done.
    assert_eq!(row(&rotom, &marked)["group"], "done");
    assert_eq!(poll["added"], 0, "{poll}");
    let seen: jiff::Timestamp = task(&rotom, &marked)["seen_at"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!(jiff::Timestamp::now().duration_since(seen) < jiff::SignedDuration::from_hours(1));
}

/// A ping Matt marked Done goes once Slack's unread lists have left it out for a week, judged only
/// by polls that read both views to the end, and comes back as a new ping if Slack lists it again.
#[test]
fn a_ping_matt_dismissed_goes_a_week_after_slack_stops_listing_it_and_comes_back_if_listed_again() {
    let World { rotom, slack, .. } = world();
    let mention = slack.post_as(OTHER, &TEAM, 1, "<@U0000000001> can you look?");
    slack.ping("at_user", &mention);
    rotom.poll_once();
    let marked = id("ping", TEAM.id, &mention);
    rotom.ok(&["done", "--item", &marked]);
    rotom.poll_once();
    assert!(task(&rotom, &marked)["seen_at"].is_string());
    slack.read(&mention);
    rotom.poll_once();

    // Done 8 days ago, but listed 6 days ago: it stays.
    rotom.age_task(&marked, "updated_at", 8);
    rotom.age_task(&marked, "seen_at", 6);
    rotom.poll_once();
    assert_eq!(row(&rotom, &marked)["group"], "done");

    // Listed 8 days ago, but a poll that can't read a view whole can't tell it's gone.
    rotom.age_task(&marked, "seen_at", 8);
    for view in ["activity.feed", "subscriptions.thread.getView"] {
        slack.fail(view, Some("ratelimited"));
        assert!(rotom.poll_once()["error"].is_string());
        assert_eq!(row(&rotom, &marked)["group"], "done");
        slack.fail(view, None);
    }

    let poll = rotom.poll_once();
    assert!(poll.get("error").is_none(), "{poll}");
    assert!(!rotom.state.join(format!("tasks/{marked}.json")).exists());

    // Matt marks it unread in Slack: it comes back to Pings.
    slack.ping("at_user", &mention);
    assert_eq!(rotom.poll_once()["added"], 1);
    assert_eq!(row(&rotom, &marked)["group"], "pings");
    assert_eq!(task(&rotom, &marked)["state"], "open");
}

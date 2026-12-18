//! The pings digest against the fake Slack: a poll turns the Activity view's unread items and the
//! followed threads with unread replies into rows in Pings, a ping Slack lists again is skipped,
//! Done and Skip change only Rotom's files, and Open hands the message's link to macOS's `open`.

use std::fs;
use std::os::unix::fs::PermissionsExt;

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
        assert_eq!(row["actions"], json!(["open", "done", "skip"]), "{row}");
    }
    // Newest first.
    let ids: Vec<&str> = all.iter().map(|row| row["id"].as_str().unwrap()).collect();
    assert_eq!(
        ids,
        [
            id("thread", TEAM.id, &followed).as_str(),
            &id("thread", TEAM.id, &parent),
            &id("ping", TEAM.id, &mine),
            &id("ping", DM.id, &dm),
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
    assert_title(
        &row(&rotom, &id("ping", DM.id, &dm)),
        "Example Other messaged you in a DM",
    );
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

    // A fake `open` on PATH that records its arguments.
    let bin = rotom.root.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let opened = rotom.root.join("opened");
    let script = bin.join("open");
    fs::write(
        &script,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" >> '{}'\n",
            opened.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:/usr/bin:/bin", bin.display());
    let open = |id: &str| {
        rotom
            .command(&["open", "--item", id])
            .env("PATH", &path)
            .output()
            .unwrap()
    };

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

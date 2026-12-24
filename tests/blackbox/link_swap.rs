//! The link swap end to end against the fake Slack and Devin APIs: a poll turns Matt's message with
//! a Devin session link into a Ready to send row, `send --print` shows the exact `chat.update`, and
//! `send --expect` sends it, or exits 13 when the message changed in between.

use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use crate::common::*;
use crate::fake_devin::{self, FakeDevin};
use crate::fake_slack::{self, DM, FakeSlack, OTHER, TEAM};

const PR_7: &str = "https://github.com/example-org/widgets/pull/7";
const PR_8: &str = "https://github.com/example-org/widgets/pull/8";

struct World {
    rotom: Rotom,
    slack: FakeSlack,
    devin: FakeDevin,
}

/// A Rotom signed in to the fake Slack, with a Devin token and organization.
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
        &json!({"devin_org": fake_devin::ORG}).to_string(),
    ]);
    World {
        rotom,
        slack,
        devin,
    }
}

fn items(rotom: &Rotom) -> Vec<Value> {
    rotom.checked_status()["items"].as_array().unwrap().clone()
}

/// `send --item <id> --print`: the saved request, parsed, and the fingerprint.
fn print(rotom: &Rotom, id: &str) -> (Value, String) {
    let out = rotom.ok(&["send", "--item", id, "--print"]);
    let lines: Vec<&str> = out.lines().collect();
    let fingerprint = lines
        .last()
        .unwrap()
        .strip_prefix("fingerprint: ")
        .unwrap_or_else(|| panic!("{out}"))
        .to_owned();
    let file = Path::new(lines[0]);
    assert!(file.starts_with(&rotom.state), "{out}");
    let request = serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap();
    (request, fingerprint)
}

/// Every file under `folder`, as text.
fn every_file(folder: &Path) -> Vec<(String, String)> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(every_file(&path));
        } else {
            let text = String::from_utf8_lossy(&fs::read(&path).unwrap()).into_owned();
            found.push((path.display().to_string(), text));
        }
    }
    found
}

#[test]
fn send_run_from_a_shell_rather_than_prompting_time_changes_nothing() {
    let World {
        rotom,
        slack,
        devin,
    } = world();
    devin.session("aaa111", &[PR_7]);
    let text = "Fixed in <https://app.devin.ai/sessions/aaa111|the session>, please review";
    let ts = slack.post(&TEAM, 5, text);
    assert_eq!(rotom.poll_once()["added"], 1, "{}", rotom.log());
    let id = format!("swap-{}-{}", TEAM.id, ts.replace('.', "-"));
    let (_, fingerprint) = print(&rotom, &id);

    // An agent in a terminal carries no EEVEE_CHAT_AGENT, but its shell isn't Prompting Time.
    let (code, error) = rotom.in_a_shell(&["send", "--item", &id, "--expect", &fingerprint]);
    assert_eq!(code, Some(1), "{error}");
    assert!(
        error.contains("only Prompting Time's confirmation runs this; nothing ran"),
        "{error}"
    );
    assert!(slack.calls("chat.update").is_empty());
    assert_eq!(slack.text(&ts), text);
    assert_eq!(items(&rotom)[0]["group"], "ready");
}

#[test]
fn a_poll_makes_a_ready_row_and_send_edits_the_message_once_confirmed() {
    let World {
        rotom,
        slack,
        devin,
    } = world();
    devin.session("aaa111", &[PR_7]);
    let text = "Fixed in <https://app.devin.ai/sessions/aaa111|the session>, please review";
    let ts = slack.post(&TEAM, 5, text);
    // Not Matt's, sent before the poll's look-back, and with no Devin link: no tasks.
    slack.post_as(OTHER, &TEAM, 1, "<https://app.devin.ai/sessions/aaa111>");
    slack.post(&TEAM, 120, "<https://app.devin.ai/sessions/aaa111>");
    slack.post(&TEAM, 1, "no links here");

    let poll = rotom.poll_once();
    assert_eq!(poll["added"], 1, "{poll} {}", rotom.log());
    let query = &slack.calls("search.messages")[0]["query"];
    assert!(
        query.starts_with("from:me \"app.devin.ai/sessions\" after:"),
        "{query}"
    );
    let rows = items(&rotom);
    assert_eq!(rows.len(), 1, "{rows:#?}");
    let row = &rows[0];
    let id = format!("swap-{}-{}", TEAM.id, ts.replace('.', "-"));
    assert_eq!(row["id"], id.as_str());
    assert_eq!(row["group"], "ready");
    assert_eq!(row["dot"], "attention");
    assert_eq!(row["actions"], json!(["send", "skip"]));
    let title = row["title"].as_str().unwrap();
    assert!(
        title.starts_with("Swap 1 Devin link in your message in #example-team ("),
        "{title}"
    );
    assert_eq!(
        row["detail"],
        format!("https://app.devin.ai/sessions/aaa111 → {PR_7}").as_str()
    );

    // --print shows the exact edit and sends nothing.
    let (request, fingerprint) = print(&rotom, &id);
    let new_text = format!("Fixed in <{PR_7}>, please review\n_edited by Rotom AI_");
    assert_eq!(
        request,
        json!({"method": "chat.update", "channel": TEAM.id, "ts": ts, "text": new_text})
    );
    assert!(slack.calls("chat.update").is_empty());
    assert_eq!(slack.text(&ts), text);

    // --expect sends that edit.
    let out = rotom.ok(&["send", "--item", &id, "--expect", &fingerprint]);
    assert_eq!(out, "Edited your message in #example-team.\n");
    let updates = slack.calls("chat.update");
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0]["channel"], TEAM.id);
    assert_eq!(updates[0]["ts"], ts);
    assert_eq!(updates[0]["text"], new_text);
    assert_eq!(updates[0]["cookie"], format!("d={}", fake_slack::COOKIE));
    assert_eq!(slack.text(&ts), new_text);
    assert!(
        !rotom
            .state
            .join(format!("requests/send-{id}.json"))
            .exists()
    );

    let row = &items(&rotom)[0];
    assert_eq!(row["group"], "done");
    assert_eq!(row["actions"], json!([]));
    let log = fs::read_to_string(rotom.state.join("log.jsonl")).unwrap();
    let entry: Value = serde_json::from_str(log.lines().last().unwrap()).unwrap();
    assert_eq!(entry["action"], "send");
    assert_eq!(entry["task"], id.as_str());
    assert_eq!(entry["ok"], true);

    // Sending again refuses; a later poll adds nothing, since the message has its task.
    let again = rotom.run(&["send", "--item", &id, "--print"]);
    assert!(!again.status.success());
    assert!(
        String::from_utf8_lossy(&again.stderr)
            .contains(&format!("task {id} is done, not ready to send")),
        "{}",
        String::from_utf8_lossy(&again.stderr)
    );
    assert_eq!(rotom.poll_once()["added"], 0);
    assert_eq!(devin.calls().len(), 1);

    // No secret reached the state folder or the run log.
    for (path, text) in every_file(&rotom.state)
        .into_iter()
        .chain([("run.log".to_owned(), rotom.log())])
    {
        for secret in [fake_slack::TOKEN, fake_slack::COOKIE, fake_devin::TOKEN] {
            assert!(!text.contains(secret), "{path} holds a secret");
        }
    }
}

#[test]
fn a_message_edited_after_print_exits_13_and_sends_nothing() {
    let World {
        rotom,
        slack,
        devin,
    } = world();
    devin.session("aaa111", &[PR_7]);
    devin.session("bbb222", &[PR_8]);
    let ts = slack.post(&TEAM, 1, "<https://app.devin.ai/sessions/aaa111>");
    assert_eq!(rotom.poll_once()["added"], 1);
    let id = format!("swap-{}-{}", TEAM.id, ts.replace('.', "-"));
    let (_, fingerprint) = print(&rotom, &id);

    slack.edit(&ts, "<https://app.devin.ai/sessions/aaa111> and a note");
    let out = rotom.run(&["send", "--item", &id, "--expect", &fingerprint]);
    assert_eq!(out.status.code(), Some(13));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("changed after you confirmed"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(slack.calls("chat.update").is_empty());
    assert_eq!(items(&rotom)[0]["group"], "ready");

    // The new preview carries Matt's edit, and confirming it sends that.
    let (request, fingerprint) = print(&rotom, &id);
    assert_eq!(
        request["text"],
        format!("<{PR_7}> and a note\n_edited by Rotom AI_")
    );
    rotom.ok(&["send", "--item", &id, "--expect", &fingerprint]);
    assert_eq!(slack.calls("chat.update").len(), 1);
}

#[test]
fn a_reply_in_a_thread_is_read_from_its_thread() {
    let World {
        rotom,
        slack,
        devin,
    } = world();
    devin.session("aaa111", &[PR_7]);
    let parent = slack.post(&DM, 3, "can you send the PR?");
    let reply = slack.reply(&DM, &parent, "here: <https://app.devin.ai/sessions/aaa111>");
    assert_eq!(rotom.poll_once()["added"], 1);
    let row = &items(&rotom)[0];
    assert!(
        row["title"]
            .as_str()
            .unwrap()
            .starts_with("Swap 1 Devin link in your message in a DM ("),
        "{row}"
    );
    let id = format!("swap-{}-{}", DM.id, reply.replace('.', "-"));
    let (request, fingerprint) = print(&rotom, &id);
    assert_eq!(request["ts"], reply.as_str());
    assert_eq!(
        request["text"],
        format!("here: <{PR_7}>\n_edited by Rotom AI_")
    );
    assert_eq!(slack.calls("conversations.replies")[0]["ts"], parent);
    rotom.ok(&["send", "--item", &id, "--expect", &fingerprint]);
    assert_eq!(
        slack.text(&reply),
        format!("here: <{PR_7}>\n_edited by Rotom AI_")
    );
    assert_eq!(slack.text(&parent), "can you send the PR?");
}

#[test]
fn a_session_slack_refuses_shows_the_sign_in_blocker_until_sign_in_succeeds() {
    let World { rotom, slack, .. } = world();
    slack.expire();
    let poll = rotom.poll_once();
    assert!(
        poll["error"].as_str().unwrap().contains("invalid_auth"),
        "{poll}"
    );
    let status = rotom.checked_status();
    let blocker = &status["blockers"][0];
    assert_eq!(blocker["id"], "slack-sign-in");
    assert_eq!(blocker["action"], "sign-in");
    assert_eq!(blocker["dot"], "error");
    let title = blocker["title"].as_str().unwrap();
    for words in [
        "Slack sign-in expired",
        "(invalid_auth)",
        "Safari or Firefox",
        "printf 'add-generic-password -U -s rotom -a slack-token -w \"%s\"\\n' \"$(pbpaste)\" | security -i",
        "printf 'add-generic-password -U -s rotom -a slack-cookie -w \"%s\"\\n' \"$(pbpaste)\" | security -i",
        "Sign in to Slack",
    ] {
        assert!(title.contains(words), "{words}: {title}");
    }

    let out = rotom.run(&["sign-in"]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("Slack sign-in expired"), "{stderr}");
    assert!(stderr.contains("-a slack-cookie -w"), "{stderr}");
}

#[test]
fn a_session_copied_from_a_device_bound_browser_counts_as_signed_out() {
    let World { rotom, slack, .. } = world();
    slack.fail("auth.test", Some("dbsc_cookie_invalid"));
    let out = rotom.run(&["sign-in"]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    for words in [
        "Slack sign-in expired",
        "(dbsc_cookie_invalid)",
        "Safari or Firefox",
    ] {
        assert!(stderr.contains(words), "{words}: {stderr}");
    }
    let status = rotom.checked_status();
    assert_eq!(status["blockers"][0]["id"], "slack-sign-in");
}

#[test]
fn with_no_session_in_the_keychain_sign_in_says_how_to_copy_one_in() {
    let slack = FakeSlack::start();
    let rotom = Rotom::new().with_apis(&slack.url, "http://127.0.0.1:9");
    let poll = rotom.poll_once();
    assert!(
        poll["error"]
            .as_str()
            .unwrap()
            .contains("no Slack session in the Keychain"),
        "{poll}"
    );
    let status = rotom.checked_status();
    let blocker = &status["blockers"][0];
    assert_eq!(blocker["action"], "sign-in");
    let title = blocker["title"].as_str().unwrap();
    assert!(
        title.starts_with("Sign in to Slack: Rotom finds no Slack session in the Keychain."),
        "{title}"
    );
    assert!(title.contains("-a slack-token -w"), "{title}");
    assert!(slack.calls("search.messages").is_empty());

    let out = rotom.run(&["sign-in"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("-a slack-cookie -w"));

    // Once Matt copies the pair in, sign-in checks it and the blocker goes.
    rotom.secrets(json!({
        "slack-token": fake_slack::TOKEN,
        "slack-cookie": fake_slack::COOKIE,
    }));
    assert_eq!(
        rotom.ok(&["sign-in"]),
        "Signed in to Slack as example.user on https://example-team.slack.com/\n"
    );
    assert_eq!(slack.calls("auth.test").len(), 1);
    assert_eq!(rotom.checked_status()["blockers"], json!([]));
}

#[test]
fn with_no_devin_token_and_nothing_found_a_failed_row_waits_until_the_token_finds_it() {
    let World {
        rotom,
        slack,
        devin,
    } = world();
    rotom.secrets(json!({
        "slack-token": fake_slack::TOKEN,
        "slack-cookie": fake_slack::COOKIE,
    }));
    devin.session("aaa111", &[PR_7]);
    let ts = slack.post(&TEAM, 1, "<https://app.devin.ai/sessions/aaa111>");
    assert_eq!(rotom.poll_once()["added"], 1);
    let row = &items(&rotom)[0];
    assert_eq!(row["group"], "failed");
    assert_eq!(row["dot"], "error");
    assert_eq!(row["actions"], json!(["skip"]));
    // Without a token Rotom skips Devin's API; GitHub's search and Devin's page found nothing.
    assert_eq!(row["detail"], "session aaa111 has no pull request yet");
    assert!(devin.calls().is_empty());
    assert_eq!(rotom.gh_calls().len(), 1);
    let id = format!("swap-{}-{}", TEAM.id, ts.replace('.', "-"));
    let out = rotom.run(&["send", "--item", &id, "--print"]);
    assert!(!out.status.success());

    // With the token added, the next poll looks the session up and the row is ready.
    rotom.secrets(json!({
        "slack-token": fake_slack::TOKEN,
        "slack-cookie": fake_slack::COOKIE,
        "devin-token": fake_devin::TOKEN,
    }));
    assert_eq!(rotom.poll_once()["added"], 0);
    let row = &items(&rotom)[0];
    assert_eq!(row["group"], "ready", "{row}");

    // Skip moves it to Done and leaves Slack alone.
    assert_eq!(
        rotom.ok(&["skip", "--item", &id]),
        "Skipped; Slack is unchanged.\n"
    );
    let row = &items(&rotom)[0];
    assert_eq!(row["group"], "done");
    assert!(
        row["title"]
            .as_str()
            .unwrap()
            .starts_with("Skipped swapping")
    );
    assert!(slack.calls("chat.update").is_empty());
}

#[test]
fn a_session_with_no_pull_request_fails_and_one_with_a_stack_is_ready_with_all_of_it() {
    let World {
        rotom,
        slack,
        devin,
    } = world();
    devin.session("aaa111", &[]);
    devin.session("bbb222", &[PR_8, PR_7]);
    slack.post(&TEAM, 2, "<https://app.devin.ai/sessions/aaa111>");
    slack.post(&TEAM, 1, "<https://app.devin.ai/sessions/bbb222>");
    assert_eq!(rotom.poll_once()["added"], 2);
    let rows: Vec<(String, String)> = items(&rotom)
        .iter()
        .map(|row| {
            (
                row["group"].as_str().unwrap().to_owned(),
                row["detail"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert!(
        rows.contains(&(
            "failed".to_owned(),
            "session aaa111 has no pull request yet".to_owned()
        )),
        "{rows:?}"
    );
    assert!(
        rows.contains(&(
            "ready".to_owned(),
            format!("https://app.devin.ai/sessions/bbb222 → {PR_7}, {PR_8}")
        )),
        "{rows:?}"
    );
}

#[test]
fn an_enterprise_hosts_links_are_found_and_swapped_when_the_devin_address_names_it() {
    let World {
        rotom,
        slack,
        devin,
    } = world();
    rotom.ok(&[
        "save-settings",
        r#"{"devin_url": "https://example.devinenterprise.com/"}"#,
    ]);
    devin.session("aaa111", &[PR_7]);
    devin.session("bbb222", &[PR_8]);
    let host = "https://example.devinenterprise.com";
    let both = slack.post(
        &TEAM,
        2,
        &format!("<{host}/sessions/aaa111|the session> and <https://app.devin.ai/sessions/bbb222>"),
    );
    let enterprise = slack.post(&TEAM, 1, &format!("see <{host}/sessions/devin-bbb222>"));
    assert_eq!(rotom.poll_once()["added"], 2);

    // One search for each host; the message in both makes one task.
    let queries: Vec<String> = slack
        .calls("search.messages")
        .iter()
        .map(|call| call["query"].clone())
        .collect();
    assert_eq!(queries.len(), 2, "{queries:?}");
    assert!(
        queries[0].starts_with("from:me \"app.devin.ai/sessions\" after:"),
        "{queries:?}"
    );
    assert!(
        queries[1].starts_with("from:me \"example.devinenterprise.com/sessions\" after:"),
        "{queries:?}"
    );

    let id = format!("swap-{}-{}", TEAM.id, both.replace('.', "-"));
    let (request, fingerprint) = print(&rotom, &id);
    let new_text = format!("<{PR_7}> and <{PR_8}>\n_edited by Rotom AI_");
    assert_eq!(request["text"], new_text);
    rotom.ok(&["send", "--item", &id, "--expect", &fingerprint]);
    assert_eq!(slack.text(&both), new_text);

    let id = format!("swap-{}-{}", TEAM.id, enterprise.replace('.', "-"));
    let (request, _) = print(&rotom, &id);
    assert_eq!(
        request["text"],
        format!("see <{PR_8}>\n_edited by Rotom AI_")
    );
}

#[test]
fn item_ids_that_could_leave_the_tasks_folder_are_refused() {
    let rotom = Rotom::new();
    for id in ["../settings", "a/b", "x.json"] {
        let out = rotom.run(&["skip", "--item", id]);
        assert!(!out.status.success());
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("Rotom has no task"),
            "{id}"
        );
    }
}

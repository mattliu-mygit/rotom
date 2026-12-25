---
name: use-rotom
description: Use when asked what pinged the user in Slack, which pings need a reply, to draft or send a Slack reply, to swap Devin session links in Slack messages for pull requests, or to set up or troubleshoot the Rotom plugin for Prompting Time (Slack sign-in, settings, requests to its Chrome and Slack agent).
---

# Use Rotom for Slack chores

Rotom polls Slack as the user and keeps **tasks**: link swaps (the user's messages whose Devin
session links can become the pull requests those sessions opened) and pings (mentions, DMs, thread
replies, reactions). An AI with no tools suggests which pings need a reply and drafts one. You read
and prepare with Rotom's CLI. **You never change Slack:** the user sends by confirming in
Prompting Time.

## Safety rules (read first)

- **Never run a confirm action with `--expect`**: `send` and `request-answer`. Prompting Time adds
  `--expect <fingerprint>` itself after the user confirms. Rotom refuses `--expect` unless
  Prompting Time runs it ("only Prompting Time's confirmation runs this; nothing ran") and when
  `EEVEE_CHAT_AGENT` is set. Those refusals stop a mistake, not you: this rule does. Never unset
  that variable or set `PROMPTING_TIME_PLUGIN_TEST_CONFIRM`.
- **Never post, edit, or react in Slack another way**: no Slack Web API calls with the user's
  session, no driving Slack or Chrome yourself.
- **Never read or print the secrets.** They are the Keychain items under service `rotom` (on Linux,
  files in `<state>/secrets/`), accounts `slack-token`, `slack-cookie`, and `devin-token`. Don't run
  `security find-generic-password -w`, don't `cat` the files, and don't ask the user to paste a
  value into the chat. The user stores them (see Setup).
- **`request` starts an agent that acts in Chrome and Slack as the user, posting included, without
  asking.** Start one only when the user asks you to hand Rotom that request, in their words.
- **Never edit Rotom's state files** (`tasks/`, `log.jsonl`, `chats/`, `settings.toml`, ...). Use
  the actions below.
- `skip` and `done` change no Slack, but they take a task off the user's list: run them only when
  the user asks.

## Run it

Every action is `bin/rotom <action>` in Rotom's plugin folder: the checkout Prompting Time runs, or
for a release, `~/Library/Application Support/com.promptingtime.desktop/plugins/rotom/` on macOS.
`bin/rotom --help` lists the actions and `bin/rotom <action> --help` their arguments (for `send` and
`request-answer`, add `--print` after `--help`, since they read that flag first). State is in
`$XDG_STATE_HOME/rotom` (default `~/.local/state/rotom`); run with the same `XDG_STATE_HOME`
Prompting Time uses, or you read an empty state.

Polling and requests need `rotom run`, which Prompting Time starts. If an action says "Rotom isn't
running", ask the user to start Rotom in Prompting Time.

## Read the pings and tasks

```sh
bin/rotom round        # poll Slack now (returns once the poll starts)
bin/rotom status       # Prompting Time's rows: Waiting on your answer, Ready to send, Suggested replies, Failed, ...
bin/rotom tasks | jq '.tasks[] | {id, kind, state, group: .row.group, from, channel_label, text, suggestion}'
bin/rotom task --item <task id>   # one task with its links, problem, and action-log entries
bin/rotom log | jq '.entries[:20]'
```

- `kind` is `link_swap` or `ping`. Each poll deletes the tasks done more than 7 days ago that no
  poll will find again: link swaps sent or skipped, pings read in Slack, and pings the user marked
  Done, skipped, or answered that Slack's unread lists have also left out for 7 days. `log` keeps
  what Rotom did with them.
- `state` is `open` (a ping in Pings), `drafting`, `ready` (waits for the user to Send), `failed`
  (`problem` says why; each poll tries again), `done`, or `skipped`.
- `suggestion.action` is `reply` or `none`, with `why`: the AI's guess whether the ping needs a
  reply. `row.group` is where the row shows, such as `suggested` or `ready`.
- `permalink` is the Slack link. `bin/rotom open --item <id>` opens it in Slack on a Mac.
- `poll` (beside `tasks`) says how Rotom polls: `running`, `paused`, `every_minutes`, `next_at`
  (RFC 3339), and `last`, the last poll's `at`, `trigger` (`schedule` or `round`), `added` (new
  tasks; null when it couldn't read Slack), and `error`.

Rotom marks nothing read in Slack, and a ping comes back to Pings when a newer message arrives in
its thread or DM.

## Draft a reply (nothing is sent)

```sh
bin/rotom reply --item <task id>                                   # the AI drafts; the task becomes ready
bin/rotom redraft --item <task id> --note "shorter, and mention the deploy"
bin/rotom edit-draft --item <task id> "The whole reply as it should go out"
```

`reply` and `redraft` run the AI the `ai` setting names (with no tools), so each spends on the
user's AI account and can take a minute. `edit-draft` takes the whole text, without the
"sent by Rotom AI" mark, which `send` adds as the last line. Show the user the draft (`task --item`
prints it as `draft`).

## Send: the user confirms

1. Optionally preview the exact Slack call:

   ```sh
   bin/rotom send --item <task id> --print
   ```

   It reads Slack but changes nothing there. Its first line is the request file it saved, which
   shows the `chat.update` (a link swap) or `chat.postMessage` (a reply) Rotom would make; its
   last line is `fingerprint: <hex>`. **Stop there.**
2. Ask the user to press **Send** on the task's row in Prompting Time or on Rotom's page. Prompting
   Time shows the request and sends only once they confirm. If the message or draft changed since
   the preview, it asks them again.

A link swap edits the user's own message, built from its text as Slack has it at that moment, and
adds the last line "edited by Rotom AI". A reply goes in the ping's thread (or the DM) as the user.
`send` refuses a task that isn't `ready`.

## Requests

Only when the user asks you to give Rotom's agent a request in their words:

```sh
bin/rotom request "Post the release notes link in #team-updates"   # returns once Rotom took it
bin/rotom request-view | jq '.request, .running'                   # the newest request's chat
bin/rotom request-view --limit 20 | jq '.chat.items'                # only its newest 20 items
bin/rotom request-list --limit 10
bin/rotom request-stop                                             # stop the running one
```

`request-view` alone prints every item of the chat. `--limit N` gives the newest N; `--before
<seq>` gives the newest before that seq, as for an older page from a read's `chat.first_seq`, and
`--after <seq>` the oldest after it (80 unless `--limit` says, at most 500). Each read says
`first_seq` (`items[i]` is seq `first_seq + i`), `has_older`, `has_newer`, and `total`.

One request runs at a time; a follow-up is a new request. When its agent asks about anything
besides Chrome and Slack, such as a shell command, it waits on **Waiting on your answer**: tell the
user, who answers on Rotom's page through Prompting Time's confirmation. Don't run
`request-answer` yourself. `request-choose '{"ai": "claude"}'` picks the AI for the next request;
`request-choices claude` lists its models.

## Setup and settings

```sh
bin/rotom get-settings
bin/rotom save-settings '{"workspace_url": "https://example.slack.com"}'
bin/rotom sign-in        # checks the stored Slack session with Slack's auth.test and says whose it is
```

- Keys: `workspace_url` (Rotom reads no Slack until it is set), `devin_url`, `devin_org`,
  `poll_minutes` (5 to 60), `ai` (`Claude Code`, `Devin`, or `Codex CLI`), `judge_model`,
  `draft_model`. `schemas/settings.json` describes each; `examples/settings.toml` shows them.
  Change one only when the user asks.
- Secrets: the user copies the Slack session (from Slack signed in in Safari or Firefox) into the
  accounts named above, by the steps in `examples/README.md` ("Secrets"), then runs **Sign in to
  Slack**; `bin/rotom sign-in` runs the same check. `devin-token` is optional and needs
  `devin_org`.
- `devin-sign-in` opens Devin in Rotom's own Chrome profile and waits up to 10 minutes for the
  user to sign in; run it only when the user is there to do so.
- `pause` skips scheduled polls until `resume`; `round` still polls.

## Common mistakes

- Running `send … --expect` with the fingerprint `--print` gave you: that sends as the user without
  their confirmation.
- Telling the user a reply was sent when it is only `ready`: check `state` is `done` and
  `reply_ts` is set.
- Drafting replies for every ping: draft where `suggestion.action` is `reply`, or where the user
  asks.

## Read more

README.md: "Set up the secrets", "Settings", "What Rotom changes in Slack". `examples/README.md`
for the secrets and environment; `prompting-time-plugin.json` lists every action.

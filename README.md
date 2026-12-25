# Rotom

Rotom is a [Prompting Time](https://github.com/mattliu-mygit/prompting-time) plugin that watches
Slack for chores and does them once you confirm:

- It finds your messages with Devin session links, looks up the pull request each session opened,
  and offers to swap the links for the pull requests.
- It lists what pinged you in Slack (Activity and Threads) as Pings, and marks nothing read in Slack.
- An AI run with no tools suggests which pings need your reply and drafts one, which you can edit on
  Rotom's page before you send it.
- On a Mac, you can give an agent (Claude Code, Codex CLI, or Devin) a request in your words. It acts
  in Google Chrome and Slack's desktop app through a Cua Driver of Rotom's own.

## Install

Each [release](https://github.com/mattliu-mygit/rotom/releases) has two archives, each with a
`.sha256` file beside it: `rotom-<version>-macos.tar.gz` for a Mac (both processors) and
`rotom-<version>-linux-x86_64.tar.gz` for Linux, such as Prompting Time's cloud instance. In
Prompting Time, choose **Add plugin…**, give the archive's URL or file and its SHA-256, and
Prompting Time checks the archive against it before installing.

On a Mac you can run a checkout instead: build the binary and the page, then add the folder as a
plugin:

```sh
scripts/install-local
```

It builds `libexec/rotom` and the page. On a Mac it also signs the binary with a code-signing
identity when you have one (`ROTOM_SIGN_IDENTITY`, by default `Local Code Signing`). Rotom reads its
secrets from the Keychain through `/usr/bin/security`, which made each item and so reads it without
asking for your password, whether or not the binary is signed.

`bin/rotom`, the command Prompting Time runs for Rotom and each of its actions, runs
`libexec/rotom`. `scripts/build-release` builds the release archives.

Rotom also uses, when they are on `PATH`:

- `claude`, `codex`, or `devin`, signed in: the AI the `ai` setting names.
- `gh`, signed in: GitHub's search for a session's pull request when Devin's API has no answer.
- `cua-driver` (Mac only): requests, **Sign in to Devin**, and reading Devin's session pages in
  Rotom's own Chrome.

## Set up the secrets

Rotom reads three secrets. On a Mac each is a generic password in the Keychain under the service
`rotom`; on Linux each is the file `<state>/secrets/<account>`, which only Rotom's user may read.
`<state>` is `$XDG_STATE_HOME/rotom`, by default `~/.local/state/rotom`.

| Account | Holds |
| --- | --- |
| `slack-token` | The Slack web app's session token, `xoxc-…` |
| `slack-cookie` | The Slack web app's `d` cookie, `xoxd-…`, URL-encoded as the browser shows it |
| `devin-token` | A Devin API token, to ask Devin's API for a session's pull request (optional; also set `devin_org`) |

Copy the Slack session from Slack signed in in Safari or Firefox: Chrome and Edge tie the session to
the browser, so Slack refuses a copy of it. [`examples/README.md`](examples/README.md#secrets) has
the command that puts a value in the Keychain without it appearing on a command line, and the Linux
steps. Then run **Sign in to Slack** in Prompting Time, which checks the session with Slack and says
whose it is.

## Settings

Prompting Time's Settings tab edits `<state>/settings.toml`: your Slack workspace, the Devin
address and organization, how often Rotom polls, and the AI and models that suggest and draft
replies. [`examples/settings.toml`](examples/settings.toml) shows each key with its default, and
`schemas/settings.json` describes them. Rotom reads no Slack until `workspace_url` is set.

## What Rotom keeps

Each poll deletes the tasks done more than 7 days ago that no poll would find again: link swaps you
sent or skipped, and pings Rotom moved to Done because you read them in Slack. A ping you marked
Done or skipped, or answered through Rotom, stays while Slack lists it as unread, since its file is
what keeps it done; it goes once Slack's unread lists have left it out for 7 days, judged only by
polls that read those lists to the end. If Slack lists it again after that, as when you mark it
unread there, it comes back to Pings. The action log (`<state>/log.jsonl`) keeps what Rotom did with
the tasks it deleted.

Rotom's page reads a request's newest 80 chat items (`request-view --limit 80`), and older ones 80 at
a time as you scroll up or press **Show older messages** (`--before`), so a long request reads and
draws as fast as a short one.

## What Rotom changes in Slack

Rotom reads Slack as you. Of its actions, only **Send** changes Slack, and only after you confirm
in Prompting Time's dialog. Send either edits your message to swap its Devin session links for pull requests, adding the
last line "edited by Rotom AI", or posts a drafted reply as you in the ping's thread, with the last
line "sent by Rotom AI". It builds the edit from the message as Slack has it at that moment, and the
reply from the draft as you last saved it, so a change since asks you again. Every other action, Skip
and Done included, leaves Slack as it is.

The AI runs that suggest and draft replies have no tools, and get neither your Slack session nor
your Devin token. A request's agent is the exception: it acts in Chrome and Slack, posting in Slack
as you included, without asking first. Anything else its CLI asks about, such as a shell command,
waits for your answer on Rotom's page, which Prompting Time also asks you to confirm.

## A skill for agents

[`skills/use-rotom/SKILL.md`](skills/use-rotom/SKILL.md) tells an agent how to read your pings,
draft replies, and prepare sends with Rotom's actions while leaving every send to your
confirmation. Link its folder into `~/.agents/skills` or `~/.claude/skills` to give it to your
agents.

## Examples

[`examples/README.md`](examples/README.md) explains each example file, where it goes, and the
environment variables Rotom reads:

- [`examples/settings.toml`](examples/settings.toml): the settings.
- [`examples/request-choice.json`](examples/request-choice.json): the AI, model, effort, and
  context size a new request starts with.

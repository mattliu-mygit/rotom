# Rotom

A Prompting Time plugin that watches Slack for chores and does them once you confirm: it swaps
the Devin session links in your messages for the pull requests the sessions opened, lists what
pinged you, drafts replies with an AI, and hands requests in your words to an agent that acts in
Chrome and Slack through a Cua Driver of Rotom's own. One Rust binary: `bin/rotom` runs
`libexec/rotom`, `rotom run` is the start command, and every other subcommand is an action in
`prompting-time-plugin.json`. The page is Solid on `solid-ditto`, in `page/`.

## Checks before pushing

There is no CI, so run the checks here. Run what covers the change: fmt and clippy, plus the
tests for the code you touched (`cargo test --bin rotom <module>` for unit tests,
`cargo test --test blackbox <module>` for the black-box ones, and `npm test` in `page/` for the
page). Run the whole list for a broad change, such as a dependency bump:

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test -- --test-threads=4   # unit tests, and tests/blackbox against a throwaway state folder
(cd page && npm ci && npm test && npm run typecheck && npm run build)
```

`page/src/api.gen.ts` is generated from `src/page_types.rs`; `npm run generate:types` in `page/`
rewrites it, and `cargo test` fails while it is stale.

## Layout

- `src/run.rs`: `rotom run`, which holds the run lock, polls on the schedule, and runs requests on
  a thread of their own; `round` asks it to poll now.
- `src/poll.rs`, `src/rules.rs`, `src/devin.rs`: a poll's link swaps and pings, the swap rule, and
  the lookup of a Devin session's pull request (Devin's API, then `gh`, then the session's page in
  Rotom's Chrome, `src/cua_steps.rs`).
- `src/slack/`: Slack's Web API with the browser session from the Keychain, or on Linux from
  files in the state folder (`src/secrets.rs`);
  only `slack/write.rs` changes Slack, and only `send` calls it.
- `src/judge.rs`, `src/draft.rs`, `src/agent.rs`: the AI that suggests which pings need a reply
  and drafts replies, one eevee run each, with no tools.
- `src/request.rs`, `src/chat.rs`: requests, each an eevee-chat chat that eevee-chat's host runs
  inside `rotom run`, with Rotom's Cua daemon for requests (`src/cua.rs`) as the agent's one tool
  server.
- `src/send.rs`: the confirm action that edits or posts in Slack; `request-answer` in
  `src/request.rs` is the other confirm action.
- `src/status.rs`, `src/page.rs`, `src/page_types.rs`: what Prompting Time's row and Rotom's page
  read. `src/settings.rs`: the settings Rotom runs with, from `settings.toml` through
  `prompting_time_plugin::settings`.
- `src/child.rs`: runs `gh`, `open`, and `cua-driver` with a time limit.
- `src/platform.rs`: whether Rotom runs on a Mac. On Linux, such as Prompting Time's cloud
  instance, it has no Keychain, `open`, or Cua Driver: Open, Sign in to Devin, Devin's pages in
  Chrome, and requests refuse, saying why. `src/state.rs` also names the cache folder,
  `$XDG_CACHE_HOME/rotom`, for what Rotom makes again (the AIs' model lists, Devin's page reads).
- `examples/`: scrubbed examples of what a user sets up, the settings, the Request tab's
  `request-choice.json`, and the secrets' names, each loaded by a test; `examples/README.md` lists
  them. `README.md`, for people, says how to install Rotom and set it up, and links them.
- `skills/use-rotom/`: the skill that tells an agent how to use Rotom's actions, not how to
  develop it; a change to an action or a rule about Slack changes it too.
- `tests/blackbox/`: the real binary against a throwaway `XDG_STATE_HOME` and `HOME`, with fake
  Slack and Devin APIs on 127.0.0.1 and stand-ins on `PATH` for the agent CLIs (eevee's), `gh`,
  `open`, and `cua-driver`; no test reads the Keychain or the real state folder.

## Releases

`scripts/build-release` builds `release/rotom-<version>-macos.tar.gz` (both Mac processors) and
`release/rotom-<version>-linux-x86_64.tar.gz` (built in Docker, in Rust's Debian trixie image for
`linux/amd64`, the Debian release of Prompting Time's server image), each with a `.sha256`. Each
holds one folder with HEAD's files, the built page, and `libexec/rotom`, which `bin/rotom` runs.

## Prompting Time's cloud instance

There Rotom runs from the Linux archive as a user of its own, with no Keychain, Cua Driver,
`open`, or Chrome, and no `gh` login, since Prompting Time keeps its own from plugins.

- **Works:** polls, with their link swaps and pings, the AI's suggestions and drafts, Send, the
  page, and settings, with the Slack session and Devin token in `<state>/secrets/`, files Rotom's
  user owns with mode 600. A Devin session's pull request is found only through Devin's API.
- **Refuses, saying why:** Open, Sign in to Devin, Devin's pages in Chrome, and requests; GitHub's
  search fails for want of a `gh` login.
- **Storage:** the state folder, which the cloud snapshots, keeps tasks, the action log, settings,
  the secret files, the requests' chats, and the confirm requests; the cache folder keeps the AIs'
  model lists and Devin's page reads.
- **Hosts it reaches:** the Slack workspace's address (`<name>.slack.com` or
  `<name>.enterprise.slack.com`); with a Devin token, Devin's API (`api.devin.ai`,
  `api.devinenterprise.com`, or `api.<name>.devinenterprise.com`); `api.github.com` for `gh`; and
  the hosts of the AI the `ai` setting names: `api.anthropic.com` for Claude Code, `chatgpt.com`
  and `api.openai.com` for Codex CLI (`auth.openai.com` to sign in), and `app.devin.ai` and
  `api.devin.ai` for Devin, or the servers a Devin login names.

## Shared code

What another product needs too lives in a shared library, and Rotom uses it rather than a copy:

- `eevee` and `eevee-chat` run the agent CLIs and the requests' chats.
- `eevee-os` gives the state folder, the stop flag on SIGTERM, SIGINT, and SIGHUP, the
  time-limited runner, and whole-file writes. Every child process starts under
  its spawn lock; `clippy.toml` refuses std's own spawn, output, and status. Each whole-file
  write names its file's mode, 0o600, since the state folder holds Slack messages and drafts.
- `prompting-time-plugin` is the plugin side of Prompting Time's contract: confirm actions, the
  run lock, progress lines, status format 2, `get-settings` and `save-settings` over
  `settings.toml` checked against `schemas/settings.json` (`settings::Schema`), and the schemas
  the tests check against.
- `solid-ditto` is the page's components, its chat, and its side of the page protocol
  (`solid-ditto/plugin-page`).

## Taking a new eevee or Ditto

Every product moves to the same eevee commit and Ditto version in one pass.

- **eevee:** read eevee's `AGENTS.md`, "Taking a new eevee", and the subjects with `!` in
  `git log --oneline <old>..<new>`. Set the one rev on `eevee`, `eevee-chat`, `eevee-os`, and the
  `eevee` dev-dependency, and on `prompting-time-plugin`'s rev, which pins its own `eevee-os`: take
  the plugin crate's commit that pins the same eevee rev, or the build has two `eevee-os`
  (`cargo tree -i eevee-os` shows one). Run `cargo update -p eevee -p eevee-chat -p eevee-os -p
  prompting-time-plugin`, then the checks. The tests use eevee's stand-in CLIs (`eevee::fake`), so
  there is nothing to copy.
- **Ditto:** read the release commits since the version `page/package.json` names: a breaking
  change says what to do instead. Set the exact version, `npm install` in `page/` to update the
  lockfile, then the page's checks.

## Rules

- **This repository is public** (github.com/mattliu-mygit/rotom). Commit nothing that isn't: no
  personal paths, no employer names or hosts, no real IDs or tokens. Fixtures and tests use
  stand-ins such as `example.slack.com` and `example.devinenterprise.com`.
- **Only a confirmed action changes Slack.** `send` posts or edits only after Prompting Time's
  confirmation (`--print`, then `--expect <fingerprint>`), and `request-answer` answers an agent
  only the same way; both refuse `--expect` from a process an agent started and from any process
  whose parent isn't Prompting Time (`prompting-time-plugin`'s check, which is why `bin/rotom`
  `exec`s the binary). The black-box tests stand in for Prompting Time with
  `PROMPTING_TIME_PLUGIN_TEST_CONFIRM=1`, which only a debug build reads. A request's agent
  may act in Chrome and Slack without asking, which Matt accepted; anything else its CLI asks
  about waits for his confirmed answer.

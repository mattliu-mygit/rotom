# Example configuration

Scrubbed examples of what you set up for Rotom. `<state>` is Rotom's state folder,
`$XDG_STATE_HOME/rotom` (default `~/.local/state/rotom`, on macOS too). The tests load each
example with Rotom's own loader, so an example that stops fitting fails `cargo test`.

| Example | Goes in | What it configures |
| --- | --- | --- |
| [`settings.toml`](settings.toml) | `<state>/settings.toml` | The Slack workspace, the Devin address and organization, the poll interval, and the AI and models that suggest and draft replies. Prompting Time's Settings tab edits it; `schemas/settings.json` describes each key. |
| [`request-choice.json`](request-choice.json) | `<state>/request-choice.json` | The AI a new request starts on, and the model, effort, and context size last chosen for each AI. The Request tab's picker writes it; write one only to preset the picker. |
| Secrets, below | the Keychain on macOS, `<state>/secrets/` elsewhere | The Slack session and the Devin API token. |

## Secrets

Rotom reads three secrets, never from a file in this repository or from a command line. On macOS
each is a generic password in the Keychain under the service `rotom`; elsewhere, such as on
Prompting Time's cloud instance, each is the file `<state>/secrets/<account>`, which only Rotom's
user may read (`chmod 600`; Rotom refuses a file others can read, and a link).

| Account | Holds | Needed for |
| --- | --- | --- |
| `slack-token` | The Slack web app's session token, `xoxc-…` | Reading and changing Slack |
| `slack-cookie` | The Slack web app's `d` cookie, `xoxd-…`, URL-encoded as the browser shows it | Reading and changing Slack, with the token |
| `devin-token` | A Devin API token (a personal access token or a service user's) | Asking Devin's API for a session's pull request; also set `devin_org` |

To put one in the Keychain, copy the value and run, with the account's name:

```sh
printf 'add-generic-password -U -s rotom -a slack-token -w "%s"\n' "$(pbpaste)" | security -i
```

It pipes the value into `security -i` because `security add-generic-password -w`'s prompt keeps only
128 characters, and the cookie is longer. On Linux:

```sh
mkdir -p ~/.local/state/rotom/secrets
(umask 077 && cat > ~/.local/state/rotom/secrets/slack-token)   # paste, then Ctrl-D
```

Rotom's Sign in to Slack action, in Prompting Time, checks the Slack pair once both are there.

## `request-choice.json`

| Key | What it is |
| --- | --- |
| `ai` | The AI a new request starts on: `claude`, `codex`, or `devin`. Missing, a request starts on the settings' `ai`. |
| `models.<ai>.model` | That AI's model, as its CLI's `--model` takes it. Devin's names carry the thinking level, such as `claude-opus-5-5-medium`. Missing is the CLI's default. |
| `models.<ai>.effort` | The effort, such as `high`, on `claude` and `codex`; Devin takes none. Missing is the CLI's default. |
| `models.<ai>.context_budget` | The context size in tokens at which the agent compacts the conversation: 200000, 300000, 400000, or 500000 on `claude` and `codex`, 50000 to 1000000 on `devin`. Missing is eevee-chat's default. |

## Environment

| Variable | What it changes |
| --- | --- |
| `XDG_STATE_HOME` | The state folder, `$XDG_STATE_HOME/rotom`, when it is an absolute path. |
| `XDG_CACHE_HOME` | The cache folder, `$XDG_CACHE_HOME/rotom` (default `~/.cache/rotom`), when it is an absolute path: the AIs' model lists and Devin page reads, which Rotom makes again. |

Variables named `ROTOM_TEST_…` are for the tests; a release build ignores them.

## Not configuration

Everything else in the state and cache folders is Rotom's own record, which it writes for itself:
tasks, the action log, poll times, requests' chats, the Slack cursor, and the Cua Driver
manifests, which Rotom writes again at each daemon's start. `prompting-time-plugin.json` is Rotom's
manifest for Prompting Time and ships as it is. Claude Code, Codex CLI, and Devin keep their own
logins and settings; set them up with each CLI.

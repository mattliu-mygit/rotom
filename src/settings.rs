//! `get-settings` and `save-settings`: the settings in `<state>/settings.toml`, checked against
//! `schemas/settings.json`, which Prompting Time draws its Settings form from, through
//! `prompting_time_plugin::settings`. A missing key takes the schema's `default`, and a save
//! changes only the keys it is given, keeping comments.

use std::path::Path;
use std::sync::LazyLock;

use prompting_time_plugin::settings::Schema;
use serde_json::Value;

use crate::Result;

/// The first line of a settings file `save-settings` makes.
const HEADER: &str = "# Rotom's settings. Prompting Time's Settings tab saves changes here and keeps your comments.\n";
static SCHEMA: LazyLock<Schema> =
    LazyLock::new(|| Schema::new(include_str!("../schemas/settings.json"), HEADER));

/// The settings `rotom run` and the actions use.
#[derive(Clone)]
pub struct Settings {
    pub poll_minutes: i64,
    /// The Slack workspace's address, without a trailing `/`, such as
    /// `https://example.slack.com`; empty until Matt sets it.
    pub workspace_url: String,
    /// The Devin web app's address, without a trailing `/`, such as `https://app.devin.ai` or
    /// `https://example.devinenterprise.com`.
    pub devin_url: String,
    /// The Devin organization's ID, such as `org-abc123`; None until Matt sets it.
    pub devin_org: Option<String>,
    /// The agent CLI the judge and the drafts run on (`agent.rs`).
    pub ai: Ai,
    /// The model the judge runs on; None is the CLI's own default.
    pub judge_model: Option<String>,
    /// The model the drafts run on; None is the CLI's own default.
    pub draft_model: Option<String>,
}

/// The agent CLIs the `ai` setting offers, by the names the schema shows. Cursor's `agent` isn't
/// one: eevee runs it once only with no tools, and a draft has read-only tools.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ai {
    Claude,
    Devin,
    Codex,
}

impl Ai {
    fn from_name(name: &str) -> Ai {
        match name {
            "Devin" => Ai::Devin,
            "Codex CLI" => Ai::Codex,
            "Claude Code" => Ai::Claude,
            other => panic!("the schema allows no ai {other:?}"),
        }
    }

    /// The name the settings give it, such as `Claude Code`.
    pub fn name(self) -> &'static str {
        match self {
            Ai::Claude => "Claude Code",
            Ai::Devin => "Devin",
            Ai::Codex => "Codex CLI",
        }
    }
}

impl Default for Settings {
    /// The schema's defaults.
    fn default() -> Self {
        from_values(&SCHEMA.defaults())
    }
}

/// `values` once the schema has accepted them.
fn from_values(values: &Value) -> Settings {
    let text = |key: &str| {
        values[key]
            .as_str()
            .unwrap_or_else(|| panic!("the schema makes {key} a string"))
            .to_owned()
    };
    let devin_org = text("devin_org");
    let model = |key: &str| Some(text(key)).filter(|model| !model.is_empty());
    Settings {
        poll_minutes: values["poll_minutes"]
            .as_i64()
            .expect("the schema makes poll_minutes an integer"),
        workspace_url: text("workspace_url").trim_end_matches('/').to_owned(),
        devin_url: text("devin_url").trim_end_matches('/').to_owned(),
        devin_org: (!devin_org.is_empty()).then_some(devin_org),
        ai: Ai::from_name(&text("ai")),
        judge_model: model("judge_model"),
        draft_model: model("draft_model"),
    }
}

/// The settings as one JSON object, for `get-settings`.
pub fn read(state: &Path) -> Result<Value> {
    SCHEMA.read(state)
}

pub fn load(state: &Path) -> Result<Settings> {
    SCHEMA.read(state).map(|values| from_values(&values))
}

/// Saves `changes_json`, the settings to change as one JSON object, such as `{"poll_minutes": 15}`;
/// returns the settings saved.
pub fn save(state: &Path, changes_json: &str) -> Result<Value> {
    SCHEMA.save(state, changes_json)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    const EXAMPLE: &str = include_str!("../examples/settings.toml");

    /// examples/settings.toml loads as Rotom's settings, names every setting the schema has, and
    /// shows each it leaves commented out with the schema's default.
    #[test]
    fn the_example_settings_load_and_show_every_setting_with_its_default() {
        let state = tempfile::tempdir().unwrap();
        fs::write(
            state.path().join(prompting_time_plugin::settings::FILE),
            EXAMPLE,
        )
        .unwrap();
        let loaded = load(state.path()).unwrap();
        assert_eq!(loaded.workspace_url, "https://example.slack.com");
        assert_eq!(loaded.devin_url, "https://example.devinenterprise.com");
        assert_eq!(loaded.devin_org.as_deref(), Some("org-example123"));

        // The commented-out settings, uncommented, are the defaults.
        let commented: Vec<&str> = (EXAMPLE.lines())
            .filter_map(|line| line.strip_prefix("# "))
            .filter(|line| {
                line.split_once(" = ")
                    .is_some_and(|(key, _)| !key.contains(' '))
            })
            .collect();
        let path = state.path().join("commented.toml");
        fs::write(&path, commented.join("\n")).unwrap();
        let commented = eevee_os::settings::Settings::read(&path).unwrap().json();
        let defaults = SCHEMA.defaults();
        for (key, value) in commented.as_object().unwrap() {
            assert_eq!(Some(value), defaults.get(key), "{key}");
        }

        let file = eevee_os::settings::Settings::read(
            &state.path().join(prompting_time_plugin::settings::FILE),
        )
        .unwrap();
        let set = file.json();
        for key in SCHEMA.json()["properties"].as_object().unwrap().keys() {
            assert!(
                set.get(key).is_some() || commented.get(key).is_some(),
                "examples/settings.toml doesn't show {key}"
            );
        }
    }
}

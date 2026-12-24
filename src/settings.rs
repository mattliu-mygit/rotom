//! `get-settings` and `save-settings`: the settings in `<state>/settings.toml`, checked against
//! `schemas/settings.json`, which Prompting Time draws its Settings form from. A missing key takes
//! the schema's `default`. A save rewrites only the lines of the keys it changes, so comments stay.

use std::path::Path;
use std::sync::OnceLock;

use eevee_os::settings;
use jsonschema::Validator;
use serde_json::{Map, Value};

use crate::{Result, state};

const SCHEMA: &str = include_str!("../schemas/settings.json");
/// The first line of a settings file `save-settings` makes.
const HEADER: &str = "# Rotom's settings. Prompting Time's Settings tab saves changes here and keeps your comments.\n";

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
        from_values(&with_defaults(&Value::Null))
    }
}

/// `values` once the schema has accepted them.
fn from_values(values: &Map<String, Value>) -> Settings {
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

fn schema() -> &'static Value {
    static SCHEMA_VALUE: OnceLock<Value> = OnceLock::new();
    SCHEMA_VALUE
        .get_or_init(|| serde_json::from_str(SCHEMA).expect("schemas/settings.json is JSON"))
}

fn validator() -> &'static Validator {
    static VALIDATOR: OnceLock<Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| {
        jsonschema::validator_for(schema()).expect("schemas/settings.json is a JSON Schema")
    })
}

/// Refuses `values` unless they fit the schema, naming each problem, such as
/// `poll_minutes: 2 is less than the minimum of 5`.
fn check(values: &Map<String, Value>, source: &str) -> Result<()> {
    let values = Value::Object(values.clone());
    let problems: Vec<String> = validator()
        .iter_errors(&values)
        .map(|error| {
            let path = error.instance_path().to_string();
            match path.trim_start_matches('/') {
                "" => error.to_string(),
                key => format!("{key}: {error}"),
            }
        })
        .collect();
    if problems.is_empty() {
        Ok(())
    } else {
        Err(format!("{source}: {}", problems.join("; ")))
    }
}

/// The schema's defaults under `file`'s values, such as `{"poll_minutes": 15}`. A value JSON reads
/// from TOML that the schema doesn't allow, such as a table, is refused by the check.
fn with_defaults(file: &Value) -> Map<String, Value> {
    let mut values: Map<String, Value> = schema()["properties"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(key, property)| Some((key.clone(), property.get("default")?.clone())))
        .collect();
    if let Some(file) = file.as_object() {
        values.extend(file.clone());
    }
    values
}

/// The settings as one JSON object, for `get-settings`.
pub fn read(state: &Path) -> Result<Value> {
    checked_values(state).map(Value::Object)
}

fn checked_values(state: &Path) -> Result<Map<String, Value>> {
    let path = state.join(state::SETTINGS);
    let file = settings::Settings::read(&path).map_err(|error| error.to_string())?;
    let values = with_defaults(&file.json());
    check(&values, &path.display().to_string())?;
    Ok(values)
}

pub fn load(state: &Path) -> Result<Settings> {
    checked_values(state).map(|values| from_values(&values))
}

/// Saves `changes_json`, the settings to change as one JSON object, such as `{"poll_minutes": 15}`,
/// once the changes and the settings they give all fit the schema; returns the settings saved.
/// Of two saves at once, such as from Prompting Time and a terminal, neither loses the other's
/// change (`eevee_os::settings`).
pub fn save(state: &Path, changes_json: &str) -> Result<Value> {
    let changes: Value = serde_json::from_str(changes_json)
        .map_err(|error| format!("the settings are not JSON: {error}"))?;
    let Value::Object(changes) = changes else {
        return Err("the settings must be one JSON object".into());
    };
    check(&changes, "the settings")?;
    let path = state.join(state::SETTINGS);
    let mut file = settings::Settings::read(&path).map_err(|error| error.to_string())?;
    file.set(&[], &Value::Object(changes))?;
    // The first save writes a file that says what it is; one another save made meanwhile is
    // saved to as any other.
    let made = !path.exists()
        && eevee_os::fs::write_new(&path, format!("{HEADER}{file}").as_bytes(), 0o600).is_ok();
    if !made {
        file.save(&path, |values| {
            check(&with_defaults(values), "the settings")
        })
        .map_err(|error| error.to_string())?;
    }
    Ok(Value::Object(with_defaults(&file.json())))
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
        fs::write(state.path().join(state::SETTINGS), EXAMPLE).unwrap();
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
        let commented = settings::Settings::read(&path).unwrap().json();
        let defaults = with_defaults(&Value::Null);
        for (key, value) in commented.as_object().unwrap() {
            assert_eq!(Some(value), defaults.get(key), "{key}");
        }

        let file = settings::Settings::read(&state.path().join(state::SETTINGS)).unwrap();
        let set = file.json();
        for key in schema()["properties"].as_object().unwrap().keys() {
            assert!(
                set.get(key).is_some() || commented.get(key).is_some(),
                "examples/settings.toml doesn't show {key}"
            );
        }
    }
}

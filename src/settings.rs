//! `get-settings` and `save-settings`: the settings in `<state>/settings.toml`, checked against
//! `schemas/settings.json`, which Prompting Time draws its Settings form from. A missing key takes
//! the schema's `default`. A save rewrites only the lines of the keys it changes, so comments stay.

use std::path::Path;
use std::sync::OnceLock;
use std::{fs, io};

use jsonschema::Validator;
use serde_json::{Map, Value};
use toml_edit::{DocumentMut, Item};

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
        from_values(&values(None))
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

/// The settings file, or None when there is none yet.
fn document(path: &Path) -> Result<Option<DocumentMut>> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("can't read {}: {error}", path.display())),
    };
    text.parse()
        .map(Some)
        .map_err(|error| format!("{} is not TOML: {error}", path.display()))
}

/// The schema's defaults under the file's values. A value TOML holds that JSON can't, such as a
/// date or a table, reads as null, which the schema then refuses.
fn values(document: Option<&DocumentMut>) -> Map<String, Value> {
    let mut values: Map<String, Value> = schema()["properties"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(key, property)| Some((key.clone(), property.get("default")?.clone())))
        .collect();
    for (key, item) in document.into_iter().flat_map(DocumentMut::iter) {
        let value = match item.as_value() {
            Some(toml_edit::Value::Integer(number)) => Value::from(*number.value()),
            Some(toml_edit::Value::Float(number)) => Value::from(*number.value()),
            Some(toml_edit::Value::String(text)) => Value::from(text.value().as_str()),
            Some(toml_edit::Value::Boolean(flag)) => Value::from(*flag.value()),
            _ => Value::Null,
        };
        values.insert(key.to_owned(), value);
    }
    values
}

/// The settings as one JSON object, for `get-settings`.
pub fn read(state: &Path) -> Result<Value> {
    checked_values(state).map(Value::Object)
}

fn checked_values(state: &Path) -> Result<Map<String, Value>> {
    let path = state.join(state::SETTINGS);
    let values = values(document(&path)?.as_ref());
    check(&values, &path.display().to_string())?;
    Ok(values)
}

pub fn load(state: &Path) -> Result<Settings> {
    checked_values(state).map(|values| from_values(&values))
}

/// Saves `changes_json`, the settings to change as one JSON object, such as `{"poll_minutes": 15}`,
/// once the changes and the settings they give all fit the schema; returns the settings saved.
///
/// Two saves at the same moment, such as from Prompting Time and a terminal, can each keep only
/// their own change, since neither locks the file; add a lock if something other than the
/// Settings tab starts saving.
pub fn save(state: &Path, changes_json: &str) -> Result<Value> {
    let changes: Value = serde_json::from_str(changes_json)
        .map_err(|error| format!("the settings are not JSON: {error}"))?;
    let Value::Object(changes) = changes else {
        return Err("the settings must be one JSON object".into());
    };
    check(&changes, "the settings")?;
    let path = state.join(state::SETTINGS);
    let existing = document(&path)?;
    let header = if existing.is_some() { "" } else { HEADER };
    let mut document = existing.unwrap_or_default();
    for (key, value) in &changes {
        set(&mut document, key, value)?;
    }
    let values = values(Some(&document));
    check(&values, "the settings")?;
    eevee_os::fs::write_atomic(&path, format!("{header}{document}").as_bytes())
        .map_err(|error| format!("can't write {}: {error}", path.display()))?;
    Ok(Value::Object(values))
}

/// Sets `key` to `value`, keeping the comments around its line.
fn set(document: &mut DocumentMut, key: &str, value: &Value) -> Result<()> {
    let new = if let Some(number) = value.as_i64() {
        toml_edit::Value::from(number)
    } else if let Some(text) = value.as_str() {
        toml_edit::Value::from(text)
    } else if let Some(flag) = value.as_bool() {
        toml_edit::Value::from(flag)
    } else {
        return Err(format!("Rotom can't save {key} = {value} in settings.toml"));
    };
    match document.get_mut(key).and_then(Item::as_value_mut) {
        Some(old) => {
            let decor = old.decor().clone();
            *old = new;
            *old.decor_mut() = decor;
        }
        None => {
            document.insert(key, Item::Value(new));
        }
    }
    Ok(())
}

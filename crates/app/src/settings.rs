//! Trice's settings, under the names of the environment variables that
//! override them.
//!
//! The instance started at login sees no shell variables, so settings live
//! where it can find them: API keys in the system keychain (Windows
//! Credential Manager, macOS Keychain), everything else in `settings.json`
//! in Trice's folder. A set environment variable still wins, for
//! development and for trying a model once.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use crate::Paths;

/// Settings kept in the keychain.
const SECRETS: [&str; 2] = ["ANTHROPIC_API_KEY", "OPENAI_API_KEY"];

/// Every setting, with what it does.
pub const ALL: [(&str, &str); 5] = [
    (
        "ANTHROPIC_API_KEY",
        "Claude API key; answers come from Claude",
    ),
    (
        "OPENAI_API_KEY",
        "API key for OpenAI or a service with the same API",
    ),
    (
        "OPENAI_BASE_URL",
        "address of such a service, such as a local model",
    ),
    ("TRICE_MODEL", "the model to ask"),
    ("TRICE_HOTKEY", "the gesture key, such as ctrl+alt+space"),
];

/// The keychain service Trice's keys are stored under.
const KEYCHAIN: &str = "Trice";

/// Where a setting's value came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Environment,
    Saved,
}

/// The value of setting `name`, if any.
pub fn get(paths: &Paths, name: &str) -> Option<String> {
    lookup(paths, name).map(|(value, _)| value)
}

/// The value of setting `name` and where it came from.
pub fn lookup(paths: &Paths, name: &str) -> Option<(String, Source)> {
    let set = |value: String| Some(value).filter(|v| !v.trim().is_empty());
    if let Some(value) = std::env::var(name).ok().and_then(set) {
        return Some((value, Source::Environment));
    }
    let saved = match SECRETS.contains(&name) {
        true => keychain(name)?.get_password().ok(),
        false => read(&paths.settings).remove(name),
    };
    saved.and_then(set).map(|value| (value, Source::Saved))
}

/// Saves setting `name`. An empty value removes it.
pub fn set(paths: &Paths, name: &str, value: &str) -> Result<(), String> {
    if !ALL.iter().any(|(known, _)| *known == name) {
        let names: Vec<&str> = ALL.iter().map(|(n, _)| *n).collect();
        return Err(format!(
            "{name} is not a setting; the settings are {}",
            names.join(", ")
        ));
    }
    let value = value.trim();
    if SECRETS.contains(&name) {
        let entry = keychain(name).ok_or("the system keychain cannot be used")?;
        let saved = match value.is_empty() {
            true => match entry.delete_credential() {
                Err(keyring::Error::NoEntry) => Ok(()),
                other => other,
            },
            false => entry.set_password(value),
        };
        return saved.map_err(|e| format!("the system keychain refused: {e}"));
    }
    let mut settings = read(&paths.settings);
    match value.is_empty() {
        true => settings.remove(name),
        false => settings.insert(name.to_owned(), value.to_owned()),
    };
    write(&paths.settings, &settings)
}

/// Shows a secret's last four characters only.
pub fn masked(name: &str, value: &str) -> String {
    if !SECRETS.contains(&name) {
        return value.to_owned();
    }
    let tail: String = value
        .chars()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("…{tail}")
}

fn keychain(name: &str) -> Option<keyring::Entry> {
    keyring::Entry::new(KEYCHAIN, name).ok()
}

fn read(file: &Path) -> BTreeMap<String, String> {
    fs::read_to_string(file)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn write(file: &Path, settings: &BTreeMap<String, String>) -> Result<(), String> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    fs::write(file, text + "\n").map_err(|e| format!("cannot write {}: {e}", file.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_settings_are_saved_in_the_file_and_removed_when_empty() {
        let folder = std::env::temp_dir().join(format!("trice-settings-{}", std::process::id()));
        let paths = Paths::in_folder(&folder);
        let _ = fs::remove_dir_all(&folder);
        set(&paths, "OPENAI_BASE_URL", " http://localhost:11434/v1 ").unwrap();
        assert_eq!(
            read(&paths.settings)
                .get("OPENAI_BASE_URL")
                .map(String::as_str),
            Some("http://localhost:11434/v1")
        );
        set(&paths, "OPENAI_BASE_URL", "").unwrap();
        assert!(read(&paths.settings).is_empty());
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn unknown_settings_are_refused_with_the_known_ones() {
        let paths = Paths::in_folder(Path::new("unused"));
        let error = set(&paths, "TRICE_COLOR", "blue").unwrap_err();
        assert!(error.contains("TRICE_HOTKEY"));
    }

    #[test]
    fn secrets_show_only_their_end() {
        assert_eq!(masked("ANTHROPIC_API_KEY", "sk-ant-abcdef1234"), "…1234");
        assert_eq!(masked("TRICE_MODEL", "claude-opus-5-5"), "claude-opus-5-5");
    }
}

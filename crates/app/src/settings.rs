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

use trice_core::{Autonomy, Place};

use crate::Paths;

/// Settings kept in the keychain.
const SECRETS: [&str; 2] = ["ANTHROPIC_API_KEY", "OPENAI_API_KEY"];

/// Every setting, with what it does.
pub const ALL: [(&str, &str); 7] = [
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
    (
        "TRICE_AUTONOMY",
        "how much Trice does on its own: look, ask (the default) or autopilot",
    ),
    (
        "TRICE_PLACE",
        "where Trice works: view (the default) or background, off the mouse and keyboard",
    ),
];

/// What `TRICE_AUTONOMY` must be.
const AUTONOMIES: &str = "look (Trice changes nothing), ask (it asks before \
    anything that reaches others or cannot be undone) or autopilot (it asks only \
    before what cannot be undone)";

/// How much Trice does on its own: what `TRICE_AUTONOMY` says, asking
/// first where it says nothing. The error says what it must be instead.
pub fn autonomy(paths: &Paths) -> Result<Autonomy, String> {
    match get(paths, "TRICE_AUTONOMY") {
        None => Ok(Autonomy::default()),
        Some(name) => Autonomy::named(&name)
            .ok_or_else(|| format!("TRICE_AUTONOMY {name:?} must be {AUTONOMIES}")),
    }
}

/// What `TRICE_PLACE` must be.
const PLACES: &str = "view (Trice may take the mouse and the keyboard) or background \
    (Trice works only through the apps' own controls, unless you lend it the screen)";

/// Where Trice works: what `TRICE_PLACE` says, in view where it says nothing.
/// The error says what it must be instead.
pub fn place(paths: &Paths) -> Result<Place, String> {
    match get(paths, "TRICE_PLACE") {
        None => Ok(Place::default()),
        Some(name) => {
            Place::named(&name).ok_or_else(|| format!("TRICE_PLACE {name:?} must be {PLACES}"))
        }
    }
}

/// Where Trice works for a job of the panel or the Island, where a wrong
/// setting must not give it the mouse and the keyboard: a value Trice does
/// not understand is read as the background, and `Some` says so, in words
/// for the user.
pub fn place_safely(paths: &Paths) -> (Place, Option<String>) {
    safe(place(paths))
}

fn safe(read: Result<Place, String>) -> (Place, Option<String>) {
    match read {
        Ok(place) => (place, None),
        Err(why) => (
            Place::Background,
            Some(format!(
                "{why}. Until it is fixed, Trice works in the background."
            )),
        ),
    }
}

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
    if name == "TRICE_AUTONOMY" && !value.is_empty() && Autonomy::named(value).is_none() {
        return Err(format!("TRICE_AUTONOMY must be {AUTONOMIES}"));
    }
    if name == "TRICE_PLACE" && !value.is_empty() && Place::named(value).is_none() {
        return Err(format!("TRICE_PLACE must be {PLACES}"));
    }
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
    fn autonomy_is_saved_only_by_one_of_its_names() {
        let folder = std::env::temp_dir().join(format!("trice-autonomy-{}", std::process::id()));
        let paths = Paths::in_folder(&folder);
        let _ = fs::remove_dir_all(&folder);
        assert_eq!(autonomy(&paths), Ok(Autonomy::AskFirst));
        let refused = set(&paths, "TRICE_AUTONOMY", "everything").unwrap_err();
        assert!(refused.contains("autopilot"), "{refused}");
        set(&paths, "TRICE_AUTONOMY", "Autopilot").unwrap();
        assert_eq!(autonomy(&paths), Ok(Autonomy::Autopilot));
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn place_is_saved_only_by_one_of_its_names() {
        let folder = std::env::temp_dir().join(format!("trice-place-{}", std::process::id()));
        let paths = Paths::in_folder(&folder);
        let _ = fs::remove_dir_all(&folder);
        assert_eq!(place(&paths), Ok(Place::InView));
        let refused = set(&paths, "TRICE_PLACE", "away").unwrap_err();
        assert!(refused.contains("background"), "{refused}");
        set(&paths, "TRICE_PLACE", "Background").unwrap();
        assert_eq!(place(&paths), Ok(Place::Background));
        set(&paths, "TRICE_PLACE", "").unwrap();
        assert_eq!(place(&paths), Ok(Place::InView));
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_place_that_is_not_understood_is_the_background() {
        let (place, note) = safe(Err("TRICE_PLACE \"backgroud\" must be background".into()));
        assert_eq!(place, Place::Background);
        let note = note.unwrap();
        assert!(
            note.contains("backgroud") && note.contains("in the background"),
            "{note}"
        );
        assert_eq!(safe(Ok(Place::InView)), (Place::InView, None));
    }

    #[test]
    fn secrets_show_only_their_end() {
        assert_eq!(masked("ANTHROPIC_API_KEY", "sk-ant-abcdef1234"), "…1234");
        assert_eq!(masked("TRICE_MODEL", "claude-opus-5-5"), "claude-opus-5-5");
    }
}

//! Presses a key or a shortcut in an app.

wit_bindgen::generate!({ world: "verb", path: "../../../wit" });

use trice::verb::desktop;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    keys: String,
}

struct PressKeys;

impl Guest for PressKeys {
    fn run(input: String) -> Result<String, String> {
        let Input { keys } =
            serde_json::from_str(&input).map_err(|e| format!("Expected {{\"keys\": ...}}: {e}"))?;
        desktop::press(&keys)
    }
}

export!(PressKeys);

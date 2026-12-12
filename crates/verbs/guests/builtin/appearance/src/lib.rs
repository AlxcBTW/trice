//! Switches the computer between light and dark mode, or says which is on.

wit_bindgen::generate!({ world: "verb", path: "../../../wit" });

use serde::Deserialize;
use trice::verb::desktop;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    dark: Option<bool>,
}

struct Appearance;

impl Guest for Appearance {
    fn run(input: String) -> Result<String, String> {
        let Input { dark } = serde_json::from_str(&input)
            .map_err(|e| format!("Expected {{\"dark\": true or false}}: {e}"))?;
        desktop::appearance(dark)
    }
}

export!(Appearance);

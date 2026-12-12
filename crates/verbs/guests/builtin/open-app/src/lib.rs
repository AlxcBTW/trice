//! Opens an installed app by its name.

wit_bindgen::generate!({ world: "verb", path: "../../../wit" });

use trice::verb::desktop;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    name: String,
}

struct OpenApp;

impl Guest for OpenApp {
    fn run(input: String) -> Result<String, String> {
        let Input { name } =
            serde_json::from_str(&input).map_err(|e| format!("Expected {{\"name\": ...}}: {e}"))?;
        let opened = desktop::open_app(&name)?;
        let mut told = format!("Opened {opened}.");
        // The window it opens with, once it shows; none is no failure.
        if let Ok(look) = desktop::look(Some(&opened), None) {
            told.push('\n');
            told.push_str(&look);
        }
        Ok(told)
    }
}

export!(OpenApp);

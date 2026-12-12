//! Types text where the user was working.

wit_bindgen::generate!({ world: "verb", path: "../../../wit" });

use trice::verb::desktop;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    text: String,
}

struct Write;

impl Guest for Write {
    fn run(input: String) -> Result<String, String> {
        let Input { text } =
            serde_json::from_str(&input).map_err(|e| format!("Expected {{\"text\": ...}}: {e}"))?;
        let app = desktop::write(&text)?;
        Ok(format!("Wrote it in {app}."))
    }
}

export!(Write);

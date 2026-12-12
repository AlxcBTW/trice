//! Reminds the user of something at a moment they name.

wit_bindgen::generate!({ world: "verb", path: "../../../wit" });

use trice::verb::desktop;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    at: String,
    text: String,
}

struct Remind;

impl Guest for Remind {
    fn run(input: String) -> Result<String, String> {
        let Input { at, text } = serde_json::from_str(&input)
            .map_err(|e| format!("Expected {{\"at\": ..., \"text\": ...}}: {e}"))?;
        let when = desktop::remind(&at, &text)?;
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        Ok(format!("Reminder set for {when}: {text}."))
    }
}

export!(Remind);

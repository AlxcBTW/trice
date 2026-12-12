//! Reads an app's window for the model.

wit_bindgen::generate!({ world: "verb", path: "../../../wit" });

use trice::verb::desktop;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    app: Option<String>,
}

struct LookAtApp;

impl Guest for LookAtApp {
    fn run(input: String) -> Result<String, String> {
        let Input { app } =
            serde_json::from_str(&input).map_err(|e| format!("Expected {{\"app\": ...}}: {e}"))?;
        desktop::look(app.as_deref())
    }
}

export!(LookAtApp);

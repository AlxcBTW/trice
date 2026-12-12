//! Clicks a point in the latest picture of an app's window.

wit_bindgen::generate!({ world: "verb", path: "../../../wit" });

use trice::verb::desktop;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    x: u32,
    y: u32,
    what: String,
}

struct ClickAt;

impl Guest for ClickAt {
    fn run(input: String) -> Result<String, String> {
        let Input { x, y, what } = serde_json::from_str(&input).map_err(|e| {
            format!("Expected {{\"x\": a number, \"y\": a number, \"what\": text}}: {e}")
        })?;
        desktop::click_at(x, y, &what)
    }
}

export!(ClickAt);

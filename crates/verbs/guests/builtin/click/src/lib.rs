//! Clicks a control of the latest look.

wit_bindgen::generate!({ world: "verb", path: "../../../wit" });

use trice::verb::desktop;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    control: u32,
}

struct Click;

impl Guest for Click {
    fn run(input: String) -> Result<String, String> {
        let Input { control } = serde_json::from_str(&input)
            .map_err(|e| format!("Expected {{\"control\": a number}}: {e}"))?;
        desktop::click(control)
    }
}

export!(Click);

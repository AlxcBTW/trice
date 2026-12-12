//! Stops a routine: the inverse of repeat.

wit_bindgen::generate!({ world: "verb", path: "../../../wit" });

use trice::verb::desktop;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    about: String,
}

struct StopRepeating;

impl Guest for StopRepeating {
    fn run(input: String) -> Result<String, String> {
        let Input { about } = serde_json::from_str(&input)
            .map_err(|e| format!("Expected {{\"about\": ...}}: {e}"))?;
        let stopped = desktop::stop_repeating(&about)?;
        Ok(format!("Stopped the routine: {stopped}."))
    }
}

export!(StopRepeating);

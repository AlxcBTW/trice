//! Says what time it is somewhere else. Verbs have no clock of their own,
//! so Trice reads it and works out the time there.

wit_bindgen::generate!({ world: "verb", path: "../../../wit" });

use serde::Deserialize;
use trice::verb::desktop;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    zone: String,
}

struct Clock;

impl Guest for Clock {
    fn run(input: String) -> Result<String, String> {
        let Input { zone } = serde_json::from_str(&input)
            .map_err(|e| format!("Expected {{\"zone\": \"Asia/Tokyo\"}}: {e}"))?;
        desktop::time_in(&zone)
    }
}

export!(Clock);

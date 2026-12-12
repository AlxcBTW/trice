//! Reads and changes how loud the speakers or headphones are. Trice says
//! what the volume was, so the model can set it back.

wit_bindgen::generate!({ world: "verb", path: "../../../wit" });

use serde::Deserialize;
use trice::verb::desktop::{self, Loudness};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    level: Option<i64>,
    change: Option<i64>,
    muted: Option<bool>,
}

struct Volume;

impl Guest for Volume {
    fn run(input: String) -> Result<String, String> {
        let Input {
            level,
            change,
            muted,
        } = serde_json::from_str(&input).map_err(|e| {
            format!("Expected {{\"level\": ..., \"change\": ..., \"muted\": ...}}: {e}")
        })?;
        let loudness = match (level, change) {
            (Some(_), Some(_)) => return Err("Give a level or a change, not both.".into()),
            (Some(level), None) => Some(Loudness::To(
                u8::try_from(level)
                    .ok()
                    .filter(|level| *level <= 100)
                    .ok_or("Use a level from 0 to 100.")?,
            )),
            (None, Some(change)) => Some(Loudness::By(change.clamp(-100, 100) as i8)),
            (None, None) => None,
        };
        desktop::volume(loudness, muted)
    }
}

export!(Volume);

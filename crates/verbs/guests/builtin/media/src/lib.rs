//! Plays, pauses and skips what plays, or says what plays and where.

wit_bindgen::generate!({ world: "verb", path: "../../../wit" });

use serde::Deserialize;
use trice::verb::desktop::{self, Playback};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    act: Option<String>,
}

struct Media;

impl Guest for Media {
    fn run(input: String) -> Result<String, String> {
        let Input { act } = serde_json::from_str(&input)
            .map_err(|e| format!("Expected {{\"act\": \"pause\"}}: {e}"))?;
        let act = match act.as_deref().map(str::trim) {
            None => None,
            Some("play") => Some(Playback::Play),
            Some("pause" | "stop") => Some(Playback::Pause),
            Some("next") => Some(Playback::Next),
            Some("previous") => Some(Playback::Previous),
            Some(other) => {
                return Err(format!(
                    "{other} is not something media can do; use play, pause, next or previous."
                ));
            }
        };
        desktop::media(act)
    }
}

export!(Media);

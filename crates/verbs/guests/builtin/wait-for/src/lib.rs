//! Waits for a state of an app's window.

wit_bindgen::generate!({ world: "verb", path: "../../../wit" });

use trice::verb::desktop;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    until: Until,
    words: Option<String>,
    seconds: Option<u32>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Until {
    Appears,
    Gone,
    Title,
}

struct WaitFor;

impl Guest for WaitFor {
    fn run(input: String) -> Result<String, String> {
        let Input {
            until,
            words,
            seconds,
        } = serde_json::from_str(&input).map_err(|e| {
            format!(
                "Expected {{\"until\": \"appears\", \"gone\" or \"title\", \"words\": ...}}: {e}"
            )
        })?;
        let until = match until {
            Until::Appears => desktop::Awaiting::Appears,
            Until::Gone => desktop::Awaiting::Gone,
            Until::Title => desktop::Awaiting::Title,
        };
        desktop::wait_for(until, words.as_deref(), seconds.unwrap_or(10))
    }
}

export!(WaitFor);

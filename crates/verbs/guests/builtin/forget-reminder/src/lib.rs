//! Forgets a reminder that is still waiting: the inverse of remind.

wit_bindgen::generate!({ world: "verb", path: "../../../wit" });

use trice::verb::desktop;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    about: String,
}

struct ForgetReminder;

impl Guest for ForgetReminder {
    fn run(input: String) -> Result<String, String> {
        let Input { about } = serde_json::from_str(&input)
            .map_err(|e| format!("Expected {{\"about\": ...}}: {e}"))?;
        let forgotten = desktop::forget_reminder(&about)?;
        Ok(format!("Forgot the reminder: {forgotten}."))
    }
}

export!(ForgetReminder);

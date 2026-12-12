//! Runs a command in the computer's own shell.

wit_bindgen::generate!({ world: "verb", path: "../../../wit" });

use trice::verb::desktop;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    command: String,
}

struct RunCommand;

impl Guest for RunCommand {
    fn run(input: String) -> Result<String, String> {
        let Input { command } = serde_json::from_str(&input)
            .map_err(|e| format!("Expected {{\"command\": ...}}: {e}"))?;
        desktop::run_command(&command)
    }
}

export!(RunCommand);

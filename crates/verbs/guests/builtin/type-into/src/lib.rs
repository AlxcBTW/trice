//! Puts text into a field of the latest look.

wit_bindgen::generate!({ world: "verb", path: "../../../wit" });

use trice::verb::desktop;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    control: u32,
    text: String,
}

struct TypeInto;

impl Guest for TypeInto {
    fn run(input: String) -> Result<String, String> {
        let Input { control, text } = serde_json::from_str(&input)
            .map_err(|e| format!("Expected {{\"control\": a number, \"text\": ...}}: {e}"))?;
        desktop::type_into(control, &text)
    }
}

export!(TypeInto);

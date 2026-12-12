//! Opens a web page in the user's browser.

wit_bindgen::generate!({ world: "verb", path: "../../../wit" });

use trice::verb::desktop;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    url: String,
}

struct OpenLink;

impl Guest for OpenLink {
    fn run(input: String) -> Result<String, String> {
        let Input { url } =
            serde_json::from_str(&input).map_err(|e| format!("Expected {{\"url\": ...}}: {e}"))?;
        desktop::open_link(&url)?;
        Ok(format!("Opened {url}."))
    }
}

export!(OpenLink);

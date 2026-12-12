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
        Ok(format!("Opened {}.", site(&url)))
    }
}

/// The site an address belongs to, which says enough: "example.com" for
/// `https://www.example.com/a?b=c`.
fn site(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    host.strip_prefix("www.").unwrap_or(host)
}

export!(OpenLink);

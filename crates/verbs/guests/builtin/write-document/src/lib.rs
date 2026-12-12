//! Writes a document.

wit_bindgen::generate!({ world: "verb", path: "../../../wit" });

use trice::verb::desktop;

struct WriteDocument;

impl Guest for WriteDocument {
    fn run(input: String) -> Result<String, String> {
        // The host checks every field; the guest only passes the request on.
        let request: serde_json::Value = serde_json::from_str(&input)
            .map_err(|e| format!("Expected {{\"path\": ..., \"text\": ...}}: {e}"))?;
        desktop::write_document(&request.to_string())
    }
}

export!(WriteDocument);

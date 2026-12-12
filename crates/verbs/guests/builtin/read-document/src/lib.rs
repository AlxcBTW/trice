//! Reads a document for the model.

wit_bindgen::generate!({ world: "verb", path: "../../../wit" });

use trice::verb::desktop;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    path: String,
    pages: Option<String>,
    sheet: Option<String>,
    rows: Option<String>,
}

struct ReadDocument;

impl Guest for ReadDocument {
    fn run(input: String) -> Result<String, String> {
        let Input {
            path,
            pages,
            sheet,
            rows,
        } = serde_json::from_str(&input).map_err(|e| {
            format!("Expected {{\"path\": ..., \"pages\": ..., \"sheet\": ..., \"rows\": ...}}: {e}")
        })?;
        desktop::read_document(
            &path,
            pages.as_deref(),
            sheet.as_deref(),
            rows.as_deref(),
        )
    }
}

export!(ReadDocument);

//! Makes or changes a spreadsheet.

wit_bindgen::generate!({ world: "verb", path: "../../../wit" });

use trice::verb::desktop;

struct EditSpreadsheet;

impl Guest for EditSpreadsheet {
    fn run(input: String) -> Result<String, String> {
        // The host checks every field; the guest only passes the request on.
        let request: serde_json::Value = serde_json::from_str(&input)
            .map_err(|e| format!("Expected {{\"path\": ..., \"edits\": [...]}}: {e}"))?;
        desktop::edit_spreadsheet(&request.to_string())
    }
}

export!(EditSpreadsheet);

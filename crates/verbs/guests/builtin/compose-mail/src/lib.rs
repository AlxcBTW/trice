//! Writes a mail as a draft in the user's mail app. The user sends it, so
//! nothing leaves the machine until they do.

wit_bindgen::generate!({ world: "verb", path: "../../../wit" });

use trice::verb::desktop;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    #[serde(default)]
    to: Vec<String>,
    #[serde(default)]
    subject: String,
    #[serde(default)]
    body: String,
}

struct ComposeMail;

impl Guest for ComposeMail {
    fn run(input: String) -> Result<String, String> {
        let Input { to, subject, body } = serde_json::from_str(&input).map_err(|e| {
            format!("Expected {{\"to\": [...], \"subject\": ..., \"body\": ...}}: {e}")
        })?;
        let to: Vec<String> = to.iter().map(|address| address.trim().to_owned()).collect();
        desktop::compose_mail(&to, &subject, &body)?;
        Ok(match to.as_slice() {
            [] => {
                "Opened a draft in the mail app; the user adds the recipients and sends it.".into()
            }
            [one] => {
                format!("Opened a draft to {one} in the mail app, for the user to check and send.")
            }
            [first @ .., last] => format!(
                "Opened a draft to {} and {last} in the mail app, for the user to check and send.",
                first.join(", ")
            ),
        })
    }
}

export!(ComposeMail);

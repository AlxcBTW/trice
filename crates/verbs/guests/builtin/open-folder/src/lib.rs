//! Opens one of the user's own folders. Only these seven can be named, so
//! a verb cannot open a path the user did not mean.

wit_bindgen::generate!({ world: "verb", path: "../../../wit" });

use serde::Deserialize;
use trice::verb::desktop::{self, Folder};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    folder: String,
}

struct OpenFolder;

impl Guest for OpenFolder {
    fn run(input: String) -> Result<String, String> {
        let Input { folder } = serde_json::from_str(&input)
            .map_err(|e| format!("Expected {{\"folder\": \"downloads\"}}: {e}"))?;
        let (meant, called) = match folder.trim().to_lowercase().as_str() {
            "home" => (Folder::Home, "your home folder"),
            "desktop" => (Folder::Desktop, "the Desktop folder"),
            "documents" => (Folder::Documents, "the Documents folder"),
            "downloads" => (Folder::Downloads, "the Downloads folder"),
            "pictures" => (Folder::Pictures, "the Pictures folder"),
            "music" => (Folder::Music, "the Music folder"),
            "videos" => (Folder::Videos, "the Videos folder"),
            _ => {
                return Err(format!(
                    "{folder} is not a folder Trice can open; it opens home, desktop, \
                     documents, downloads, pictures, music and videos."
                ));
            }
        };
        desktop::open_folder(meant)?;
        Ok(format!("Opened {called}."))
    }
}

export!(OpenFolder);

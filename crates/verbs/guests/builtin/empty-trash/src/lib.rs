//! Empties the trash for good, once the user has said yes.

wit_bindgen::generate!({ world: "verb", path: "../../../wit" });

use trice::verb::desktop;

struct EmptyTrash;

impl Guest for EmptyTrash {
    fn run(_input: String) -> Result<String, String> {
        desktop::empty_trash()
    }
}

export!(EmptyTrash);

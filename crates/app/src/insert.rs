//! Puts text where the user is working. Short text on one line is typed.
//! Anything else is pasted through the clipboard: a typed line break
//! presses Enter, which sends the message in a chat app, and long text
//! types visibly slowly in some apps.

use std::thread;
use std::time::Duration;

use arboard::Clipboard;
use enigo::{Direction, Enigo, Key, Keyboard, Settings};

/// Longer text is pasted.
const TYPE_AT_MOST: usize = 160;

/// How long the app gets to read the clipboard before the user's own text
/// goes back on it.
const RESTORE_AFTER: Duration = Duration::from_millis(500);

pub struct Inserter {
    keyboard: Enigo,
}

impl Inserter {
    pub fn new() -> Result<Self, String> {
        let keyboard = Enigo::new(&Settings::default())
            .map_err(|e| format!("cannot simulate the keyboard: {e}"))?;
        Ok(Self { keyboard })
    }

    /// Inserts `text` into the focused app. `held` keys are let go of first:
    /// the user may still hold the gesture's modifiers, which would turn
    /// typing into shortcuts.
    pub fn insert(&mut self, text: &str, held: &[Key]) -> Result<(), String> {
        for key in held {
            self.keyboard
                .key(*key, Direction::Release)
                .map_err(|e| e.to_string())?;
        }
        if must_paste(text) {
            return self.paste(text);
        }
        self.keyboard.text(text).or_else(|typing| {
            self.paste(text)
                .map_err(|pasting| format!("{typing}; pasting failed too: {pasting}"))
        })
    }

    /// Pastes `text`, then puts the clipboard's earlier text back.
    fn paste(&mut self, text: &str) -> Result<(), String> {
        let mut clipboard = Clipboard::new().map_err(|e| e.to_string())?;
        // Only text can be put back. Other content, such as an image, is lost.
        let earlier = clipboard.get_text().ok();
        set_unrecorded(&mut clipboard, text)?;
        drop(clipboard);
        let pressed = self.press_paste();
        let pasted = text.to_owned();
        thread::spawn(move || {
            thread::sleep(RESTORE_AFTER);
            if let Some(earlier) = earlier {
                restore(&pasted, &earlier);
            }
        });
        pressed
    }

    fn press_paste(&mut self) -> Result<(), String> {
        #[cfg(target_os = "macos")]
        let (modifier, v) = (Key::Meta, Key::Unicode('v'));
        #[cfg(target_os = "windows")]
        let (modifier, v) = (Key::Control, Key::V);
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let (modifier, v) = (Key::Control, Key::Unicode('v'));

        let keys = &mut self.keyboard;
        keys.key(modifier, Direction::Press)
            .map_err(|e| e.to_string())?;
        let pressed = keys.key(v, Direction::Click);
        let released = keys.key(modifier, Direction::Release);
        pressed.and(released).map_err(|e| e.to_string())
    }
}

fn must_paste(text: &str) -> bool {
    text.contains(['\n', '\r']) || text.chars().count() > TYPE_AT_MOST
}

/// Puts `earlier` back unless the user copied something new meanwhile.
fn restore(pasted: &str, earlier: &str) {
    let Ok(mut clipboard) = Clipboard::new() else {
        return;
    };
    if clipboard.get_text().is_ok_and(|now| now == pasted) {
        let _ = set_unrecorded(&mut clipboard, earlier);
    }
}

/// Sets clipboard text that clipboard history tools do not keep.
fn set_unrecorded(clipboard: &mut Clipboard, text: &str) -> Result<(), String> {
    let set = clipboard.set();
    #[cfg(target_os = "windows")]
    let set = {
        use arboard::SetExtWindows;
        set.exclude_from_history().exclude_from_cloud()
    };
    #[cfg(target_os = "macos")]
    let set = {
        use arboard::SetExtApple;
        set.exclude_from_history()
    };
    set.text(text).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_single_lines_are_typed_and_the_rest_pasted() {
        assert!(!must_paste("Thursday at 3 works for me."));
        assert!(must_paste("Hi Sam,\nThursday works."));
        assert!(must_paste("one\r\ntwo"));
        assert!(must_paste(&"word ".repeat(40)));
        assert!(!must_paste(&"ä".repeat(TYPE_AT_MOST)));
    }
}

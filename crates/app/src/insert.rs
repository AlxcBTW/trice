//! Puts text where the user is working. Short text on one line is typed.
//! Anything else is pasted through the clipboard: a typed line break
//! presses Enter, which sends the message in a chat app, and long text
//! types visibly slowly in some apps. Presses keys and shortcuts too.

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

    /// Types `text` into the grid of cells that has the keyboard, from its
    /// selected cell, as a person fills a sheet (see [`cells`]). A long
    /// value is pasted into its cell.
    pub fn insert_cells(&mut self, text: &str) -> Result<(), String> {
        for piece in cells(text) {
            match piece {
                Cell::Value(value) if value.chars().count() > TYPE_AT_MOST => self.paste(value)?,
                Cell::Value(value) => self.keyboard.text(value).map_err(|e| e.to_string())?,
                Cell::Next => self
                    .keyboard
                    .key(Key::Tab, Direction::Click)
                    .map_err(|e| e.to_string())?,
                Cell::Row => self
                    .keyboard
                    .key(Key::Return, Direction::Click)
                    .map_err(|e| e.to_string())?,
            }
        }
        Ok(())
    }

    /// Presses the key or shortcut `keys` names, such as "enter" or
    /// "ctrl+shift+n": the modifiers are held while the last key goes down.
    pub fn press(&mut self, keys: &str) -> Result<(), String> {
        let (modifiers, key) = chord(keys)?;
        if let Some(sign) = typed_alone(&modifiers, key) {
            return self
                .keyboard
                .text(&sign.to_string())
                .map_err(|e| e.to_string());
        }
        let board = &mut self.keyboard;
        let mut held = Vec::with_capacity(modifiers.len());
        let mut pressed = Ok(());
        for modifier in modifiers {
            pressed = board.key(modifier, Direction::Press);
            if pressed.is_err() {
                break;
            }
            held.push(modifier);
        }
        if pressed.is_ok() {
            pressed = board.key(key, Direction::Click);
        }
        // Whatever happened, no modifier stays down.
        for modifier in held.into_iter().rev() {
            let _ = board.key(modifier, Direction::Release);
        }
        pressed.map_err(|e| e.to_string())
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

/// The modifiers and the key that `keys` names, such as "ctrl+shift+n".
fn chord(keys: &str) -> Result<(Vec<Key>, Key), String> {
    let names: Vec<String> = keys
        .split('+')
        .map(|name| name.trim().to_lowercase())
        .collect();
    let Some((last, modifiers)) = names.split_last() else {
        return Err("Name a key, such as enter or ctrl+n.".into());
    };
    let modifiers = modifiers
        .iter()
        .map(|name| {
            modifier(name)
                .ok_or_else(|| format!("{name} is not a key to hold; use ctrl, shift, alt or cmd."))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let key = key(last).ok_or_else(|| format!("Trice does not know the key {last:?}."))?;
    Ok((modifiers, key))
}

fn modifier(name: &str) -> Option<Key> {
    Some(match name {
        "ctrl" | "control" => Key::Control,
        "shift" => Key::Shift,
        "alt" | "option" | "opt" => Key::Alt,
        "cmd" | "command" | "meta" | "win" | "windows" | "super" => Key::Meta,
        _ => return None,
    })
}

fn key(name: &str) -> Option<Key> {
    const F: [Key; 12] = [
        Key::F1,
        Key::F2,
        Key::F3,
        Key::F4,
        Key::F5,
        Key::F6,
        Key::F7,
        Key::F8,
        Key::F9,
        Key::F10,
        Key::F11,
        Key::F12,
    ];
    Some(match name {
        "enter" | "return" => Key::Return,
        "tab" => Key::Tab,
        "esc" | "escape" => Key::Escape,
        "space" => Key::Space,
        "backspace" => Key::Backspace,
        "delete" | "del" => Key::Delete,
        "up" | "arrowup" => Key::UpArrow,
        "down" | "arrowdown" => Key::DownArrow,
        "left" | "arrowleft" => Key::LeftArrow,
        "right" | "arrowright" => Key::RightArrow,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" | "pgup" => Key::PageUp,
        "pagedown" | "pgdn" => Key::PageDown,
        #[cfg(target_os = "windows")]
        "insert" | "ins" => Key::Insert,
        #[cfg(target_os = "windows")]
        "printscreen" | "printscr" | "prtsc" => Key::PrintScr,
        #[cfg(target_os = "windows")]
        "menu" | "apps" | "contextmenu" => Key::Apps,
        _ => {
            if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse::<usize>().ok()) {
                return F.get(n.checked_sub(1)?).copied();
            }
            if let Some(c) = sign(name) {
                return Some(character(c));
            }
            let mut chars = name.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) if !c.is_whitespace() => character(c),
                _ => return None,
            }
        }
    })
}

/// The sign that a key pressed with nothing held is typed as, as text. On
/// Windows a sign that takes Shift or AltGr on the user's layout, such as
/// @ on a German keyboard (AltGr+Q), would go out as a key code with the
/// shift state folded into it, which no key has, and nothing arrives. Text
/// arrives on any layout; letters and digits stay keys, for shortcuts.
fn typed_alone(modifiers: &[Key], key: Key) -> Option<char> {
    match key {
        Key::Unicode(sign) if cfg!(target_os = "windows") && modifiers.is_empty() => Some(sign),
        _ => None,
    }
}

/// The sign a key is named for when it is written out, as keyboard tools
/// and browsers name them: "backslash" for the key that types `\`.
fn sign(name: &str) -> Option<char> {
    Some(match name {
        "backslash" => '\\',
        "slash" => '/',
        "minus" | "hyphen" | "dash" => '-',
        "plus" => '+',
        "equal" | "equals" => '=',
        "comma" => ',',
        "period" | "dot" => '.',
        "semicolon" => ';',
        "colon" => ':',
        "quote" | "apostrophe" => '\'',
        "backquote" | "backtick" | "grave" => '`',
        "bracketleft" | "leftbracket" => '[',
        "bracketright" | "rightbracket" => ']',
        _ => return None,
    })
}

/// The key that types `c`. On Windows, a letter or digit is pressed as its
/// key, so that a shortcut reaches the app as one.
fn character(c: char) -> Key {
    #[cfg(target_os = "windows")]
    if c.is_ascii_alphanumeric() {
        return Key::Other(u32::from(c.to_ascii_uppercase()));
    }
    Key::Unicode(c)
}

/// A piece of typing into a grid of cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cell<'a> {
    /// What a cell gets.
    Value(&'a str),
    /// Tab: the next cell to the right.
    Next,
    /// Enter: the row is entered, and the next starts under its first cell,
    /// as spreadsheets move after a row typed with Tab.
    Row,
}

/// `text` as keys for a grid: a tab between cells, a line break between
/// rows, and the last row entered too, so that no cell is left being
/// edited. An empty cell between two tabs is passed over as it is.
fn cells(text: &str) -> Vec<Cell<'_>> {
    let text = text.strip_suffix('\n').unwrap_or(text);
    let text = text.strip_suffix('\r').unwrap_or(text);
    let mut pieces = Vec::new();
    for row in text.split('\n') {
        let row = row.strip_suffix('\r').unwrap_or(row);
        for (i, value) in row.split('\t').enumerate() {
            if i > 0 {
                pieces.push(Cell::Next);
            }
            if !value.is_empty() {
                pieces.push(Cell::Value(value));
            }
        }
        pieces.push(Cell::Row);
    }
    pieces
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

    #[test]
    fn a_block_is_typed_cell_by_cell_and_row_by_row() {
        use Cell::{Next, Row, Value};
        assert_eq!(
            cells("Year\tProfit\n2015\t55000\n"),
            [
                Value("Year"),
                Next,
                Value("Profit"),
                Row,
                Value("2015"),
                Next,
                Value("55000"),
                Row
            ]
        );
        // One value is entered too; a line break of Windows is one.
        assert_eq!(cells("Net Income"), [Value("Net Income"), Row]);
        assert_eq!(cells("a\r\nb\r\n"), [Value("a"), Row, Value("b"), Row]);
        // An empty cell is passed over, and a formula is typed as it is.
        assert_eq!(
            cells("x\t\t=SUM(A1:A3)"),
            [Value("x"), Next, Next, Value("=SUM(A1:A3)"), Row]
        );
    }

    #[test]
    fn keys_are_read_as_modifiers_held_over_one_key() {
        assert_eq!(chord("enter").unwrap(), (vec![], Key::Return));
        assert_eq!(
            chord("Ctrl + Shift + Tab").unwrap(),
            (vec![Key::Control, Key::Shift], Key::Tab)
        );
        assert_eq!(chord("cmd+f12").unwrap(), (vec![Key::Meta], Key::F12));
        assert_eq!(chord("alt+n").unwrap().1, character('n'));
        assert_eq!(chord("ctrl+/").unwrap().1, Key::Unicode('/'));
        // A sign may be written out, as keyboard tools name it.
        assert_eq!(chord("backslash").unwrap().1, Key::Unicode('\\'));
        assert_eq!(chord("ctrl+Minus").unwrap().1, Key::Unicode('-'));
        assert_eq!(chord("shift+comma").unwrap().1, Key::Unicode(','));
        // A sign alone is typed on Windows, so @ arrives on a German layout.
        let alone = |keys| {
            let (held, key) = chord(keys).unwrap();
            typed_alone(&held, key)
        };
        let windows = cfg!(target_os = "windows");
        assert_eq!(alone("@"), windows.then_some('@'));
        assert_eq!(alone("ctrl+/"), None);
        assert_eq!(alone("a"), None);
        #[cfg(target_os = "windows")]
        assert_eq!(chord("shift+insert").unwrap().1, Key::Insert);
        assert!(chord("f13").is_err());
        assert!(chord("ctrl+").is_err());
        assert_eq!(
            chord("enter+a").unwrap_err(),
            "enter is not a key to hold; use ctrl, shift, alt or cmd."
        );
        assert_eq!(
            chord("hello").unwrap_err(),
            "Trice does not know the key \"hello\"."
        );
    }
}

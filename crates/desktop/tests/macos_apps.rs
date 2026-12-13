//! Trice's macOS desktop path against a real app: TextEdit's window read
//! through the Accessibility API, typed into, and operated (ADR 0017).
//!
//! They need the Accessibility permission for the test binary and a
//! session where apps open, so they run only in CI's `gesture-macos` job,
//! never on a desktop someone is working at. They open and end TextEdit.
//! Each test needs a process of its own: the list of running apps does not
//! change in a process without a run loop, so a TextEdit ended by an
//! earlier test would still be listed.
//! Keys are never sent: text goes in as the field's value and a button is
//! pressed through its own action, so no input reaches other apps.
#![cfg(target_os = "macos")]

use std::path::PathBuf;
use std::process::Command;
use std::sync::{Mutex, MutexGuard};
use std::thread::sleep;
use std::time::{Duration, Instant};

use trice_core::{Control, Kind};
use trice_desktop::{Input, Typed, Window, may_type, open_app};

/// One test at a time has TextEdit.
static DESKTOP: Mutex<()> = Mutex::new(());

const TYPED: &str = "Typed by Trice!";

/// TextEdit with one document open; ended again when dropped.
struct TextEdit {
    _desktop: MutexGuard<'static, ()>,
    file: PathBuf,
}

impl TextEdit {
    /// Ends any TextEdit, writes an empty plain-text document and opens it.
    fn open(name: &str) -> (Self, Window) {
        let desktop = DESKTOP.lock().unwrap_or_else(|e| e.into_inner());
        end_textedit();
        let file = std::env::temp_dir().join(format!("trice-{name}.txt"));
        std::fs::write(&file, "").unwrap();
        assert!(
            may_type(false),
            "This test binary has no Accessibility permission; the job grants it first."
        );
        let status = Command::new("/usr/bin/open")
            .args(["-a", "TextEdit"])
            .arg(&file)
            .status()
            .unwrap();
        assert!(status.success(), "open -a TextEdit: {status}");
        let open = Self {
            _desktop: desktop,
            file,
        };
        // The app is listed before its window can be read: ask until the
        // window answers with its text view.
        let until = Instant::now() + Duration::from_secs(90);
        loop {
            let last = match Window::of_app("TextEdit", Duration::from_secs(1)) {
                Ok(window) if field(&window).is_some() => return (open, window),
                Ok(window) => window.look().text(),
                Err(said) => said,
            };
            assert!(
                Instant::now() < until,
                "TextEdit never showed a field:\n{last}"
            );
            sleep(Duration::from_millis(500));
        }
    }
}

impl Drop for TextEdit {
    fn drop(&mut self) {
        end_textedit();
        let _ = std::fs::remove_file(&self.file);
    }
}

fn end_textedit() {
    let _ = Command::new("/usr/bin/pkill")
        .args(["-x", "TextEdit"])
        .status();
    let until = Instant::now() + Duration::from_secs(10);
    while Instant::now() < until
        && Command::new("/usr/bin/pgrep")
            .args(["-x", "TextEdit"])
            .status()
            .is_ok_and(|s| s.success())
    {
        sleep(Duration::from_millis(200));
    }
}

/// The window read again until `done` holds of it, or `None` after `wait`.
fn until(wait: Duration, window: &Window, done: impl Fn(&Window) -> bool) -> Option<Window> {
    let until = Instant::now() + wait;
    let mut window = window.again().ok()?;
    loop {
        if done(&window) {
            return Some(window);
        }
        if Instant::now() >= until {
            return None;
        }
        sleep(Duration::from_millis(300));
        window = window.again().ok()?;
    }
}

/// The number of the text field that can be typed into.
fn field(window: &Window) -> Option<u32> {
    number(window, |c| c.kind == Kind::Field && c.state.editable)
}

/// The number the look gives the first control that `is`.
fn number(window: &Window, is: impl Fn(&Control) -> bool) -> Option<u32> {
    let at = window.look().controls.iter().position(is)?;
    Some(at as u32 + 1)
}

fn value_of(window: &Window) -> Option<String> {
    let n = field(window)?;
    window.look().controls[n as usize - 1].value.clone()
}

#[test]
#[ignore = "opens TextEdit; CI runs it in gesture-macos"]
fn textedit_window_is_read_through_accessibility() {
    let (_textedit, window) = TextEdit::open("read");
    let look = window.look();
    let text = look.text();
    assert_eq!(look.app, "TextEdit", "{text}");
    assert!(look.title.contains("trice-read"), "{text}");
    assert!(field(&window).is_some(), "{text}");
    assert!(
        look.controls.iter().any(|c| c.kind == Kind::Button),
        "{text}"
    );
}

#[test]
#[ignore = "opens TextEdit; CI runs it in gesture-macos"]
fn text_typed_into_the_document_is_read_back() {
    let (_textedit, window) = TextEdit::open("type");
    let n = field(&window).unwrap();
    let done = window.type_into(n, TYPED, Input::Withheld).unwrap();
    assert!(
        matches!(done.typed, Typed::Set),
        "the field did not take the text as its value"
    );
    let window = until(Duration::from_secs(10), &window, |w| {
        value_of(w).as_deref() == Some(TYPED)
    })
    .unwrap_or_else(|| {
        panic!(
            "the field does not hold the text:\n{}",
            window.again().unwrap().look().text()
        )
    });
    assert_eq!(value_of(&window).as_deref(), Some(TYPED));
}

#[test]
#[ignore = "opens TextEdit; CI runs it in gesture-macos"]
fn a_button_is_clicked_through_accessibility() {
    let (_textedit, window) = TextEdit::open("click");
    let n = field(&window).unwrap();
    window.type_into(n, TYPED, Input::Withheld).unwrap();
    // Closing a changed document asks whether to save: a sheet with its
    // own buttons, which is a window of its own to read.
    let window = until(Duration::from_secs(10), &window, |w| {
        value_of(w).as_deref() == Some(TYPED)
    })
    .expect("the text did not arrive");
    // The window's buttons carry no name; the first is its close button.
    let close = number(&window, |c| c.kind == Kind::Button)
        .unwrap_or_else(|| panic!("no close button:\n{}", window.look().text()));
    window.click(close, Input::Withheld).unwrap();
    let is_cancel = |c: &Control| c.kind == Kind::Button && c.name == "Cancel";
    let window = until(Duration::from_secs(15), &window, |w| {
        number(w, is_cancel).is_some()
    })
    .unwrap_or_else(|| {
        panic!(
            "no question came:\n{}",
            window.again().unwrap().look().text()
        )
    });
    let cancel = number(&window, is_cancel).unwrap();
    window.click(cancel, Input::Withheld).unwrap();
    let window = until(Duration::from_secs(15), &window, |w| {
        number(w, is_cancel).is_none()
    })
    .unwrap_or_else(|| {
        panic!(
            "the question stayed:\n{}",
            window.again().unwrap().look().text()
        )
    });
    // Cancel keeps the document, and what was typed.
    assert_eq!(value_of(&window).as_deref(), Some(TYPED));
}

#[test]
#[ignore = "opens TextEdit; CI runs it in gesture-macos"]
fn textedit_is_opened_by_name() {
    let _desktop = DESKTOP.lock().unwrap_or_else(|e| e.into_inner());
    end_textedit();
    let name = open_app("textedit").unwrap();
    assert_eq!(name, "TextEdit");
    sleep(Duration::from_secs(2));
    end_textedit();
}

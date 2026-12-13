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
#![allow(unsafe_code)]

use std::io::Read;
use std::path::PathBuf;
use std::process::Command;
use std::ptr::NonNull;
use std::sync::{Mutex, MutexGuard};
use std::thread::sleep;
use std::time::{Duration, Instant};

use flate2::read::ZlibDecoder;
use objc2_application_services::{AXError, AXUIElement, AXValue, AXValueType};
use objc2_core_foundation::{CFRetained, CFString, CFType, CGPoint, CGSize};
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
    loop {
        // A read that fails now may well work in a moment.
        if let Ok(window) = window.again()
            && done(&window)
        {
            return Some(window);
        }
        if Instant::now() >= until {
            return None;
        }
        sleep(Duration::from_millis(300));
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
    // The window's buttons carry no name; the first is its close button.
    let close = number(&window, |c| c.kind == Kind::Button)
        .unwrap_or_else(|| panic!("no close button:\n{}", window.look().text()));
    window.click(close, Input::Withheld).unwrap();
    // The document is unchanged, so closing asks nothing and the window
    // goes; a window that stays, or a sheet in it, is what the look shows.
    let until = Instant::now() + Duration::from_secs(15);
    loop {
        let now = match window.again() {
            Ok(now) => now,
            Err(said) => return assert!(said.contains("no window"), "{said}"),
        };
        assert!(
            Instant::now() < until,
            "the window stayed open:\n{}",
            now.look().text()
        );
        sleep(Duration::from_millis(300));
    }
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

/// Left, top, width and height, in points.
type Frame = (f64, f64, f64, f64);

/// The value of an Accessibility attribute.
fn ax(element: &AXUIElement, name: &'static str) -> Option<CFRetained<CFType>> {
    let name = CFString::from_static_str(name);
    let mut value: *const CFType = std::ptr::null();
    // SAFETY: `value` is a valid place for the result, which on success is
    // a reference this function then owns.
    let error = unsafe { element.copy_attribute_value(&name, NonNull::from(&mut value)) };
    if error != AXError::Success {
        return None;
    }
    // SAFETY: the copy above handed over this reference.
    Some(unsafe { CFRetained::from_raw(NonNull::new(value.cast_mut())?) })
}

/// Where an Accessibility element is on the screen, in points: left, top,
/// width, height.
fn ax_frame(element: &AXUIElement) -> Option<Frame> {
    let mut at = CGPoint::new(0.0, 0.0);
    let mut size = CGSize::new(0.0, 0.0);
    let position = ax(element, "AXPosition")?.downcast::<AXValue>().ok()?;
    let extent = ax(element, "AXSize")?.downcast::<AXValue>().ok()?;
    // SAFETY: the pointers are to a CGPoint and a CGSize, as asked for.
    let read = unsafe {
        position.value(AXValueType::CGPoint, NonNull::from(&mut at).cast())
            && extent.value(AXValueType::CGSize, NonNull::from(&mut size).cast())
    };
    read.then_some((at.x, at.y, size.width, size.height))
}

/// TextEdit's front window and its close button, as Accessibility places
/// them.
fn textedit_frames() -> (Frame, Frame) {
    let out = Command::new("/usr/bin/pgrep")
        .args(["-x", "TextEdit"])
        .output()
        .unwrap();
    let pid: i32 = String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()
        .and_then(|line| line.trim().parse().ok())
        .expect("TextEdit runs");
    // SAFETY: creates a reference to the app's accessibility object.
    let app = unsafe { AXUIElement::new_application(pid) };
    let window = ax(&app, "AXFocusedWindow")
        .or_else(|| ax(&app, "AXMainWindow"))
        .and_then(|window| window.downcast::<AXUIElement>().ok())
        .expect("TextEdit has a window");
    let close = ax(&window, "AXCloseButton")
        .and_then(|button| button.downcast::<AXUIElement>().ok())
        .expect("the window has a close button");
    (
        ax_frame(&window).expect("the window has a frame"),
        ax_frame(&close).expect("the close button has a frame"),
    )
}

/// The pixels of a PNG as Trice writes it (8 bits, RGB, every row filtered
/// with Sub): width, height and the unfiltered bytes.
fn decode(png: &[u8]) -> (u32, u32, Vec<u8>) {
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n", "not a PNG");
    let (mut at, mut size, mut packed) = (8, (0, 0), Vec::new());
    while at + 8 <= png.len() {
        let length = u32::from_be_bytes(png[at..at + 4].try_into().unwrap()) as usize;
        let data = &png[at + 8..at + 8 + length];
        match &png[at + 4..at + 8] {
            b"IHDR" => {
                size = (
                    u32::from_be_bytes(data[0..4].try_into().unwrap()),
                    u32::from_be_bytes(data[4..8].try_into().unwrap()),
                );
                assert_eq!(&data[8..10], &[8, 2], "not 8-bit RGB");
            }
            b"IDAT" => packed.extend_from_slice(data),
            _ => {}
        }
        at += 12 + length;
    }
    let mut filtered = Vec::new();
    ZlibDecoder::new(&packed[..])
        .read_to_end(&mut filtered)
        .unwrap();
    let row = size.0 as usize * 3;
    assert_eq!(filtered.len(), (row + 1) * size.1 as usize);
    let mut rgb = Vec::with_capacity(row * size.1 as usize);
    for line in filtered.chunks_exact(row + 1) {
        assert_eq!(line[0], 1, "not filtered with Sub");
        let start = rgb.len();
        for (i, &byte) in line[1..].iter().enumerate() {
            let left = if i >= 3 { rgb[start + i - 3] } else { 0 };
            rgb.push(byte.wrapping_add(left));
        }
    }
    (size.0, size.1, rgb)
}

#[test]
#[ignore = "opens TextEdit; CI runs it in gesture-macos"]
fn textedit_window_is_seen_as_a_picture() {
    let (_textedit, window) = TextEdit::open("see");
    let shot = window.see().unwrap_or_else(|said| panic!("{said}"));
    let (width, height, rgb) = decode(&shot.png);
    assert_eq!((width, height), (shot.width, shot.height));
    // A window of a few hundred points, scaled to at most 1568 pixels on
    // its longer side.
    assert!(
        (200..=1568).contains(&width.max(height)),
        "{width}x{height}"
    );
    assert!(width.min(height) >= 100, "{width}x{height}");
    assert!(
        rgb.as_chunks::<3>()
            .0
            .iter()
            .any(|pixel| pixel != &rgb[..3]),
        "the picture is one color: {:?}",
        &rgb[..3]
    );
    // Not black either: a window that drew nothing is an error, and a
    // TextEdit window is mostly light.
    let light = rgb.iter().filter(|&&byte| byte > 200).count();
    assert!(light * 4 > rgb.len(), "the picture is mostly dark");
    println!("seen: {width}x{height} pixels");
}

#[test]
#[ignore = "opens TextEdit; CI runs it in gesture-macos"]
fn a_point_in_the_picture_lands_on_the_same_point_of_the_screen() {
    let (_textedit, window) = TextEdit::open("map");
    window.bring_forward();
    let shot = window.see().unwrap_or_else(|said| panic!("{said}"));
    let ((left, top, width, height), (bx, by, bw, bh)) = textedit_frames();
    // The picture is of the window alone, scaled the same in both
    // directions, at whatever the display's backing scale is.
    let across = f64::from(shot.width) / width;
    let down = f64::from(shot.height) / height;
    println!(
        "window {width}x{height} points, picture {}x{} pixels",
        shot.width, shot.height
    );
    assert!(
        (across / down - 1.0).abs() < 0.02,
        "{across} against {down}"
    );
    // The close button's middle, as a pixel of the picture. Clicking it
    // closes the window, which only happens where the click lands.
    let x = ((bx + bw / 2.0 - left) * across).round() as u32;
    let y = ((by + bh / 2.0 - top) * down).round() as u32;
    window
        .click_at(&shot, x, y, || {
            window.bring_forward();
            Ok(())
        })
        .unwrap_or_else(|said| panic!("{said}"));
    let until = Instant::now() + Duration::from_secs(15);
    loop {
        let now = match window.again() {
            Ok(now) => now,
            Err(said) => return assert!(said.contains("no window"), "{said}"),
        };
        assert!(
            Instant::now() < until,
            "the click did not land on the close button at pixel ({x}, {y}):\n{}",
            now.look().text()
        );
        sleep(Duration::from_millis(300));
    }
}

#[test]
#[ignore = "opens TextEdit; CI runs it in gesture-macos"]
fn a_picture_is_refused_once_the_window_has_gone() {
    let (_textedit, window) = TextEdit::open("gone");
    window.bring_forward();
    let shot = window.see().unwrap_or_else(|said| panic!("{said}"));
    end_textedit();
    // The click must do nothing and say why: there is no window now.
    let said = window
        .click_at(&shot, 5, 5, || Ok(()))
        .expect_err("a click into a window that is gone");
    assert!(!said.is_empty());
}

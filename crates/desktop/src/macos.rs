//! macOS: the frontmost app, a surface that floats on every Space, and text
//! fields read through the Accessibility API. Links and apps open through
//! `open`, which asks Launch Services.
//!
//! Trice runs as an accessory app, so ordering its window to the front does
//! not activate it; the user's app keeps the keyboard until Trice asks.
#![allow(unsafe_code)]

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr::NonNull;
use std::{env, fs};

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSApplication, NSApplicationActivationOptions, NSRunningApplication, NSView, NSWindow,
    NSWindowCollectionBehavior, NSWorkspace,
};
use objc2_application_services::{AXError, AXUIElement};
use objc2_core_foundation::{CFRetained, CFString, CFType, CGPoint};
use objc2_core_graphics::{CGEvent, CGEventFlags, CGEventTapLocation, CGEventType, CGMouseButton};
use objc2_foundation::NSString;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::Focus;
use crate::drag::{self, Pointer};
use trice_core::{Button, Modifier};

mod apps;
mod sight;
pub(crate) use apps::{
    WindowTarget, bring_forward, describes_late, find_window, in_front, open_windows, operate,
    read, window_at,
};
pub(crate) use sight::{click_point, frame, window_rect};

/// The frontmost app's process id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Target(i32);

/// A file an app has open does not keep others from replacing it here.
pub(crate) fn holders(_: &Path) -> Vec<String> {
    Vec::new()
}

pub(crate) fn open_link(url: &str) -> Result<(), String> {
    open([OsStr::new(url)])
}

pub(crate) fn folder(folder: crate::Folder) -> Result<PathBuf, String> {
    use crate::Folder::*;
    let home = env::var_os("HOME").ok_or("Trice does not know your home folder.")?;
    let home = PathBuf::from(home);
    Ok(match folder {
        Home => home,
        Desktop => home.join("Desktop"),
        Documents => home.join("Documents"),
        Downloads => home.join("Downloads"),
        Pictures => home.join("Pictures"),
        Music => home.join("Music"),
        Videos => home.join("Movies"),
    })
}

pub(crate) fn open_path(path: &Path) -> Result<(), String> {
    open([path.as_os_str()])
}

pub(crate) const TRASH: &str = "Trash";

/// The items in the Trash. Finder does not say their size without adding
/// up every file, so the size is left out.
pub(crate) fn trash() -> Result<(u64, Option<u64>), String> {
    let count = finder("count items of trash")?;
    let items = count
        .trim()
        .parse()
        .map_err(|_| format!("Finder said {count:?} about the Trash."))?;
    Ok((items, None))
}

pub(crate) fn empty_trash() -> Result<(), String> {
    finder("empty trash").map(drop)
}

pub(crate) fn sound() -> Result<(u8, bool), String> {
    // "output volume:50, input volume:75, alert volume:100, output muted:false"
    let said = script(&["get volume settings"], "read")?;
    let field = |name: &str| {
        said.split(',')
            .find_map(|field| field.trim().strip_prefix(name))
            .map(str::trim)
    };
    let level = field("output volume:")
        .and_then(|level| level.parse().ok())
        .ok_or("This sound output has no volume Trice can read.")?;
    Ok((level, field("output muted:") == Some("true")))
}

pub(crate) fn set_sound(level: u8, muted: bool) -> Result<(), String> {
    script(
        &[
            &format!("set volume output volume {level}"),
            &format!("set volume output muted {muted}"),
        ],
        "changed",
    )
    .map(drop)
}

/// Runs AppleScript `lines` about the volume, which need no app's
/// permission; if they fail, the volume could not be `done`.
fn script(lines: &[&str], done: &str) -> Result<String, String> {
    let mut osascript = Command::new("osascript");
    for line in lines {
        osascript.args(["-e", line]);
    }
    let out = osascript
        .output()
        .map_err(|e| format!("AppleScript could not run: {e}"))?;
    match out.status.success() {
        true => Ok(String::from_utf8_lossy(&out.stdout).into_owned()),
        false => Err(format!(
            "The volume could not be {done}: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )),
    }
}

/// The players Trice can ask, by bundle id and name; both understand the
/// same AppleScript terms.
const PLAYERS: [(&str, &str); 2] = [
    ("com.spotify.client", "Spotify"),
    ("com.apple.Music", "Music"),
];

pub(crate) fn media(act: Option<crate::Playback>) -> Result<Option<crate::Playing>, String> {
    use crate::Playback::*;
    // Only players already open: asking one that is not would start it.
    let open = PLAYERS.into_iter().filter(|(id, _)| {
        !NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(id))
            .is_empty()
    });
    let mut found = Vec::new();
    for (id, name) in open {
        found.push((id, player(id, name, PLAYING)?));
    }
    // The one that plays, else the first one open.
    let Some(index) = found
        .iter()
        .position(|(_, now)| now.playing)
        .or((!found.is_empty()).then_some(0))
    else {
        return Ok(None);
    };
    let (id, mut now) = found.swap_remove(index);
    if let Some(act) = act {
        let command = match act {
            Play => "play",
            Pause => "pause",
            Next => "next track",
            Previous => "previous track",
        };
        player(id, &now.app, command)?;
        match act {
            Play | Pause => now.playing = act == Play,
            Next | Previous => now = player(id, &now.app, PLAYING)?,
        }
    }
    Ok(Some(now))
}

/// What a player is asked for to say whether it plays and what.
const PLAYING: &str = "set out to (player state as text)
    try
        set out to out & linefeed & (name of current track) & linefeed & (artist of current track)
    end try
    return out";

/// Has the player `id`, called `name`, run `command`, and reads what it
/// says as what plays.
fn player(id: &str, name: &str, command: &str) -> Result<crate::Playing, String> {
    let said = tell_block(&format!("application id \"{id}\""), name, command)?;
    let mut lines = said.lines();
    Ok(crate::Playing {
        app: name.to_owned(),
        playing: lines.next().is_some_and(|state| state.trim() == "playing"),
        title: lines.next().unwrap_or_default().trim().to_owned(),
        artist: lines.next().unwrap_or_default().trim().to_owned(),
    })
}

pub(crate) fn dark() -> Result<bool, String> {
    let said = tell(
        "System Events",
        "tell appearance preferences to get dark mode",
    )?;
    Ok(said.trim() == "true")
}

pub(crate) fn set_dark(dark: bool) -> Result<(), String> {
    tell(
        "System Events",
        &format!("tell appearance preferences to set dark mode to {dark}"),
    )
    .map(drop)
}

/// Has Finder do `command`.
fn finder(command: &str) -> Result<String, String> {
    tell("Finder", command)
}

/// Has `app` do `command`. macOS asks the user once whether Trice may.
fn tell(app: &str, command: &str) -> Result<String, String> {
    tell_block(&format!("application \"{app}\""), app, command)
}

/// Has `target`, an AppleScript app reference to the app called `app`,
/// run `script`, which may be several lines.
fn tell_block(target: &str, app: &str, script: &str) -> Result<String, String> {
    let script = format!("tell {target}\n{script}\nend tell");
    let out = Command::new("osascript")
        .args(["-e", &script])
        .output()
        .map_err(|e| format!("{app} could not be asked: {e}"))?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let said = String::from_utf8_lossy(&out.stderr);
    Err(match said.contains("-1743") {
        true => format!(
            "Trice may not control {app}. Allow it in System Settings, Privacy & \
             Security, Automation."
        ),
        false => format!("{app} could not do it: {}", said.trim()),
    })
}

pub(crate) fn open_app(name: &str) -> Result<String, String> {
    let apps = installed_apps();
    // A bundle's file name is the same in every language.
    let meant = crate::best_app(
        name,
        apps.iter().map(|(name, _)| (name.as_str(), name.as_str())),
    )
    .ok_or_else(|| format!("No app called {name} is installed."))?;
    let (found, path) = &apps[meant];
    open([OsStr::new("-a"), path.as_os_str()])?;
    Ok(found.clone())
}

/// The name and bundle of every app in the folders apps are installed to.
fn installed_apps() -> Vec<(String, PathBuf)> {
    let mut folders: Vec<PathBuf> = [
        "/Applications",
        "/Applications/Utilities",
        "/System/Applications",
        "/System/Applications/Utilities",
    ]
    .map(PathBuf::from)
    .into();
    if let Some(home) = env::var_os("HOME") {
        folders.push(Path::new(&home).join("Applications"));
    }
    folders
        .iter()
        .filter_map(|folder| fs::read_dir(folder).ok())
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let name = path.file_stem()?.to_str()?.to_owned();
            (path.extension()? == "app").then_some((name, path))
        })
        .collect()
}

/// Runs `open` directly, with no shell to read the arguments.
fn open<'a>(arguments: impl IntoIterator<Item = &'a OsStr>) -> Result<(), String> {
    let done = Command::new("/usr/bin/open")
        .args(arguments)
        .output()
        .map_err(|e| format!("open did not start: {e}"))?;
    if done.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&done.stderr).trim().to_owned())
    }
}

pub(crate) fn may_type(ask: bool) -> bool {
    use objc2_application_services::{AXIsProcessTrustedWithOptions, kAXTrustedCheckOptionPrompt};
    use objc2_core_foundation::{CFBoolean, CFDictionary};

    // SAFETY: a constant string exported by ApplicationServices.
    let key: &CFString = unsafe { kAXTrustedCheckOptionPrompt };
    let options = CFDictionary::<CFString, CFBoolean>::from_slices(&[key], &[CFBoolean::new(ask)]);
    let options: &CFDictionary = (*options).as_ref();
    // SAFETY: the options map a CFString key to a CFBoolean, as documented.
    unsafe { AXIsProcessTrustedWithOptions(Some(options)) }
}

/// How long an app may take to answer an Accessibility request, in seconds.
const ACCESSIBILITY_TIMEOUT_S: f32 = 1.0;

/// A focused element that shares its text.
pub(crate) struct Field {
    element: CFRetained<AXUIElement>,
}

pub(crate) fn focused_field() -> Option<Field> {
    // SAFETY: creates a reference to the system-wide accessibility object.
    let system = unsafe { AXUIElement::new_system_wide() };
    // SAFETY: sets a timeout on an element this process holds.
    unsafe { system.set_messaging_timeout(ACCESSIBILITY_TIMEOUT_S) };
    let element = attribute(&system, "AXFocusedUIElement")?
        .downcast::<AXUIElement>()
        .ok()?;
    let secure = attribute(&element, "AXSubrole")
        .and_then(|role| role.downcast::<CFString>().ok())
        .is_some_and(|role| role.to_string() == "AXSecureTextField");
    // Text elements count their characters; the count says so without
    // reading the text, which Trice does only in a field it wrote to.
    let text = attribute(&element, "AXNumberOfCharacters").is_some();
    (!secure && text).then_some(Field { element })
}

/// The text selected in the element that has the keyboard. macOS gives
/// it whole, so `most` is for the caller to apply.
pub(crate) fn selected_text(_most: usize) -> Option<String> {
    // SAFETY: creates a reference to the system-wide accessibility object.
    let system = unsafe { AXUIElement::new_system_wide() };
    // SAFETY: sets a timeout on an element this process holds.
    unsafe { system.set_messaging_timeout(ACCESSIBILITY_TIMEOUT_S) };
    let element = attribute(&system, "AXFocusedUIElement")?
        .downcast::<AXUIElement>()
        .ok()?;
    let secure = attribute(&element, "AXSubrole")
        .and_then(|role| role.downcast::<CFString>().ok())
        .is_some_and(|role| role.to_string() == "AXSecureTextField");
    if secure {
        return None;
    }
    let text = attribute(&element, "AXSelectedText")?;
    Some(text.downcast::<CFString>().ok()?.to_string())
}

impl Field {
    pub(crate) fn text(&self) -> Option<String> {
        let value = attribute(&self.element, "AXValue")?;
        Some(value.downcast::<CFString>().ok()?.to_string())
    }

    pub(crate) fn same(&self, other: &Self) -> bool {
        self.element == other.element
    }
}

/// The value of an element's attribute, such as `AXValue`.
fn attribute(element: &AXUIElement, name: &'static str) -> Option<CFRetained<CFType>> {
    let name = CFString::from_static_str(name);
    let mut value: *const CFType = std::ptr::null();
    // SAFETY: `value` is a valid place for the result, which on success is
    // a reference this function then owns.
    let error = unsafe { element.copy_attribute_value(&name, NonNull::from(&mut value)) };
    if error != AXError::Success {
        return None;
    }
    let value = NonNull::new(value.cast_mut())?;
    // SAFETY: the copy above handed over this reference.
    Some(unsafe { CFRetained::from_raw(value) })
}

/// A double-clicked program opens in Terminal, which stays open after it.
pub(crate) fn open_terminal() -> bool {
    false
}

pub(crate) fn terminal_columns() -> Option<usize> {
    let mut size = libc::winsize {
        ws_row: 0,
        ws_col: 0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: TIOCGWINSZ writes one `winsize` through the pointer; a file
    // descriptor that is no terminal makes it fail, which is checked.
    let done = unsafe { libc::ioctl(libc::STDERR_FILENO, libc::TIOCGWINSZ, &mut size) };
    (done == 0 && size.ws_col > 0).then_some(usize::from(size.ws_col))
}

pub(crate) fn focus() -> Option<Focus> {
    let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
    Some(Focus {
        app: app
            .localizedName()
            .map(|name| name.to_string())
            .unwrap_or_default(),
        // Window titles need the Accessibility permission; the app name is
        // enough to say where a result goes.
        title: String::new(),
        build: String::new(),
        target: Target(app.processIdentifier()),
    })
}

pub(crate) fn restore(target: &Target) -> bool {
    NSRunningApplication::runningApplicationWithProcessIdentifier(target.0)
        .is_some_and(|app| app.activateWithOptions(NSApplicationActivationOptions::empty()))
}

pub(crate) fn prepare(window: &impl HasWindowHandle) {
    let Some(window) = ns_window(window) else {
        return;
    };
    window.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::IgnoresCycle,
    );
    window.setHasShadow(false);
    window.setIgnoresMouseEvents(true);
    window.orderOut(None);
}

pub(crate) fn set_shown(window: &impl HasWindowHandle, shown: bool) {
    let Some(window) = ns_window(window) else {
        return;
    };
    if shown {
        window.orderFrontRegardless();
    } else {
        window.orderOut(None);
    }
}

pub(crate) fn set_interactive(window: &impl HasWindowHandle, interactive: bool) {
    if let Some(window) = ns_window(window) {
        window.setIgnoresMouseEvents(!interactive);
    }
}

pub(crate) fn take_focus(window: &impl HasWindowHandle) -> bool {
    let (Some(window), Some(mtm)) = (ns_window(window), MainThreadMarker::new()) else {
        return false;
    };
    NSApplication::sharedApplication(mtm).activate();
    window.makeKeyAndOrderFront(None);
    true
}

pub(crate) fn has_focus(window: &impl HasWindowHandle) -> bool {
    ns_window(window).is_some_and(|window| window.isKeyWindow())
}

fn ns_window(window: &impl HasWindowHandle) -> Option<Retained<NSWindow>> {
    MainThreadMarker::new()?;
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::AppKit(handle) => {
            // SAFETY: the handle points at the window's live NSView, and we
            // are on the main thread, where AppKit objects may be touched.
            let view: Retained<NSView> =
                unsafe { Retained::retain(handle.ns_view.as_ptr().cast()) }?;
            view.window()
        }
        _ => None,
    }
}

/// Virtual key codes of the modifier keys (`kVK_Shift`, `kVK_Control`,
/// `kVK_Option` in `Events.h`), which do not depend on the keyboard layout.
const KEY_SHIFT: u16 = 0x38;
const KEY_CONTROL: u16 = 0x3B;
const KEY_OPTION: u16 = 0x3A;

/// A mouse that posts mouse events to the system, as the hardware would.
/// Positions are points on the screen, as Trice's pictures are measured
/// in here. A held key is pressed as a real key event and also carried as a
/// flag on every mouse event, the way the system itself reports it to apps.
struct Mouse {
    at: (f64, f64),
    down: Option<Button>,
    flags: CGEventFlags,
}

impl Mouse {
    fn new() -> Self {
        Self {
            at: (0.0, 0.0),
            down: None,
            flags: CGEventFlags::empty(),
        }
    }

    fn post(&self, kind: CGEventType, button: Button) -> Result<(), String> {
        let button = match button {
            Button::Left => CGMouseButton::Left,
            Button::Right => CGMouseButton::Right,
            Button::Middle => CGMouseButton::Center,
        };
        let at = CGPoint::new(self.at.0, self.at.1);
        let event = CGEvent::new_mouse_event(None, kind, at, button)
            .ok_or("macOS would not make a mouse event.")?;
        CGEvent::set_flags(Some(&event), self.flags);
        CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&event));
        Ok(())
    }
}

impl Pointer for Mouse {
    fn move_to(&mut self, x: i32, y: i32) -> Result<(), String> {
        self.at = (f64::from(x), f64::from(y));
        // With a button held the system reports a drag of that button, not
        // a plain move, and apps draw and select on those.
        match self.down {
            Some(Button::Left) => self.post(CGEventType::LeftMouseDragged, Button::Left),
            Some(Button::Right) => self.post(CGEventType::RightMouseDragged, Button::Right),
            Some(Button::Middle) => self.post(CGEventType::OtherMouseDragged, Button::Middle),
            None => self.post(CGEventType::MouseMoved, Button::Left),
        }
    }

    fn press(&mut self, button: Button) -> Result<(), String> {
        let kind = match button {
            Button::Left => CGEventType::LeftMouseDown,
            Button::Right => CGEventType::RightMouseDown,
            Button::Middle => CGEventType::OtherMouseDown,
        };
        self.post(kind, button)?;
        self.down = Some(button);
        Ok(())
    }

    fn release(&mut self, button: Button) -> Result<(), String> {
        let kind = match button {
            Button::Left => CGEventType::LeftMouseUp,
            Button::Right => CGEventType::RightMouseUp,
            Button::Middle => CGEventType::OtherMouseUp,
        };
        self.down = None;
        self.post(kind, button)
    }

    fn hold(&mut self, key: Modifier, down: bool) -> Result<(), String> {
        let (flag, code) = match key {
            Modifier::Shift => (CGEventFlags::MaskShift, KEY_SHIFT),
            Modifier::Ctrl => (CGEventFlags::MaskControl, KEY_CONTROL),
            Modifier::Alt => (CGEventFlags::MaskAlternate, KEY_OPTION),
        };
        self.flags.set(flag, down);
        let event = CGEvent::new_keyboard_event(None, code, down)
            .ok_or("macOS would not make a key event.")?;
        CGEvent::set_flags(Some(&event), self.flags);
        CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&event));
        Ok(())
    }
}

/// Drags along `path`, points on the screen, with `button` down and
/// `hold` held, after which the pointer goes back to where it was.
pub(crate) fn drag(
    path: &[(i32, i32)],
    button: Button,
    hold: Option<Modifier>,
) -> Result<(), String> {
    let before = CGEvent::new(None).map(|event| CGEvent::location(Some(&event)));
    let mut mouse = Mouse::new();
    let dragged = drag::perform(&mut mouse, path, button, hold, &drag::PACE);
    if let Some(before) = before {
        mouse.at = (before.x, before.y);
        mouse.down = None;
        let _ = mouse.post(CGEventType::MouseMoved, Button::Left);
    }
    dragged
}

/// Nothing watches here yet.
pub(crate) struct Watch;

pub(crate) fn watch(
    _: std::sync::Arc<std::sync::Mutex<Vec<trice_core::Watched>>>,
) -> Result<Watch, String> {
    Err("Watching works on Windows only for now.".into())
}

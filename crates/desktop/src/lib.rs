//! What Trice needs from the desktop it runs on.
//!
//! [`Focus`] is the app the user is working in, read once when a gesture
//! starts, so its result can go back there. The surface functions let the
//! Island appear and disappear without ever taking the keyboard from that
//! app, and take it only when the user asks to type into the Island.

use raw_window_handle::HasWindowHandle;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as platform;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as platform;
#[cfg(not(any(windows, target_os = "macos")))]
mod other;
#[cfg(not(any(windows, target_os = "macos")))]
use other as platform;

/// The app that had the keyboard at one moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Focus {
    app: String,
    title: String,
    target: platform::Target,
}

impl Focus {
    /// The app that has the keyboard now, if any.
    pub fn current() -> Option<Self> {
        platform::focus()
    }

    /// The app's name, such as "Firefox".
    pub fn app(&self) -> &str {
        &self.app
    }

    /// The title of its focused window; empty where the platform does not
    /// share it without extra permission.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Gives the keyboard back to this app. Returns false when the app is
    /// gone or the system refused.
    pub fn restore(&self) -> bool {
        platform::restore(&self.target)
    }
}

/// Whether this process may type into other apps. macOS asks the user to
/// allow that under Accessibility; elsewhere it is always allowed. With
/// `ask`, macOS shows its prompt, which also lists Trice in the settings.
pub fn may_type(ask: bool) -> bool {
    platform::may_type(ask)
}

/// Makes sure the process has a terminal to talk in, and opens one when
/// it was started without, as by a double click. Returns whether that
/// terminal closes when this process ends, so the last words need a pause.
pub fn open_terminal() -> bool {
    platform::open_terminal()
}

/// Turns `window` into a surface that floats above every app, stays out of
/// the task switcher, lets clicks pass through and starts hidden. Call once,
/// right after creating it, and change it afterwards only through the
/// functions here: some windowing libraries re-show, and so activate, a
/// window whenever they change its style.
pub fn prepare_surface(window: &impl HasWindowHandle) {
    platform::prepare(window);
}

/// Shows or hides the surface without activating it, so the keyboard stays
/// where the user is typing.
pub fn set_surface_shown(window: &impl HasWindowHandle, shown: bool) {
    platform::set_shown(window, shown);
}

/// Lets the surface take clicks and the keyboard (`true`), or makes it
/// click-through and unable to take focus again (`false`).
pub fn set_surface_interactive(window: &impl HasWindowHandle, interactive: bool) {
    platform::set_interactive(window, interactive);
}

/// Gives the keyboard to the surface, after the user asked to type into it.
/// Returns false when the system refused.
pub fn focus_surface(window: &impl HasWindowHandle) -> bool {
    platform::take_focus(window)
}

/// The file name of an executable without folder and extension, with its
/// first letter capitalised: `C:\…\firefox.exe` becomes "Firefox".
#[cfg_attr(not(windows), allow(dead_code))]
fn app_name_from_path(path: &str) -> String {
    let file = path.rsplit(['\\', '/']).next().unwrap_or(path);
    let stem = match file.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => file,
    };
    let mut chars = stem.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_names_come_from_the_executable() {
        assert_eq!(
            app_name_from_path(r"C:\Program Files\Mozilla Firefox\firefox.exe"),
            "Firefox"
        );
        assert_eq!(app_name_from_path("/usr/bin/zed"), "Zed");
        assert_eq!(app_name_from_path("Code.exe"), "Code");
        assert_eq!(app_name_from_path(".hidden"), ".hidden");
        assert_eq!(app_name_from_path(""), "");
    }

    #[test]
    fn the_focus_can_be_read_where_there_is_a_desktop() {
        // CI machines may have no foreground window; this only checks that
        // asking never fails loudly.
        if let Some(focus) = Focus::current() {
            assert!(!focus.app().contains('\\'));
        }
    }
}

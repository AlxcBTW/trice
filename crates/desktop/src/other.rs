//! Platforms Trice does not support yet: nothing is focused, surfaces stay
//! as the windowing library made them.

use raw_window_handle::HasWindowHandle;

use crate::Focus;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Target;

/// Any process may send keys to the apps of its user.
pub(crate) fn may_type(_ask: bool) -> bool {
    true
}

/// A double-clicked program opens in Terminal, which stays open after it.
pub(crate) fn open_terminal() -> bool {
    false
}

pub(crate) fn terminal_columns() -> Option<usize> {
    None
}

pub(crate) struct Field;

impl Field {
    pub(crate) fn text(&self) -> Option<String> {
        None
    }

    pub(crate) fn same(&self, _: &Self) -> bool {
        false
    }
}

pub(crate) fn focused_field() -> Option<Field> {
    None
}

pub(crate) fn selected_text(_most: usize) -> Option<String> {
    None
}

/// No window can be read here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WindowTarget;

pub(crate) fn window_at(_: &Target) -> Option<WindowTarget> {
    None
}

pub(crate) fn open_windows() -> Vec<(String, String)> {
    Vec::new()
}

pub(crate) fn find_window(_: &str) -> Option<WindowTarget> {
    None
}

pub(crate) fn read(_: &WindowTarget) -> Result<crate::window::Read, String> {
    Err("Reading apps is not supported on this system yet.".into())
}

pub(crate) fn operate(
    _: &WindowTarget,
    _: &[u32],
    _: &trice_core::Control,
    _: crate::window::Operation<'_>,
) -> Result<crate::Typed, String> {
    Err("Operating apps is not supported on this system yet.".into())
}

pub(crate) fn bring_forward(_: &WindowTarget) -> bool {
    false
}

pub(crate) fn describes_late(_: &WindowTarget) -> bool {
    false
}

pub(crate) fn in_front(_: &WindowTarget) -> bool {
    true
}

pub(crate) fn holders(_: &std::path::Path) -> Vec<String> {
    Vec::new()
}

pub(crate) fn open_link(_: &str) -> Result<(), String> {
    Err("Opening links is not supported on this system yet.".into())
}

pub(crate) fn open_app(_: &str) -> Result<String, String> {
    Err("Opening apps is not supported on this system yet.".into())
}

pub(crate) fn folder(_: crate::Folder) -> Result<std::path::PathBuf, String> {
    Err("Opening folders is not supported on this system yet.".into())
}

pub(crate) fn open_path(_: &std::path::Path) -> Result<(), String> {
    Err("Opening folders is not supported on this system yet.".into())
}

pub(crate) const TRASH: &str = "trash";

pub(crate) fn trash() -> Result<(u64, Option<u64>), String> {
    Err("Emptying the trash is not supported on this system yet.".into())
}

pub(crate) fn empty_trash() -> Result<(), String> {
    Err("Emptying the trash is not supported on this system yet.".into())
}

pub(crate) fn sound() -> Result<(u8, bool), String> {
    Err("Reading the volume is not supported on this system yet.".into())
}

pub(crate) fn set_sound(_: u8, _: bool) -> Result<(), String> {
    Err("Changing the volume is not supported on this system yet.".into())
}

pub(crate) fn media(_: Option<crate::Playback>) -> Result<Option<crate::Playing>, String> {
    Err("Controlling media is not supported on this system yet.".into())
}

pub(crate) fn dark() -> Result<bool, String> {
    Err("Dark mode is not supported on this system yet.".into())
}

pub(crate) fn set_dark(_: bool) -> Result<(), String> {
    Err("Dark mode is not supported on this system yet.".into())
}

pub(crate) fn focus() -> Option<Focus> {
    None
}

pub(crate) fn restore(_: &Target) -> bool {
    false
}

pub(crate) fn prepare(_: &impl HasWindowHandle) {}

pub(crate) fn set_shown(_: &impl HasWindowHandle, _: bool) {}

pub(crate) fn set_interactive(_: &impl HasWindowHandle, _: bool) {}

pub(crate) fn take_focus(_: &impl HasWindowHandle) -> bool {
    false
}

pub(crate) fn has_focus(_: &impl HasWindowHandle) -> bool {
    false
}

pub(crate) fn frame(_: &WindowTarget) -> Result<crate::picture::Frame, String> {
    Err("Trice cannot see windows on this system yet.".into())
}

pub(crate) fn window_rect(_: &WindowTarget) -> Result<crate::picture::Rect, String> {
    Err("Trice cannot see windows on this system yet.".into())
}

pub(crate) fn click_point(_: i32, _: i32) -> Result<(), String> {
    Err("Trice cannot click at a point on this system yet.".into())
}

pub(crate) fn drag(
    _: &[(i32, i32)],
    _: trice_core::Button,
    _: Option<trice_core::Modifier>,
) -> Result<(), String> {
    Err("Trice cannot drag the mouse on this system yet.".into())
}

/// Nothing watches here yet.
pub(crate) struct Watch;

pub(crate) fn watch(
    _: std::sync::Arc<std::sync::Mutex<Vec<trice_core::Watched>>>,
) -> Result<Watch, String> {
    Err("Watching works on Windows only for now.".into())
}

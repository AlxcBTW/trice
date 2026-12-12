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

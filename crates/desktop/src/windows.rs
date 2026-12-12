//! Windows: the foreground window, and a surface hidden by DWM cloaking.
//!
//! Showing a window with `ShowWindow` activates it, which would take the
//! keyboard from the user. A cloaked window stays shown as far as Windows is
//! concerned but is not drawn, not hit and not listed in Alt+Tab, so
//! cloaking and uncloaking never moves focus.
#![allow(unsafe_code)]

use std::ffi::c_void;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::Foundation::{CloseHandle, HWND};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_CLOAK, DWMWA_COLOR_NONE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_DONOTROUND, DwmSetWindowAttribute,
};
use windows_sys::Win32::System::Console::{AllocConsole, GetConsoleProcessList, GetConsoleWindow};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetForegroundWindow, GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, IsWindow, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
};

use crate::{Focus, app_name_from_path};

/// A window handle kept as a number, so a `Focus` can cross threads. It is
/// only ever handed back to the system, which checks it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Target(isize);

/// Any process may send keys to the apps of its user.
pub(crate) fn may_type(_ask: bool) -> bool {
    true
}

/// Trice's manifest asks Windows not to open a console unless one is
/// inherited, so the background instance never shows a window.
pub(crate) fn open_terminal() -> bool {
    // SAFETY: plain calls without pointers, apart from a buffer of the size given.
    unsafe {
        if GetConsoleWindow().is_null() {
            return AllocConsole() != 0;
        }
        // A console no other process is attached to was made for this one.
        let mut processes = [0u32; 2];
        GetConsoleProcessList(processes.as_mut_ptr(), 2) == 1
    }
}

pub(crate) fn focus() -> Option<Focus> {
    // SAFETY: no arguments; returns null when no window has the keyboard.
    let window = unsafe { GetForegroundWindow() };
    if window.is_null() {
        return None;
    }
    Some(Focus {
        app: process_path(window)
            .map(|path| app_name_from_path(&path))
            .unwrap_or_default(),
        title: window_title(window),
        target: Target(window as isize),
    })
}

pub(crate) fn restore(target: &Target) -> bool {
    let window = target.0 as HWND;
    // SAFETY: both calls accept any value; IsWindow rejects stale handles.
    unsafe { IsWindow(window) != 0 && SetForegroundWindow(window) != 0 }
}

pub(crate) fn prepare(window: &impl HasWindowHandle) {
    let Some(window) = hwnd(window) else { return };
    // A surface draws its own shape: no system corners, no system border.
    set_attribute(window, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND);
    set_attribute(window, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE);
    set_attribute(window, DWMWA_CLOAK, 1);
    // A tool window is left out of the taskbar and Alt+Tab.
    change_style(window, WS_EX_TOOLWINDOW | PASSIVE, 0);
}

/// Click-through (layered and transparent to hit-testing) and never
/// activated, as tao itself does it for click-through windows.
const PASSIVE: u32 = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE;

pub(crate) fn set_interactive(window: &impl HasWindowHandle, interactive: bool) {
    let Some(window) = hwnd(window) else { return };
    let passive = WS_EX_TRANSPARENT | WS_EX_NOACTIVATE;
    if interactive {
        change_style(window, 0, passive);
    } else {
        change_style(window, passive, 0);
    }
}

fn change_style(window: HWND, add: u32, remove: u32) {
    // SAFETY: plain style bits on a window we own; SWP_NOACTIVATE keeps the
    // refresh from activating it.
    unsafe {
        let style = GetWindowLongPtrW(window, GWL_EXSTYLE) as u32;
        SetWindowLongPtrW(window, GWL_EXSTYLE, ((style | add) & !remove) as isize);
        SetWindowPos(
            window,
            std::ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

pub(crate) fn set_shown(window: &impl HasWindowHandle, shown: bool) {
    if let Some(window) = hwnd(window) {
        set_attribute(window, DWMWA_CLOAK, i32::from(!shown));
    }
}

pub(crate) fn take_focus(window: &impl HasWindowHandle) -> bool {
    // Allowed right after a hotkey, since the hotkey's message was the last
    // input. No tricks beyond that: if Windows refuses, the user clicks.
    hwnd(window).is_some_and(|window| unsafe { SetForegroundWindow(window) != 0 })
}

fn hwnd(window: &impl HasWindowHandle) -> Option<HWND> {
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as HWND),
        _ => None,
    }
}

fn set_attribute<T: Copy>(window: HWND, attribute: i32, value: T) {
    // SAFETY: `value` lives for the call and its size is passed along; DWM
    // copies it. Unsupported attributes (older Windows) fail harmlessly.
    unsafe {
        DwmSetWindowAttribute(
            window,
            attribute as u32,
            (&raw const value).cast::<c_void>(),
            size_of::<T>() as u32,
        );
    }
}

fn window_title(window: HWND) -> String {
    // SAFETY: the buffer is as long as we say; the call writes at most that
    // many UTF-16 units and returns how many it wrote.
    unsafe {
        let length = GetWindowTextLengthW(window);
        if length <= 0 {
            return String::new();
        }
        let mut buffer = vec![0u16; length as usize + 1];
        let written = GetWindowTextW(window, buffer.as_mut_ptr(), buffer.len() as i32);
        String::from_utf16_lossy(&buffer[..written.max(0) as usize])
    }
}

fn process_path(window: HWND) -> Option<String> {
    // SAFETY: the process handle is checked and closed; the buffer size is
    // passed in and the returned size bounds what is read.
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(window, &mut pid);
        if pid == 0 {
            return None;
        }
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let mut buffer = vec![0u16; 1024];
        let mut size = buffer.len() as u32;
        let ok =
            QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, buffer.as_mut_ptr(), &mut size);
        CloseHandle(process);
        (ok != 0).then(|| String::from_utf16_lossy(&buffer[..size as usize]))
    }
}

//! Windows: the foreground window, a surface hidden by DWM cloaking, and
//! text fields read through UI Automation.
//!
//! Showing a window with `ShowWindow` activates it, which would take the
//! keyboard from the user. A cloaked window stays shown as far as Windows is
//! concerned but is not drawn, not hit and not listed in Alt+Tab, so
//! cloaking and uncloaking never moves focus.
#![allow(unsafe_code)]

use std::ffi::c_void;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, IUIAutomation, IUIAutomation2, IUIAutomationElement, IUIAutomationTextPattern,
    IUIAutomationValuePattern, UIA_TextPatternId, UIA_ValuePatternId,
};
use windows::core::Interface;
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

/// How long UI Automation waits for an app before giving up, in ms.
const AUTOMATION_TIMEOUT_MS: u32 = 1_000;

thread_local! {
    /// UI Automation for this thread, made on first use.
    static AUTOMATION: Option<IUIAutomation> = automation();
}

fn automation() -> Option<IUIAutomation> {
    // SAFETY: COM set-up for this thread. A thread that already chose its
    // COM model keeps it; UI Automation works in either.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let automation: IUIAutomation =
            CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
        // An app that hangs would otherwise hold a call for 20 seconds.
        if let Ok(timed) = automation.cast::<IUIAutomation2>() {
            let _ = timed.SetConnectionTimeout(AUTOMATION_TIMEOUT_MS);
            let _ = timed.SetTransactionTimeout(AUTOMATION_TIMEOUT_MS);
        }
        Some(automation)
    }
}

/// A focused element that offers its text.
pub(crate) struct Field {
    element: IUIAutomationElement,
}

pub(crate) fn focused_field() -> Option<Field> {
    AUTOMATION.with(|automation| {
        let automation = automation.as_ref()?;
        // SAFETY: calls on COM objects made on this thread.
        unsafe {
            let element = automation.GetFocusedElement().ok()?;
            if element.CurrentIsPassword().ok()?.as_bool() {
                return None;
            }
            let field = Field { element };
            (field.text_pattern().is_some() || field.value_pattern().is_some()).then_some(field)
        }
    })
}

impl Field {
    pub(crate) fn text(&self) -> Option<String> {
        // One unit past the limit tells a text that is too long from one
        // that just fits; Field::text turns it away.
        let limit = i32::try_from(crate::FIELD_TEXT_LIMIT + 1).unwrap_or(i32::MAX);
        // SAFETY: calls on COM objects made on this thread.
        unsafe {
            if let Some(pattern) = self.text_pattern()
                && let Ok(text) = pattern.DocumentRange().and_then(|all| all.GetText(limit))
            {
                return (text.len() <= crate::FIELD_TEXT_LIMIT).then(|| text.to_string());
            }
            Some(self.value_pattern()?.CurrentValue().ok()?.to_string())
        }
    }

    pub(crate) fn same(&self, other: &Self) -> bool {
        AUTOMATION.with(|automation| {
            automation.as_ref().is_some_and(|automation| {
                // SAFETY: calls on COM objects made on this thread.
                unsafe { automation.CompareElements(&self.element, &other.element) }
                    .is_ok_and(|same| same.as_bool())
            })
        })
    }

    /// Documents and rich text offer their text this way.
    unsafe fn text_pattern(&self) -> Option<IUIAutomationTextPattern> {
        // SAFETY: a call on a COM object made on this thread.
        unsafe { self.element.GetCurrentPatternAs(UIA_TextPatternId) }.ok()
    }

    /// Plain text boxes offer their text this way.
    unsafe fn value_pattern(&self) -> Option<IUIAutomationValuePattern> {
        // SAFETY: a call on a COM object made on this thread.
        unsafe { self.element.GetCurrentPatternAs(UIA_ValuePatternId) }.ok()
    }
}

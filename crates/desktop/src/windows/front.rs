//! Bringing a window to the front, the way a process that was not given
//! the foreground has to.
//!
//! Windows lets only some processes call `SetForegroundWindow`: the one that
//! received the last input, the foreground process and a few more. A `trice
//! do` started by a test harness or a VM's server is none of them, so the
//! bare call fails there and the window stays behind. Each way below is
//! tried in order and checked against `GetForegroundWindow` before the next
//! one is; only when all of them fail is the answer no. The sequence is
//! AutoHotkey's `SetForegroundWindowEx`, with UI Automation's focus added
//! before the keystroke.

use std::thread::sleep;
use std::time::Duration;

use windows::Win32::Foundation::HWND as Handle;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, SetFocus, VK_MENU,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, GW_OWNER, GetForegroundWindow, GetWindow, GetWindowThreadProcessId,
    IsHungAppWindow, IsIconic, IsWindow, SW_RESTORE, SetForegroundWindow, ShowWindow,
};

/// How long Windows gets to move the foreground after a call that says it
/// did: it can report failure for a switch that then happens a moment
/// later, and success for one that does not.
const SETTLE: Duration = Duration::from_millis(40);

/// A key no keyboard has, which Windows takes as a keystroke between an
/// Alt press and its release, so that the release does not open the
/// window's menu bar. AutoHotkey uses the same, and documents 0xE8 as
/// unassigned.
const MENU_MASK: u16 = 0xE8;

/// Brings `window` to the front and says whether it is there.
pub(super) fn bring_to_front(window: HWND) -> bool {
    // SAFETY: every call accepts any window handle.
    unsafe {
        if IsWindow(window) == 0 {
            return false;
        }
        // A minimized window cannot be brought forward until it is restored.
        if IsIconic(window) != 0 {
            ShowWindow(window, SW_RESTORE);
        }
        if in_front(window) {
            return true;
        }
        // A window that does not answer would hold the calls below for good.
        if IsHungAppWindow(window) != 0 {
            return false;
        }
        // 1. The plain call: all that is needed where Trice may set the
        //    foreground, and cheap where it may not.
        if settled(window, || SetForegroundWindow(window) != 0) {
            eprintln!("trice: window brought forward by SetForegroundWindow");
            return true;
        }
        // 2. Join the input queues of the foreground window's thread and the
        //    target's: Windows lets a thread that shares the foreground's
        //    input set it. Attached threads are always detached again.
        if with_attached_input(window) {
            eprintln!("trice: window brought forward by attached input");
            return true;
        }
        // 3. UI Automation's focus on the window, which asks the app itself
        //    to take the keyboard, and so is not the foreground lock's to
        //    refuse.
        if uia_focus(window) && settled(window, || true) {
            eprintln!("trice: window brought forward by UI Automation focus");
            return true;
        }
        // 4. An Alt key release lifts the foreground lock ("the system
        //    enables SetForegroundWindow if the user presses the ALT key"),
        //    with a mask key in between so no menu bar activates.
        alt_tap();
        let brought = settled(window, || SetForegroundWindow(window) != 0);
        eprintln!(
            "trice: window {} by the Alt tap",
            if brought {
                "brought forward"
            } else {
                "NOT brought forward, all four ways failed"
            }
        );
        brought
    }
}

/// Whether `window`, or a window it owns, has the foreground. A window that
/// owns a visible dialog cannot itself be the foreground window, so its
/// dialog being in front counts.
pub(super) fn in_front(window: HWND) -> bool {
    // SAFETY: no arguments; the handles are only compared.
    unsafe {
        let mut front = GetForegroundWindow();
        for _ in 0..8 {
            if front.is_null() {
                return false;
            }
            if front == window {
                return true;
            }
            front = GetWindow(front, GW_OWNER);
        }
        false
    }
}

/// Runs `attempt`, gives Windows a moment, and checks the result.
fn settled(window: HWND, attempt: impl FnOnce() -> bool) -> bool {
    attempt();
    sleep(SETTLE);
    in_front(window)
}

/// Step 2: attach this thread to the foreground window's thread, and that
/// one to the target's, then set the foreground, raise the window and give
/// it the focus.
unsafe fn with_attached_input(window: HWND) -> bool {
    // SAFETY: thread ids come from the system; a failed attach is reported
    // by its return value, and what attached is detached before returning.
    unsafe {
        let front = GetForegroundWindow();
        let (mine, theirs) = (
            GetCurrentThreadId(),
            GetWindowThreadProcessId(window, std::ptr::null_mut()),
        );
        let theirs_front = match front.is_null() {
            true => 0,
            false => GetWindowThreadProcessId(front, std::ptr::null_mut()),
        };
        let mut attached = Vec::new();
        for (from, to) in [(mine, theirs_front), (theirs_front, theirs)] {
            if from != 0 && to != 0 && from != to && AttachThreadInput(from, to, 1) != 0 {
                attached.push((from, to));
            }
        }
        let mut done = false;
        for _ in 0..3 {
            done = settled(window, || {
                let set = SetForegroundWindow(window) != 0;
                BringWindowToTop(window);
                SetFocus(window);
                set
            });
            if done {
                break;
            }
        }
        for (from, to) in attached {
            AttachThreadInput(from, to, 0);
        }
        done
    }
}

/// Step 3: asks UI Automation to focus the window's element.
fn uia_focus(window: HWND) -> bool {
    let Some(automation) = super::automation(2_000) else {
        return false;
    };
    // SAFETY: calls on a COM object made on this thread.
    unsafe {
        automation
            .ElementFromHandle(Handle(window))
            .and_then(|element| element.SetFocus())
            .is_ok()
    }
}

/// Step 4: Alt down, the mask key down and up, Alt up.
fn alt_tap() {
    let key = |vk: u16, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if up { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let inputs = [
        key(VK_MENU, false),
        key(MENU_MASK, false),
        key(MENU_MASK, true),
        key(VK_MENU, true),
    ];
    // SAFETY: the array and the size of one input are what SendInput takes.
    unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            size_of::<INPUT>() as i32,
        );
    }
}

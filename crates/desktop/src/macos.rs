//! macOS: the frontmost app, and a surface that floats on every Space.
//!
//! Trice runs as an accessory app, so ordering its window to the front does
//! not activate it; the user's app keeps the keyboard until Trice asks.
#![allow(unsafe_code)]

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSApplication, NSApplicationActivationOptions, NSRunningApplication, NSView, NSWindow,
    NSWindowCollectionBehavior, NSWorkspace,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::Focus;

/// The frontmost app's process id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Target(i32);

pub(crate) fn may_type(ask: bool) -> bool {
    use objc2_application_services::{AXIsProcessTrustedWithOptions, kAXTrustedCheckOptionPrompt};
    use objc2_core_foundation::{CFBoolean, CFDictionary, CFString};

    // SAFETY: a constant string exported by ApplicationServices.
    let key: &CFString = unsafe { kAXTrustedCheckOptionPrompt };
    let options = CFDictionary::<CFString, CFBoolean>::from_slices(&[key], &[CFBoolean::new(ask)]);
    let options: &CFDictionary = (*options).as_ref();
    // SAFETY: the options map a CFString key to a CFBoolean, as documented.
    unsafe { AXIsProcessTrustedWithOptions(Some(options)) }
}

/// A double-clicked program opens in Terminal, which stays open after it.
pub(crate) fn open_terminal() -> bool {
    false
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

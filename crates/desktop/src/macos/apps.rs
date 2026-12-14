//! macOS: apps' windows read and operated through the Accessibility API,
//! which needs the user's permission under Privacy & Security.

use std::ptr::NonNull;

use objc2_app_kit::{
    NSApplicationActivationOptions, NSApplicationActivationPolicy, NSRunningApplication,
    NSWorkspace,
};
use objc2_application_services::{AXError, AXUIElement};
use objc2_core_foundation::{CFArray, CFBoolean, CFNumber, CFRetained, CFString, CFType};

use trice_core::{Control, Found, Kind, State, needs_screen};

use super::{Target, attribute};
use crate::window::{
    Input, Operated, Operation, Read, Typed, keyboard, moved_on, refound, set_unseen, value_taken,
};

/// How long an app may take to answer while Trice reads or operates it, in
/// seconds: a large window of a busy app can take a while.
const PATIENCE_S: f32 = 5.0;
/// The most controls read of one window, and how deep.
const NODES: usize = 4_000;
const DEPTH: usize = 60;

/// The app whose window Trice reads: macOS addresses windows through the
/// process that owns them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WindowTarget(pub(super) i32);

/// Whether the app describes its windows only once asked to, as apps
/// built on Electron do: asking is setting `AXManualAccessibility`, which
/// only they accept, so this asks as it tells.
pub(crate) fn describes_late(target: &WindowTarget) -> bool {
    // SAFETY: creates a reference to the app's accessibility object and
    // sets an attribute on it, which the app may refuse.
    unsafe {
        let app = AXUIElement::new_application(target.0);
        app.set_messaging_timeout(PATIENCE_S);
        let manual = CFString::from_static_str("AXManualAccessibility");
        app.set_attribute_value(&manual, CFBoolean::new(true)) == AXError::Success
    }
}

pub(crate) fn window_at(focus: &Target) -> Option<WindowTarget> {
    NSRunningApplication::runningApplicationWithProcessIdentifier(focus.0)
        .map(|_| WindowTarget(focus.0))
}

/// The regular apps that run, each with no window title.
pub(crate) fn open_windows() -> Vec<(String, String)> {
    let running = NSWorkspace::sharedWorkspace().runningApplications();
    (0..running.count())
        .map(|i| running.objectAtIndex(i))
        .filter(|running| running.activationPolicy() == NSApplicationActivationPolicy::Regular)
        .filter_map(|running| {
            running
                .localizedName()
                .map(|n| (n.to_string(), String::new()))
        })
        .collect()
}

pub(crate) fn find_window(app: &str) -> Option<WindowTarget> {
    let running = NSWorkspace::sharedWorkspace().runningApplications();
    let apps: Vec<(String, String, i32)> = (0..running.count())
        .map(|i| running.objectAtIndex(i))
        .filter(|running| running.activationPolicy() == NSApplicationActivationPolicy::Regular)
        .map(|running| {
            let name = running
                .localizedName()
                .map(|n| n.to_string())
                .unwrap_or_default();
            let id = running
                .bundleIdentifier()
                .map(|n| n.to_string())
                .unwrap_or_default();
            (name, id, running.processIdentifier())
        })
        .collect();
    let pairs = apps
        .iter()
        .map(|(name, id, _)| (name.as_str(), id.as_str()));
    crate::best_app(app, pairs).map(|i| WindowTarget(apps[i].2))
}

/// The front window of the app `target` names.
fn front_window(target: &WindowTarget) -> Result<(String, CFRetained<AXUIElement>), String> {
    let name = NSRunningApplication::runningApplicationWithProcessIdentifier(target.0)
        .and_then(|running| running.localizedName())
        .map(|name| name.to_string())
        .ok_or("That app has quit.")?;
    if !crate::may_type(false) {
        return Err(
            "Trice may not read other apps yet: allow it under Privacy & Security, \
                    Accessibility."
                .into(),
        );
    }
    // SAFETY: creates a reference to the app's accessibility object, and
    // sets how long it may take to answer.
    let app = unsafe { AXUIElement::new_application(target.0) };
    // SAFETY: as above.
    unsafe { app.set_messaging_timeout(PATIENCE_S) };
    let window = ["AXFocusedWindow", "AXMainWindow"]
        .into_iter()
        .find_map(|name| attribute(&app, name)?.downcast::<AXUIElement>().ok())
        .or_else(|| children_named(&app, "AXWindows").into_iter().next())
        .ok_or_else(|| format!("{name} has no window open."))?;
    Ok((name, window))
}

/// The title of the window the Accessibility read takes, which `bring_forward`
/// raises: the focused or the main window.
pub(super) fn front_title(target: &WindowTarget) -> Option<String> {
    let (_, window) = front_window(target).ok()?;
    Some(text_of(&window, "AXTitle"))
}

pub(crate) fn read(target: &WindowTarget) -> Result<Read, String> {
    let (app, window) = front_window(target)?;
    let mut read = Read {
        app,
        title: text_of(&window, "AXTitle"),
        found: Vec::new(),
        paths: Vec::new(),
    };
    walk(&window, 0, &mut Vec::new(), &mut read);
    Ok(read)
}

/// Adds `element` and what it holds to `read`, in reading order.
fn walk(element: &AXUIElement, depth: usize, path: &mut Vec<u32>, read: &mut Read) {
    if read.found.len() >= NODES || depth > DEPTH {
        return;
    }
    let Some(found) = describe(element, depth) else {
        return;
    };
    read.found.push(found);
    read.paths.push(path.clone());
    for (i, child) in children_named(element, "AXChildren").iter().enumerate() {
        path.push(i as u32);
        walk(child, depth + 1, path, read);
        path.pop();
    }
}

/// The elements an attribute such as `AXChildren` lists.
fn children_named(element: &AXUIElement, name: &'static str) -> Vec<CFRetained<AXUIElement>> {
    let Some(list) = attribute(element, name).and_then(|value| value.downcast::<CFArray>().ok())
    else {
        return Vec::new();
    };
    (0..list.len())
        // SAFETY: the Accessibility API lists elements under these names.
        .filter_map(|i| unsafe { list.cast_unchecked::<CFType>() }.get(i))
        .filter_map(|item| item.downcast::<AXUIElement>().ok())
        .collect()
}

/// The text of an attribute, or nothing.
fn text_of(element: &AXUIElement, name: &'static str) -> String {
    attribute(element, name)
        .and_then(|value| value.downcast::<CFString>().ok())
        .map(|text| text.to_string())
        .unwrap_or_default()
}

/// A yes-or-no attribute, where the element has it.
fn flag(element: &AXUIElement, name: &'static str) -> Option<bool> {
    let value = attribute(element, name)?;
    match value.downcast::<CFBoolean>() {
        Ok(flag) => Some(flag.as_bool()),
        Err(value) => value
            .downcast::<CFNumber>()
            .ok()
            .and_then(|number| number.as_i64())
            .map(|n| n != 0),
    }
}

/// Whether the element's attribute can be changed, as a field's value can.
fn settable(element: &AXUIElement, name: &'static str) -> bool {
    let name = CFString::from_static_str(name);
    let mut can = 0u8;
    // SAFETY: `can` is a valid place for the answer.
    let error = unsafe { element.is_attribute_settable(&name, NonNull::from(&mut can)) };
    error == AXError::Success && can != 0
}

/// A control as the element describes itself; `None` for what only
/// scrolls or separates, and everything in it.
fn describe(element: &AXUIElement, depth: usize) -> Option<Found> {
    let role = text_of(element, "AXRole");
    let subrole = text_of(element, "AXSubrole");
    let kind = kind(&role, &subrole)?;
    let secret = subrole == "AXSecureTextField";
    let value = attribute(element, "AXValue");
    let words = value
        .clone()
        .and_then(|value| value.downcast::<CFString>().ok())
        .map(|text| text.to_string());
    let number = value
        .and_then(|value| value.downcast::<CFNumber>().ok())
        .and_then(|number| number.as_f64());
    let mut name = text_of(element, "AXTitle");
    for other in ["AXDescription", "AXPlaceholderValue"] {
        if name.trim().is_empty() {
            name = text_of(element, other);
        }
    }
    // Text shows its words as its value.
    let value = match kind {
        Kind::Text if name.trim().is_empty() => {
            name = words.unwrap_or_default();
            None
        }
        _ if secret => None,
        Kind::CheckBox | Kind::RadioButton | Kind::Tab => None,
        _ => words.or_else(|| number.map(|n| n.to_string())),
    };
    let checked = matches!(kind, Kind::CheckBox).then(|| number.is_some_and(|n| n != 0.0));
    let editable =
        matches!(kind, Kind::Field | Kind::Document | Kind::Choice) && settable(element, "AXValue");
    Some(Found {
        depth,
        offscreen: false,
        folded: false,
        control: Control {
            depth: 0,
            kind,
            role: text_of(element, "AXRoleDescription"),
            name,
            value,
            state: State {
                enabled: flag(element, "AXEnabled").unwrap_or(true),
                focused: flag(element, "AXFocused").unwrap_or(false),
                checked,
                expanded: flag(element, "AXExpanded"),
                selected: flag(element, "AXSelected").unwrap_or(false)
                    || (kind == Kind::Tab && number.is_some_and(|n| n != 0.0)),
                editable,
                secret,
                offscreen: false,
            },
        },
    })
}

/// The kind of an Accessibility role; `None` for scroll bars, splitters
/// and columns, which a look leaves out with everything in them.
fn kind(role: &str, subrole: &str) -> Option<Kind> {
    Some(match role {
        "AXButton" | "AXMenuButton" | "AXDisclosureTriangle" => Kind::Button,
        "AXTextField" | "AXTextArea" => Kind::Field,
        "AXWebArea" => Kind::Document,
        "AXStaticText" | "AXHeading" => Kind::Text,
        "AXLink" => Kind::Link,
        "AXCheckBox" => Kind::CheckBox,
        "AXRadioButton" if subrole == "AXTabButton" => Kind::Tab,
        "AXRadioButton" => Kind::RadioButton,
        "AXList" | "AXOutline" | "AXBrowser" => Kind::List,
        "AXRow" => Kind::Item,
        "AXCell" => Kind::Cell,
        "AXTable" | "AXGrid" => Kind::Table,
        "AXMenu" | "AXMenuBar" => Kind::Menu,
        "AXMenuItem" | "AXMenuBarItem" => Kind::MenuItem,
        "AXPopUpButton" | "AXComboBox" => Kind::Choice,
        "AXSlider" | "AXIncrementor" | "AXProgressIndicator" | "AXLevelIndicator" => Kind::Slider,
        "AXToolbar" => Kind::Toolbar,
        "AXImage" => Kind::Image,
        "AXWindow" | "AXSheet" | "AXDrawer" => Kind::Window,
        "AXScrollBar" | "AXSplitter" | "AXValueIndicator" | "AXGrowArea" | "AXColumn"
        | "AXRuler" => return None,
        "AXGroup" | "AXScrollArea" | "AXSplitGroup" | "AXLayoutArea" | "AXTabGroup"
        | "AXUnknown" | "" => Kind::Group,
        _ => Kind::Other,
    })
}

pub(crate) fn operate(
    target: &WindowTarget,
    path: &[u32],
    expected: &Control,
    operation: Operation<'_>,
    input: Input,
) -> Result<Operated, String> {
    // The element at `path` and what it is now.
    let at = |path: &[u32]| -> Option<(CFRetained<AXUIElement>, Found)> {
        let (_, mut element) = front_window(target).ok()?;
        for &i in path {
            element = children_named(&element, "AXChildren")
                .into_iter()
                .nth(i as usize)?;
        }
        let found = describe(&element, path.len())?;
        Some((element, found))
    };
    let same = |found: &Found| expected.still_is(&found.control);
    front_window(target)?;
    let (element, found, again) = match at(path) {
        Some((element, found)) if same(&found) => (element, found, false),
        here => {
            // The tree may have been rebuilt around the control: look for
            // it in the live window by kind and name.
            let now = here.as_ref().map(|(_, found)| &found.control);
            let live = read(target)?;
            let (element, found) = refound(expected, &live.found)
                .and_then(|i| at(&live.paths[i]))
                .ok_or_else(|| moved_on(expected, now))?;
            if !same(&found) {
                return Err(moved_on(expected, now));
            }
            (element, found, true)
        }
    };
    let typed = match operation {
        Operation::Click => press(&element).map(|()| Typed::Set)?,
        Operation::Focus => {
            if input == Input::Withheld {
                return Err(needs_screen("a grid of cells takes its text key by key."));
            }
            let focused = CFString::from_static_str("AXFocused");
            // SAFETY: sets an attribute of an element this process holds.
            match unsafe { element.set_attribute_value(&focused, CFBoolean::new(true)) } {
                AXError::Success => Typed::Focused,
                _ => return Err("The control did not take the keyboard.".into()),
            }
        }
        Operation::Type(text) => {
            if found.control.state.secret {
                return Err("Trice does not type passwords; type it yourself.".into());
            }
            let value = CFString::from_str(text);
            let name = CFString::from_static_str("AXValue");
            let mut held = None;
            // SAFETY: sets an attribute of an element this process holds.
            if settable(&element, "AXValue") {
                let before = value_words(&element);
                held = before.clone();
                // SAFETY: as above.
                if unsafe { element.set_attribute_value(&name, &value) } == AXError::Success {
                    let after = value_words(&element);
                    // Web editors say success and keep their old content:
                    // then the field gets the keyboard and the caller types.
                    if value_taken(before.as_deref(), after.as_deref(), text) {
                        return Ok(Operated {
                            typed: Typed::Set,
                            refound: again,
                        });
                    }
                    held = set_unseen(held, text);
                }
            }
            if input == Input::Withheld {
                return Err(needs_screen(
                    "the field takes keys only, so the text can only be typed key by key.",
                ));
            }
            let focused = CFString::from_static_str("AXFocused");
            // SAFETY: as above.
            match unsafe { element.set_attribute_value(&focused, CFBoolean::new(true)) } {
                AXError::Success => keyboard(held.as_deref()),
                _ => return Err("The field did not take the keyboard.".into()),
            }
        }
    };
    Ok(Operated {
        typed,
        refound: again,
    })
}

/// The words an element holds as its value, if it holds words.
fn value_words(element: &AXUIElement) -> Option<String> {
    attribute(element, "AXValue")?
        .downcast::<CFString>()
        .ok()
        .map(|text| text.to_string())
}

/// Presses `element` with the first action it offers of those that do
/// what a click does.
fn press(element: &AXUIElement) -> Result<(), String> {
    for action in ["AXPress", "AXPick", "AXConfirm", "AXOpen", "AXShowMenu"] {
        let action = CFString::from_static_str(action);
        // SAFETY: asks an element this process holds to perform an action.
        match unsafe { element.perform_action(&action) } {
            AXError::Success => return Ok(()),
            AXError::ActionUnsupported => continue,
            error => return Err(format!("The app refused the click ({}).", error.0)),
        }
    }
    Err("That control cannot be clicked.".into())
}

/// Whether the window's app is the frontmost one.
pub(crate) fn in_front(target: &WindowTarget) -> bool {
    NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .is_some_and(|app| app.processIdentifier() == target.0)
}

pub(crate) fn bring_forward(target: &WindowTarget) -> bool {
    let Some(running) = NSRunningApplication::runningApplicationWithProcessIdentifier(target.0)
    else {
        return false;
    };
    let active = running.activateWithOptions(NSApplicationActivationOptions::empty());
    if let Ok((_, window)) = front_window(target) {
        let raise = CFString::from_static_str("AXRaise");
        // SAFETY: asks a window this process holds to come forward.
        let _ = unsafe { window.perform_action(&raise) };
    }
    active
}

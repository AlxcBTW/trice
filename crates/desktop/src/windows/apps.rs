//! Windows: apps' windows read and operated through UI Automation, in its
//! control view, which leaves out what only lays controls out.

use windows::Win32::Foundation::{HWND as Handle, POINT};
use windows::Win32::UI::Accessibility::{
    ExpandCollapseState_Collapsed, ExpandCollapseState_Expanded,
    ExpandCollapseState_PartiallyExpanded, IUIAutomation, IUIAutomationCacheRequest,
    IUIAutomationElement, IUIAutomationExpandCollapsePattern, IUIAutomationInvokePattern,
    IUIAutomationLegacyIAccessiblePattern, IUIAutomationScrollItemPattern,
    IUIAutomationSelectionItemPattern, IUIAutomationTogglePattern, IUIAutomationValuePattern,
    ToggleState_On, TreeScope, TreeScope_Children, TreeScope_Element, TreeScope_Subtree,
    UIA_BoundingRectanglePropertyId, UIA_CONTROLTYPE_ID, UIA_ControlTypePropertyId,
    UIA_ExpandCollapseExpandCollapseStatePropertyId, UIA_ExpandCollapsePatternId,
    UIA_HasKeyboardFocusPropertyId, UIA_InvokePatternId, UIA_IsEnabledPropertyId,
    UIA_IsOffscreenPropertyId, UIA_IsPasswordPropertyId, UIA_LegacyIAccessiblePatternId,
    UIA_LocalizedControlTypePropertyId, UIA_NamePropertyId, UIA_ScrollItemPatternId,
    UIA_SelectionItemIsSelectedPropertyId, UIA_SelectionItemPatternId, UIA_SpinnerControlTypeId,
    UIA_TogglePatternId, UIA_ToggleToggleStatePropertyId, UIA_ValueIsReadOnlyPropertyId,
    UIA_ValuePatternId, UIA_ValueValuePropertyId,
};
use windows::core::BSTR;
use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows_sys::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEINPUT, SendInput,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GWL_EXSTYLE, GetClassNameW, GetWindow, GetWindowLongPtrW, GetWindowRect,
    GetWindowThreadProcessId, IsWindow, IsWindowVisible, SetCursorPos, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW,
};

use trice_core::{Control, Found, Kind, State, needs_screen};

use super::{Target, automation, process_path, window_title};
use crate::app_name_from_path;
use crate::window::{
    Input, Operated, Operation, Read, Typed, keyboard, moved_on, refound, set_unseen, value_taken,
};

/// How long reading or operating an app may wait for it, in ms: a large
/// window of a busy app can take seconds to describe itself.
const PATIENCE_MS: u32 = 5_000;
/// The least width and height of a window without a title that Trice
/// counts as one to work in; smaller ones are an app's helpers.
const UNTITLED_SIDE: i32 = 200;
/// The most controls read of one window, and how deep.
const NODES: usize = 4_000;
const DEPTH: usize = 60;

thread_local! {
    /// UI Automation for reading apps on this thread, made on first use.
    static LOOKING: Option<IUIAutomation> = automation(PATIENCE_MS);
}

/// A top-level window, kept as a number so a `Window` can cross threads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WindowTarget(pub(super) isize);

/// Whether the window is Chromium's, which describes its page only once
/// UI Automation asks: Chrome, Edge, and apps built on Chromium such as
/// Spotify, Slack or Visual Studio Code.
pub(crate) fn describes_late(window: &WindowTarget) -> bool {
    let mut class = [0u16; 64];
    // SAFETY: the buffer and its length match; any window value is checked.
    let length = unsafe { GetClassNameW(window.0 as HWND, class.as_mut_ptr(), class.len() as i32) };
    String::from_utf16_lossy(&class[..length.max(0) as usize]).starts_with("Chrome_WidgetWin")
}

/// Whether the window, or a dialog it owns, has the foreground.
pub(crate) fn in_front(window: &WindowTarget) -> bool {
    super::front::in_front(window.0 as HWND)
}

pub(crate) fn window_at(focus: &Target) -> Option<WindowTarget> {
    let window = focus.0 as HWND;
    // SAFETY: IsWindow accepts any value and rejects stale handles.
    (unsafe { IsWindow(window) } != 0).then_some(WindowTarget(focus.0))
}

pub(crate) fn find_window(app: &str) -> Option<WindowTarget> {
    let windows = app_windows();
    let named: Vec<(String, String)> = windows
        .iter()
        .map(|&window| {
            let path = process_path(window);
            let name = path.as_deref().map(app_name_from_path).unwrap_or_default();
            // A window without a title is found by what its program calls
            // itself: msedge.exe is Microsoft Edge.
            let title = match window_title(window) {
                title if title.is_empty() => {
                    path.as_deref().and_then(described).unwrap_or_default()
                }
                title => title,
            };
            (name, title)
        })
        .collect();
    let pairs = named
        .iter()
        .map(|(name, title)| (name.as_str(), title.as_str()));
    crate::best_app(app, pairs).map(|i| WindowTarget(windows[i] as isize))
}

/// What the program at `path` calls itself, such as "Microsoft Edge" for
/// msedge.exe: the description in its version information.
fn described(path: &str) -> Option<String> {
    let wide = |text: &str| text.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let file = wide(path);
    // SAFETY: every buffer outlives the calls that read it, and its length
    // is the one given; what VerQueryValueW points to lies inside `data`.
    unsafe {
        let size = GetFileVersionInfoSizeW(file.as_ptr(), std::ptr::null_mut());
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        if GetFileVersionInfoW(file.as_ptr(), 0, size, data.as_mut_ptr().cast()) == 0 {
            return None;
        }
        let mut found = std::ptr::null_mut();
        let mut length = 0u32;
        let translation = wide("\\VarFileInfo\\Translation");
        if VerQueryValueW(
            data.as_ptr().cast(),
            translation.as_ptr(),
            &mut found,
            &mut length,
        ) == 0
            || length < 4
        {
            return None;
        }
        let pair = found as *const u16;
        let (language, code_page) = (*pair, *pair.add(1));
        let key = wide(&format!(
            "\\StringFileInfo\\{language:04x}{code_page:04x}\\FileDescription"
        ));
        if VerQueryValueW(data.as_ptr().cast(), key.as_ptr(), &mut found, &mut length) == 0
            || length == 0
        {
            return None;
        }
        let text = std::slice::from_raw_parts(found as *const u16, length as usize);
        let text = String::from_utf16_lossy(text);
        let text = text.trim_end_matches(char::from(0)).trim();
        (!text.is_empty()).then(|| text.to_owned())
    }
}

/// The app and title of each window a user can switch to, front first.
pub(crate) fn open_windows() -> Vec<(String, String)> {
    app_windows()
        .into_iter()
        .map(|window| {
            let app = process_path(window)
                .map(|path| app_name_from_path(&path))
                .unwrap_or_default();
            (app, window_title(window))
        })
        .collect()
}

/// The windows a user can switch to, front first, without Trice's own. A
/// dialog its app owns counts: it is where the app waits for the user. A
/// window without a title counts when it stands on its own and is large
/// enough to work in, as a browser's first window after it is installed.
fn app_windows() -> Vec<HWND> {
    unsafe extern "system" fn each(window: HWND, list: LPARAM) -> i32 {
        // SAFETY: `list` is the vector passed to EnumWindows below, alive
        // for the whole enumeration.
        let list = unsafe { &mut *(list as *mut Vec<HWND>) };
        list.push(window);
        1
    }
    let mut all: Vec<HWND> = Vec::new();
    // SAFETY: the callback only pushes to the vector it is given.
    unsafe { EnumWindows(Some(each), &mut all as *mut Vec<HWND> as LPARAM) };
    // SAFETY: no arguments.
    let own = unsafe { GetCurrentProcessId() };
    all.into_iter()
        .filter(|&window| {
            // SAFETY: every call accepts any window handle.
            unsafe {
                let mut pid = 0;
                GetWindowThreadProcessId(window, &mut pid);
                let mut cloaked = 0u32;
                DwmGetWindowAttribute(
                    window,
                    DWMWA_CLOAKED as u32,
                    (&mut cloaked as *mut u32).cast(),
                    size_of::<u32>() as u32,
                );
                let extended = GetWindowLongPtrW(window, GWL_EXSTYLE) as u32;
                let tool = extended & WS_EX_TOOLWINDOW != 0;
                let untitled_app = || {
                    let mut bounds: RECT = std::mem::zeroed();
                    let large = GetWindowRect(window, &mut bounds) != 0
                        && bounds.right - bounds.left >= UNTITLED_SIDE
                        && bounds.bottom - bounds.top >= UNTITLED_SIDE;
                    GetWindow(window, GW_OWNER).is_null()
                        && extended & WS_EX_NOACTIVATE == 0
                        && large
                };
                pid != own
                    && IsWindowVisible(window) != 0
                    && !tool
                    && cloaked == 0
                    && (!window_title(window).is_empty() || untitled_app())
            }
        })
        .collect()
}

pub(crate) fn read(window: &WindowTarget) -> Result<Read, String> {
    let handle = window.0 as HWND;
    // SAFETY: IsWindow accepts any value.
    if unsafe { IsWindow(handle) } == 0 {
        return Err("That window is closed.".into());
    }
    let app = process_path(handle)
        .map(|path| app_name_from_path(&path))
        .unwrap_or_default();
    let title = window_title(handle);
    LOOKING.with(|automation| {
        let automation = automation
            .as_ref()
            .ok_or("UI Automation is not available.")?;
        // SAFETY: calls on COM objects made on this thread.
        unsafe {
            let request = request(automation, TreeScope_Subtree)?;
            let root = automation
                .ElementFromHandleBuildCache(Handle(handle), &request)
                .map_err(|e| format!("{app} did not describe its window: {e}"))?;
            let mut read = Read {
                app,
                title,
                found: Vec::new(),
                paths: Vec::new(),
            };
            walk(&root, 0, &mut Vec::new(), &mut read);
            Ok(read)
        }
    })
}

/// A request for everything a look needs of a control, over `scope`, in
/// the control view.
unsafe fn request(
    automation: &IUIAutomation,
    scope: TreeScope,
) -> Result<IUIAutomationCacheRequest, String> {
    let failed = |e: windows::core::Error| format!("UI Automation failed: {e}");
    // SAFETY: calls on COM objects made on this thread.
    unsafe {
        let request = automation.CreateCacheRequest().map_err(failed)?;
        for property in [
            UIA_ControlTypePropertyId,
            UIA_NamePropertyId,
            UIA_LocalizedControlTypePropertyId,
            UIA_IsOffscreenPropertyId,
            UIA_BoundingRectanglePropertyId,
            UIA_IsEnabledPropertyId,
            UIA_HasKeyboardFocusPropertyId,
            UIA_IsPasswordPropertyId,
            UIA_ValueValuePropertyId,
            UIA_ValueIsReadOnlyPropertyId,
            UIA_ToggleToggleStatePropertyId,
            UIA_ExpandCollapseExpandCollapseStatePropertyId,
            UIA_SelectionItemIsSelectedPropertyId,
        ] {
            request.AddProperty(property).map_err(failed)?;
        }
        for pattern in [
            UIA_ValuePatternId,
            UIA_TogglePatternId,
            UIA_ExpandCollapsePatternId,
            UIA_SelectionItemPatternId,
        ] {
            request.AddPattern(pattern).map_err(failed)?;
        }
        request.SetTreeScope(scope).map_err(failed)?;
        let view = automation.ControlViewCondition().map_err(failed)?;
        request.SetTreeFilter(&view).map_err(failed)?;
        Ok(request)
    }
}

/// Adds `element` and what it holds to `read`, in reading order.
unsafe fn walk(element: &IUIAutomationElement, depth: usize, path: &mut Vec<u32>, read: &mut Read) {
    if read.found.len() >= NODES || depth > DEPTH {
        return;
    }
    // SAFETY: calls on COM objects made on this thread.
    let Some(found) = (unsafe { describe(element, depth) }) else {
        return;
    };
    read.found.push(found);
    read.paths.push(path.clone());
    // SAFETY: as above; an element without children has no array.
    let Ok(children) = (unsafe { element.GetCachedChildren() }) else {
        return;
    };
    // SAFETY: as above.
    let count = unsafe { children.Length() }.unwrap_or(0);
    for i in 0..count {
        // SAFETY: as above, with an index below the array's length.
        if let Ok(child) = unsafe { children.GetElement(i) } {
            path.push(i as u32);
            // SAFETY: as above.
            unsafe { walk(&child, depth + 1, path, read) };
            path.pop();
        }
    }
}

/// A control as its cached properties describe it; `None` for what only
/// scrolls or separates, and everything in it.
unsafe fn describe(element: &IUIAutomationElement, depth: usize) -> Option<Found> {
    // SAFETY: calls on a COM object made on this thread, reading what the
    // request cached.
    unsafe {
        let control_type = element.CachedControlType().ok()?;
        let kind = kind(control_type)?;
        // A spinner with a value to write is a number field, as a browser
        // shows <input type=number>; one without is only its arrows.
        let spinner = control_type == UIA_SpinnerControlTypeId;
        let text =
            |value: windows::core::Result<BSTR>| value.map(|s| s.to_string()).unwrap_or_default();
        let yes =
            |value: windows::core::Result<windows::core::BOOL>| value.is_ok_and(|b| b.as_bool());
        let secret = yes(element.CachedIsPassword());
        let value = element
            .GetCachedPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            .ok();
        let editable = match &value {
            Some(value) => !yes(value.CachedIsReadOnly()),
            None => kind == Kind::Field,
        };
        let value = value
            .filter(|_| !secret)
            .and_then(|value| value.CachedValue().ok())
            .map(|value| value.to_string());
        let checked = element
            .GetCachedPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
            .ok()
            .and_then(|toggle| toggle.CachedToggleState().ok())
            .map(|state| state == ToggleState_On);
        let expanded = element
            .GetCachedPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId)
            .ok()
            .and_then(|pattern| pattern.CachedExpandCollapseState().ok())
            .and_then(|state| match state {
                s if s == ExpandCollapseState_Expanded
                    || s == ExpandCollapseState_PartiallyExpanded =>
                {
                    Some(true)
                }
                s if s == ExpandCollapseState_Collapsed => Some(false),
                _ => None,
            });
        let selected = element
            .GetCachedPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)
            .ok()
            .is_some_and(|item| yes(item.CachedIsSelected()));
        // Some apps, Firefox among them, keep the items of a closed menu,
        // with no room on the screen.
        let folded = matches!(kind, Kind::Menu | Kind::MenuItem)
            && element
                .CachedBoundingRectangle()
                .is_ok_and(|area| area.right <= area.left || area.bottom <= area.top);
        Some(Found {
            depth,
            offscreen: yes(element.CachedIsOffscreen()),
            folded,
            control: Control {
                depth: 0,
                kind,
                role: text(element.CachedLocalizedControlType()),
                name: text(element.CachedName()),
                value,
                state: State {
                    enabled: yes(element.CachedIsEnabled()),
                    focused: yes(element.CachedHasKeyboardFocus()),
                    checked,
                    expanded,
                    selected,
                    editable: editable
                        && (spinner || matches!(kind, Kind::Field | Kind::Document | Kind::Choice)),
                    secret,
                    offscreen: false,
                },
            },
        })
    }
}

/// The kind of a UI Automation control type; `None` for scroll bars,
/// their thumbs, separators and tooltips, which a look leaves out with
/// everything in them.
pub(super) fn kind(control_type: UIA_CONTROLTYPE_ID) -> Option<Kind> {
    Some(match control_type.0 {
        50000 | 50031 => Kind::Button,                // button, split button
        50004 => Kind::Field,                         // edit
        50030 => Kind::Document,                      // document
        50020 => Kind::Text,                          // text
        50005 => Kind::Link,                          // hyperlink
        50002 => Kind::CheckBox,                      // check box
        50013 => Kind::RadioButton,                   // radio button
        50019 => Kind::Tab,                           // tab item
        50008 | 50023 => Kind::List,                  // list, tree
        50007 | 50024 | 50029 | 50035 => Kind::Item, // list item, tree item, data item, header item
        50009 | 50010 => Kind::Menu,                 // menu, menu bar
        50011 => Kind::MenuItem,                     // menu item
        50003 => Kind::Choice,                       // combo box
        50028 | 50036 => Kind::Table,                // data grid, table
        50015 | 50016 | 50012 => Kind::Slider,       // slider, spinner, progress bar
        50021 => Kind::Toolbar,                      // tool bar
        50006 => Kind::Image,                        // image
        50032 => Kind::Window,                       // window
        50014 | 50027 | 50038 | 50022 => return None, // scroll bar, thumb, separator, tooltip
        50025 => Kind::Other,                        // custom
        _ => Kind::Group,                            // group, pane, tab, title bar, status bar, ...
    })
}

pub(crate) fn operate(
    window: &WindowTarget,
    path: &[u32],
    expected: &Control,
    operation: Operation<'_>,
    input: Input,
) -> Result<Operated, String> {
    let handle = window.0 as HWND;
    // SAFETY: IsWindow accepts any value.
    if unsafe { IsWindow(handle) } == 0 {
        return Err("That window is closed.".into());
    }
    LOOKING.with(|automation| {
        let automation = automation
            .as_ref()
            .ok_or("UI Automation is not available.")?;
        let failed = |e: windows::core::Error| format!("UI Automation failed: {e}");
        // SAFETY: calls on COM objects made on this thread.
        unsafe {
            let request = request(automation, TreeScope_Element)?;
            let view = automation.ControlViewCondition().map_err(failed)?;
            // The element at `path` and what it is now.
            let at = |path: &[u32]| -> Option<(IUIAutomationElement, Found)> {
                let mut element = automation
                    .ElementFromHandleBuildCache(Handle(handle), &request)
                    .ok()?;
                for &i in path {
                    let children = element
                        .FindAllBuildCache(TreeScope_Children, &view, &request)
                        .ok()?;
                    element = children.GetElement(i as i32).ok()?;
                }
                let found = describe(&element, path.len())?;
                Some((element, found))
            };
            let same = |found: &Found| expected.still_is(&found.control);
            let (element, again) = match at(path) {
                Some((element, found)) if same(&found) => (element, false),
                here => {
                    // The tree may have been rebuilt around the control:
                    // look for it in the live window by kind and name.
                    let now = here.as_ref().map(|(_, found)| &found.control);
                    let live = read(window)?;
                    let (element, found) = refound(expected, &live.found)
                        .and_then(|i| at(&live.paths[i]))
                        .ok_or_else(|| moved_on(expected, now))?;
                    if !same(&found) {
                        return Err(moved_on(expected, now));
                    }
                    (element, true)
                }
            };
            let typed = match operation {
                Operation::Click => click(&element, handle, input).map(|()| Typed::Set)?,
                Operation::Type(text) => type_into(&element, text, input, expected.names_a_file())?,
                Operation::Focus => {
                    if input == Input::Withheld {
                        return Err(needs_screen("a grid of cells takes its text key by key."));
                    }
                    element
                        .SetFocus()
                        .map_err(|e| format!("The control did not take the keyboard: {e}"))?;
                    Typed::Focused
                }
            };
            Ok(Operated {
                typed,
                refound: again,
            })
        }
    })
}

/// Clicks `element` the way it offers: invoked, toggled, chosen or opened;
/// failing those, its default action, and failing that, a click of the
/// mouse at its place, with its window in front.
unsafe fn click(element: &IUIAutomationElement, window: HWND, input: Input) -> Result<(), String> {
    let failed = |e: windows::core::Error| format!("The app refused the click: {e}");
    // SAFETY: calls on a COM object made on this thread.
    unsafe {
        // A pattern offered but failing (a text field may claim Invoke and
        // answer "pattern not found") leaves the next way to try.
        if let Ok(pattern) =
            element.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
            && pattern.Invoke().is_ok()
        {
            return Ok(());
        }
        if let Ok(pattern) =
            element.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
            && pattern.Toggle().is_ok()
        {
            return Ok(());
        }
        if let Ok(pattern) = element
            .GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)
            && pattern.Select().is_ok()
        {
            return Ok(());
        }
        if let Ok(pattern) = element
            .GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId)
        {
            let open = pattern
                .CurrentExpandCollapseState()
                .is_ok_and(|state| state == ExpandCollapseState_Expanded);
            let done = match open {
                true => pattern.Collapse(),
                false => pattern.Expand(),
            };
            if done.is_ok() {
                return Ok(());
            }
        }
        if let Ok(pattern) = element.GetCurrentPatternAs::<IUIAutomationLegacyIAccessiblePattern>(
            UIA_LegacyIAccessiblePatternId,
        ) && pattern.DoDefaultAction().is_ok()
        {
            return Ok(());
        }
        if input == Input::Withheld {
            return Err(needs_screen(
                "the control has no action of its own, so it can only be clicked with the mouse.",
            ));
        }
        // A control scrolled out of view has no place on the screen that a
        // click would reach: it is scrolled into view first, or not clicked.
        let away = || {
            element
                .CurrentIsOffscreen()
                .is_ok_and(|offscreen| offscreen.as_bool())
        };
        if away() {
            if let Ok(pattern) = element
                .GetCurrentPatternAs::<IUIAutomationScrollItemPattern>(UIA_ScrollItemPatternId)
            {
                let _ = pattern.ScrollIntoView();
            }
            if away() {
                return Err(
                    "The control is out of view and could not be scrolled into it, so it was not clicked; scroll to it and look again."
                        .into(),
                );
            }
        }
        let mut point = POINT::default();
        if !element
            .GetClickablePoint(&mut point)
            .is_ok_and(|got| got.as_bool())
        {
            let place = element.CurrentBoundingRectangle().map_err(failed)?;
            point = POINT {
                x: (place.left + place.right) / 2,
                y: (place.top + place.bottom) / 2,
            };
        }
        if !bring_to_front(window) {
            return Err("The app did not come to the front for the click.".into());
        }
        mouse_click(point.x, point.y)
    }
}

/// Whether UI Automation reaches the element its provider describes so
/// through the MSAA proxy, as it does LibreOffice and other apps that speak
/// only the older interfaces. A value set there changes the field's text
/// without the app hearing of it: a dialog then keeps its old value when OK
/// is pressed, as WindowsAgentArena's Rename Sheet showed.
fn through_msaa(provider: &str) -> bool {
    provider.contains("MSAA Proxy")
}

/// Puts `text` into `element`: as its value where it takes one, or by
/// giving it the keyboard for the caller to type. A field the app would not
/// hear a value set in gets keys where Trice may type: one reached through
/// the MSAA proxy, and the file name of a file dialog, which keeps its own
/// copy of the name and saves under the old one after a value is set.
unsafe fn type_into(
    element: &IUIAutomationElement,
    text: &str,
    input: Input,
    file_name: bool,
) -> Result<Typed, String> {
    // SAFETY: calls on a COM object made on this thread.
    unsafe {
        if element
            .CurrentIsPassword()
            .is_ok_and(|secret| secret.as_bool())
        {
            return Err("Trice does not type passwords; type it yourself.".into());
        }
        let mut held = None;
        let keys = input == Input::Allowed
            && (file_name
                || element
                    .CurrentProviderDescription()
                    .is_ok_and(|provider| through_msaa(&provider.to_string())));
        if let Ok(value) =
            element.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            && !value
                .CurrentIsReadOnly()
                .is_ok_and(|read_only| read_only.as_bool())
        {
            let before = value.CurrentValue().ok().map(|v| v.to_string());
            held = before.clone();
            if !keys && value.SetValue(&BSTR::from(text)).is_ok() {
                let after = value.CurrentValue().ok().map(|v| v.to_string());
                // Rich editors say OK and keep their old content: then the
                // field gets the keyboard and the caller types instead.
                if value_taken(before.as_deref(), after.as_deref(), text) {
                    return Ok(Typed::Set);
                }
                held = set_unseen(held, text);
            }
        }
        if input == Input::Withheld {
            return Err(needs_screen(
                "the field takes keys only, so the text can only be typed key by key.",
            ));
        }
        element
            .SetFocus()
            .map_err(|e| format!("The field did not take the keyboard: {e}"))?;
        Ok(keyboard(held.as_deref()))
    }
}

pub(crate) fn bring_forward(window: &WindowTarget) -> bool {
    bring_to_front(window.0 as HWND)
}

fn bring_to_front(window: HWND) -> bool {
    super::front::bring_to_front(window)
}

/// A left click at `x`, `y` on the screen.
pub(super) fn mouse_click(x: i32, y: i32) -> Result<(), String> {
    let button = |flags| INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: 0,
                dy: 0,
                mouseData: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let inputs = [button(MOUSEEVENTF_LEFTDOWN), button(MOUSEEVENTF_LEFTUP)];
    // SAFETY: the array holds as many inputs as we say, each of its size.
    let sent = unsafe {
        if SetCursorPos(x, y) == 0 {
            return Err("The mouse could not be moved there.".into());
        }
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            size_of::<INPUT>() as i32,
        )
    };
    match sent as usize == inputs.len() {
        true => Ok(()),
        false => Err("Windows refused the click.".into()),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::thread;

    use windows_sys::Win32::Foundation::{LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        BS_AUTOCHECKBOX, BS_PUSHBUTTON, CreateWindowExW, DefWindowProcW, DispatchMessageW,
        ES_AUTOHSCROLL, GetMessageW, MSG, PostMessageW, PostQuitMessage, RegisterClassW,
        SW_SHOWNOACTIVATE, SetWindowTextW, ShowWindow, TranslateMessage, WM_CLOSE, WM_DESTROY,
        WNDCLASSW, WS_CHILD, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_OVERLAPPED, WS_VISIBLE,
    };

    use super::*;

    #[test]
    fn a_program_is_known_by_what_it_calls_itself() {
        let windows = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
        let explorer = described(&format!(r"{windows}\explorer.exe")).unwrap_or_default();
        assert!(explorer.contains("Explorer"), "{explorer}");
        assert_eq!(described(&format!(r"{windows}\no-such-program.exe")), None);
    }
    use crate::{Focus, Input, Typed, Window};

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    unsafe extern "system" fn procedure(
        window: HWND,
        message: u32,
        w: WPARAM,
        l: LPARAM,
    ) -> LRESULT {
        if message == WM_DESTROY {
            // SAFETY: ends this thread's message loop.
            unsafe { PostQuitMessage(0) };
            return 0;
        }
        // SAFETY: the default handling of a message for this window.
        unsafe { DefWindowProcW(window, message, w, l) }
    }

    /// A window of the test's own, far off the screen and never active, with
    /// a button, a checkbox and a field, on a thread that answers for it.
    /// Returns the window and its checkbox.
    fn own_window() -> (HWND, HWND) {
        let (sent, made) = mpsc::channel();
        thread::spawn(move || {
            // SAFETY: plain Win32 window set-up, with strings that outlive
            // the calls, and a message loop that ends when it is destroyed.
            unsafe {
                let instance = GetModuleHandleW(std::ptr::null());
                let class = wide("TriceLookTest");
                let mut description: WNDCLASSW = std::mem::zeroed();
                description.lpfnWndProc = Some(procedure);
                description.hInstance = instance;
                description.lpszClassName = class.as_ptr();
                RegisterClassW(&description);
                let child = |kind: &str, text: &str, style: u32, y: i32, parent: HWND| {
                    CreateWindowExW(
                        0,
                        wide(kind).as_ptr(),
                        wide(text).as_ptr(),
                        WS_CHILD | WS_VISIBLE | style,
                        10,
                        y,
                        200,
                        24,
                        parent,
                        std::ptr::null_mut(),
                        instance,
                        std::ptr::null(),
                    )
                };
                let window = CreateWindowExW(
                    WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                    class.as_ptr(),
                    wide("Trice look test").as_ptr(),
                    WS_OVERLAPPED,
                    -32000,
                    -32000,
                    300,
                    200,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    instance,
                    std::ptr::null(),
                );
                child("BUTTON", "Send", BS_PUSHBUTTON as u32, 10, window);
                let keep = child("BUTTON", "Keep", BS_AUTOCHECKBOX as u32, 40, window);
                child("EDIT", "draft one", ES_AUTOHSCROLL as u32, 70, window);
                ShowWindow(window, SW_SHOWNOACTIVATE);
                sent.send((window as isize, keep as isize)).unwrap();
                let mut message: MSG = std::mem::zeroed();
                while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        });
        let (window, keep) = made.recv().unwrap();
        (window as HWND, keep as HWND)
    }

    /// Reads and types into a window of the test's own. Nothing takes the
    /// keyboard or moves the mouse: the window is never active, and the
    /// field takes its text as a value.
    #[test]
    fn a_window_is_read_typed_into_and_guarded_against_change() {
        let (window, keep) = own_window();
        let focus = Focus {
            app: "Test".into(),
            title: String::new(),
            build: String::new(),
            target: Target(window as isize),
        };
        let read = Window::of_focus(&focus).unwrap();
        let look = read.look();
        println!("{}", look.text());
        // A plain Win32 field has a proxy of its own, which the app hears:
        // it takes a whole value below, as before.
        assert!(!through_msaa(
            "[pid:1,providerId:0x0 Main:Microsoft: Edit Proxy (unmanaged:uiautomationcore.dll)]"
        ));
        assert!(through_msaa(
            "[pid:1,providerId:0x0 Main:Nested [pid:1,providerId:0x0 Main:Microsoft: MSAA Proxy (unmanaged:uiautomationcore.dll)]]"
        ));
        let number = |kind: Kind, name: Option<&str>| {
            let i = look
                .controls
                .iter()
                .position(|c| c.kind == kind && name.is_none_or(|name| c.name == name))
                .unwrap_or_else(|| panic!("no {kind:?} {name:?} in\n{}", look.text()));
            i as u32 + 1
        };
        let send = look.control(number(Kind::Button, Some("Send"))).unwrap();
        assert!(send.state.enabled);
        let checkbox = look.control(number(Kind::CheckBox, Some("Keep"))).unwrap();
        assert_eq!(checkbox.state.checked, Some(false));
        let field = number(Kind::Field, None);
        assert_eq!(
            look.control(field).unwrap().value.as_deref(),
            Some("draft one")
        );
        assert!(look.control(field).unwrap().state.editable);

        assert_eq!(
            read.type_into(field, "hello there", Input::Allowed)
                .unwrap()
                .typed,
            Typed::Set
        );
        let after = read.again().unwrap();
        assert_eq!(
            after.look().control(field).unwrap().value.as_deref(),
            Some("hello there")
        );

        // The checkbox is renamed: the earlier look no longer holds there.
        // SAFETY: the checkbox lives until the window is closed below.
        unsafe { SetWindowTextW(keep, wide("Pin").as_ptr()) };
        let changed = read.type_into(number(Kind::CheckBox, Some("Keep")), "x", Input::Allowed);
        assert!(
            changed.as_ref().is_err_and(|e| e.contains("is now “Pin”")),
            "{changed:?}"
        );
        assert!(read.type_into(99, "x", Input::Allowed).is_err());

        // Working in the background, a control that takes no value is not
        // given the keyboard: the step fails, saying it needs the screen,
        // before any input. A field that takes a whole value needs none.
        let refused = read.type_into(number(Kind::Button, Some("Send")), "x", Input::Withheld);
        assert!(
            refused
                .as_ref()
                .is_err_and(|e| trice_core::says_needs_screen(e)),
            "{refused:?}"
        );
        let typed = read.type_into(field, "quiet", Input::Withheld);
        assert_eq!(typed.unwrap().typed, Typed::Set);

        // The window has a picture too, taken off the screen and never
        // showing anything of the user's.
        let shot = read.see().unwrap();
        assert_eq!(&shot.png[..8], b"\x89PNG\r\n\x1a\n");
        // About 300 by 200 pixels, more where the screen is scaled up.
        assert!((200..=1568).contains(&shot.width), "{}", shot.width);
        assert!((100..=1568).contains(&shot.height), "{}", shot.height);
        // Clicking in it fails while nothing is in front, before any click.
        let outside = read.click_at(&shot, shot.width, 0, || Ok(()));
        assert!(outside.unwrap_err().contains("outside the picture"));
        let refused = read.click_at(&shot, 1, 1, || Err("no front".into()));
        assert_eq!(refused, Err("no front".to_owned()));

        // SAFETY: asks the window's own thread to close it.
        unsafe { PostMessageW(window, WM_CLOSE, 0, 0) };
    }

    /// LibreOffice speaks only the older interfaces, so its fields reach
    /// Trice through the MSAA proxy: a value set there is not heard by the
    /// app (ADR 0043). Calc's Name Box gets the keyboard where Trice may type,
    /// and still a whole value where it works in the background.
    #[test]
    #[ignore = "needs LibreOffice; CI installs it"]
    fn a_libreoffice_field_gets_keys_and_not_a_value() {
        let soffice = r"C:\Program Files\LibreOffice\program\soffice.exe";
        // The starter hands Calc to soffice.bin, and may stay until it ends.
        let mut starter = std::process::Command::new(soffice)
            .args(["--calc", "--norestore", "--nologo"])
            .spawn()
            .expect("LibreOffice starts");
        // Its first start makes a profile, which can take minutes.
        let calc = (0..480).find_map(|_| {
            let found = app_windows()
                .into_iter()
                .find(|&window| window_title(window).contains("LibreOffice Calc"));
            if found.is_none() {
                thread::sleep(std::time::Duration::from_millis(500));
            }
            found
        });
        let window = calc.unwrap_or_else(|| {
            panic!(
                "Calc never showed its window; open are {:?}",
                open_windows()
            )
        });
        // Its controls fill in after the window shows.
        thread::sleep(std::time::Duration::from_secs(5));
        let focus = Focus {
            app: "Soffice".into(),
            title: String::new(),
            build: String::new(),
            target: Target(window as isize),
        };
        let read = Window::of_focus(&focus).unwrap();
        let look = read.look();
        println!("{}", look.text());
        let name_box =
            look.controls
                .iter()
                .position(|c| c.kind == Kind::Field && c.name == "A1")
                .unwrap_or_else(|| panic!("no Name Box in\n{}", look.text())) as u32
                + 1;
        let quiet = read.type_into(name_box, "C3", Input::Withheld).unwrap();
        assert_eq!(quiet.typed, Typed::Set, "a value where no key may be typed");
        let typed = read.type_into(name_box, "C3", Input::Allowed).unwrap();
        assert_ne!(typed.typed, Typed::Set, "keys where Trice may type");
        let _ = std::process::Command::new("taskkill")
            .args(["/F", "/IM", "soffice.bin"])
            .status();
        let _ = starter.kill();
        let _ = starter.wait();
    }
}

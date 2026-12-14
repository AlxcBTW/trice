//! Windows: the foreground window, a surface hidden by DWM cloaking, and
//! text fields read through UI Automation, and links and apps opened
//! through the shell.
//!
//! Showing a window with `ShowWindow` activates it, which would take the
//! keyboard from the user. A cloaked window stays shown as far as Windows is
//! concerned but is not drawn, not hit and not listed in Alt+Tab, so
//! cloaking and uncloaking never moves focus.
#![allow(unsafe_code)]

use std::ffi::c_void;
use std::path::{Path, PathBuf};

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, COINIT_MULTITHREADED,
    CoCreateInstance, CoInitializeEx, CoTaskMemFree,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, IUIAutomation, IUIAutomation2, IUIAutomationElement, IUIAutomationTextPattern,
    IUIAutomationValuePattern, UIA_TextPatternId, UIA_ValuePatternId,
};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads,
    FOLDERID_Music, FOLDERID_Pictures, FOLDERID_Profile, FOLDERID_Videos, IEnumShellItems,
    IShellItem, KF_FLAG_DEFAULT, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND,
    SHEmptyRecycleBinW, SHGetKnownFolderItem, SHGetKnownFolderPath, SHQUERYRBINFO,
    SHQueryRecycleBinW, SIGDN, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HRESULT, HSTRING, Interface, PCWSTR, w};
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_FILE_NOT_FOUND, HWND, LPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_CLOAK, DWMWA_COLOR_NONE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_DONOTROUND, DwmSetWindowAttribute,
};
use windows_sys::Win32::System::Console::{
    AllocConsole, CONSOLE_SCREEN_BUFFER_INFO, GetConsoleProcessList, GetConsoleScreenBufferInfo,
    GetConsoleWindow, GetStdHandle, STD_ERROR_HANDLE,
};
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_DWORD, RRF_RT_REG_DWORD, RegGetValueW, RegSetKeyValueW,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetForegroundWindow, GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, HWND_BROADCAST, SMTO_ABORTIFHUNG, SWP_FRAMECHANGED, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SendMessageTimeoutW, SetForegroundWindow,
    SetWindowLongPtrW, SetWindowPos, WM_SETTINGCHANGE, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
};

use crate::{Focus, app_name_from_path};

mod apps;
mod front;
mod sight;
mod watch;
pub(crate) use apps::{
    WindowTarget, bring_forward, describes_late, find_window, in_front, open_windows, operate,
    read, window_at,
};
pub(crate) use sight::{click_point, drag, frame, window_rect};
pub(crate) use watch::{Watch, watch};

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

pub(crate) fn terminal_columns() -> Option<usize> {
    // SAFETY: the buffer is plain data of the size the call wants; a handle
    // that is no console makes the call return 0, which is checked.
    unsafe {
        let mut info: CONSOLE_SCREEN_BUFFER_INFO = std::mem::zeroed();
        if GetConsoleScreenBufferInfo(GetStdHandle(STD_ERROR_HANDLE), &mut info) == 0 {
            return None;
        }
        let columns = i32::from(info.srWindow.Right) - i32::from(info.srWindow.Left) + 1;
        usize::try_from(columns).ok().filter(|&c| c > 0)
    }
}

pub(crate) fn focus() -> Option<Focus> {
    // SAFETY: no arguments; returns null when no window has the keyboard.
    let window = unsafe { GetForegroundWindow() };
    if window.is_null() {
        return None;
    }
    let path = process_path(window);
    Some(Focus {
        app: path.as_deref().map(app_name_from_path).unwrap_or_default(),
        title: window_title(window),
        build: path.unwrap_or_default(),
        target: Target(window as isize),
    })
}

pub(crate) fn restore(target: &Target) -> bool {
    let window = target.0 as HWND;
    front::bring_to_front(window)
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

pub(crate) fn has_focus(window: &impl HasWindowHandle) -> bool {
    // SAFETY: no arguments; the handle returned is only compared.
    hwnd(window).is_some_and(|window| unsafe { GetForegroundWindow() } == window)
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
    let mut pid = 0u32;
    // SAFETY: any window value is checked by the system.
    unsafe { GetWindowThreadProcessId(window, &mut pid) };
    path_of_process(pid)
}

fn path_of_process(pid: u32) -> Option<String> {
    // SAFETY: the process handle is checked and closed; the buffer size is
    // passed in and the returned size bounds what is read.
    unsafe {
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
pub(crate) fn open_link(url: &str) -> Result<(), String> {
    shell_open(url)
}

/// The Restart Manager knows which processes have a file open, and the
/// name each app gives itself.
pub(crate) fn holders(path: &Path) -> Vec<String> {
    use std::os::windows::ffi::OsStrExt;

    use windows_sys::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS};
    use windows_sys::Win32::System::RestartManager::{
        CCH_RM_SESSION_KEY, RM_PROCESS_INFO, RmEndSession, RmGetList, RmRegisterResources,
        RmStartSession,
    };

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut session = 0;
    let mut key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
    // SAFETY: `key` has room for the session key and its terminating zero,
    // as the call wants.
    if unsafe { RmStartSession(&mut session, 0, key.as_mut_ptr()) } != ERROR_SUCCESS {
        return Vec::new();
    }
    let files = [wide.as_ptr()];
    // SAFETY: one path, a zero-terminated wide string that outlives the
    // call; no processes and no services.
    let registered = unsafe {
        RmRegisterResources(
            session,
            1,
            files.as_ptr(),
            0,
            std::ptr::null(),
            0,
            std::ptr::null(),
        )
    };
    let mut found: Vec<RM_PROCESS_INFO> = Vec::new();
    if registered == ERROR_SUCCESS {
        // A process may open the file between the two calls, so the list
        // is asked for a few times at most.
        for _ in 0..3 {
            let (mut needed, mut reasons) = (0, 0);
            let mut count = found.len() as u32;
            // SAFETY: `found` has room for `count` entries.
            let result = unsafe {
                RmGetList(
                    session,
                    &mut needed,
                    &mut count,
                    found.as_mut_ptr(),
                    &mut reasons,
                )
            };
            match result {
                ERROR_SUCCESS => {
                    found.truncate(count as usize);
                    break;
                }
                // SAFETY: the entry is plain numbers and characters, for
                // which zero is a value.
                ERROR_MORE_DATA => found = vec![unsafe { std::mem::zeroed() }; needed as usize],
                _ => {
                    found.clear();
                    break;
                }
            }
        }
    }
    // SAFETY: the session started above and is ended once.
    unsafe { RmEndSession(session) };
    let mut names: Vec<String> = Vec::new();
    for process in &found {
        let end = process
            .strAppName
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(process.strAppName.len());
        let name = String::from_utf16_lossy(&process.strAppName[..end])
            .trim()
            .to_owned();
        // An app without a name of its own goes by its program's.
        let name = match name.is_empty() {
            true => path_of_process(process.Process.dwProcessId)
                .map(|path| app_name_from_path(&path))
                .unwrap_or_default(),
            false => name,
        };
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// Every app in the Start menu, Store apps included, lives in the shell's
/// Apps folder, and opening its entry there starts it.
pub(crate) fn open_app(name: &str) -> Result<String, String> {
    let apps =
        installed_apps().map_err(|e| format!("The installed apps could not be listed: {e}"))?;
    let meant = crate::best_app(
        name,
        apps.iter().map(|(name, id)| (name.as_str(), id.as_str())),
    )
    .ok_or_else(|| format!("No app called {name} is installed."))?;
    let (found, id) = &apps[meant];
    shell_open(&format!("shell:AppsFolder\\{id}"))?;
    Ok(found.clone())
}

pub(crate) fn folder(folder: crate::Folder) -> Result<PathBuf, String> {
    use crate::Folder::*;
    let id = match folder {
        Home => &FOLDERID_Profile,
        Desktop => &FOLDERID_Desktop,
        Documents => &FOLDERID_Documents,
        Downloads => &FOLDERID_Downloads,
        Pictures => &FOLDERID_Pictures,
        Music => &FOLDERID_Music,
        Videos => &FOLDERID_Videos,
    };
    shell_thread();
    // SAFETY: `id` is a known folder's id; the path the shell allocates is
    // copied, then freed once.
    unsafe {
        let path = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None)
            .map_err(|e| format!("Windows did not say where that folder is: {}", e.message()))?;
        let copied = path.to_string();
        CoTaskMemFree(Some(path.0 as *const c_void));
        copied
            .map(PathBuf::from)
            .map_err(|_| "The folder's path is not valid text.".to_owned())
    }
}

pub(crate) fn open_path(path: &Path) -> Result<(), String> {
    let path = path
        .to_str()
        .ok_or("The folder's path is not valid text.")?;
    shell_open(path)
}

/// The longest Trice waits for the shell to start something. A link whose
/// app Windows has not chosen waits for a person to pick one, and a call
/// that waits like that would hold the whole run for good.
const SHELL_WAIT: std::time::Duration = std::time::Duration::from_secs(20);

/// Opens `target` as a double click would, waiting at most `SHELL_WAIT`.
fn shell_open(target: &str) -> Result<(), String> {
    let (done, answer) = std::sync::mpsc::channel();
    let asked = target.to_owned();
    std::thread::spawn(move || {
        let _ = done.send(shell_execute(&asked));
    });
    answer.recv_timeout(SHELL_WAIT).unwrap_or_else(|_| {
        let what = match target.split_once(':') {
            Some(("mailto", _)) => "the mail link".to_owned(),
            _ => target.to_owned(),
        };
        Err(format!(
            "Windows did not finish opening {what} within {} seconds. It may be asking which \
             app to open it with, or the app it chose does not answer; Trice stopped waiting.",
            SHELL_WAIT.as_secs()
        ))
    })
}

fn shell_execute(target: &str) -> Result<(), String> {
    shell_thread();
    // SAFETY: the strings live until the call returns, and the result is a
    // number, not a handle to free.
    let done = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(target),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    // Values above 32 mean success; the rest are error codes.
    let code = done.0 as isize;
    if code > 32 {
        Ok(())
    } else {
        Err(format!("Windows could not open {target} (error {code})."))
    }
}

/// The shell wants COM in a single-threaded apartment on the calling
/// thread. A thread that already chose its model keeps it.
fn shell_thread() {
    // SAFETY: no pointers; a second call on the same thread is harmless.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
}

pub(crate) const TRASH: &str = "Recycle Bin";

/// The items in the Recycle Bins of all drives, and their size.
pub(crate) fn trash() -> Result<(u64, Option<u64>), String> {
    shell_thread();
    let mut info = SHQUERYRBINFO {
        cbSize: size_of::<SHQUERYRBINFO>() as u32,
        i64Size: 0,
        i64NumItems: 0,
    };
    // SAFETY: `info` is a sized SHQUERYRBINFO that outlives the call; no
    // root path asks about every drive.
    unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut info) }
        .map_err(|e| format!("The Recycle Bin could not be read: {}", e.message()))?;
    let items = u64::try_from(info.i64NumItems).unwrap_or(0);
    Ok((items, u64::try_from(info.i64Size).ok()))
}

/// Empties the Recycle Bins of all drives, without the shell's own
/// question, progress or sound.
pub(crate) fn empty_trash() -> Result<(), String> {
    shell_thread();
    let quietly = SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND;
    // SAFETY: no window to own a dialog and no root path, which means
    // every drive; the flags keep the shell from showing anything.
    unsafe { SHEmptyRecycleBinW(None, PCWSTR::null(), quietly) }
        .map_err(|e| format!("The Recycle Bin could not be emptied: {}", e.message()))
}

/// What Windows calls a missing device.
const NOT_FOUND: HRESULT = HRESULT(0x8007_0490_u32 as i32);

pub(crate) fn sound() -> Result<(u8, bool), String> {
    let speakers = speakers()?;
    // SAFETY: `speakers` is a live endpoint on this thread's apartment.
    let (level, muted) = unsafe { (speakers.GetMasterVolumeLevelScalar(), speakers.GetMute()) };
    let read = |e: windows::core::Error| format!("The volume could not be read: {}", e.message());
    Ok((
        (level.map_err(read)? * 100.0).round() as u8,
        muted.map_err(read)?.as_bool(),
    ))
}

pub(crate) fn set_sound(level: u8, muted: bool) -> Result<(), String> {
    let speakers = speakers()?;
    let set = |e: windows::core::Error| format!("The volume could not be set: {}", e.message());
    // SAFETY: as in `sound`; no event context, so other apps hear of the
    // change as one of their own.
    unsafe {
        speakers
            .SetMasterVolumeLevelScalar(f32::from(level) / 100.0, std::ptr::null())
            .map_err(set)?;
        speakers.SetMute(muted, std::ptr::null()).map_err(set)
    }
}

/// The volume control of the speakers or headphones Windows plays to.
fn speakers() -> Result<IAudioEndpointVolume, String> {
    shell_thread();
    let failed = |e: windows::core::Error| match e.code() == NOT_FOUND {
        true => "No speakers or headphones are connected.".to_owned(),
        false => format!("The sound output could not be reached: {}", e.message()),
    };
    // SAFETY: COM is initialised on this thread; each result is checked
    // before it is used.
    unsafe {
        let devices: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER).map_err(failed)?;
        devices
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .and_then(|device| device.Activate::<IAudioEndpointVolume>(CLSCTX_INPROC_SERVER, None))
            .map_err(failed)
    }
}

pub(crate) fn media(act: Option<crate::Playback>) -> Result<Option<crate::Playing>, String> {
    // Waiting for WinRT blocks, so it happens on a thread of its own in
    // the multithreaded apartment, apart from the shell's.
    std::thread::spawn(move || {
        // SAFETY: no pointers; this thread is new and joins no apartment yet.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        session_media(act)
    })
    .join()
    .map_err(|_| "Windows' media controls failed.".to_owned())?
}

/// The media session Windows shows as current, as `media` describes.
fn session_media(act: Option<crate::Playback>) -> Result<Option<crate::Playing>, String> {
    use crate::Playback::*;
    let failed = |e: windows::core::Error| {
        format!(
            "Windows' media controls could not be reached: {}",
            e.message()
        )
    };
    let manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
        .and_then(|asked| asked.join())
        .map_err(failed)?;
    // No session is no error: nothing plays.
    let Ok(session) = manager.GetCurrentSession() else {
        return Ok(None);
    };
    let app = player_name(
        &session
            .SourceAppUserModelId()
            .map(|id| id.to_string())
            .unwrap_or_default(),
    );
    if let Some(act) = act {
        let asked = match act {
            Play => session.TryPlayAsync(),
            Pause => session.TryPauseAsync(),
            Next => session.TrySkipNextAsync(),
            Previous => session.TrySkipPreviousAsync(),
        };
        if !asked.and_then(|asked| asked.join()).map_err(failed)? {
            let what = match act {
                Play => "play",
                Pause => "pause",
                Next => "skip ahead",
                Previous => "go back",
            };
            return Err(format!("{app} did not let Trice {what}."));
        }
    }
    let about = session
        .TryGetMediaPropertiesAsync()
        .and_then(|asked| asked.join())
        .map_err(failed)?;
    let status = session
        .GetPlaybackInfo()
        .and_then(|info| info.PlaybackStatus())
        .map_err(failed)?;
    Ok(Some(crate::Playing {
        app,
        title: about.Title().map(|t| t.to_string()).unwrap_or_default(),
        artist: about.Artist().map(|a| a.to_string()).unwrap_or_default(),
        // The status may lag behind what was just asked.
        playing: match act {
            Some(Play) => true,
            Some(Pause) => false,
            _ => status == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing,
        },
    }))
}

/// The name the user knows the app with media session id `id` by: its
/// entry in the Start menu, else the id without its package and `.exe`.
fn player_name(id: &str) -> String {
    if let Some((name, _)) = installed_apps()
        .unwrap_or_default()
        .into_iter()
        .find(|(_, app)| app.eq_ignore_ascii_case(id))
    {
        return name;
    }
    let name = id.rsplit('!').next().unwrap_or(id);
    let name = name.rsplit('\\').next().unwrap_or(name);
    let name = name.strip_suffix(".exe").unwrap_or(name);
    match name.is_empty() {
        true => "The app that plays media".to_owned(),
        false => name.to_owned(),
    }
}

/// Where Windows keeps whether apps and the taskbar are light.
const PERSONALIZE: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");

pub(crate) fn dark() -> Result<bool, String> {
    let mut light = 1u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: `light` is a DWORD and `size` says so; both outlive the call.
    let failed = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PERSONALIZE.0,
            w!("AppsUseLightTheme").0,
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut light).cast(),
            &mut size,
        )
    };
    match failed {
        0 => Ok(light == 0),
        // Never switched, Windows is light.
        ERROR_FILE_NOT_FOUND => Ok(false),
        code => Err(format!(
            "Windows did not say whether dark mode is on (error {code})."
        )),
    }
}

pub(crate) fn set_dark(dark: bool) -> Result<(), String> {
    let light = u32::from(!dark);
    // Apps, then the taskbar and Start, as Settings switches them.
    for value in [w!("AppsUseLightTheme"), w!("SystemUsesLightTheme")] {
        // SAFETY: the data is one DWORD that outlives the call.
        let failed = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                PERSONALIZE.0,
                value.0,
                REG_DWORD,
                (&raw const light).cast(),
                size_of::<u32>() as u32,
            )
        };
        if failed != 0 {
            return Err(format!("Dark mode could not be switched (error {failed})."));
        }
    }
    // Open windows and the taskbar redraw once told; a window that hangs
    // is skipped, one that is slow holds the news for at most 100 ms.
    let mut answer = 0;
    // SAFETY: the setting's name is a static string that outlives the call.
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            w!("ImmersiveColorSet").0 as LPARAM,
            SMTO_ABORTIFHUNG,
            100,
            &mut answer,
        )
    };
    Ok(())
}

/// The settings app, whose id does not say what it is, so outside English
/// Windows only its own name in that language would find it.
const SETTINGS: &str =
    "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel";

/// The name and shell id of every installed app.
fn installed_apps() -> windows::core::Result<Vec<(String, String)>> {
    shell_thread();
    // SAFETY: COM calls on interfaces the shell returned, which free
    // themselves when dropped.
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        let mut apps = Vec::new();
        loop {
            let mut next = [None];
            let mut fetched = 0;
            items.Next(&mut next, Some(&mut fetched))?;
            let Some(item) = next[0].take().filter(|_| fetched == 1) else {
                break;
            };
            let name = display_name(&item, SIGDN_NORMALDISPLAY);
            let id = display_name(&item, SIGDN_PARENTRELATIVEPARSING);
            if let (Some(name), Some(id)) = (name, id) {
                if id.eq_ignore_ascii_case(SETTINGS) && name != "Settings" {
                    apps.push(("Settings".into(), id.clone()));
                }
                apps.push((name, id));
            }
        }
        Ok(apps)
    }
}

fn display_name(item: &IShellItem, kind: SIGDN) -> Option<String> {
    // SAFETY: the shell allocates the text with the COM allocator, and it is
    // copied before it is freed.
    unsafe {
        let text = item.GetDisplayName(kind).ok()?;
        let name = text.to_string().ok();
        CoTaskMemFree(Some(text.0 as *const c_void));
        name
    }
}

const AUTOMATION_TIMEOUT_MS: u32 = 1_000;

thread_local! {
    /// UI Automation for this thread, made on first use.
    static AUTOMATION: Option<IUIAutomation> = automation(AUTOMATION_TIMEOUT_MS);
}

/// UI Automation for this thread, waiting at most `timeout_ms` for an app.
fn automation(timeout_ms: u32) -> Option<IUIAutomation> {
    // SAFETY: COM set-up for this thread. A thread that already chose its
    // COM model keeps it; UI Automation works in either.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let automation: IUIAutomation =
            CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
        // An app that hangs would otherwise hold a call for 20 seconds.
        if let Ok(timed) = automation.cast::<IUIAutomation2>() {
            let _ = timed.SetConnectionTimeout(timeout_ms);
            let _ = timed.SetTransactionTimeout(timeout_ms);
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
            let element = focused_element(automation)?;
            if element.CurrentIsPassword().ok()?.as_bool() {
                return None;
            }
            let field = Field { element };
            (field.text_pattern().is_some() || field.value_pattern().is_some()).then_some(field)
        }
    })
}

/// The element that has the keyboard. The first lookup of a fresh UI Automation
/// client can fail outright, within a fraction of a millisecond and with the app
/// plainly in front: the client has not connected to the focus yet, and the
/// next lookup works. The selection is read on a new thread for every key
/// press, so every read starts cold. When no element has the keyboard, the
/// retries cost a few milliseconds.
unsafe fn focused_element(automation: &IUIAutomation) -> Option<IUIAutomationElement> {
    for attempt in 0..FOCUS_TRIES {
        if attempt > 0 {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        // SAFETY: a call on a COM object made on this thread.
        if let Ok(element) = unsafe { automation.GetFocusedElement() } {
            return Some(element);
        }
    }
    None
}

/// How often the element with the keyboard is asked for before giving up.
const FOCUS_TRIES: u32 = 4;

/// The text selected in the element that has the keyboard, or in the
/// nearest of its containers that holds text, as a page holds a link; at
/// most `most` characters of each selected stretch.
pub(crate) fn selected_text(most: usize) -> Option<String> {
    /// How many containers up the selection is looked for.
    const UP: usize = 8;
    AUTOMATION.with(|automation| {
        let automation = automation.as_ref()?;
        let most = i32::try_from(most).unwrap_or(i32::MAX);
        // SAFETY: calls on COM objects made on this thread.
        unsafe {
            let mut element = focused_element(automation)?;
            if element.CurrentIsPassword().ok()?.as_bool() {
                return None;
            }
            let walker = automation.ControlViewWalker().ok()?;
            for _ in 0..UP {
                if let Ok(pattern) =
                    element.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
                {
                    let stretches = pattern.GetSelection().ok()?;
                    let mut parts = Vec::new();
                    for i in 0..stretches.Length().ok()? {
                        parts.push(
                            stretches
                                .GetElement(i)
                                .ok()?
                                .GetText(most)
                                .ok()?
                                .to_string(),
                        );
                    }
                    return Some(parts.join("\n"));
                }
                element = walker.GetParentElement(&element).ok()?;
            }
            None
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

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    /// A file this process holds without letting others replace it is
    /// named as held by it; one nobody holds, by nobody.
    #[test]
    fn a_file_held_open_names_who_holds_it() {
        use std::os::windows::fs::OpenOptionsExt;

        let path = std::env::temp_dir().join(format!("trice-held-{}.txt", std::process::id()));
        std::fs::write(&path, "held").unwrap();
        assert!(holders(&path).is_empty(), "nobody holds it yet");
        // Read sharing only, as LibreOffice and Excel hold an open document.
        const FILE_SHARE_READ: u32 = 1;
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&path)
            .unwrap();
        let names = holders(&path);
        assert_eq!(names.len(), 1, "{names:?}");
        assert!(!names[0].is_empty());
        drop(held);
        assert!(holders(&path).is_empty(), "let go of again");
        let _ = std::fs::remove_file(&path);
    }

    /// Lists the installed apps, which opens nothing.
    #[test]
    fn the_installed_apps_can_be_listed() {
        let started = Instant::now();
        let apps = installed_apps().unwrap();
        let took = started.elapsed();
        println!("{} apps in {took:?}", apps.len());
        for wanted in [
            "calculator",
            "notepad",
            "settings",
            "chrome",
            "word",
            "spotify",
        ] {
            let pairs = apps.iter().map(|(name, id)| (name.as_str(), id.as_str()));
            let meant = crate::best_app(wanted, pairs).map(|i| &apps[i].0);
            println!("{wanted} -> {meant:?}");
        }
        assert!(!apps.is_empty());
    }
}

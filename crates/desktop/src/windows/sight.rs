//! Windows: pictures of windows, and a click at a point of the screen
//! (ADR 0021).

use std::thread;
use std::time::Duration;

use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
    DeleteDC, DeleteObject, GdiFlush, GetDC, HBITMAP, HDC, HGDIOBJ, ReleaseDC, SelectObject,
};
use windows_sys::Win32::Storage::Xps::PrintWindow;
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_KEYUP, MOUSEEVENTF_ABSOLUTE,
    MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP,
    MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK,
    MOUSEINPUT, SendInput, VK_CONTROL, VK_MENU, VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetSystemMetrics, GetWindowRect, IsIconic, IsWindow, SM_CXVIRTUALSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SetCursorPos,
};

use super::apps::{WindowTarget, mouse_click};
use crate::drag::{self, Pointer};
use crate::picture::{Frame, Rect};
use trice_core::{Button, Modifier};

/// `PrintWindow` flag: have the window draw everything, which makes
/// windows that are behind others, and those that draw with the GPU such as
/// Chromium's, come out whole.
const PW_RENDERFULLCONTENT: u32 = 2;

/// How long the cursor stays where a click was made before it goes back:
/// the click is then in the app's queue with its position.
const SETTLE: Duration = Duration::from_millis(40);

/// Makes this thread measure in physical pixels, whatever the process
/// does, until it is dropped. Windows then reports every size and spot in
/// the same pixels the screen has.
struct Physical(DPI_AWARENESS_CONTEXT);

impl Physical {
    fn pixels() -> Self {
        // SAFETY: no pointers; the old context is handed back on drop.
        Self(unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) })
    }
}

impl Drop for Physical {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: restores the context this thread had.
            unsafe { SetThreadDpiAwarenessContext(self.0) };
        }
    }
}

/// Where the window's own frame is on the screen, without the invisible
/// border Windows adds around it for resizing and its shadow.
fn frame_bounds(window: HWND) -> Option<RECT> {
    let mut bounds = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: the pointer and its size match a RECT.
    let known = unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            (&mut bounds as *mut RECT).cast(),
            size_of::<RECT>() as u32,
        )
    } >= 0;
    known.then_some(bounds)
}

/// The whole window, invisible border included.
fn whole(window: HWND) -> Option<RECT> {
    let mut bounds = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: the pointer is to a RECT.
    (unsafe { GetWindowRect(window, &mut bounds) } != 0).then_some(bounds)
}

/// The window's handle, if it is still there and is shown.
fn shown(target: &WindowTarget) -> Result<HWND, String> {
    let window = target.0 as HWND;
    // SAFETY: both calls accept any window value.
    unsafe {
        if IsWindow(window) == 0 {
            return Err("The window is gone.".into());
        }
        if IsIconic(window) != 0 {
            return Err(
                "The window is minimized, so it has no picture; bring it forward first.".into(),
            );
        }
    }
    Ok(window)
}

/// Where the window is on the screen now, in physical pixels.
pub(crate) fn window_rect(target: &WindowTarget) -> Result<Rect, String> {
    let _physical = Physical::pixels();
    let window = shown(target)?;
    let bounds = frame_bounds(window)
        .or_else(|| whole(window))
        .ok_or("The window's place could not be read.")?;
    Ok(Rect {
        left: bounds.left,
        top: bounds.top,
        width: (bounds.right - bounds.left).max(0) as u32,
        height: (bounds.bottom - bounds.top).max(0) as u32,
    })
}

/// A bitmap Trice draws a window into, and the means to do it, given back
/// to the system on drop.
struct Canvas {
    screen: HDC,
    memory: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *const u8,
}

impl Canvas {
    /// A canvas of `width` by `height` pixels, 32 bits each, top row first.
    fn new(width: i32, height: i32) -> Result<Self, String> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                // Negative: rows run from the top down.
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [windows_sys::Win32::Graphics::Gdi::RGBQUAD {
                rgbBlue: 0,
                rgbGreen: 0,
                rgbRed: 0,
                rgbReserved: 0,
            }],
        };
        let mut bits = std::ptr::null_mut();
        // SAFETY: plain GDI calls; each handle is checked, and what is made
        // before a failure is given back.
        unsafe {
            let screen = GetDC(std::ptr::null_mut());
            let memory = CreateCompatibleDC(screen);
            let bitmap = CreateDIBSection(
                screen,
                &info,
                DIB_RGB_COLORS,
                &mut bits,
                std::ptr::null_mut(),
                0,
            );
            if screen.is_null() || memory.is_null() || bitmap.is_null() || bits.is_null() {
                if !bitmap.is_null() {
                    DeleteObject(bitmap);
                }
                if !memory.is_null() {
                    DeleteDC(memory);
                }
                if !screen.is_null() {
                    ReleaseDC(std::ptr::null_mut(), screen);
                }
                return Err("Windows has no room for a picture of this size.".into());
            }
            let previous = SelectObject(memory, bitmap);
            Ok(Self {
                screen,
                memory,
                bitmap,
                previous,
                bits: bits.cast(),
            })
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: gives back what `new` made, once.
        unsafe {
            SelectObject(self.memory, self.previous);
            DeleteObject(self.bitmap);
            DeleteDC(self.memory);
            ReleaseDC(std::ptr::null_mut(), self.screen);
        }
    }
}

/// What the window shows now, as the system draws it, even where other
/// windows cover it.
pub(crate) fn frame(target: &WindowTarget) -> Result<Frame, String> {
    let _physical = Physical::pixels();
    let window = shown(target)?;
    let whole = whole(window).ok_or("The window's place could not be read.")?;
    let (width, height) = (whole.right - whole.left, whole.bottom - whole.top);
    if width <= 0 || height <= 0 {
        return Err("The window has no size, so it has no picture.".into());
    }
    let canvas = Canvas::new(width, height)?;
    // SAFETY: the canvas's device context lives until the end of this call.
    let drawn = unsafe {
        let drawn = PrintWindow(window, canvas.memory, PW_RENDERFULLCONTENT);
        GdiFlush();
        drawn
    };
    if drawn == 0 {
        return Err("Windows would not draw the window.".into());
    }
    // The frame inside the whole window, in the canvas's own pixels.
    let inner = frame_bounds(window).unwrap_or(whole);
    let left = (inner.left - whole.left).clamp(0, width - 1);
    let top = (inner.top - whole.top).clamp(0, height - 1);
    let right = (inner.right - whole.left).clamp(left + 1, width);
    let bottom = (inner.bottom - whole.top).clamp(top + 1, height);
    let (columns, rows) = ((right - left) as usize, (bottom - top) as usize);
    // SAFETY: the canvas is `width` by `height` pixels of four bytes, all
    // there as long as the canvas lives.
    let pixels =
        unsafe { std::slice::from_raw_parts(canvas.bits, width as usize * height as usize * 4) };
    let mut rgb = Vec::with_capacity(columns * rows * 3);
    for y in top..bottom {
        let start = (y as usize * width as usize + left as usize) * 4;
        for pixel in pixels[start..start + columns * 4].as_chunks::<4>().0 {
            // Blue, green, red, and a byte that PrintWindow leaves unset.
            rgb.extend([pixel[2], pixel[1], pixel[0]]);
        }
    }
    if rgb.iter().all(|&byte| byte == 0) {
        return Err("The window drew nothing; it may hide its content from pictures.".into());
    }
    Ok(Frame {
        rect: Rect {
            left: whole.left + left,
            top: whole.top + top,
            width: columns as u32,
            height: rows as u32,
        },
        size: (columns as u32, rows as u32),
        rgb,
    })
}

/// A left click at `x`, `y` on the screen, in physical pixels, after which
/// the cursor goes back to where it was.
pub(crate) fn click_point(x: i32, y: i32) -> Result<(), String> {
    let _physical = Physical::pixels();
    let mut before = POINT { x: 0, y: 0 };
    // SAFETY: the pointer is to a POINT.
    let had = unsafe { GetCursorPos(&mut before) } != 0;
    let clicked = mouse_click(x, y);
    thread::sleep(SETTLE);
    if had {
        // SAFETY: moves the cursor, which any process may.
        unsafe { SetCursorPos(before.x, before.y) };
    }
    clicked
}

/// A real mouse and keyboard, moved with `SendInput`. Positions are
/// absolute on the virtual desktop, so every monitor is reached, and
/// physical pixels, as the caller holds the thread to.
struct Mouse {
    left: i32,
    top: i32,
    width: i32,
    height: i32,
}

impl Mouse {
    fn new() -> Self {
        // SAFETY: plain reads of the system's metrics.
        unsafe {
            Self {
                left: GetSystemMetrics(SM_XVIRTUALSCREEN),
                top: GetSystemMetrics(SM_YVIRTUALSCREEN),
                width: GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1),
                height: GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1),
            }
        }
    }

    fn send(&self, input: INPUT, refused: &str) -> Result<(), String> {
        // SAFETY: one input, of its own size.
        let sent = unsafe { SendInput(1, &input, size_of::<INPUT>() as i32) };
        match sent {
            1 => Ok(()),
            _ => Err(refused.into()),
        }
    }

    fn mouse(&self, flags: u32, dx: i32, dy: i32) -> INPUT {
        INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx,
                    dy,
                    mouseData: 0,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }
}

/// The 0 to 65535 the system maps onto the virtual desktop for the pixel
/// `at` of `size`: rounded up, so that the system's rounding down lands on
/// the pixel.
fn normalised(at: i32, size: i32) -> i32 {
    let at = i64::from(at.clamp(0, size - 1));
    ((at * 65536 + i64::from(size) - 1) / i64::from(size)).min(65535) as i32
}

impl Pointer for Mouse {
    fn move_to(&mut self, x: i32, y: i32) -> Result<(), String> {
        let move_to = self.mouse(
            MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
            normalised(x - self.left, self.width),
            normalised(y - self.top, self.height),
        );
        self.send(move_to, "The mouse could not be moved there.")
    }

    fn press(&mut self, button: Button) -> Result<(), String> {
        let flag = match button {
            Button::Left => MOUSEEVENTF_LEFTDOWN,
            Button::Right => MOUSEEVENTF_RIGHTDOWN,
            Button::Middle => MOUSEEVENTF_MIDDLEDOWN,
        };
        self.send(self.mouse(flag, 0, 0), "Windows refused the mouse button.")
    }

    fn release(&mut self, button: Button) -> Result<(), String> {
        let flag = match button {
            Button::Left => MOUSEEVENTF_LEFTUP,
            Button::Right => MOUSEEVENTF_RIGHTUP,
            Button::Middle => MOUSEEVENTF_MIDDLEUP,
        };
        self.send(
            self.mouse(flag, 0, 0),
            "Windows refused to let the mouse button go.",
        )
    }

    fn hold(&mut self, key: Modifier, down: bool) -> Result<(), String> {
        let code = match key {
            Modifier::Shift => VK_SHIFT,
            Modifier::Ctrl => VK_CONTROL,
            Modifier::Alt => VK_MENU,
        };
        let input = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: code,
                    wScan: 0,
                    dwFlags: if down { 0 } else { KEYEVENTF_KEYUP },
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        self.send(input, "Windows refused the key.")
    }
}

/// How far, in pixels, the pointer may be from the last point of a drag and
/// still be taken to have arrived: the system maps positions onto a grid.
const ARRIVED: i32 = 2;

fn is_near(now: (i32, i32), last: (i32, i32)) -> bool {
    (now.0 - last.0).abs() <= ARRIVED && (now.1 - last.1).abs() <= ARRIVED
}

/// Drags along `path`, points on the screen in physical pixels, with
/// `button` down and `hold` held, after which the cursor goes back to
/// where it was.
pub(crate) fn drag(
    path: &[(i32, i32)],
    button: Button,
    hold: Option<Modifier>,
) -> Result<(), String> {
    let _physical = Physical::pixels();
    let mut before = POINT { x: 0, y: 0 };
    // SAFETY: the pointer is to a POINT.
    let had = unsafe { GetCursorPos(&mut before) } != 0;
    let dragged = drag::perform(&mut Mouse::new(), path, button, hold, &drag::PACE);
    thread::sleep(SETTLE);
    // `SendInput` returning means the events were queued, not that they
    // arrived: input to a window of a higher integrity level is dropped
    // without an error. Where the pointer ended says which it was.
    let dragged = dragged.and_then(|()| {
        let mut now = POINT { x: 0, y: 0 };
        // SAFETY: the pointer is to a POINT.
        let known = unsafe { GetCursorPos(&mut now) } != 0;
        match (known, path.last()) {
            (true, Some(&last)) if !is_near((now.x, now.y), last) => Err(format!(
                "The pointer did not end where the drag was meant to: it is at ({}, {}) and \
                 should be at ({}, {}). The app may run as administrator, which Trice cannot \
                 send input to, or the mouse was moved meanwhile. Do not take the drag as done.",
                now.x, now.y, last.0, last.1
            )),
            _ => Ok(()),
        }
    });
    if had {
        // SAFETY: moves the cursor, which any process may.
        unsafe { SetCursorPos(before.x, before.y) };
    }
    dragged
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixels_map_onto_the_systems_range_and_back() {
        for size in [800, 1920, 2560, 7680] {
            for at in [0, 1, size / 3, size - 2, size - 1] {
                let n = i64::from(normalised(at, size));
                assert!((0..=65535).contains(&n));
                // How the system turns it back into a pixel.
                assert_eq!(n * i64::from(size) / 65536, i64::from(at), "{at} of {size}");
            }
        }
    }

    #[test]
    fn a_pointer_that_ended_elsewhere_has_not_arrived() {
        assert!(is_near((100, 50), (100, 50)));
        assert!(is_near((101, 49), (100, 50)));
        assert!(!is_near((100, 50), (400, 50)));
        assert!(!is_near((100, 50), (100, 53)));
    }

    #[test]
    fn a_window_that_is_gone_has_no_picture() {
        let gone = WindowTarget(0);
        assert_eq!(frame(&gone).err().as_deref(), Some("The window is gone."));
        assert!(window_rect(&gone).is_err());
    }
}

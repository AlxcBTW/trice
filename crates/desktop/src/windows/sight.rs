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
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetWindowRect, IsIconic, IsWindow, SetCursorPos,
};

use super::apps::{WindowTarget, mouse_click};
use crate::picture::{Frame, Rect};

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_that_is_gone_has_no_picture() {
        let gone = WindowTarget(0);
        assert_eq!(frame(&gone).err().as_deref(), Some("The window is gone."));
        assert!(window_rect(&gone).is_err());
    }
}

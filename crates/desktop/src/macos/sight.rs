//! macOS: pictures of windows with ScreenCaptureKit, and a click at a point
//! of the screen (ADR 0021). All places and sizes here are points, as the
//! screen's own coordinates and the mouse events are; a picture's pixels
//! are points times the display's backing scale.

use std::ptr::NonNull;
use std::sync::mpsc;
use std::thread::sleep;
use std::time::Duration;

use block2::RcBlock;
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::{
    CGEvent, CGEventType, CGImage, CGMainDisplayID, CGPreflightScreenCaptureAccess,
};
use objc2_foundation::NSError;
use objc2_screen_capture_kit::{
    SCContentFilter, SCScreenshotManager, SCShareableContent, SCStreamConfiguration, SCWindow,
};

use super::{Mouse, WindowTarget};
use crate::drag::Pointer;
use crate::picture::{Frame, Layout, Rect};
use trice_core::Button;

/// How long the system may take to answer a capture request.
const PATIENCE: Duration = Duration::from_secs(10);

/// How long the pointer rests where it moved to before the button goes
/// down, so that the app has seen it there, and how long it stays after
/// the click before it goes back.
const SETTLE: Duration = Duration::from_millis(40);

/// How often a release that failed is tried again.
const RELEASES: usize = 3;

/// A window smaller than this in either direction is a helper, not the
/// app's window.
const SMALLEST: f64 = 50.0;

/// `SCStreamErrorUserDeclined`, in the `SCStreamErrorDomain`: the user has
/// not allowed Screen Recording.
const USER_DECLINED: isize = -3801;

/// What Trice says when Screen Recording is not allowed, as it says it for
/// Accessibility.
const NOT_ALLOWED: &str = "Trice may not take pictures of windows yet: allow it under Privacy & \
     Security, Screen Recording (Screen & System Audio Recording on newer macOS).";

/// What the system hands to a completion handler on its own queue, carried
/// back to the thread that waits for it. The objects are only read, and
/// only after the handler has returned.
struct Handed<T>(T);

// SAFETY: a `SCShareableContent` is an immutable snapshot the system made
// and handed over; the handler gives up its reference when it sends it, and
// the receiving thread only reads it.
unsafe impl Send for Handed<Retained<SCShareableContent>> {}

// SAFETY: a `CGImage` is immutable by definition, and CoreGraphics allows
// it to be used from any thread; the handler gives up its reference when it
// sends it.
unsafe impl Send for Handed<CFRetained<CGImage>> {}

/// Why a request came back without a result.
fn failure(error: *mut NSError) -> String {
    // SAFETY: the system hands either null or a live NSError.
    match unsafe { error.as_ref() } {
        Some(error) if error.code() == USER_DECLINED => NOT_ALLOWED.into(),
        Some(error) => format!(
            "macOS would not take the picture: {}",
            error.localizedDescription()
        ),
        None => "macOS would not take the picture.".into(),
    }
}

fn allowed() -> Result<(), String> {
    // The screenshot manager is new in macOS 14; before it the class is not
    // there, and asking for it would stop Trice.
    if objc2::runtime::AnyClass::get(c"SCScreenshotManager").is_none() {
        return Err("Trice sees windows on macOS 14 and later.".into());
    }
    // A process with no window of its own, a test or a command, has not
    // connected to the window server, and CoreGraphics stops it with
    // "CGS_REQUIRE_INIT" when it asks for a picture; asking for the main
    // display makes the connection.
    CGMainDisplayID();
    match CGPreflightScreenCaptureAccess() {
        true => Ok(()),
        false => Err(NOT_ALLOWED.into()),
    }
}

/// The windows the system lists as on the screen now.
fn on_screen() -> Result<Retained<SCShareableContent>, String> {
    let (send, receive) = mpsc::channel();
    let handler = RcBlock::new(
        move |content: *mut SCShareableContent, error: *mut NSError| {
            // SAFETY: a non-null content is live; retaining keeps it.
            let said = match unsafe { Retained::retain(content) } {
                Some(content) => Ok(Handed(content)),
                None => Err(failure(error)),
            };
            let _ = send.send(said);
        },
    );
    // SAFETY: the handler matches the method's block type.
    unsafe {
        SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(
            true, true, &handler,
        );
    }
    let said = receive
        .recv_timeout(PATIENCE)
        .map_err(|_| "macOS did not list the windows in time.".to_owned())?;
    said.map(|Handed(content)| content)
}

/// The place of a window, whole points.
fn rect_of(window: &SCWindow) -> Rect {
    // SAFETY: a plain read of a live object.
    let frame = unsafe { window.frame() };
    Rect {
        left: frame.origin.x.round() as i32,
        top: frame.origin.y.round() as i32,
        width: frame.size.width.round().max(0.0) as u32,
        height: frame.size.height.round().max(0.0) as u32,
    }
}

/// The front window of the app: of its ordinary windows on the screen, the
/// one the Accessibility read takes (the focused or the main window, found by
/// its title), so that the picture, the look and the click agree; else the
/// one the system calls active, else the largest.
fn front(target: &WindowTarget) -> Result<Retained<SCWindow>, String> {
    allowed()?;
    let content = on_screen()?;
    let wanted = super::apps::front_title(target).filter(|title| !title.is_empty());
    // SAFETY: plain reads of live objects.
    let windows = unsafe { content.windows() };
    let mut best: Option<((bool, bool, f64), Retained<SCWindow>)> = None;
    for i in 0..windows.count() {
        let window = windows.objectAtIndex(i);
        // SAFETY: as above.
        let (owner, layer, shown, frame, active, title) = unsafe {
            (
                window.owningApplication().map(|app| app.processID()),
                window.windowLayer(),
                window.isOnScreen(),
                window.frame(),
                window.isActive(),
                window.title().map(|title| title.to_string()),
            )
        };
        let ordinary =
            layer == 0 && shown && frame.size.width >= SMALLEST && frame.size.height >= SMALLEST;
        if owner != Some(target.0) || !ordinary {
            continue;
        }
        let focused = wanted.is_some() && title == wanted;
        let key = (focused, active, frame.size.width * frame.size.height);
        if best.as_ref().is_none_or(|(kept, _)| key > *kept) {
            best = Some((key, window));
        }
    }
    best.map(|(_, window)| window).ok_or_else(|| {
        "The app has no window on the screen, so it has no picture; bring it forward first.".into()
    })
}

/// Where the window is on the screen now, in points.
pub(crate) fn window_rect(target: &WindowTarget) -> Result<Rect, String> {
    front(target).map(|window| rect_of(&window))
}

/// What the window shows now, as the system draws it, even where other
/// windows cover it, at the display's own pixels.
pub(crate) fn frame(target: &WindowTarget) -> Result<Frame, String> {
    let window = front(target)?;
    let rect = rect_of(&window);
    // SAFETY: plain calls on live objects; the filter holds the window.
    let (filter, scale) = unsafe {
        let filter =
            SCContentFilter::initWithDesktopIndependentWindow(SCContentFilter::alloc(), &window);
        let scale = f64::from(SCShareableContent::infoForFilter(&filter).pointPixelScale());
        (filter, scale.max(1.0))
    };
    let (want_width, want_height) = (
        (f64::from(rect.width) * scale).round() as usize,
        (f64::from(rect.height) * scale).round() as usize,
    );
    // SAFETY: setters on an object made here.
    let config = unsafe {
        let config = SCStreamConfiguration::new();
        config.setWidth(want_width);
        config.setHeight(want_height);
        config.setShowsCursor(false);
        config.setIgnoreShadowsSingleWindow(true);
        config
    };
    let (send, receive) = mpsc::channel();
    let handler = RcBlock::new(move |image: *mut CGImage, error: *mut NSError| {
        // SAFETY: a non-null image is live; retaining keeps it.
        let said = match NonNull::new(image) {
            Some(image) => Ok(Handed(unsafe { CFRetained::retain(image) })),
            None => Err(failure(error)),
        };
        let _ = send.send(said);
    });
    // SAFETY: the handler matches the method's block type.
    unsafe {
        SCScreenshotManager::captureImageWithFilter_configuration_completionHandler(
            &filter,
            &config,
            Some(&handler),
        );
    }
    let image = receive
        .recv_timeout(PATIENCE)
        .map_err(|_| "macOS did not take the picture in time.".to_owned())??
        .0;
    let (rgb, size) = rgb_of(&image)?;
    Ok(Frame { rect, size, rgb })
}

/// The pixels of `image` as RGB, read by the channel order the image says it
/// has; a form that is not one of the usual 32-bit ones is refused.
fn rgb_of(image: &CGImage) -> Result<(Vec<u8>, (u32, u32)), String> {
    let unreadable = || "macOS gave a picture in a form Trice cannot read.".to_owned();
    let (width, height) = (CGImage::width(Some(image)), CGImage::height(Some(image)));
    let row = CGImage::bytes_per_row(Some(image));
    if CGImage::bits_per_pixel(Some(image)) != 32 || width == 0 || height == 0 {
        return Err(unreadable());
    }
    let alpha = CGImage::alpha_info(Some(image)).0;
    let info = CGImage::bitmap_info(Some(image));
    let order = CGImage::byte_order_info(Some(image)).0;
    // Bits 8 to 11 say how the components are stored: 0 for integers.
    let float = info.0 & 0xF00 != 0;
    let layout = Layout::of(
        alpha,
        order,
        CGImage::bits_per_component(Some(image)),
        float,
    )
    .ok_or_else(unreadable)?;
    let data = CGImage::data_provider(Some(image))
        .and_then(|provider| objc2_core_graphics::CGDataProvider::data(Some(&provider)))
        .ok_or("macOS gave a picture with no pixels.")?
        .to_vec();
    let rgb = layout
        .rgb(&data, row, width, height)
        .ok_or("macOS gave a picture with fewer pixels than it says.")?;
    // A capture that failed quietly comes out fully transparent; a window
    // that is black, or blank, has opaque pixels and is a picture.
    if layout.is_transparent(&data, row, width, height) {
        return Err(
            "The window drew nothing; it may be blank, or hide its content from pictures.".into(),
        );
    }
    Ok((rgb, (width as u32, height as u32)))
}

/// A left click at `x`, `y` on the screen, in points, after which the
/// pointer goes back to where it was.
pub(crate) fn click_point(x: i32, y: i32) -> Result<(), String> {
    let before = CGEvent::new(None).map(|event| CGEvent::location(Some(&event)));
    let mut mouse = Mouse::new();
    let clicked = (|| {
        mouse.move_to(x, y)?;
        sleep(SETTLE);
        mouse.press(Button::Left)?;
        // The button must come up (ADR 0037): a release that fails is tried
        // again before the click is called failed.
        let mut released = mouse.release(Button::Left);
        for _ in 0..RELEASES {
            if released.is_ok() {
                break;
            }
            sleep(SETTLE);
            released = mouse.release(Button::Left);
        }
        sleep(SETTLE);
        released.map_err(|why| format!("The mouse button may still be down: {why}"))
    })();
    if let Some(before) = before {
        mouse.at = (before.x, before.y);
        mouse.down = None;
        let _ = mouse.post(CGEventType::MouseMoved, Button::Left);
    }
    clicked
}

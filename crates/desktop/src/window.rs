//! An app's window as Trice reads and operates it through the system's
//! accessibility interface: UI Automation on Windows, the Accessibility API
//! on macOS (ADR 0017).

use std::thread;
use std::time::{Duration, Instant};

use trice_core::{Control, Kind, Look, Stroke};

use crate::picture::Shot;
use crate::{Focus, platform};

/// What a control's window found when Trice read it: the app, the window's
/// title, every control with the path to it, the window itself first.
pub(crate) struct Read {
    pub(crate) app: String,
    pub(crate) title: String,
    pub(crate) found: Vec<trice_core::Found>,
    /// For each found control, the child indices that lead to it from the
    /// window.
    pub(crate) paths: Vec<Vec<u32>>,
}

/// What to do to a control.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Operation<'a> {
    Click,
    Type(&'a str),
    /// Gives the control the keyboard and nothing else.
    Focus,
}

/// Whether Trice may send input to get a control operated when its own
/// action does not do it: a click with the mouse, the keyboard given to a
/// field (ADR 0039).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    /// It may, as when it works in view.
    Allowed,
    /// It may not: a control that cannot be operated without input fails
    /// with `trice_core::needs_screen`, having done nothing.
    Withheld,
}

/// How text reached a field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Typed {
    /// The field took the text as its new value.
    Set,
    /// The field has the keyboard now; the caller types the text.
    Focused,
    /// As `Focused`, but the field offers a value and already holds some:
    /// the caller selects all before typing, so that the field ends up
    /// holding exactly the text.
    Replace,
}

/// What operating a control came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Operated {
    /// How text reached the field; `Set` for a click.
    pub typed: Typed,
    /// Whether the control was no longer where the look saw it, and was
    /// found again as the only one of its kind and name.
    pub refound: bool,
}

/// What a field that did not take its value gets instead: `Replace` where
/// it held some text, which typing would only add to.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
pub(crate) fn keyboard(before: Option<&str>) -> Typed {
    match before {
        Some(before) if !before.is_empty() => Typed::Replace,
        _ => Typed::Focused,
    }
}

/// The one live control that is `expected` by kind and name, as an index
/// into `live`, for when the control moved while the window was rebuilt. A
/// control without a name is never found this way, nor is one of several
/// alike.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
pub(crate) fn refound(expected: &Control, live: &[trice_core::Found]) -> Option<usize> {
    let name = expected.name.trim();
    if name.is_empty() {
        return None;
    }
    let mut same = live
        .iter()
        .enumerate()
        .filter(|(_, found)| {
            found.control.kind == expected.kind && found.control.name.trim() == name
        })
        .map(|(i, _)| i);
    let only = same.next()?;
    same.next().is_none().then_some(only)
}

/// What a field may hold after the app said it took `text` as its value
/// and did not show it: Chromium's web fields show it a moment later, so
/// the text is typed over what the field holds, never after it, which
/// would leave it there twice. `held` is what it held before.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
pub(crate) fn set_unseen(held: Option<String>, text: &str) -> Option<String> {
    match text.is_empty() {
        true => held,
        false => Some(text.to_owned()),
    }
}

/// Whether a field took `text` as its value, judged by what it held
/// before and after the app said it had. Electron and Chromium editors
/// (Discord, Slack) report success and stay as they were; a field that
/// reformats what it is given (1000 becoming 1,000) did take it, and
/// typing on top would add the text twice. A field whose value cannot be
/// read is believed.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
pub(crate) fn value_taken(before: Option<&str>, after: Option<&str>, text: &str) -> bool {
    match (before, after) {
        (Some(before), Some(after)) => after == text || after != before,
        _ => true,
    }
}

/// How often Trice looks for a window that is still opening.
const GLANCE: Duration = Duration::from_millis(200);

/// How long a window that describes its page only once asked gets to do
/// so. Chromium-based apps, Spotify and Electron apps among them, build
/// that description on the first request, so the first read finds only
/// their frame.
const WAKING: Duration = Duration::from_secs(2);

/// One window of an app, as Trice read it at one moment. A window belongs
/// to no thread: each call reads the app afresh, so a `Window` can cross
/// threads and outlive the app it was read from.
pub struct Window {
    look: Look,
    /// For each control in the look, where it sits in the window.
    paths: Vec<Vec<u32>>,
    target: platform::WindowTarget,
}

/// The app and title of each window open on this computer, front first.
pub fn open_windows() -> Vec<(String, String)> {
    platform::open_windows()
}

impl Window {
    /// The front window of the app the user knows as `app`, such as
    /// "Spotify", waiting up to `patience` for one to appear, as right
    /// after the app was opened.
    pub fn of_app(app: &str, patience: Duration) -> Result<Self, String> {
        let until = Instant::now() + patience;
        loop {
            if let Some(target) = platform::find_window(app) {
                return Self::read(target);
            }
            if Instant::now() >= until {
                return Err(no_window(app, &open_windows()));
            }
            thread::sleep(GLANCE);
        }
    }

    /// The window of the app the user was working in at `focus`.
    pub fn of_focus(focus: &Focus) -> Result<Self, String> {
        let target = platform::window_at(&focus.target)
            .ok_or_else(|| format!("{} has no window open any more.", focus.app))?;
        Self::read(target)
    }

    /// The same window, read again as it is now.
    pub fn again(&self) -> Result<Self, String> {
        Self::read(self.target.clone())
    }

    fn read(target: platform::WindowTarget) -> Result<Self, String> {
        let late = platform::describes_late(&target);
        let until = Instant::now() + WAKING;
        let mut read = platform::read(&target)?;
        while late
            && !read
                .found
                .iter()
                .any(|found| found.control.kind == Kind::Document)
            && Instant::now() < until
        {
            thread::sleep(GLANCE);
            read = platform::read(&target)?;
        }
        let (shown, more) = trice_core::shown(&read.found);
        let mut paths = Vec::with_capacity(shown.len());
        let mut controls = Vec::with_capacity(shown.len());
        for (i, control) in shown {
            paths.push(read.paths[i].clone());
            controls.push(control);
        }
        Ok(Self {
            look: Look {
                app: read.app,
                title: read.title,
                controls,
                more,
            },
            paths,
            target,
        })
    }

    /// What Trice read of the window.
    pub fn look(&self) -> &Look {
        &self.look
    }

    /// Clicks the control the look numbers `number`, as a user would: it
    /// presses a button, follows a link, toggles a checkbox, chooses an
    /// entry or opens a menu. Fails, doing nothing, when that place in the
    /// window now holds another control and the control is not found again
    /// as the only one of its kind and name.
    pub fn click(&self, number: u32, input: Input) -> Result<Operated, String> {
        let (path, control) = self.at(number)?;
        platform::operate(&self.target, path, control, Operation::Click, input)
    }

    /// Puts `text` into the field the look numbers `number`. A field that
    /// takes a whole value gets exactly `text`; any other gets the keyboard,
    /// and the caller types `text` where its cursor is, after selecting all
    /// where the answer is `Typed::Replace`.
    pub fn type_into(&self, number: u32, text: &str, input: Input) -> Result<Operated, String> {
        let (path, control) = self.at(number)?;
        if control.state.secret {
            return Err("Trice does not type passwords; type it yourself.".into());
        }
        platform::operate(&self.target, path, control, Operation::Type(text), input)
    }

    /// Gives the control the look numbers `number` the keyboard, as a
    /// grid of cells needs before it is typed into where its selection is:
    /// a click would choose another cell.
    pub fn focus(&self, number: u32, input: Input) -> Result<Operated, String> {
        let (path, control) = self.at(number)?;
        platform::operate(&self.target, path, control, Operation::Focus, input)
    }

    /// Whether the window is a browser's, or an app's built on one, that
    /// shows no page because another window covers it: such a window
    /// neither paints its page nor describes it until it comes to the front.
    pub fn unpainted(&self) -> bool {
        platform::describes_late(&self.target)
            && !self.look.shows_page()
            && !platform::in_front(&self.target)
    }

    /// Brings the window in front of the others and gives it the keyboard,
    /// as keys need. Returns false when the system refused.
    pub fn bring_forward(&self) -> bool {
        platform::bring_forward(&self.target)
    }

    /// A picture of the window as it is now, scaled to what a model reads
    /// well, even where other windows cover it (ADR 0021).
    pub fn see(&self) -> Result<Shot, String> {
        let frame = platform::frame(&self.target)?;
        Ok(Shot::of(&self.look.app, &frame))
    }

    /// Clicks the pixel (`x`, `y`) of `shot`, a picture of this window.
    /// Fails, doing nothing, when the window is not where the picture saw
    /// it. `front` brings the window to the front, after which the place is
    /// checked once more, and the cursor goes back where it was.
    pub fn click_at(
        &self,
        shot: &Shot,
        x: u32,
        y: u32,
        front: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        let (at_x, at_y) = shot
            .on_screen(x, y)
            .ok_or_else(|| format!("The point ({x}, {y}) is outside the picture."))?;
        let unmoved = || match platform::window_rect(&self.target)? == shot.rect {
            true => Ok(()),
            false => Err(MOVED.to_owned()),
        };
        unmoved()?;
        front()?;
        unmoved()?;
        platform::click_point(at_x, at_y)
    }

    /// Drags along `stroke`, whose points are pixels of `shot`, a picture
    /// of this window: the button goes down at the first, the pointer moves
    /// through the rest and the button comes up at the last, even when a
    /// step fails. Fails, doing nothing, when a point is outside the
    /// picture or the window is not where the picture saw it. `front`
    /// brings the window to the front, after which the place is checked
    /// once more, and the cursor goes back where it was.
    pub fn drag(
        &self,
        shot: &Shot,
        stroke: &Stroke,
        front: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        let path = stroke
            .path()
            .iter()
            .map(|&(x, y)| {
                shot.on_screen(x, y)
                    .ok_or_else(|| format!("The point ({x}, {y}) is outside the picture."))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let unmoved = || match platform::window_rect(&self.target)? == shot.rect {
            true => Ok(()),
            false => Err(MOVED.to_owned()),
        };
        unmoved()?;
        front()?;
        unmoved()?;
        platform::drag(&path, stroke.button(), stroke.hold())
    }

    fn at(&self, number: u32) -> Result<(&[u32], &Control), String> {
        let control = self.look.control(number).ok_or_else(|| {
            format!(
                "There is no control [{number}] in the latest look at {}.",
                self.look.app
            )
        })?;
        let i = number as usize - 1;
        Ok((&self.paths[i], control))
    }
}

/// What Trice says when the place the look saw `expected` in now holds
/// another control, or none, so that the model can act on it (ADR 0032).
/// `now` is what the live window has there.
pub(crate) fn moved_on(expected: &Control, now: Option<&Control>) -> String {
    let called = expected.called();
    let was = match called.starts_with("an unnamed") {
        true => format!("The control Trice meant ({called})"),
        false => format!("The {called}"),
    };
    let is = match now {
        None => "gone from the window".to_owned(),
        Some(now) if now.kind == expected.kind && !now.name.trim().is_empty() => {
            format!(
                "now “{}”",
                now.name.trim().chars().take(60).collect::<String>()
            )
        }
        Some(now) => format!("now {}", now.called()),
    };
    format!("{was} is {is}, so Trice did nothing. Look again.")
}

/// What Trice says when a window is not where the picture saw it.
pub const MOVED: &str = "The window moved since the picture; see it again.";

/// What Trice says when no open window belongs to `app`: the windows that
/// are open, front first, by the names Trice finds them under, so that the
/// model can name one of them instead of guessing again.
fn no_window(app: &str, open: &[(String, String)]) -> String {
    const SHOWN: usize = 8;
    if open.is_empty() {
        return format!("{app} has no window open, and no other app has one. Open it first.");
    }
    let listed: Vec<String> = open
        .iter()
        .take(SHOWN)
        .map(|(name, title)| match title.trim() {
            "" => name.clone(),
            title => format!("{name} ({})", title.chars().take(60).collect::<String>()),
        })
        .collect();
    let more = match open.len().saturating_sub(SHOWN) {
        0 => String::new(),
        n => format!(" and {n} more"),
    };
    format!(
        "{app} has no window open. Open windows: {}{more}. Name one of these, or open the app first.",
        listed.join(", ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use trice_core::State;

    fn control(kind: Kind, name: &str) -> Control {
        Control {
            depth: 0,
            kind,
            role: String::new(),
            name: name.into(),
            value: None,
            state: State::default(),
        }
    }

    #[test]
    fn an_app_without_a_window_names_the_windows_that_are_open() {
        let open = vec![
            (
                "Soffice".to_owned(),
                "Sheet1.xlsx - LibreOffice Calc".to_owned(),
            ),
            ("Explorer".to_owned(), String::new()),
        ];
        assert_eq!(
            no_window("Spotify", &open),
            "Spotify has no window open. Open windows: Soffice (Sheet1.xlsx - LibreOffice Calc), \
             Explorer. Name one of these, or open the app first."
        );
        assert_eq!(
            no_window("Spotify", &[]),
            "Spotify has no window open, and no other app has one. Open it first."
        );
        let many: Vec<_> = (0..10)
            .map(|i| (format!("App{i}"), String::new()))
            .collect();
        assert!(no_window("Spotify", &many).contains("App7 and 2 more."));
    }

    #[test]
    fn a_control_that_moved_on_is_told_apart_from_one_that_is_gone() {
        let send = control(Kind::Button, "Send");
        assert_eq!(
            moved_on(&send, Some(&control(Kind::Button, "Sending…"))),
            "The button “Send” is now “Sending…”, so Trice did nothing. Look again."
        );
        assert_eq!(
            moved_on(&send, Some(&control(Kind::Link, "Send"))),
            "The button “Send” is now link “Send”, so Trice did nothing. Look again."
        );
        assert_eq!(
            moved_on(&send, None),
            "The button “Send” is gone from the window, so Trice did nothing. Look again."
        );
        assert_eq!(
            moved_on(&control(Kind::Button, ""), None),
            "The control Trice meant (an unnamed button) is gone from the window, so Trice did nothing. Look again."
        );
    }

    #[test]
    fn a_field_that_kept_its_text_is_replaced_not_added_to() {
        assert_eq!(keyboard(Some("@Jamie")), Typed::Replace);
        assert_eq!(keyboard(Some("")), Typed::Focused);
        assert_eq!(keyboard(None), Typed::Focused);
    }

    fn live(controls: &[(Kind, &str)]) -> Vec<trice_core::Found> {
        controls
            .iter()
            .map(|(kind, name)| trice_core::Found {
                depth: 0,
                offscreen: false,
                folded: false,
                control: control(*kind, name),
            })
            .collect()
    }

    #[test]
    fn a_control_that_moved_is_found_again_when_it_is_the_only_one() {
        let window = live(&[
            (Kind::List, "Results"),
            (Kind::Item, "Jamie"),
            (Kind::Choice, "Quick Switcher"),
        ]);
        let want = control(Kind::Choice, " Quick Switcher ");
        assert_eq!(refound(&want, &window), Some(2));
    }

    #[test]
    fn a_control_is_not_found_again_when_none_or_several_match() {
        let window = live(&[
            (Kind::Choice, "Quick Switcher"),
            (Kind::Choice, "Quick Switcher"),
            (Kind::Link, "Send"),
        ]);
        assert_eq!(
            refound(&control(Kind::Choice, "Quick Switcher"), &window),
            None
        );
        assert_eq!(refound(&control(Kind::Button, "Send"), &window), None);
        assert_eq!(refound(&control(Kind::Link, "Send"), &window), Some(2));
    }

    #[test]
    fn an_unnamed_control_is_never_found_again() {
        let window = live(&[(Kind::Button, ""), (Kind::Button, "  ")]);
        assert_eq!(refound(&control(Kind::Button, ""), &window), None);
        let one = live(&[(Kind::Field, "")]);
        assert_eq!(refound(&control(Kind::Field, ""), &one), None);
    }

    #[test]
    fn a_value_that_stayed_was_not_taken() {
        assert!(!value_taken(Some(""), Some(""), "hello"));
        assert!(!value_taken(Some("old"), Some("old"), "hello"));
    }

    #[test]
    fn a_value_that_became_the_text_was_taken() {
        assert!(value_taken(Some(""), Some("hello"), "hello"));
        assert!(value_taken(Some("hello"), Some("hello"), "hello"));
    }

    #[test]
    fn a_reformatted_value_was_taken() {
        assert!(value_taken(Some(""), Some("1,000"), "1000"));
    }

    #[test]
    fn an_unreadable_value_is_believed() {
        assert!(value_taken(None, None, "hello"));
        // A set the app said it took but did not show is typed over, so the
        // text cannot end up there twice when it shows after all.
        assert_eq!(
            keyboard(set_unseen(Some(String::new()), "Tamiflu").as_deref()),
            Typed::Replace
        );
        assert_eq!(
            keyboard(set_unseen(Some(String::new()), "").as_deref()),
            Typed::Focused
        );
        assert!(value_taken(Some(""), None, "hello"));
    }
}

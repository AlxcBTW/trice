//! The Island: the surface at the top of the screen. It shows a gesture
//! while it happens and how it ended, and it is where the user asks, reads
//! the answer and sends it on.
//!
//! The page (`island.html`) draws; this module decides when the surface is
//! shown, where, and whether it may take the keyboard. It never takes the
//! keyboard unless the user opened the panel to type.

use crate::answer::Line;
use serde::{Deserialize, Serialize};
use std::fmt;
use tao::dpi::{LogicalSize, PhysicalPosition};
use tao::event_loop::EventLoopWindowTarget;
use tao::window::{Window, WindowBuilder};
use trice_core::ActionClass;
use trice_verbs::Consent;
use wry::{WebView, WebViewBuilder};

use crate::Result;

const PAGE: &str = include_str!("island.html");

/// The panel's width plus room for its shadow, in logical pixels.
const WIDTH: f64 = 640.0;

/// Distance from the top edge of the screen; on macOS from below the menu bar.
#[cfg(target_os = "macos")]
const TOP: f64 = 40.0;
#[cfg(not(target_os = "macos"))]
const TOP: f64 = 10.0;

/// What the Island shows.
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum View<'a> {
    /// Trice is watching the user do a job once (ADR 0034).
    Watching,
    /// The key is held: live loudness.
    Listening,
    /// Speech is being turned into text.
    Working,
    /// How a gesture ended, shown briefly; `took` says how long a run
    /// that acted took, and in how many steps. `next` says what to do
    /// about it, for an outcome the user can do something about, and
    /// `learned` that a Convention or Path did the work, without the model.
    Outcome {
        mark: Mark,
        label: &'a str,
        #[serde(skip_serializing_if = "Option::is_none")]
        took: Option<&'a str>,
        #[serde(skip_serializing_if = "Option::is_none")]
        next: Option<&'a str>,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        learned: bool,
    },
    /// The panel, open for typing; `app` is where results will go. `undo`
    /// is what the latest action did, while it can still be undone.
    /// `hotkey` names the gesture key; `teach` asks for examples to be
    /// shown, while the user is new to Trice; `learned` is how many asks
    /// Trice has learned to answer without the model.
    Ask {
        app: &'a str,
        #[serde(skip_serializing_if = "Option::is_none")]
        undo: Option<&'a str>,
        hotkey: &'a str,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        teach: bool,
        #[serde(skip_serializing_if = "is_zero")]
        learned: usize,
    },
    /// The key is held while the panel is open.
    AskListening,
    /// Recognised speech, placed in the panel's field.
    AskText { text: &'a str },
    /// Waiting for the model's first words.
    Thinking,
    /// What Trice says and does for the panel's question, in order, so
    /// far; `done` once it is over. `insert` says whether its words can
    /// be sent to the app the user came from. `credit` names where data
    /// in it came from, as its licence asks.
    Answer {
        lines: &'a [Line],
        done: bool,
        insert: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        credit: Option<&'a str>,
    },
    /// Reminders that came due, each with when it was for. They stay until
    /// the next gesture.
    Reminders { due: &'a [Due] },
    /// Trice asks before an effect that cannot be undone or reaches other
    /// people, in its own words: what will happen, what follows from it,
    /// and the words on the button that lets it happen.
    /// `id` comes back with the answer, so it reaches only this question.
    Consent {
        id: u64,
        question: &'a str,
        /// What will run, exactly as it runs, such as a command.
        #[serde(skip_serializing_if = "Option::is_none")]
        exact: Option<&'a str>,
        consequence: &'a str,
        act: &'a str,
        #[serde(skip_serializing_if = "Option::is_none")]
        reach: Option<Reach>,
    },
    /// Trice asks once for every step that needs a yes, each in its own
    /// words and in the order they run; one button runs them all. `id`
    /// comes back with the answer, as for a consent.
    Plan {
        id: u64,
        steps: Vec<Planned<'a>>,
        act: &'a str,
    },
    /// Something the user has to act on, with how to fix it. `fix` is
    /// trusted markup written by Trice, never by a model. `key` asks for
    /// a field to paste a model's API key into.
    Problem {
        text: &'a str,
        fix: &'a str,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        key: bool,
    },
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// How far an effect that asks for consent reaches, when it reaches
/// beyond the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reach {
    /// Other people will see it.
    Others,
    /// It cannot be undone.
    Permanent,
}

impl Reach {
    pub fn of(class: ActionClass) -> Option<Self> {
        match class {
            ActionClass::Reversible => None,
            ActionClass::Shared => Some(Self::Others),
            ActionClass::Irreversible => Some(Self::Permanent),
        }
    }
}

/// A secret the page sent. It never prints, so no log line, event or
/// error message can carry it by accident.
#[derive(Deserialize)]
#[serde(transparent)]
pub struct Secret(String);

impl Secret {
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(…)")
    }
}

/// One step of a plan as the Island shows it.
#[derive(Debug, Serialize)]
pub struct Planned<'a> {
    question: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    exact: Option<&'a str>,
    consequence: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    reach: Option<Reach>,
}

impl<'a> From<&'a Consent> for Planned<'a> {
    fn from(consent: &'a Consent) -> Self {
        Self {
            question: &consent.question,
            exact: consent.exact.as_deref(),
            consequence: &consent.consequence,
            reach: Reach::of(consent.class),
        }
    }
}

/// A reminder as the Island shows it.
#[derive(Debug, Serialize)]
pub struct Due {
    pub text: String,
    /// When it was for, such as "15:30".
    pub at: String,
}

/// The symbol beside an outcome.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mark {
    Inserted,
    Nothing,
    Failed,
    Muted,
}

/// What the empty panel tells a user about Trice itself.
#[derive(Debug, Clone, Copy)]
pub struct Teaching<'a> {
    /// The gesture key as people write it, such as "Ctrl+Shift+Space".
    pub hotkey: &'a str,
    /// Whether to show examples of what to ask.
    pub examples: bool,
    /// How many asks Trice has learned to answer without the model.
    pub learned: usize,
}

/// What the page tells Trice.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Message {
    /// The user sent what is in the field.
    Submit { text: String },
    /// The user wants the answer where they were working.
    Insert,
    /// The user closed the panel.
    Dismiss,
    /// The user wants the latest action undone.
    Undo,
    /// The user pasted an API key to connect a model.
    SaveKey { key: Secret },
    /// An outcome finished fading out.
    Faded,
    /// The page has loaded and can show things.
    Ready,
    /// The question `id` is shown, with the keyboard on Cancel.
    Asking { id: u64 },
    /// The user said yes or no to the question `id`.
    Consent { id: u64, given: bool },
    /// What is shown changed height, in logical pixels.
    Size { height: f64 },
}

pub struct Island {
    // The webview must go before the window it lives in.
    webview: WebView,
    window: Window,
    shown: bool,
    interactive: bool,
    /// Whether the page has loaded; until it has, only the latest view is
    /// kept, to be shown once it has.
    loaded: bool,
    waiting: Option<String>,
    /// Whether it shows nothing a gesture is waiting on: it is hidden, or
    /// shows reminders.
    idle: bool,
}

impl Island {
    /// Creates the Island, hidden. `on_message` receives what the page says.
    pub fn new<T: 'static>(
        target: &EventLoopWindowTarget<T>,
        on_message: impl Fn(Message) + 'static,
    ) -> Result<Self> {
        let builder = WindowBuilder::new()
            .with_title("Trice")
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_always_on_top(true)
            .with_focused(false)
            .with_focusable(false)
            // On Windows the surface is shown once, off screen and without
            // activation, and hidden by cloaking from then on; tao would
            // activate it on every later show.
            .with_visible(cfg!(windows))
            .with_position(PhysicalPosition::new(-32_000, -32_000))
            .with_inner_size(LogicalSize::new(WIDTH, 64.0));
        #[cfg(windows)]
        let builder = {
            use tao::platform::windows::WindowBuilderExtWindows;
            builder
                .with_skip_taskbar(true)
                .with_undecorated_shadow(false)
        };
        #[cfg(target_os = "macos")]
        let builder = {
            use tao::platform::macos::WindowBuilderExtMacOS;
            builder.with_has_shadow(false)
        };
        let window = builder.build(target)?;
        trice_desktop::prepare_surface(&window);

        let webview = WebViewBuilder::new()
            .with_transparent(true)
            .with_background_color((0, 0, 0, 0))
            .with_html(PAGE)
            .with_devtools(cfg!(debug_assertions))
            .with_hotkeys_zoom(false)
            .with_focused(false)
            .with_accept_first_mouse(true)
            .with_ipc_handler(move |request| match serde_json::from_str(request.body()) {
                Ok(message) => on_message(message),
                Err(e) => eprintln!("trice: the Island sent something unexpected: {e}"),
            })
            .build(&window)?;

        Ok(Self {
            webview,
            window,
            shown: false,
            interactive: false,
            loaded: false,
            waiting: None,
            idle: true,
        })
    }

    /// Shows `view`, bringing the Island up where the pointer is if it was
    /// hidden. Never takes the keyboard.
    pub fn show(&mut self, view: &View) {
        let json = serde_json::to_string(view).expect("views always serialise");
        self.draw(format!("island.show({json})"));
        self.idle = matches!(view, View::Reminders { .. });
        if !self.shown {
            self.place();
            trice_desktop::set_surface_shown(&self.window, true);
            self.shown = true;
        }
    }

    /// Shows `view` as something any other view may replace, as for a
    /// routine that runs while the user is elsewhere.
    pub fn show_idle(&mut self, view: &View) {
        self.show(view);
        self.idle = true;
    }

    /// Lets the pointer reach the Island without giving it the keyboard,
    /// for a question the user may not be at the computer to answer.
    pub fn allow_clicks(&mut self) {
        if !self.interactive {
            trice_desktop::set_surface_interactive(&self.window, true);
            self.interactive = true;
        }
    }

    /// Opens the panel and gives it the keyboard; results go to `app`.
    pub fn ask(&mut self, app: &str, undo: Option<&str>, teaching: Teaching<'_>) {
        self.show(&View::Ask {
            app,
            undo,
            hotkey: teaching.hotkey,
            teach: teaching.examples,
            learned: teaching.learned,
        });
        trice_desktop::set_surface_interactive(&self.window, true);
        self.interactive = true;
        if trice_desktop::focus_surface(&self.window) {
            let _ = self.webview.focus();
        }
    }

    /// Gives the open panel the keyboard again, as after Trice brought
    /// another window to the front.
    pub fn take_keyboard(&mut self) {
        if self.interactive && trice_desktop::focus_surface(&self.window) {
            let _ = self.webview.focus();
        }
    }

    /// Whether the Island has the keyboard.
    pub fn has_keyboard(&self) -> bool {
        trice_desktop::surface_focused(&self.window)
    }

    /// Makes the Island click-through again, as when the panel closes, and
    /// leaves what it shows.
    pub fn release(&mut self) {
        if self.interactive {
            trice_desktop::set_surface_interactive(&self.window, false);
            self.interactive = false;
        }
    }

    /// Hides the Island and makes it click-through again.
    pub fn hide(&mut self) {
        self.draw("island.show({kind: 'hidden'})".into());
        self.idle = true;
        self.release();
        if self.shown {
            trice_desktop::set_surface_shown(&self.window, false);
            self.shown = false;
        }
    }

    /// Feeds the microphone's loudness (RMS) to the bars.
    pub fn level(&self, rms: f32) {
        if self.shown && self.loaded {
            self.eval(&format!("island.level({rms})"));
        }
    }

    /// Tells the page whether the key it sent was saved.
    pub fn key_saved(&self, saved: bool) {
        if self.loaded {
            self.eval(&format!("island.keySaved({saved})"));
        }
    }

    /// Fits the window to what the page shows.
    pub fn fit(&self, height: f64) {
        self.window
            .set_inner_size(LogicalSize::new(WIDTH, height.clamp(1.0, 720.0)));
    }

    /// Top centre of the screen the pointer is on.
    fn place(&self) {
        let monitor = self
            .window
            .cursor_position()
            .ok()
            .and_then(|at| self.window.monitor_from_point(at.x, at.y))
            .or_else(|| self.window.primary_monitor());
        let Some(monitor) = monitor else { return };
        let scale = monitor.scale_factor();
        let (origin, size) = (monitor.position(), monitor.size());
        let width = (WIDTH * scale).round() as i32;
        let x = origin.x + (size.width as i32 - width) / 2;
        let y = origin.y + (TOP * scale).round() as i32;
        self.window.set_outer_position(PhysicalPosition::new(x, y));
    }

    /// The page has loaded: it shows what it was asked to meanwhile.
    pub fn loaded(&mut self) {
        self.loaded = true;
        if let Some(script) = self.waiting.take() {
            self.eval(&script);
        }
    }

    /// Whether the Island shows nothing a gesture is waiting on, so
    /// something else, such as a reminder, may take it.
    pub fn idle(&self) -> bool {
        self.idle
    }

    /// Shows what `script` draws, once the page can.
    fn draw(&mut self, script: String) {
        match self.loaded {
            true => self.eval(&script),
            false => self.waiting = Some(script),
        }
    }

    fn eval(&self, script: &str) {
        if let Err(e) = self.webview.evaluate_script(script) {
            eprintln!("trice: the Island could not update: {e}");
        }
    }
}

/// Makes `text` safe to place in the Island's markup.
pub fn escape(text: &str) -> String {
    let mut safe = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => safe.push_str("&amp;"),
            '<' => safe.push_str("&lt;"),
            '>' => safe.push_str("&gt;"),
            '"' => safe.push_str("&quot;"),
            '\'' => safe.push_str("&#39;"),
            c => safe.push(c),
        }
    }
    safe
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::answer::Step;

    #[test]
    fn markup_is_escaped() {
        assert_eq!(
            escape(r#"<img src=x onerror="a&b">'"#),
            "&lt;img src=x onerror=&quot;a&amp;b&quot;&gt;&#39;"
        );
    }

    #[test]
    fn views_serialise_as_the_page_expects() {
        let view = View::Outcome {
            mark: Mark::Inserted,
            label: "Inserted",
            took: None,
            next: None,
            learned: false,
        };
        assert_eq!(
            serde_json::to_string(&view).unwrap(),
            r#"{"kind":"outcome","mark":"inserted","label":"Inserted"}"#
        );
        let view = View::Outcome {
            mark: Mark::Inserted,
            label: "Turned on dark mode",
            took: Some("0.1 s · 1 step"),
            next: None,
            learned: true,
        };
        assert_eq!(
            serde_json::to_string(&view).unwrap(),
            r#"{"kind":"outcome","mark":"inserted","label":"Turned on dark mode","took":"0.1 s · 1 step","learned":true}"#
        );
        let view = View::Ask {
            app: "Notepad",
            undo: None,
            hotkey: "Ctrl+Shift+Space",
            teach: true,
            learned: 0,
        };
        assert_eq!(
            serde_json::to_string(&view).unwrap(),
            r#"{"kind":"ask","app":"Notepad","hotkey":"Ctrl+Shift+Space","teach":true}"#
        );
        let lines = [
            Line::Said {
                text: "Okay.".into(),
            },
            Line::Step {
                text: "Opened Spotify.".into(),
                state: Step::Done,
            },
        ];
        let view = View::Answer {
            lines: &lines,
            done: false,
            insert: false,
            credit: None,
        };
        assert_eq!(
            serde_json::to_string(&view).unwrap(),
            r#"{"kind":"answer","lines":[{"kind":"said","text":"Okay."},{"kind":"step","text":"Opened Spotify.","state":"done"}],"done":false,"insert":false}"#
        );
        let view = View::AskText { text: "hi" };
        assert_eq!(
            serde_json::to_string(&view).unwrap(),
            r#"{"kind":"ask-text","text":"hi"}"#
        );
        let message: Message = serde_json::from_str(r#"{"type":"size","height":52}"#).unwrap();
        assert!(matches!(message, Message::Size { height } if height == 52.0));
    }

    #[test]
    fn a_key_from_the_page_never_prints() {
        let message: Message =
            serde_json::from_str(r#"{"type":"save-key","key":"sk-ant-secret"}"#).unwrap();
        assert!(!format!("{message:?}").contains("secret"));
        let Message::SaveKey { key } = message else {
            panic!("a key was sent");
        };
        assert_eq!(key.expose(), "sk-ant-secret");
    }

    #[test]
    fn only_effects_beyond_the_user_have_a_reach() {
        assert_eq!(Reach::of(ActionClass::Reversible), None);
        assert_eq!(Reach::of(ActionClass::Shared), Some(Reach::Others));
        assert_eq!(Reach::of(ActionClass::Irreversible), Some(Reach::Permanent));
    }
}

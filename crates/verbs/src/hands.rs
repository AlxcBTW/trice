//! Where Trice works, and the one place that holds it to that (ADR 0039).
//!
//! Every step that sends input to the user's desktop passes through
//! [`Hands`]: bringing a window forward, pressing keys, typing key by key,
//! clicking or dragging at a point. In view, a call goes straight through.
//! In the background it is stopped here, and the user is asked, in Trice's
//! words, whether Trice may take the screen for this job; without their
//! yes, the verb answers with what the model needs to find another way.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use trice_core::{Look, Place, Reach, Stroke, says_needs_screen};

use crate::{Ask, Consent, Desktop, Step};

/// How long the user's yes to take the screen lasts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lasts {
    /// For the rest of the job, as for a gesture or a request in the terminal.
    Job,
    /// For the one step that asked, as for a routine, whose user may be away.
    Step,
}

/// Where Trice works now, and whether the user has lent it the screen.
///
/// One of these belongs to a desktop. A job begins with [`Screen::begin`],
/// which sets the place and takes back any loan.
#[derive(Debug)]
pub struct Screen {
    place: Mutex<Place>,
    lent: AtomicBool,
    lasts: Lasts,
}

impl Screen {
    /// A screen where Trice works in `place`, with a loan lasting `lasts`.
    pub fn new(place: Place, lasts: Lasts) -> Self {
        Self {
            place: Mutex::new(place),
            lent: AtomicBool::new(false),
            lasts,
        }
    }

    /// Where Trice works.
    pub fn place(&self) -> Place {
        *self.place.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Starts a job in `place`, or moves the one under way there. Whatever
    /// the user lent is taken back: a new job needs a new yes, and a user
    /// who switches has changed their mind about it.
    pub fn begin(&self, place: Place) {
        *self.place.lock().unwrap_or_else(|e| e.into_inner()) = place;
        self.lent.store(false, Ordering::SeqCst);
    }

    /// Whether the user has lent the screen and it is not yet taken back.
    pub fn lent(&self) -> bool {
        self.lent.load(Ordering::SeqCst)
    }

    /// Whether Trice may send input now: it works in view, or the screen
    /// is lent. Below the verbs, where input falls back on the mouse or the
    /// keyboard by itself, this is what decides.
    pub fn allows_input(&self) -> bool {
        self.place() == Place::InView || self.lent()
    }

    /// How long a yes lasts.
    pub fn lasts(&self) -> Lasts {
        self.lasts
    }

    /// A step that was allowed to take the screen is over.
    fn spent(&self) {
        if self.lasts == Lasts::Step {
            self.lent.store(false, Ordering::SeqCst);
        }
    }
}

/// Whether a call needs the screen before it is made, or only if it says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Need {
    /// Always: keys and points are input by their nature.
    Always,
    /// Only when it answers that it has no way left but the mouse or keys,
    /// as a click on a control with no action of its own does.
    IfSaid,
}

/// The desktop's input, behind the rule of where Trice works.
pub(crate) struct Hands<'a> {
    desktop: &'a dyn Desktop,
    ask: &'a Ask,
}

impl<'a> Hands<'a> {
    pub(crate) fn new(desktop: &'a dyn Desktop, ask: &'a Ask) -> Self {
        Self { desktop, ask }
    }

    /// Types `text` where the user was working, key by key.
    pub(crate) fn write(&self, text: &str) -> Result<String, String> {
        self.through(
            "type into the app you were working in",
            Need::Always,
            || self.desktop.write(text),
        )
    }

    /// Clicks the control `number` of the latest look, `called` in words.
    pub(crate) fn click(&self, number: u32, called: &str) -> Result<Option<Look>, String> {
        let doing = format!("click {called}");
        self.through(&doing, Need::IfSaid, || self.desktop.click(number))
    }

    /// Types into the field `number`, `called` in words.
    pub(crate) fn type_into(
        &self,
        number: u32,
        text: &str,
        called: &str,
    ) -> Result<Option<Look>, String> {
        let doing = format!("type into {called}");
        self.through(&doing, Need::IfSaid, || {
            self.desktop.type_into(number, text)
        })
    }

    /// Brings the window forward, for keys to reach, and reads it; `doing`
    /// says what it is for.
    pub(crate) fn bring_forward(&self, doing: &str) -> Result<Look, String> {
        self.through(doing, Need::Always, || self.desktop.bring_forward())
    }

    /// Presses `keys` in the window brought forward.
    pub(crate) fn press(&self, keys: &str) -> Result<Option<Look>, String> {
        self.through(&format!("press {keys}"), Need::Always, || {
            self.desktop.press(keys)
        })
    }

    /// One step of a batch, `doing` in words.
    pub(crate) fn step(&self, step: Step<'_>, doing: &str) -> Result<(), String> {
        let need = match step {
            Step::Press(_) => Need::Always,
            Step::Click(_) | Step::Type(..) => Need::IfSaid,
        };
        self.through(doing, need, || self.desktop.step(step))
    }

    /// Clicks a point of the latest picture, `said` in the model's words.
    pub(crate) fn click_at(&self, x: u32, y: u32, said: &str) -> Result<(), String> {
        let doing = format!("click “{said}”");
        self.through(&doing, Need::Always, || self.desktop.click_at(x, y))
    }

    /// Drags along `stroke`, `said` in the model's words.
    pub(crate) fn drag(&self, stroke: &Stroke, said: &str) -> Result<(), String> {
        let doing = format!("drag “{said}”");
        self.through(&doing, Need::Always, || self.desktop.drag(stroke))
    }

    /// Makes `call`, which sends input, where the user allows it.
    fn through<T>(
        &self,
        doing: &str,
        need: Need,
        call: impl Fn() -> Result<T, String>,
    ) -> Result<T, String> {
        let Some(screen) = self.desktop.screen() else {
            return call();
        };
        if screen.allows_input() {
            let done = call();
            screen.spent();
            return done;
        }
        if need == Need::IfSaid {
            match call() {
                Err(said) if says_needs_screen(&said) => {}
                done => return done,
            }
        }
        self.borrow(screen, doing)?;
        let done = call();
        screen.spent();
        done
    }

    /// Asks the user to lend the screen to `doing`; on their yes it is lent.
    fn borrow(&self, screen: &Screen, doing: &str) -> Result<(), String> {
        let until = match screen.lasts() {
            Lasts::Job => "until this job is done",
            Lasts::Step => "for this one step",
        };
        let consent = Consent {
            question: format!("Take the screen to {doing}?"),
            consequence: format!(
                "Trice works in the background, and this step needs the mouse or the \
                 keyboard. If you say yes, it may move the pointer, press keys and bring \
                 a window to the front {until}. Leave them alone meanwhile."
            ),
            act: "Take the screen".into(),
            // Whether to take the screen is the user's to say under every
            // autonomy, as a click from a picture is (ADR 0021).
            class: Reach::Unknown.class(),
            exact: None,
            outside: false,
            editable: None,
            edited: Default::default(),
        };
        match (self.ask)(&consent) {
            true => {
                screen.lent.store(true, Ordering::SeqCst);
                Ok(())
            }
            false => Err(refusal(doing)),
        }
    }
}

/// What the model hears when a step needs the screen and the user did not
/// lend it: what was not done, and where to look instead.
fn refusal(doing: &str) -> String {
    format!(
        "Trice works in the background, so it did not {doing}: that needs the mouse or the \
         keyboard, and the user did not lend the screen. Look for a way that needs neither: \
         click the control itself by its number, choose a menu item you can find in the look, \
         or put the value into a field that takes a whole value. If there is none, stop and \
         tell the user which step needs the screen, so they can let Trice take it for this job \
         or switch it to work in view. Do not try the same step again."
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    /// A desktop that writes down the input it is asked to send. A control
    /// with no action of its own answers that it needs the mouse, as the
    /// real one does while the screen is not lent.
    struct Desk {
        screen: Option<Screen>,
        sent: Mutex<Vec<String>>,
    }

    impl Desk {
        fn new(place: Place, lasts: Lasts) -> Self {
            Self {
                screen: Some(Screen::new(place, lasts)),
                sent: Mutex::default(),
            }
        }

        fn sent(&self) -> Vec<String> {
            self.sent.lock().unwrap().clone()
        }
    }

    macro_rules! not_here {
        ($($name:ident),*) => { $(let _ = $name;)* };
    }

    impl Desktop for Desk {
        fn open_link(&self, url: &str) -> Result<(), String> {
            not_here!(url);
            Ok(())
        }
        fn open_app(&self, name: &str) -> Result<String, String> {
            Ok(name.into())
        }
        fn open_folder(&self, folder: crate::Folder) -> Result<(), String> {
            not_here!(folder);
            Ok(())
        }
        fn compose_mail(&self, mailto: &str) -> Result<(), String> {
            not_here!(mailto);
            Ok(())
        }
        fn remind(&self, at: jiff::Timestamp, text: &str) -> Result<(), String> {
            not_here!(at, text);
            Ok(())
        }
        fn forget_reminder(&self, about: &str) -> Result<(jiff::Timestamp, String), String> {
            Err(about.into())
        }
        fn take_back_reminder(&self, at: jiff::Timestamp, text: &str) -> Result<bool, String> {
            not_here!(at, text);
            Ok(false)
        }
        fn repeat(
            &self,
            request: &str,
            schedule: &crate::Schedule,
        ) -> Result<jiff::Timestamp, String> {
            not_here!(schedule);
            Err(request.into())
        }
        fn stop_repeating(&self, about: &str) -> Result<(String, crate::Schedule), String> {
            Err(about.into())
        }
        fn take_back_routine(
            &self,
            request: &str,
            schedule: &crate::Schedule,
        ) -> Result<bool, String> {
            not_here!(request, schedule);
            Ok(false)
        }
        fn trash(&self) -> Result<crate::Trash, String> {
            Err("no".into())
        }
        fn empty_trash(&self) -> Result<(), String> {
            Ok(())
        }
        fn sound(&self) -> Result<crate::Sound, String> {
            Err("no".into())
        }
        fn set_sound(&self, sound: crate::Sound) -> Result<(), String> {
            not_here!(sound);
            Ok(())
        }
        fn media(&self, act: Option<crate::Playback>) -> Result<Option<crate::Playing>, String> {
            not_here!(act);
            Ok(None)
        }
        fn dark(&self) -> Result<bool, String> {
            Ok(false)
        }
        fn set_dark(&self, dark: bool) -> Result<(), String> {
            not_here!(dark);
            Ok(())
        }

        fn screen(&self) -> Option<&Screen> {
            self.screen.as_ref()
        }

        fn write(&self, text: &str) -> Result<String, String> {
            self.sent.lock().unwrap().push(format!("write {text}"));
            Ok("Notepad".into())
        }

        fn click(&self, number: u32) -> Result<Option<Look>, String> {
            // Control 1 has an action of its own; any other needs the mouse.
            if number != 1 && self.screen.as_ref().is_some_and(|s| !s.allows_input()) {
                return Err(trice_core::needs_screen(
                    "the control has no action of its own.",
                ));
            }
            self.sent.lock().unwrap().push(format!("click {number}"));
            Ok(None)
        }

        fn press(&self, keys: &str) -> Result<Option<Look>, String> {
            self.sent.lock().unwrap().push(format!("press {keys}"));
            Ok(None)
        }

        fn click_at(&self, x: u32, y: u32) -> Result<(), String> {
            self.sent.lock().unwrap().push(format!("click at {x},{y}"));
            Ok(())
        }
    }

    /// An asker that says `yes` and counts its questions.
    fn asker(yes: bool) -> (Ask, Arc<Mutex<Vec<String>>>) {
        let questions = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&questions);
        let ask: Ask = Arc::new(move |consent: &Consent| {
            kept.lock().unwrap().push(consent.question.clone());
            yes
        });
        (ask, questions)
    }

    #[test]
    fn in_view_input_goes_straight_through() {
        let desk = Desk::new(Place::InView, Lasts::Job);
        let (ask, questions) = asker(false);
        let hands = Hands::new(&desk, &ask);
        hands.press("ctrl+n").unwrap();
        hands.click_at(3, 4, "Play").unwrap();
        hands.click(2, "the button “Send”").unwrap();
        assert_eq!(desk.sent(), ["press ctrl+n", "click at 3,4", "click 2"]);
        assert!(questions.lock().unwrap().is_empty());
    }

    #[test]
    fn a_desktop_with_no_screen_works_in_view() {
        let mut desk = Desk::new(Place::Background, Lasts::Job);
        desk.screen = None;
        let (ask, questions) = asker(false);
        Hands::new(&desk, &ask).press("enter").unwrap();
        assert!(questions.lock().unwrap().is_empty());
    }

    #[test]
    fn in_the_background_keys_and_points_wait_for_the_users_yes() {
        let desk = Desk::new(Place::Background, Lasts::Job);
        let (ask, questions) = asker(false);
        let hands = Hands::new(&desk, &ask);
        let said = hands.press("ctrl+n").unwrap_err();
        assert!(hands.click_at(3, 4, "Play").is_err());
        assert!(hands.write("hello").is_err());
        assert!(hands.bring_forward("press enter").is_err());
        // Nothing was sent, and the model hears what to do instead.
        assert!(desk.sent().is_empty());
        assert!(said.contains("did not press ctrl+n"), "{said}");
        assert!(
            said.contains("click the control itself by its number"),
            "{said}"
        );
        assert!(
            said.contains("tell the user which step needs the screen"),
            "{said}"
        );
        assert_eq!(
            questions.lock().unwrap()[0],
            "Take the screen to press ctrl+n?"
        );
    }

    #[test]
    fn a_yes_lends_the_screen_for_the_rest_of_the_job() {
        let desk = Desk::new(Place::Background, Lasts::Job);
        let (ask, questions) = asker(true);
        let hands = Hands::new(&desk, &ask);
        hands.press("ctrl+n").unwrap();
        hands.click_at(3, 4, "Play").unwrap();
        hands.press("enter").unwrap();
        assert_eq!(desk.sent(), ["press ctrl+n", "click at 3,4", "press enter"]);
        assert_eq!(questions.lock().unwrap().len(), 1);
        // A new job, or a switch of place, takes the loan back.
        desk.screen().unwrap().begin(Place::Background);
        assert!(!desk.screen().unwrap().lent());
        hands.press("enter").unwrap();
        assert_eq!(questions.lock().unwrap().len(), 2);
    }

    #[test]
    fn a_routine_is_asked_again_for_every_step() {
        let desk = Desk::new(Place::Background, Lasts::Step);
        let (ask, questions) = asker(true);
        let hands = Hands::new(&desk, &ask);
        hands.press("ctrl+n").unwrap();
        hands.press("enter").unwrap();
        assert_eq!(questions.lock().unwrap().len(), 2);
        assert!(!desk.screen().unwrap().lent());
    }

    #[test]
    fn a_click_that_has_an_action_of_its_own_never_asks() {
        let desk = Desk::new(Place::Background, Lasts::Job);
        let (ask, questions) = asker(false);
        let hands = Hands::new(&desk, &ask);
        hands.click(1, "the button “Send”").unwrap();
        assert_eq!(desk.sent(), ["click 1"]);
        assert!(questions.lock().unwrap().is_empty());
        // One that has none is stopped, and asks once it says so.
        let said = hands.click(2, "the button “Pin”").unwrap_err();
        assert!(said.contains("did not click the button “Pin”"), "{said}");
        assert_eq!(desk.sent(), ["click 1"]);
        assert_eq!(questions.lock().unwrap().len(), 1);
    }

    #[test]
    fn the_same_click_goes_ahead_once_the_screen_is_lent() {
        let desk = Desk::new(Place::Background, Lasts::Job);
        let (ask, _) = asker(true);
        let hands = Hands::new(&desk, &ask);
        hands.click(2, "the button “Pin”").unwrap();
        assert_eq!(desk.sent(), ["click 2"]);
    }
}

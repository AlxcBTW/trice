//! Learns what the user did with inserted text (ADR 0008).
//!
//! When text lands, Trice remembers the field it went into. At the next
//! press in that same field it reads the field once and judges the earlier
//! episode. No other field is ever read. Fields are read on a thread of
//! their own, since asking an app stalls while that app hangs.
//!
//! Text typed into an app can also vanish, as when the app runs as
//! administrator or another part of its window has the keyboard. So the
//! field is read right after inserting too: text that is not in it never
//! arrived, and is no reaction of the user's.

use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use trice_core::{Reaction, judge};
use trice_desktop::Field;

/// Fields waiting for their next press; past this the oldest is dropped.
const WAITING: usize = 16;

/// A note handled later than this is dropped: the field that has the
/// keyboard by then may not be the one the note is about.
const STALE: Duration = Duration::from_millis(500);

/// How long typed text gets to show up in its field, and how often the
/// field is read meanwhile.
const ARRIVING: Duration = Duration::from_millis(500);
const GLANCE: Duration = Duration::from_millis(50);

/// The thread that watches for reactions.
pub struct Reactions {
    notes: mpsc::Sender<Sent>,
}

/// Who hears whether typed text arrived.
type Told = Box<dyn FnOnce(bool) + Send>;

enum Note {
    /// The text of the episode that started at `episode` just landed;
    /// `told`, if anyone, hears whether it showed up.
    Inserted {
        episode: u64,
        text: String,
        told: Option<Told>,
    },
    /// The key went down.
    Pressed,
}

/// A note and when it was sent.
struct Sent(Note, Instant);

impl Reactions {
    /// Starts watching. `found` gets each reaction, with the start of the
    /// episode it belongs to; `missing` gets inserted text that never
    /// showed up in its field.
    pub fn start(
        found: impl Fn(u64, Reaction) + Send + 'static,
        missing: impl Fn(u64, String) + Send + 'static,
    ) -> Self {
        let (notes, inbox) = mpsc::channel();
        thread::Builder::new()
            .name("trice-reactions".into())
            .spawn(move || watch(&inbox, &found, &missing))
            .expect("the reactions thread could not start");
        Self { notes }
    }

    /// Text of the episode that started at `episode` landed in the
    /// focused field.
    pub fn inserted(&self, episode: u64, text: &str) {
        self.note(episode, text, None);
    }

    /// Text a verb typed for the episode that started at `episode` landed
    /// in the focused field; `told` hears whether it showed up there.
    pub fn written(&self, episode: u64, text: &str, told: impl FnOnce(bool) + Send + 'static) {
        self.note(episode, text, Some(Box::new(told)));
    }

    fn note(&self, episode: u64, text: &str, told: Option<Told>) {
        let text = text.to_owned();
        let note = Note::Inserted {
            episode,
            text,
            told,
        };
        let _ = self.notes.send(Sent(note, Instant::now()));
    }

    /// The key went down outside the panel.
    pub fn pressed(&self) {
        let _ = self.notes.send(Sent(Note::Pressed, Instant::now()));
    }
}

fn watch(
    inbox: &mpsc::Receiver<Sent>,
    found: &impl Fn(u64, Reaction),
    missing: &impl Fn(u64, String),
) {
    let mut waiting: Vec<(Field, u64, String)> = Vec::new();
    for Sent(note, at) in inbox {
        let field = (at.elapsed() <= STALE).then(Field::focused).flatten();
        let Some(field) = field else {
            // Nothing can be checked: what was typed may well be there.
            if let Note::Inserted {
                told: Some(told), ..
            } = note
            {
                told(true);
            }
            continue;
        };
        let earlier = waiting.iter().position(|(other, ..)| *other == field);
        match note {
            Note::Pressed => {
                let Some(earlier) = earlier else { continue };
                let (_, episode, inserted) = waiting.remove(earlier);
                if let Some(now) = field.text() {
                    found(episode, judge(&inserted, &now));
                }
            }
            Note::Inserted {
                episode,
                text,
                told,
            } => {
                if let Some(earlier) = earlier {
                    waiting.remove(earlier);
                }
                let arrived = arrived(&field, &text);
                if let Some(told) = told {
                    told(arrived);
                }
                if !arrived {
                    missing(episode, text);
                    continue;
                }
                if waiting.len() == WAITING {
                    waiting.remove(0);
                }
                waiting.push((field, episode, text));
            }
        }
    }
}

/// Whether `inserted` shows up in `field` within a moment. A field
/// whose text cannot be read may have it: nothing says otherwise.
fn arrived(field: &Field, inserted: &str) -> bool {
    let until = Instant::now() + ARRIVING;
    loop {
        let now = field.text();
        if landed(inserted, now.as_deref()) {
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        thread::sleep(GLANCE);
    }
}

/// Whether `inserted` is in a field that reads `now`, as the app may
/// have changed it: corrected, or with other line breaks. Text that
/// cannot be read may hold it.
fn landed(inserted: &str, now: Option<&str>) -> bool {
    now.is_none_or(|now| judge(inserted, now) != Reaction::Undone)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_found_where_it_landed_even_as_the_app_changed_it() {
        let sent = "Please send the weekly report to the whole team.";
        assert!(landed(
            sent,
            Some("Hi all,\r\rPlease send the weekly report to the whole team.\r")
        ));
        assert!(landed(
            sent,
            Some("please send the weekly report to the team")
        ));
        assert!(landed(sent, None));
        assert!(!landed(sent, Some("")));
        assert!(!landed(sent, Some("Notes from Monday: call Anna.")));
    }
}

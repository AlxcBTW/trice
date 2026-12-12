//! Learns what the user did with inserted text (ADR 0008).
//!
//! When text lands, Trice remembers the field it went into. At the next
//! press in that same field it reads the field once and judges the earlier
//! episode. No other field is ever read. Fields are read on a thread of
//! their own, since asking an app stalls while that app hangs.

use std::sync::mpsc;
use std::thread;

use trice_core::{Reaction, judge};
use trice_desktop::Field;

/// Fields waiting for their next press; past this the oldest is dropped.
const WAITING: usize = 16;

/// The thread that watches for reactions.
pub struct Reactions {
    notes: mpsc::Sender<Note>,
}

enum Note {
    /// The text of the episode that started at `episode` just landed.
    Inserted { episode: u64, text: String },
    /// The key went down.
    Pressed,
}

impl Reactions {
    /// Starts watching. `found` gets each reaction, with the start of the
    /// episode it belongs to.
    pub fn start(found: impl Fn(u64, Reaction) + Send + 'static) -> Self {
        let (notes, inbox) = mpsc::channel();
        thread::Builder::new()
            .name("trice-reactions".into())
            .spawn(move || watch(&inbox, &found))
            .expect("the reactions thread could not start");
        Self { notes }
    }

    /// Text of the episode that started at `episode` landed in the
    /// focused field.
    pub fn inserted(&self, episode: u64, text: &str) {
        let text = text.to_owned();
        let _ = self.notes.send(Note::Inserted { episode, text });
    }

    /// The key went down outside the panel.
    pub fn pressed(&self) {
        let _ = self.notes.send(Note::Pressed);
    }
}

fn watch(inbox: &mpsc::Receiver<Note>, found: &impl Fn(u64, Reaction)) {
    let mut waiting: Vec<(Field, u64, String)> = Vec::new();
    for note in inbox {
        let Some(field) = Field::focused() else {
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
            Note::Inserted { episode, text } => {
                if let Some(earlier) = earlier {
                    waiting.remove(earlier);
                }
                if waiting.len() == WAITING {
                    waiting.remove(0);
                }
                waiting.push((field, episode, text));
            }
        }
    }
}

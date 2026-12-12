//! Demonstrations: a job the user did once while Trice watched, kept so
//! Trice can do it again with other values (ADR 0034).
//!
//! The recorder reports what the user did as [`Event`]s, each anchored to
//! the control it happened in. [`Demonstration::from_events`] turns a stream
//! of them into steps and slots, and leaves out everything a password could
//! be in. [`Demonstration::plan`] fills the slots for one row, and
//! [`locate`] finds a step's control in a fresh look and checks what must
//! hold before the step acts. Nothing here touches an app.
//!
//! A saved demonstration is plain JSON (`Demonstration`'s serde form, with
//! `version` 1): a list of steps, each `{do, anchor, said?, expect?}`, and
//! the slots the `type` steps fill. Anything that can read it can run it.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::Look;

/// The most steps a demonstration keeps; a longer one is a different job.
pub const MAX_STEPS: usize = 200;

/// The most characters of one typed value a demonstration keeps.
const MAX_VALUE: usize = 2_000;

/// The format of a saved demonstration.
const VERSION: u32 = 1;

/// Where in an app something happened, as the app's accessibility interface
/// names it. Replay finds the control again by these, never by position.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Anchor {
    /// The app's name, such as "Notepad".
    pub app: String,
    /// The title of the window the control sits in.
    #[serde(default)]
    pub window: String,
    /// What sort of control it is, in the words of a look (`Kind::word`).
    pub control: String,
    /// The control's name; may be empty.
    #[serde(default)]
    pub name: String,
    /// The app's own id for the control; may be empty.
    #[serde(default)]
    pub automation_id: String,
    /// The names of the controls it sits in, outermost first.
    #[serde(default)]
    pub path: Vec<String>,
    /// The app says it is a password field.
    #[serde(default)]
    pub secret: bool,
}

impl Anchor {
    /// Whether what is typed here could be a password: the app says so, or
    /// the control's name or id says so.
    pub fn is_secret(&self) -> bool {
        self.secret || mentions_secret(&self.name) || mentions_secret(&self.automation_id)
    }

    /// The control as a sentence, such as `field “Name”`.
    fn called(&self) -> String {
        match self.name.trim() {
            "" => format!("an unnamed {}", self.control),
            name => format!("{} “{name}”", self.control),
        }
    }
}

/// One thing the recorder saw the user do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The keyboard moved to a control.
    Focused {
        /// Where.
        anchor: Anchor,
    },
    /// A control was used: a button pressed, a link followed.
    Invoked {
        /// Where.
        anchor: Anchor,
    },
    /// A field's text changed to `text`.
    Typed {
        /// Where.
        anchor: Anchor,
        /// What the field holds now.
        text: String,
    },
    /// An entry of a list, a tab or a choice was selected.
    Selected {
        /// Where.
        anchor: Anchor,
    },
    /// A window or dialog opened.
    Opened {
        /// The window, as a control of its own.
        anchor: Anchor,
    },
    /// The user said something while watching.
    Said {
        /// What was said.
        text: String,
    },
}

/// What a step does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Act {
    /// Use the control.
    Click,
    /// Select the entry.
    Choose,
    /// Put the value of slot `slot` into the field.
    Type {
        /// Which slot, counted from 0.
        slot: usize,
    },
    /// The field takes a password. Trice never types or keeps one, so the
    /// run stops here and the user does this step.
    Yours,
}

/// One step of a demonstration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    /// What it does.
    #[serde(flatten)]
    pub act: Act,
    /// Where.
    pub anchor: Anchor,
    /// What the user said just before it, if anything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<String>,
    /// The window that opened because of it, if one did; replay waits for
    /// it before going on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect: Option<String>,
}

/// A value that changes from row to row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slot {
    /// What the field is called.
    pub label: String,
    /// What the user typed in the demonstration.
    pub example: String,
}

/// A job as the user did it once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Demonstration {
    /// The format of this file.
    pub version: u32,
    /// What the user calls it.
    pub name: String,
    /// The app the first step is in.
    pub app: String,
    /// What the user said that no step followed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// The steps, in order.
    pub steps: Vec<Step>,
    /// The values that vary, in the order they are typed.
    pub slots: Vec<Slot>,
    /// How many times Trice has done it since; the first run is shown and
    /// asked before, later ones follow the usual gates.
    #[serde(default)]
    pub runs: u32,
}

/// Why a recording did not become a demonstration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// The user did nothing Trice can repeat.
    Nothing,
    /// More than [`MAX_STEPS`] steps.
    TooLong,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Nothing => f.write_str("Nothing there that Trice could repeat."),
            Self::TooLong => write!(
                f,
                "That is more than {MAX_STEPS} steps; show a shorter job."
            ),
        }
    }
}

/// One step with its value filled in, ready to run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    /// Which step of the demonstration, counted from 0.
    pub step: usize,
    /// What it does.
    pub act: Act,
    /// Where.
    pub anchor: Anchor,
    /// What to type, for a `Type` step.
    pub text: Option<String>,
    /// The window that should open after it.
    pub expect: Option<String>,
}

/// Why a row of values does not fit a demonstration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mismatch {
    /// The demonstration has `wanted` slots and the row has `given` values.
    Values {
        /// How many slots.
        wanted: usize,
        /// How many values.
        given: usize,
    },
    /// A value is empty.
    Empty(String),
}

impl fmt::Display for Mismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Values { wanted, given } => {
                write!(
                    f,
                    "This job takes {wanted} values per row, and one has {given}."
                )
            }
            Self::Empty(label) => write!(f, "The value for {label} is empty."),
        }
    }
}

/// Why a step's control cannot be used now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    /// The window has no such control.
    Gone,
    /// This many controls match equally well, so Trice cannot tell which.
    Several(usize),
    /// The control is there but greyed out.
    Disabled,
    /// The control does not take text.
    NotAField,
}

impl Missing {
    /// What to tell the user about `anchor`.
    pub fn said(self, anchor: &Anchor) -> String {
        let what = anchor.called();
        match self {
            Self::Gone => format!("The window has no {what} now."),
            Self::Several(n) => format!("{n} controls look like {what}; Trice cannot tell which."),
            Self::Disabled => format!("The {what} is greyed out."),
            Self::NotAField => format!("The {what} does not take text now."),
        }
    }
}

impl Demonstration {
    /// Turns what the recorder saw into steps and slots. Focus changes
    /// only place the user and make no step. Repeated typing in one field
    /// is one step with its last text. A field that may hold a password
    /// becomes a step that is the user's own, and what was typed in it is
    /// dropped; so are spoken words that mention one.
    pub fn from_events(name: &str, events: &[Event]) -> Result<Self, Refused> {
        let mut steps: Vec<Step> = Vec::new();
        let mut typed: Vec<String> = Vec::new();
        let mut said: Option<String> = None;
        for event in events {
            match event {
                Event::Said { text } => {
                    let text = text.trim();
                    if !text.is_empty() && !mentions_secret(text) {
                        let joined = match said.take() {
                            Some(before) => format!("{before} {text}"),
                            None => text.to_owned(),
                        };
                        said = Some(joined);
                    }
                }
                Event::Focused { .. } => {}
                Event::Typed { anchor, text } => {
                    let secret = anchor.is_secret();
                    let same = steps.last().is_some_and(|last| last.anchor == *anchor);
                    match (same, steps.last_mut()) {
                        (true, Some(last)) if secret && last.act == Act::Yours => {}
                        (true, Some(last)) if !secret && matches!(last.act, Act::Type { .. }) => {
                            if let Some(example) = typed.last_mut() {
                                *example = cut(text);
                            }
                        }
                        _ if secret => steps.push(step(Act::Yours, anchor, &mut said)),
                        _ if text.trim().is_empty() => {}
                        _ => {
                            typed.push(cut(text));
                            let act = Act::Type {
                                slot: typed.len() - 1,
                            };
                            steps.push(step(act, anchor, &mut said));
                        }
                    }
                }
                Event::Invoked { anchor } | Event::Selected { anchor } => {
                    let act = match event {
                        Event::Invoked { .. } => Act::Click,
                        _ => Act::Choose,
                    };
                    // Choosing an entry is often reported as selected and
                    // then used: one step.
                    let twice = steps.last().is_some_and(|last| {
                        last.anchor == *anchor && matches!(last.act, Act::Click | Act::Choose)
                    });
                    if !twice {
                        steps.push(step(act, anchor, &mut said));
                    }
                }
                Event::Opened { anchor } => {
                    if let Some(last) = steps.last_mut()
                        && last.expect.is_none()
                    {
                        last.expect = Some(match anchor.name.trim() {
                            "" => anchor.window.clone(),
                            title => title.to_owned(),
                        });
                    }
                }
            }
        }
        if steps.is_empty() {
            return Err(Refused::Nothing);
        }
        if steps.len() > MAX_STEPS {
            return Err(Refused::TooLong);
        }
        let slots = steps
            .iter()
            .filter_map(|step| match step.act {
                Act::Type { slot } => Some(Slot {
                    label: match step.anchor.name.trim() {
                        "" => format!("value {}", slot + 1),
                        label => label.to_owned(),
                    },
                    example: typed[slot].clone(),
                }),
                _ => None,
            })
            .collect();
        Ok(Self {
            version: VERSION,
            name: name.trim().to_owned(),
            app: steps[0].anchor.app.clone(),
            notes: said.into_iter().collect(),
            steps,
            slots,
            runs: 0,
        })
    }

    /// The steps for one row of values, one per slot in order.
    pub fn plan(&self, row: &[String]) -> Result<Vec<Planned>, Mismatch> {
        if row.len() != self.slots.len() {
            return Err(Mismatch::Values {
                wanted: self.slots.len(),
                given: row.len(),
            });
        }
        if let Some(i) = row.iter().position(|value| value.trim().is_empty()) {
            return Err(Mismatch::Empty(self.slots[i].label.clone()));
        }
        Ok(self
            .steps
            .iter()
            .enumerate()
            .map(|(i, step)| Planned {
                step: i,
                act: step.act,
                anchor: step.anchor.clone(),
                text: match step.act {
                    Act::Type { slot } => Some(row[slot].trim().to_owned()),
                    _ => None,
                },
                expect: step.expect.clone(),
            })
            .collect())
    }

    /// The steps in plain words, for the user to read before the first run.
    pub fn describe(&self) -> Vec<String> {
        self.steps
            .iter()
            .map(|step| match step.act {
                Act::Click => format!("Use the {}", step.anchor.called()),
                Act::Choose => format!("Choose the {}", step.anchor.called()),
                Act::Type { slot } => format!(
                    "Type the {} into the {}",
                    self.slots.get(slot).map_or("value", |s| s.label.as_str()),
                    step.anchor.called()
                ),
                Act::Yours => format!(
                    "Stop at the {}: it may take a password, so that step is yours",
                    step.anchor.called()
                ),
            })
            .collect()
    }
}

/// The rows of values in a request: rows end at a line break or a
/// semicolon, values at a comma. Empty rows are dropped.
pub fn rows(text: &str) -> Vec<Vec<String>> {
    text.split(['\n', ';'])
        .map(|row| {
            row.split(',')
                .map(|value| value.trim().to_owned())
                .collect::<Vec<_>>()
        })
        .filter(|row| row.iter().any(|value| !value.is_empty()))
        .collect()
}

/// The number, counting from 1, of the control in `look` that `step` means,
/// if it can be used now: the window has exactly one control of that sort
/// and name, it is enabled, and a field takes text.
pub fn locate(look: &Look, step: &Planned) -> Result<u32, Missing> {
    let want = step.anchor.name.trim().to_lowercase();
    let found: Vec<usize> = look
        .controls
        .iter()
        .enumerate()
        .filter(|(_, c)| {
            c.kind.word() == step.anchor.control && c.name.trim().to_lowercase() == want
        })
        .map(|(i, _)| i)
        .collect();
    let i = match found.as_slice() {
        [] => return Err(Missing::Gone),
        [i] => *i,
        many => return Err(Missing::Several(many.len())),
    };
    let control = &look.controls[i];
    if !control.state.enabled {
        return Err(Missing::Disabled);
    }
    if matches!(step.act, Act::Type { .. }) && !control.state.editable {
        return Err(Missing::NotAField);
    }
    Ok(i as u32 + 1)
}

fn step(act: Act, anchor: &Anchor, said: &mut Option<String>) -> Step {
    Step {
        act,
        anchor: anchor.clone(),
        said: said.take(),
        expect: None,
    }
}

fn cut(text: &str) -> String {
    text.chars().take(MAX_VALUE).collect()
}

/// Words that mark a password or another secret, in the languages most
/// people use. Short ones count only as whole words.
fn mentions_secret(text: &str) -> bool {
    const PHRASES: [&str; 12] = [
        "password",
        "passwort",
        "kennwort",
        "passcode",
        "passphrase",
        "contrase",
        "mot de passe",
        "secret",
        "token",
        "api key",
        "security code",
        "card number",
    ];
    const WORDS: [&str; 6] = ["pin", "cvv", "cvc", "otp", "pwd", "2fa"];
    let lower = text.to_lowercase();
    PHRASES.iter().any(|p| lower.contains(p))
        || lower
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| WORDS.contains(&word))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Control, Kind, State};

    fn at(control: &str, name: &str) -> Anchor {
        Anchor {
            app: "Orders".into(),
            window: "New customer".into(),
            control: control.into(),
            name: name.into(),
            ..Anchor::default()
        }
    }

    fn typed(name: &str, text: &str) -> Event {
        Event::Typed {
            anchor: at("field", name),
            text: text.into(),
        }
    }

    fn demo() -> Demonstration {
        let events = [
            Event::Said {
                text: "I add the customer".into(),
            },
            Event::Focused {
                anchor: at("field", "Name"),
            },
            typed("Name", "A"),
            typed("Name", "Anna"),
            typed("Name", "Anna Berg"),
            typed("City", "Leipzig"),
            Event::Selected {
                anchor: at("item", "Germany"),
            },
            Event::Invoked {
                anchor: at("item", "Germany"),
            },
            Event::Invoked {
                anchor: at("button", "Add"),
            },
            Event::Opened {
                anchor: at("window", "Saved"),
            },
        ];
        Demonstration::from_events("add customer", &events).unwrap()
    }

    #[test]
    fn events_become_steps_and_slots() {
        let d = demo();
        let acts: Vec<Act> = d.steps.iter().map(|s| s.act).collect();
        assert_eq!(
            acts,
            [
                Act::Type { slot: 0 },
                Act::Type { slot: 1 },
                Act::Choose,
                Act::Click
            ]
        );
        assert_eq!(d.slots[0].example, "Anna Berg");
        assert_eq!(d.slots[0].label, "Name");
        assert_eq!(d.slots[1].example, "Leipzig");
        assert_eq!(d.steps[0].said.as_deref(), Some("I add the customer"));
        assert_eq!(d.steps[3].expect.as_deref(), Some("Saved"));
        assert_eq!(d.app, "Orders");
    }

    #[test]
    fn a_password_is_never_kept() {
        let mut secret = at("field", "Enter value");
        secret.secret = true;
        let events = [
            typed("Name", "Anna"),
            Event::Typed {
                anchor: secret,
                text: "hunter2".into(),
            },
            typed("Password", "hunter3"),
            typed("Login PIN", "1234"),
            Event::Said {
                text: "my password is hunter2".into(),
            },
        ];
        let d = Demonstration::from_events("x", &events).unwrap();
        let json = serde_json::to_string(&d).unwrap();
        for leaked in ["hunter", "1234"] {
            assert!(!json.contains(leaked), "{leaked} leaked: {json}");
        }
        assert_eq!(d.slots.len(), 1);
        assert_eq!(d.steps.iter().filter(|s| s.act == Act::Yours).count(), 3);
        assert!(d.notes.is_empty());
    }

    #[test]
    fn nothing_to_repeat_is_refused() {
        let events = [Event::Focused {
            anchor: at("field", "Name"),
        }];
        assert_eq!(
            Demonstration::from_events("x", &events),
            Err(Refused::Nothing)
        );
        assert_eq!(Demonstration::from_events("x", &[]), Err(Refused::Nothing));
    }

    #[test]
    fn a_job_survives_saving() {
        let d = demo();
        let json = serde_json::to_string_pretty(&d).unwrap();
        assert!(json.contains("\"do\": \"type\""));
        assert_eq!(serde_json::from_str::<Demonstration>(&json).unwrap(), d);
    }

    #[test]
    fn a_row_fills_the_slots() {
        let d = demo();
        let row = vec!["Ben Roth".to_owned(), "Bonn".to_owned()];
        let plan = d.plan(&row).unwrap();
        assert_eq!(plan[0].text.as_deref(), Some("Ben Roth"));
        assert_eq!(plan[1].text.as_deref(), Some("Bonn"));
        assert_eq!(plan[3].text, None);
        assert_eq!(
            d.plan(&row[..1]),
            Err(Mismatch::Values {
                wanted: 2,
                given: 1
            })
        );
        assert_eq!(
            d.plan(&["Ben".to_owned(), " ".to_owned()]),
            Err(Mismatch::Empty("City".into()))
        );
    }

    #[test]
    fn rows_are_read_from_a_request() {
        assert_eq!(
            rows("Ben Roth, Bonn; Eva Lutz, Köln\n\nTom, Ulm"),
            [
                vec!["Ben Roth", "Bonn"],
                vec!["Eva Lutz", "Köln"],
                vec!["Tom", "Ulm"]
            ]
        );
    }

    fn control(kind: Kind, name: &str, enabled: bool, editable: bool) -> Control {
        Control {
            depth: 0,
            kind,
            role: String::new(),
            name: name.into(),
            value: None,
            state: State {
                enabled,
                editable,
                ..State::default()
            },
        }
    }

    fn look(controls: Vec<Control>) -> Look {
        Look {
            app: "Orders".into(),
            title: "New customer".into(),
            controls,
            more: 0,
        }
    }

    #[test]
    fn a_step_finds_its_control_or_says_why_not() {
        let d = demo();
        let plan = d.plan(&["A".into(), "B".into()]).unwrap();
        let ok = look(vec![
            control(Kind::Field, "name", true, true),
            control(Kind::Button, "Add", true, false),
        ]);
        assert_eq!(locate(&ok, &plan[0]), Ok(1));
        assert_eq!(locate(&ok, &plan[3]), Ok(2));
        assert_eq!(locate(&ok, &plan[1]), Err(Missing::Gone));
        let grey = look(vec![control(Kind::Button, "Add", false, false)]);
        assert_eq!(locate(&grey, &plan[3]), Err(Missing::Disabled));
        let twice = look(vec![
            control(Kind::Button, "Add", true, false),
            control(Kind::Button, "Add", true, false),
        ]);
        assert_eq!(locate(&twice, &plan[3]), Err(Missing::Several(2)));
        let fixed = look(vec![control(Kind::Field, "Name", true, false)]);
        assert_eq!(locate(&fixed, &plan[0]), Err(Missing::NotAField));
    }

    #[test]
    fn the_steps_read_in_plain_words() {
        let words = demo().describe();
        assert_eq!(words[0], "Type the Name into the field “Name”");
        assert_eq!(words[3], "Use the button “Add”");
    }
}

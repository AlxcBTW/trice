//! Several steps in one app at once: each is checked against the live window
//! right before it runs, the batch stops at the first that fails, and one
//! report says how far it got (ADR 0032).

use trice_core::{Kind, Look, Operation};

use super::{ACT, KEYS, Permission, Planned, Run, Step, WRITE, cut, takes_no_text, told};

/// The most steps one batch holds.
const STEPS: usize = 12;

/// A step checked against the latest look, ready to run.
enum Ready {
    Click(u32),
    Type(u32, String),
    Press(String),
}

impl Run {
    /// Does `steps` in order against the latest look, whose numbers every
    /// step goes by, since no step reads the window again before the last.
    /// The desktop walks to each control as it comes to it, so a step whose
    /// control is gone or has another name fails there, doing nothing.
    pub(super) fn do_steps(&mut self, steps: Vec<Planned>) -> Result<String, String> {
        if steps.is_empty() || steps.len() > STEPS {
            return Err(format!("Give between 1 and {STEPS} steps."));
        }
        let uses = |wanted: fn(&Planned) -> bool| steps.iter().any(wanted);
        if uses(|step| matches!(step, Planned::Click(_))) {
            self.may(Permission::Click)?;
        }
        if uses(|step| matches!(step, Planned::TypeInto(_))) {
            self.may(Permission::Type)?;
        }
        if uses(|step| matches!(step, Planned::Press(_))) {
            self.may(Permission::Keys)?;
        }
        // The window every step goes by: the latest look, or for keys alone
        // the one in front.
        // A batch of keys alone has no look yet: its first step brings the
        // window forward and reads it, under that step's one yes.
        let mut first = match steps.iter().any(|step| !matches!(step, Planned::Press(_))) {
            true => Some(
                self.desktop
                    .latest()
                    .ok_or("Look at the app first: steps go by the numbers of the latest look.")?,
            ),
            false => None,
        };
        // Everything that can be known before the first step is checked
        // before it, so a batch that cannot work does nothing.
        let mut ready = Vec::with_capacity(steps.len());
        for (i, step) in steps.into_iter().enumerate() {
            let step = self
                .ready(step)
                .map_err(|why| format!("Step {} is wrong, so Trice did nothing: {why}", i + 1))?;
            ready.push(step);
        }
        let total = ready.len();
        let mut done: Vec<String> = Vec::with_capacity(total);
        for (i, step) in ready.iter().enumerate() {
            match self.one(step, &mut first) {
                Ok(said) => done.push(said),
                Err(why) => {
                    let after = match (done.is_empty(), &first) {
                        (false, Some(first)) => {
                            Some(told(first, self.desktop.settle().unwrap_or(None)))
                        }
                        _ => None,
                    };
                    return Err(stopped(i, total, why, &done, after));
                }
            }
        }
        let first = first.ok_or("Trice did nothing.")?;
        let after = told(&first, self.desktop.settle().unwrap_or(None));
        Ok(format!(
            "Did {total} {} in {}:\n{}{after}",
            if total == 1 { "step" } else { "steps" },
            first.app,
            numbered(&done)
        ))
    }

    /// Checks `step` against the latest look: the control is there, takes
    /// what the step gives it, and the words are no longer than allowed.
    fn ready(&self, step: Planned) -> Result<Ready, String> {
        match step {
            Planned::Click(control) => {
                self.seen(control)?;
                Ok(Ready::Click(control))
            }
            Planned::TypeInto(typing) => {
                if typing.text.chars().count() > WRITE {
                    return Err(format!("Trice types at most {WRITE} characters at once."));
                }
                let (look, field) = self.seen(typing.control)?;
                if field.state.secret {
                    return Err("Trice does not type passwords; the user types them.".into());
                }
                if !(field.state.editable || matches!(field.kind, Kind::Field | Kind::Document)) {
                    return Err(takes_no_text(&look, typing.control, &field));
                }
                Ok(Ready::Type(typing.control, typing.text))
            }
            Planned::Press(keys) => {
                let keys = keys.trim().to_lowercase();
                if keys.is_empty() || keys.chars().count() > KEYS {
                    return Err("Name one key or shortcut, such as enter or ctrl+n.".into());
                }
                Ok(Ready::Press(keys))
            }
        }
    }

    /// Runs one step, asking the user first where it may reach beyond them,
    /// and says what it did.
    fn one(&self, step: &Ready, first: &mut Option<Look>) -> Result<String, String> {
        match step {
            Ready::Click(control) => {
                let (look, target) = self.seen(*control)?;
                let called = target.called();
                let reach = trice_core::reach(Operation::Click(&target));
                let act = match target.name.trim() {
                    "" => "Click it".to_owned(),
                    name => format!("Click {}", cut(name, ACT)),
                };
                self.consent(reach, &look.app, &format!("click {called}"), &act)?;
                self.hands()
                    .step(Step::Click(*control), &format!("click {called}"))?;
                Ok(format!("Clicked {called}.{}", self.remarked()))
            }
            Ready::Type(control, text) => {
                let (_, field) = self.seen(*control)?;
                self.hands().step(
                    Step::Type(*control, text),
                    &format!("type into {}", field.called()),
                )?;
                Ok(format!("Typed into {}.{}", field.called(), self.remarked()))
            }
            Ready::Press(keys) => {
                // Where the keyboard is now, which earlier steps may have moved.
                // Bringing forward and pressing take one yes to the screen.
                let now = self.hands().in_front(&format!("press {keys}"), |now| {
                    let focused = now.focused();
                    let reach = trice_core::reach(Operation::Press { keys, focused });
                    let doing = match focused {
                        Some(control) => format!("press {keys} on {}", control.called()),
                        None => format!("press {keys}"),
                    };
                    self.consent(reach, &now.app, &doing, &format!("Press {keys}"))?;
                    self.hands()
                        .step(Step::Press(keys), &format!("press {keys}"))?;
                    Ok(now)
                })?;
                first.get_or_insert(now);
                Ok(format!("Pressed {keys}."))
            }
        }
    }
}

/// The steps done, one to a line.
fn numbered(done: &[String]) -> String {
    done.iter()
        .enumerate()
        .map(|(i, said)| format!("{}. {said}\n", i + 1))
        .collect()
}

/// What Trice says of a batch that stopped at step `at` (counted from 0)
/// of `total`, with what the steps before it changed, if any ran.
fn stopped(at: usize, total: usize, why: String, done: &[String], after: Option<String>) -> String {
    let mut text = format!("Step {} of {total} did not run: {why}", at + 1);
    match after {
        None => text.push_str("\nNothing was done."),
        Some(after) => {
            text.push_str(&format!(
                "\nDone before it:\n{}The steps after it did not run.{after}",
                numbered(done)
            ));
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_batch_that_stopped_says_how_far_it_got() {
        let done = vec!["Typed into field “To”.".to_owned()];
        let text = stopped(
            1,
            3,
            "The button “Send” is now “Sending…”.".into(),
            &done,
            Some("\nNothing changed.".into()),
        );
        assert_eq!(
            text,
            "Step 2 of 3 did not run: The button “Send” is now “Sending…”.\n\
             Done before it:\n1. Typed into field “To”.\n\
             The steps after it did not run.\nNothing changed."
        );
        assert_eq!(
            stopped(0, 2, "no".into(), &[], None),
            "Step 1 of 2 did not run: no\nNothing was done."
        );
    }
}

//! What a job did, and how much of it can be put back (ADR 0033).
//!
//! A job is every action of one request. Each step that changed something
//! the host recorded, or something it cannot record, is kept in order;
//! undo walks them newest first and names what stays.

use trice_core::ActionClass;

use super::{Change, Consent, Contract, Verbs, cut};

/// What a job's runs did, as the host functions recorded it, so it can be
/// put back (ADR 0015, 0033). Opening something is not a step: the user
/// closes what was opened.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Undo {
    /// The steps, in the order they ran.
    steps: Vec<Step>,
}

/// One run of a verb that changed something.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Step {
    /// What the run reported, as the user saw it.
    said: String,
    /// How far the verb's effect reaches.
    class: ActionClass,
    /// What the host recorded, empty where it could not.
    changes: Vec<Change>,
}

/// How many reasons a question names before it counts the rest.
const NAMED: usize = 3;

impl Undo {
    /// The step a run of `contract` that `said` and `changed` makes, if it
    /// is one: it changed something recorded, or went through that could
    /// not be taken back or was not recorded.
    pub(crate) fn of(
        contract: Option<&Contract>,
        said: &Result<String, String>,
        changes: Vec<Change>,
    ) -> Self {
        let class = contract.map_or(ActionClass::Reversible, |c| c.class);
        let stays = said.is_ok()
            && contract.is_some_and(|c| {
                c.acts() && (c.class > ActionClass::Reversible || c.leaves_unrecorded())
            });
        if changes.is_empty() && !stays {
            return Self::default();
        }
        Self {
            steps: vec![Step {
                said: said.clone().unwrap_or_else(|why| why),
                class,
                changes,
            }],
        }
    }

    /// Whether nothing was recorded that can be put back.
    pub fn is_empty(&self) -> bool {
        self.steps.iter().all(|step| step.changes.is_empty())
    }

    /// What the runs it puts back reported, as the user saw it.
    pub fn said(&self) -> String {
        let said = self.steps.iter().filter(|s| !s.changes.is_empty());
        said.map(|step| step.said.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Adds what a later run did.
    pub fn then(&mut self, later: Undo) {
        self.steps.extend(later.steps);
    }
}

impl Step {
    /// Why this step cannot be put back whatever the desktop looks like.
    fn stays(&self) -> Option<String> {
        let said = cut(&self.said, 90);
        let said = said.trim_end_matches('.');
        match (self.changes.is_empty(), self.class) {
            (_, ActionClass::Irreversible) => Some(format!("{said}. It cannot come back.")),
            (_, ActionClass::Shared) => Some(format!("{said}. Others have it, so it stays.")),
            (true, _) => Some(format!("{said}. Trice kept nothing to put it back.")),
            _ => None,
        }
    }
}

/// How much of a job undo would put back, and what would stay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// How many steps would be put back.
    back: usize,
    /// Why each step that would stay stays, newest first.
    stays: Vec<String>,
}

impl Plan {
    /// Whether undo can run without asking: nothing stays, or nothing at
    /// all comes back and undo has only to say why.
    pub fn is_clear(&self) -> bool {
        self.stays.is_empty() || self.back == 0
    }

    /// The question for the user, in Trice's words, when something stays.
    pub fn consent(&self) -> Consent {
        let all = self.back + self.stays.len();
        let mut said: Vec<&str> = Vec::new();
        for why in &self.stays {
            if !said.contains(&why.as_str()) {
                said.push(why);
            }
        }
        let more = said.len().saturating_sub(NAMED);
        let mut consequence = said[..said.len() - more].join(" ");
        if more > 0 {
            consequence.push_str(&format!(" {more} more stay."));
        }
        consequence.push_str(&match self.back {
            1 => " The other step comes back.".to_owned(),
            n => format!(" The other {n} steps come back."),
        });
        Consent {
            question: format!("Put back {} of {all} steps?", self.back),
            consequence,
            act: match self.back {
                1 => "Put back 1 step".to_owned(),
                n => format!("Put back {n} steps"),
            },
            class: ActionClass::Reversible,
            exact: None,
            outside: false,
            changeable: None,
            changed: Default::default(),
        }
    }
}

impl Verbs {
    /// What undoing `undo` would put back, looking at the desktop but
    /// changing nothing.
    pub fn plan(&self, undo: &Undo) -> Plan {
        // What each thing was found to be, so a later change that holds
        // vouches for the earlier ones it will be put back over.
        let mut found: Vec<(String, Result<(), String>)> = Vec::new();
        let (mut back, mut stays) = (0, Vec::new());
        for step in undo.steps.iter().rev() {
            if let Some(why) = step.stays() {
                stays.push(why);
                continue;
            }
            let mut broken = None;
            for change in step.changes.iter().rev() {
                let held = match change.thing() {
                    Some(thing) => match found.iter().find(|(known, _)| *known == thing) {
                        Some((_, held)) => held.clone(),
                        None => {
                            let held = change.holds(&*self.desktop);
                            found.push((thing, held.clone()));
                            held
                        }
                    },
                    None => change.holds(&*self.desktop),
                };
                if let Err(why) = held {
                    broken = Some(why);
                    break;
                }
            }
            match broken {
                Some(why) => stays.push(why),
                None => back += 1,
            }
        }
        Plan { back, stays }
    }

    /// Puts back what `undo` recorded, newest step first, each change only
    /// while the desktop is still as the run left it. A step that cannot be
    /// put back is skipped and named, and the walk goes on. Says how many
    /// steps came back; it is an error only if none did.
    pub fn undo(&self, undo: &Undo) -> Result<String, String> {
        let (mut back, mut said, mut stays) = (0, Vec::new(), Vec::new());
        for step in undo.steps.iter().rev() {
            if let Some(why) = step.stays() {
                stays.push(why);
                continue;
            }
            let mut whole = true;
            for change in step.changes.iter().rev() {
                match change.put_back(&*self.desktop) {
                    Ok(done) => said.push(done),
                    Err(why) => {
                        stays.push(why);
                        whole = false;
                        break;
                    }
                }
            }
            back += usize::from(whole);
        }
        let all = undo.steps.len();
        let words = match (back == all, all) {
            (true, 1) => said.join(" "),
            (true, _) => format!("Put back all {all} steps."),
            (false, 1) => format!("{} {}", said.join(" "), stays.join(" ")),
            (false, _) => format!("Put back {back} of {all} steps. {}", stays.join(" ")),
        };
        match said.is_empty() {
            true => Err(stays.join(" ")),
            false => Ok(words.trim().to_owned()),
        }
    }
}

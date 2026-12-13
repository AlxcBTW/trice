//! The plan: what a run would do that needs the user's yes, shown once at
//! its end and run on one yes (ADR 0029).
//!
//! Each host function already works out its question for consent from the
//! live system before it acts, and acts only on a yes. That question is the
//! preview. While a plan collects, an effect that needs a yes under the
//! user's autonomy is previewed and recorded instead of asked, the verb
//! reports that it waits, and nothing happens. On a yes the steps run in
//! order, each asked again in the host function; a step whose question is
//! not the one the user saw asks on its own.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use trice_core::{Action, Autonomy};
use trice_verbs::{Ask, Consent, Ran, Undo, Verbs};

use crate::answer::Reply;
use crate::watch::noted;

/// How a step that waits for the plan reports to the model.
const WAITS: &str = "Waiting for the user's approval of the plan; nothing has happened yet.";

/// Whether `action` is a step that waits for the plan rather than one
/// that ran or failed.
pub fn waits_for_plan(action: &Action) -> bool {
    action.report.starts_with(WAITS)
}

/// What a step the user declined, or that never ran, reports.
const DECLINED: &str = "The user declined the plan, so nothing ran.";

/// One verb call whose effects wait for the user's yes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub verb: String,
    pub input: String,
    /// What each of its effects asks, as previewed, in the order it asks.
    pub consents: Vec<Consent>,
    /// Where a value in it came from, when one came from outside (ADR 0030).
    pub note: Option<String>,
    /// What the user changed before saying yes: the number of the
    /// question among the step's, and the new text.
    pub changes: Vec<(usize, String)>,
}

/// The user's answer to a question for consent or to a plan, with what they
/// changed before giving it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Approval {
    pub given: bool,
    pub changes: Vec<Change>,
}

impl Approval {
    /// Whether the user said yes to `consent`, a question asked alone. A
    /// change they made goes back to the verb that waits for it.
    pub fn answers(&self, consent: &Consent) -> bool {
        if self.given
            && let (Some(change), Some(changeable)) = (self.changes.first(), &consent.changeable)
            && differs(changeable, &change.text)
        {
            consent.changed.set(change.text.clone());
        }
        self.given
    }
}

/// Whether `text` is not what the model wrote.
fn differs(changeable: &trice_verbs::Changeable, text: &str) -> bool {
    text.trim() != changeable.text.trim()
}

/// A change the user made to one question of the plan before saying yes:
/// `at` counts the questions of all steps in order, as `consents` lists them.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct Change {
    pub at: usize,
    pub text: String,
}

/// The steps a run collected, shared with the asks of its verb calls.
#[derive(Clone)]
pub struct Plan {
    autonomy: Autonomy,
    /// Verbs that ask at their effect even so: what they do shows in the
    /// window only once they have run, and the steps after them need it.
    at_once: &'static [&'static str],
    steps: Arc<Mutex<Vec<Step>>>,
}

/// One verb call's part in the plan.
pub struct Attempt {
    ask: Ask,
    at: Arc<Mutex<Option<usize>>>,
    steps: Arc<Mutex<Vec<Step>>>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl Plan {
    /// An empty plan for a run under `autonomy`.
    pub fn new(autonomy: Autonomy) -> Self {
        Self {
            autonomy,
            at_once: &[],
            steps: Arc::default(),
        }
    }

    /// An empty plan for a request on the command line, which works in apps
    /// step by step: what clicks and keys do is seen in the window before the
    /// next step, so they ask where they act, as in ADR 0029's weakest case.
    pub fn for_apps(autonomy: Autonomy) -> Self {
        Self {
            at_once: &["click", "click-at", "drag", "press-keys", "do-steps"],
            ..Self::new(autonomy)
        }
    }

    /// Whether any step waits for the user.
    pub fn waits(&self) -> bool {
        !locked(&self.steps).is_empty()
    }

    /// What the user is asked to approve, in order.
    pub fn consents(&self) -> Vec<Consent> {
        let steps = locked(&self.steps);
        steps.iter().flat_map(|s| s.consents.clone()).collect()
    }

    /// Takes part for the call of `verb` with `input`: its `ask` records an
    /// effect that needs a yes and says no, and passes on any other. Each
    /// question says `note`, where a value in `input` came from, if any.
    pub fn attempt(&self, verb: &str, input: &str, ask: &Ask, note: Option<&str>) -> Attempt {
        let at: Arc<Mutex<Option<usize>>> = Arc::default();
        if self.at_once.contains(&verb) {
            let (passed, note) = (Arc::clone(ask), note.map(str::to_owned));
            return Attempt {
                ask: Arc::new(move |consent: &Consent| passed(&noted(consent, note.as_deref()))),
                at,
                steps: Arc::clone(&self.steps),
            };
        }
        let (steps, mine, autonomy, passed) = (
            Arc::clone(&self.steps),
            Arc::clone(&at),
            self.autonomy,
            Arc::clone(ask),
        );
        let (verb, input, note) = (verb.to_owned(), input.to_owned(), note.map(str::to_owned));
        let asked = AtomicUsize::new(0);
        let ask: Ask = Arc::new(move |consent: &Consent| {
            let consent = &noted(consent, note.as_deref());
            if !consent.asks(autonomy) {
                return passed(consent);
            }
            let nth = asked.fetch_add(1, Ordering::Relaxed);
            let (mut steps, mut at) = (locked(&steps), locked(&mine));
            // The same call again, with the same preview, is the same step.
            let same = |s: &Step| {
                s.verb == verb && s.input == input && s.consents.first() == Some(consent)
            };
            let index = *at.get_or_insert_with(|| {
                steps.iter().position(same).unwrap_or_else(|| {
                    steps.push(Step {
                        verb: verb.clone(),
                        input: input.clone(),
                        consents: Vec::new(),
                        note: note.clone(),
                        changes: Vec::new(),
                    });
                    steps.len() - 1
                })
            });
            if steps[index].consents.len() <= nth {
                steps[index].consents.push(consent.clone());
            }
            false
        });
        Attempt {
            ask,
            at,
            steps: Arc::clone(&self.steps),
        }
    }

    /// Takes in what the user changed before saying yes. A change to a
    /// question that has no value to change is ignored.
    pub fn change(&self, changes: &[Change]) {
        let mut steps = locked(&self.steps);
        for change in changes {
            let mut before = 0;
            for step in steps.iter_mut() {
                let n = step.consents.len();
                if change.at < before + n {
                    let nth = change.at - before;
                    let changeable = step.consents[nth].changeable.as_ref();
                    if changeable.is_some_and(|changeable| differs(changeable, &change.text)) {
                        step.changes.retain(|(at, _)| *at != nth);
                        step.changes.push((nth, change.text.clone()));
                    }
                    break;
                }
                before += n;
            }
        }
    }

    /// Settles the plan after the run: on a yes runs the steps in order,
    /// each as the user saw it; on a no, runs nothing. The actions that
    /// waited get what came of them, and the words end with what happened.
    pub fn resolve(&self, reply: &mut Reply, verbs: &Verbs, approved: bool, ask: &Ask) {
        let steps = locked(&self.steps).clone();
        let outcomes = match approved {
            true => {
                let (outcomes, undo) = run_steps(&steps, ask, |step, ask| {
                    verbs.run_asking(&step.verb, &step.input, ask)
                });
                reply.undo.then(undo);
                outcomes
            }
            false => steps
                .iter()
                .map(|step| outcome(step, DECLINED, false))
                .collect(),
        };
        for (step, outcome) in steps.iter().zip(&outcomes) {
            let waiting = reply.actions.iter_mut().find(|a| {
                a.verb == step.verb && a.input == step.input && a.report.starts_with(WAITS)
            });
            if let Some(action) = waiting {
                action.report.clone_from(&outcome.report);
                action.done = outcome.done;
                // What ran is what the log holds, marked as the user's.
                action.input.clone_from(&outcome.input);
                action.changed = outcome.changed;
            }
            reply.run.finished(outcome);
        }
        // A call the model made twice was planned once.
        for action in reply
            .actions
            .iter_mut()
            .filter(|a| a.report.starts_with(WAITS))
        {
            action.report = "The same step, planned once.".into();
        }
        if reply.text.is_ok() {
            reply.text = Ok(match approved {
                true => (outcomes.iter().map(|o| o.report.as_str()))
                    .collect::<Vec<_>>()
                    .join("\n"),
                false => "Nothing ran: you declined the plan.".into(),
            });
        }
    }
}

impl Attempt {
    /// The ask to give the verb.
    pub fn ask(&self) -> Ask {
        Arc::clone(&self.ask)
    }

    /// What the verb reports to the model when its effect waits for the
    /// plan, in Trice's own words with the predicted result.
    pub fn waiting(&self) -> Option<String> {
        let at = (*locked(&self.at))?;
        let steps = locked(&self.steps);
        let predicted: Vec<String> = (steps[at].consents.iter())
            .map(|c| format!("{} {}", c.question, c.consequence))
            .collect();
        Some(format!(
            "{WAITS} If the user approves, this will happen: {}",
            predicted.join(" ")
        ))
    }
}

/// The words on the button that approves `consents`: the act itself for
/// one, a count for several.
pub fn button(consents: &[Consent]) -> String {
    match consents {
        [only] => only.act.clone(),
        _ => format!("Run {} steps", consents.len()),
    }
}

/// `input`, JSON, with each `(field, text)` of `changed` in place of what
/// the model wrote.
pub(crate) fn changed_input(input: &str, changed: &[(String, String)]) -> String {
    let Ok(mut json) = serde_json::from_str::<serde_json::Value>(input) else {
        return input.to_owned();
    };
    for (field, text) in changed {
        json[field.as_str()] = serde_json::Value::String(text.clone());
    }
    json.to_string()
}

fn outcome(step: &Step, report: &str, done: bool) -> Action {
    Action {
        verb: step.verb.clone(),
        input: step.input.clone(),
        report: report.into(),
        done,
        changed: false,
    }
}

/// Runs `steps` in order with `run`, which gets the ask for each: it says
/// yes to what the user saw and passes anything else on to `ask`. The
/// first step that does not complete ends the run.
fn run_steps(
    steps: &[Step],
    ask: &Ask,
    mut run: impl FnMut(&Step, Ask) -> Ran,
) -> (Vec<Action>, Undo) {
    let mut outcomes = Vec::with_capacity(steps.len());
    let mut undo = Undo::default();
    for (n, step) in steps.iter().enumerate() {
        let (approved, passed) = (step.consents.clone(), Arc::clone(ask));
        let note = step.note.clone();
        let changes = step.changes.clone();
        let changed: Arc<Mutex<Vec<(String, String)>>> = Arc::default();
        let applied = Arc::clone(&changed);
        let asked = AtomicUsize::new(0);
        // The step runs with the same note it was approved with. What the
        // user changed goes to the verb with the yes; a question that is
        // no longer the one they saw asks on its own, unchanged.
        let bound: Ask = Arc::new(move |consent: &Consent| {
            let seen = &noted(consent, note.as_deref());
            let nth = asked.fetch_add(1, Ordering::Relaxed);
            if approved.get(nth) != Some(seen) {
                return passed(seen);
            }
            let change = changes.iter().find(|(at, _)| *at == nth);
            if let (Some((_, text)), Some(changeable)) = (change, &consent.changeable) {
                consent.changed.set(text.clone());
                locked(&applied).push((changeable.field.clone(), text.clone()));
            }
            true
        });
        let ran = run(step, bound);
        undo.then(ran.undo);
        let (report, done) = match ran.said {
            Ok(report) => (report, true),
            Err(why) => (why, false),
        };
        let mut result = outcome(step, &report, done);
        let changed = locked(&changed).clone();
        if !changed.is_empty() {
            result.input = changed_input(&step.input, &changed);
            result.changed = true;
        }
        outcomes.push(result);
        if !done {
            let stopped = format!("Not run: the plan stopped at step {}.", n + 1);
            outcomes.extend(steps[n + 1..].iter().map(|s| outcome(s, &stopped, false)));
            break;
        }
    }
    (outcomes, undo)
}

#[cfg(test)]
mod tests {
    use super::*;
    use trice_core::ActionClass;

    fn consent(question: &str, class: ActionClass) -> Consent {
        Consent {
            question: question.into(),
            consequence: "23 items (1.2 GB) will be deleted for good.".into(),
            act: "Empty Recycle Bin".into(),
            class,
            exact: None,
            outside: false,
            changeable: None,
            changed: Default::default(),
        }
    }

    fn nobody() -> Ask {
        Arc::new(|_| panic!("nobody is asked"))
    }

    fn said(report: &str) -> Ran {
        Ran {
            said: Ok(report.into()),
            undo: Undo::default(),
            pictures: Vec::new(),
        }
    }

    #[test]
    fn what_needs_a_yes_is_previewed_and_recorded_not_asked() {
        let plan = Plan::new(Autonomy::AskFirst);
        let attempt = plan.attempt("empty-trash", "{}", &nobody(), None);
        let empty = consent("Empty the Recycle Bin?", ActionClass::Irreversible);
        assert!(!(attempt.ask())(&empty));
        assert!(plan.waits());
        assert_eq!(plan.consents(), vec![empty]);
        let told = attempt.waiting().unwrap();
        assert!(told.starts_with(WAITS), "{told}");
        assert!(told.ends_with("23 items (1.2 GB) will be deleted for good."));
        // Calling it again, as the model may, is the same step.
        let again = plan.attempt("empty-trash", "{}", &nobody(), None);
        assert!(!(again.ask())(&plan.consents()[0]));
        assert_eq!(plan.consents().len(), 1);
    }

    #[test]
    fn autonomy_decides_what_waits() {
        let sends = consent("Send it?", ActionClass::Shared);
        for (autonomy, waits) in [(Autonomy::AskFirst, true), (Autonomy::Autopilot, false)] {
            let plan = Plan::new(autonomy);
            let yes: Ask = Arc::new(|_| true);
            let attempt = plan.attempt("send", "{}", &yes, None);
            assert_eq!((attempt.ask())(&sends), !waits, "{autonomy:?}");
            assert_eq!(plan.waits(), waits);
        }
        // What is always irreversible waits even on autopilot.
        let plan = Plan::new(Autonomy::Autopilot);
        let attempt = plan.attempt("run-command", "{}", &nobody(), None);
        assert!(!(attempt.ask())(&consent(
            "Run this?",
            ActionClass::Irreversible
        )));
        assert!(plan.waits());
    }

    #[test]
    fn on_the_command_line_clicks_ask_where_they_act_and_commands_wait() {
        let plan = Plan::for_apps(Autonomy::AskFirst);
        let yes: Ask = Arc::new(|_| true);
        let click = plan.attempt("click", "{}", &yes, None);
        assert!((click.ask())(&consent(
            "Click it?",
            ActionClass::Irreversible
        )));
        assert!(!plan.waits() && click.waiting().is_none());
        let command = plan.attempt("run-command", "{}", &nobody(), None);
        assert!(!(command.ask())(&consent(
            "Run this?",
            ActionClass::Irreversible
        )));
        assert!(plan.waits());
    }

    #[test]
    fn one_button_is_named_after_what_happens() {
        let one = consent("Empty the Recycle Bin?", ActionClass::Irreversible);
        assert_eq!(button(std::slice::from_ref(&one)), "Empty Recycle Bin");
        assert_eq!(button(&[one.clone(), one.clone(), one]), "Run 3 steps");
    }

    #[test]
    fn a_value_from_outside_waits_for_the_plan_and_runs_as_approved() {
        let plan = Plan::new(Autonomy::Autopilot);
        let note = "The address a@b.example came from the page.";
        let attempt = plan.attempt("send", "{}", &nobody(), Some(note));
        assert!(!(attempt.ask())(&consent("Send it?", ActionClass::Shared)));
        let seen = plan.consents();
        assert_eq!(seen.len(), 1);
        assert!(seen[0].outside && seen[0].consequence.starts_with(note));
        let steps = locked(&plan.steps).clone();
        let (outcomes, _) = run_steps(&steps, &nobody(), |_, ask| {
            assert!(ask(&consent("Send it?", ActionClass::Shared)));
            said("Sent.")
        });
        assert!(outcomes[0].done, "{}", outcomes[0].report);
    }

    #[test]
    fn a_step_as_the_user_saw_it_runs_without_asking_again() {
        let seen = consent("Empty the Recycle Bin?", ActionClass::Irreversible);
        let steps = [Step {
            verb: "empty-trash".into(),
            input: "{}".into(),
            consents: vec![seen.clone()],
            note: None,
            changes: Vec::new(),
        }];
        let (outcomes, _) = run_steps(&steps, &nobody(), |_, ask| {
            assert!(ask(&seen));
            said("Emptied it.")
        });
        assert_eq!(outcomes[0].report, "Emptied it.");
        assert!(outcomes[0].done);
    }

    fn command() -> Consent {
        Consent {
            question: "Run this in PowerShell?".into(),
            consequence: "It runs with your rights.".into(),
            act: "Run command".into(),
            class: ActionClass::Irreversible,
            exact: Some("Remove-Item x".into()),
            outside: false,
            changeable: Some(trice_verbs::Changeable {
                value: trice_verbs::Value::Command,
                field: "command".into(),
                text: "Remove-Item x".into(),
                before: String::new(),
                after: String::new(),
                most: 2_000,
            }),
            changed: Default::default(),
        }
    }

    fn step_of(consent: Consent) -> Step {
        Step {
            verb: "run-command".into(),
            input: r#"{"command":"Remove-Item x"}"#.into(),
            consents: vec![consent],
            note: None,
            changes: Vec::new(),
        }
    }

    #[test]
    fn what_the_user_changed_runs_and_the_log_marks_it() {
        let plan = Plan::new(Autonomy::AskFirst);
        let attempt = plan.attempt(
            "run-command",
            r#"{"command":"Remove-Item x"}"#,
            &nobody(),
            None,
        );
        assert!(!(attempt.ask())(&command()));
        // Changing a question to what it already says is no change.
        plan.change(&[Change {
            at: 0,
            text: " Remove-Item x ".into(),
        }]);
        assert!(locked(&plan.steps)[0].changes.is_empty());
        plan.change(&[
            Change {
                at: 0,
                text: "Get-Date".into(),
            },
            Change {
                at: 7,
                text: "nowhere".into(),
            },
        ]);
        let steps = locked(&plan.steps).clone();
        assert_eq!(steps[0].changes, [(0, "Get-Date".to_owned())]);
        let (outcomes, _) = run_steps(&steps, &nobody(), |_, ask| {
            let live = command();
            assert!(ask(&live));
            // The verb finds what the user wrote waiting for it.
            assert_eq!(live.changed.take().as_deref(), Some("Get-Date"));
            said("Ran it.")
        });
        assert!(outcomes[0].done && outcomes[0].changed);
        assert_eq!(outcomes[0].input, r#"{"command":"Get-Date"}"#);
    }

    #[test]
    fn a_change_never_reaches_a_question_that_is_not_the_one_the_user_saw() {
        let mut step = step_of(command());
        step.changes.push((0, "Get-Date".into()));
        let asked = Arc::new(Mutex::new(0));
        let counted = Arc::clone(&asked);
        let no: Ask = Arc::new(move |_| {
            *counted.lock().unwrap() += 1;
            false
        });
        let mut now = command();
        now.exact = Some("Remove-Item y".into());
        let (outcomes, _) = run_steps(&[step], &no, |_, ask| {
            assert!(!ask(&now));
            assert!(now.changed.take().is_none());
            Ran {
                said: Err("No.".into()),
                undo: Undo::default(),
                pictures: Vec::new(),
            }
        });
        assert_eq!(*asked.lock().unwrap(), 1);
        assert!(!outcomes[0].changed);
        assert_eq!(outcomes[0].input, r#"{"command":"Remove-Item x"}"#);
    }

    #[test]
    fn a_single_question_hands_the_change_to_the_verb_that_waits() {
        let yes = Approval {
            given: true,
            changes: vec![Change {
                at: 0,
                text: "Get-Date".into(),
            }],
        };
        let consent = command();
        assert!(yes.answers(&consent));
        assert_eq!(consent.changed.take().as_deref(), Some("Get-Date"));
        let no = Approval {
            given: false,
            ..yes
        };
        assert!(!no.answers(&consent));
        assert!(consent.changed.take().is_none());
    }

    #[test]
    fn a_step_that_differs_from_what_the_user_saw_asks_on_its_own() {
        let seen = consent("Empty the Recycle Bin?", ActionClass::Irreversible);
        let mut now = seen.clone();
        now.consequence = "30 items (1.4 GB) will be deleted for good.".into();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&asked);
        let no: Ask = Arc::new(move |consent| {
            kept.lock().unwrap().push(consent.consequence.clone());
            false
        });
        let steps = [
            Step {
                verb: "empty-trash".into(),
                input: "{}".into(),
                consents: vec![seen],
                note: None,
                changes: Vec::new(),
            },
            Step {
                verb: "volume".into(),
                input: "{}".into(),
                consents: vec![],
                note: None,
                changes: Vec::new(),
            },
        ];
        let (outcomes, _) = run_steps(&steps, &no, |_, ask| match ask(&now) {
            true => said("Emptied it."),
            false => Ran {
                said: Err("The user chose not to empty it.".into()),
                undo: Undo::default(),
                pictures: Vec::new(),
            },
        });
        assert_eq!(
            *asked.lock().unwrap(),
            ["30 items (1.4 GB) will be deleted for good."]
        );
        // Declined on its own, so it and what follows it did not run.
        assert!(!outcomes[0].done);
        assert_eq!(outcomes[1].report, "Not run: the plan stopped at step 1.");
    }
}

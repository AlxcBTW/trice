//! Several requests in one breath (ADR 0035), as they run: the two calls
//! that split a request, the state of each part, and the order they keep.
//!
//! The model lists the parts and says which one its verbs belong to. Trice
//! keeps them apart: a verb whose part needs another part that did not
//! finish is not run, and a part that fails or waits for the user's yes
//! stops nothing else. No call of its own is made for this: a request of one
//! part never meets any of it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;
use serde_json::{Value, json};
use trice_core::Action;
use trice_core::part::{self, Part};
use trice_verbs::Ask;

use crate::answer::Line;

/// The longest a reason is, in characters, where it is shown.
const WHY: usize = 80;

/// How far one part has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum PartState {
    /// Listed, and its turn has not come.
    Waiting,
    /// Its steps are running.
    Running,
    /// Its last step worked and the next part began, or the run ended.
    Done,
    /// The user said no to what it asked, or gave no answer.
    NeedsYou,
    /// A step failed, nothing ran, or a part it needs did not finish.
    Failed,
}

/// What the last step of a part came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Last {
    Done,
    Declined,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Slot {
    part: Part,
    /// Where its line is on the run.
    line: usize,
    last: Option<Last>,
    /// Why its steps were not run: the part it needs, and how that stands.
    blocked: Option<(usize, PartState)>,
    /// The next part has begun, or the run is over.
    ended: bool,
    actions: Vec<Action>,
}

/// The parts of one request while it runs. Empty for a request that was
/// not split.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Parts {
    slots: Vec<Slot>,
    current: Option<usize>,
}

/// What came of one part, once the run is over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartRun {
    /// The part in the user's words.
    pub words: String,
    /// How it ended.
    pub state: PartState,
    /// Why it did not finish, in a few words; empty when it did or when the
    /// user's yes is what it waits for.
    pub why: String,
}

/// Whether the user said no to a question while a verb ran.
pub struct Declined(Arc<AtomicBool>);

impl Declined {
    /// Whether a question was answered with no.
    pub fn said(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// `ask`, and a note of whether the user answered no to any question.
pub fn watching(ask: &Ask) -> (Ask, Declined) {
    let flag = Arc::new(AtomicBool::new(false));
    let note = Arc::clone(&flag);
    let ask = Arc::clone(ask);
    let watched: Ask = Arc::new(move |consent| {
        let yes = ask(consent);
        if !yes {
            note.store(true, Ordering::SeqCst);
        }
        yes
    });
    (watched, Declined(flag))
}

/// The two calls that split a request, in the format of the service.
pub fn tools(claude: bool) -> Vec<Value> {
    let list = json!({
        "type": "object",
        "properties": {
            "parts": {
                "type": "array",
                "minItems": 2,
                "maxItems": part::MOST,
                "items": {
                    "type": "object",
                    "properties": {
                        "words": {
                            "type": "string",
                            "description": "The part, in the user's own words, as they said it.",
                        },
                        "after": {
                            "type": "array",
                            "items": {"type": "integer"},
                            "description": "Numbers, from 1, of earlier parts whose result \
                                            this part needs first.",
                        },
                    },
                    "required": ["words"],
                },
            },
        },
        "required": ["parts"],
    });
    let begin = json!({
        "type": "object",
        "properties": {
            "n": {"type": "integer", "description": "The number of the part, from 1."},
        },
        "required": ["n"],
    });
    let does = [
        (
            part::DECLARE,
            "Call this first, and only when the request holds several separate things to do, \
             such as \"move my 3 pm, tell the team and mute Slack until 4\". List each in the \
             user's own words, in the order to do them, and name in after the parts whose result \
             one needs. List only what needs a verb: a part where none runs is not done, so a \
             question the context already answers is no part. It runs nothing. Never call it for \
             a request of one thing.",
            list,
        ),
        (
            part::BEGIN,
            "Say which listed part the verbs after this call belong to. Call it before the \
             first verb of each part, in order. It runs nothing.",
            begin,
        ),
    ];
    does.into_iter()
        .map(|(name, description, schema)| match claude {
            true => json!({
                "name": name,
                "description": description,
                "input_schema": schema,
                "eager_input_streaming": true,
            }),
            false => json!({
                "type": "function",
                "function": {"name": name, "description": description, "parameters": schema},
            }),
        })
        .collect()
}

impl Parts {
    /// Takes in a `parts` or `part` call, and says what it came to for the
    /// model. `lines` is the run, where each part is shown.
    pub fn mark(&mut self, verb: &str, input: &str, lines: &mut Vec<Line>) -> Action {
        let said = match verb {
            part::DECLARE => self.list(input, lines),
            _ => self.begin(input),
        };
        self.paint(lines);
        let (report, done) = match said {
            Ok(report) => (report, true),
            Err(why) => (why, false),
        };
        Action {
            verb: verb.into(),
            input: input.into(),
            report,
            done,
            changed: false,
        }
    }

    fn list(&mut self, input: &str, lines: &mut Vec<Line>) -> Result<String, String> {
        if !self.slots.is_empty() {
            return Err("The parts are already listed; say which one with part.".into());
        }
        let parts = part::declared(input)?;
        let mut told = String::from("Parts:");
        for (n, part) in parts.iter().enumerate() {
            let needs: Vec<String> = part.after.iter().map(|a| (a + 1).to_string()).collect();
            let needs = match needs.is_empty() {
                true => String::new(),
                false => format!(" (after {})", needs.join(", ")),
            };
            told.push_str(&format!(" {}. {}{needs}.", n + 1, part.words));
            lines.push(Line::Part {
                text: part.words.clone(),
                state: PartState::Waiting,
            });
            self.slots.push(Slot {
                part: part.clone(),
                line: lines.len() - 1,
                last: None,
                blocked: None,
                ended: false,
                actions: Vec::new(),
            });
        }
        told.push_str(
            " Do them in this order, calling part with a number before the verbs of each. A part \
             that fails or waits for the user must not stop a part that does not need it.",
        );
        Ok(told)
    }

    fn begin(&mut self, input: &str) -> Result<String, String> {
        if self.slots.is_empty() {
            return Err("List the parts first, with parts.".into());
        }
        let n = part::begun(input, self.slots.len())?;
        if let Some(before) = self.current.filter(|&before| before != n) {
            self.slots[before].ended = true;
        }
        self.current = Some(n);
        self.slots[n].ended = false;
        Ok(format!("Part {}: {}.", n + 1, self.slots[n].part.words))
    }

    /// The part the next verbs belong to, if the request was split.
    pub fn current(&self) -> Option<usize> {
        self.current
    }

    /// Whether a verb about to run, which belongs to the part begun last,
    /// has to be left out because a part it needs did not finish. Gives the
    /// action that says so; the verb does not run.
    pub fn before(&mut self, verb: &str, input: &str, lines: &mut [Line]) -> Option<Action> {
        let at = self.current?;
        let blocking = self.slots[at].part.after.iter().copied().find_map(|need| {
            let state = self.state(need);
            (state != PartState::Done).then_some((need, state))
        });
        let (need, state) = match blocking {
            Some(found) => found,
            None => {
                self.slots[at].blocked = None;
                return None;
            }
        };
        let blocked = match state {
            PartState::NeedsYou => PartState::NeedsYou,
            _ => PartState::Failed,
        };
        self.slots[at].blocked = Some((need, blocked));
        self.paint(lines);
        let report = match state {
            PartState::NeedsYou => format!(
                "Not run: part {} needs part {} (\"{}\"), which is waiting for the user's yes. \
                 Go on with the parts that do not need it, and say plainly that this one waits.",
                at + 1,
                need + 1,
                self.slots[need].part.words
            ),
            _ => format!(
                "Not run: part {} needs part {} (\"{}\"), which did not finish. Go on with the \
                 parts that do not need it, or fix that part first.",
                at + 1,
                need + 1,
                self.slots[need].part.words
            ),
        };
        Some(Action {
            verb: verb.into(),
            input: input.into(),
            report,
            done: false,
            changed: false,
        })
    }

    /// Notes what a verb of the part begun last came to. `declined` says the
    /// user answered no to a question while it ran.
    pub fn after(&mut self, action: &Action, declined: bool, lines: &mut [Line]) {
        let Some(slot) = self.current.and_then(|at| self.slots.get_mut(at)) else {
            return;
        };
        slot.blocked = None;
        slot.last = Some(match (action.done, declined) {
            (true, _) => Last::Done,
            (false, true) => Last::Declined,
            (false, false) => Last::Failed,
        });
        slot.actions.push(action.clone());
        self.paint(lines);
    }

    /// Ends the parts at the end of the run and says how each came out.
    pub fn finish(&mut self, lines: &mut [Line]) -> Vec<PartRun> {
        self.current = None;
        for slot in &mut self.slots {
            slot.ended = true;
        }
        self.paint(lines);
        (0..self.slots.len())
            .map(|n| {
                let slot = &self.slots[n];
                let state = self.state(n);
                let why = match (state, slot.blocked) {
                    (PartState::NeedsYou, _) => String::new(),
                    (_, Some((need, _))) => {
                        format!("it needs \u{201c}{}\u{201d}", self.slots[need].part.words)
                    }
                    (PartState::Failed, None) => slot
                        .actions
                        .iter()
                        .rev()
                        .find(|action| !action.done)
                        .map(|action| first_line(&action.report))
                        .unwrap_or_else(|| "nothing ran".into()),
                    _ => String::new(),
                };
                PartRun {
                    words: slot.part.words.clone(),
                    state,
                    why,
                }
            })
            .collect()
    }

    fn state(&self, n: usize) -> PartState {
        let slot = &self.slots[n];
        if let Some((_, blocked)) = slot.blocked {
            return blocked;
        }
        match slot.last {
            Some(Last::Failed) => PartState::Failed,
            Some(Last::Declined) => PartState::NeedsYou,
            Some(Last::Done) if slot.ended => PartState::Done,
            Some(Last::Done) => PartState::Running,
            None if self.current == Some(n) => PartState::Running,
            None if slot.ended => PartState::Failed,
            None => PartState::Waiting,
        }
    }

    fn paint(&self, lines: &mut [Line]) {
        for (n, slot) in self.slots.iter().enumerate() {
            if let Some(line) = lines.get_mut(slot.line) {
                *line = Line::Part {
                    text: slot.part.words.clone(),
                    state: self.state(n),
                };
            }
        }
    }
}

/// The first line of `report`, cut to what a reason shows.
fn first_line(report: &str) -> String {
    let line = report.lines().next().unwrap_or_default().trim();
    match line.char_indices().nth(WHY) {
        Some((at, _)) => format!("{}\u{2026}", line[..at].trim_end()),
        None => line.to_owned(),
    }
}

/// What Trice says of a request that was split: the model's last words, and
/// after them each part that did not finish, so a part that failed or waits
/// is never lost in a sentence that sounds finished.
pub fn outcome(parts: &[PartRun], said: &str) -> String {
    let said = said.trim();
    let open: Vec<String> = parts
        .iter()
        .filter(|part| part.state != PartState::Done)
        .map(|part| match (part.state, part.why.as_str()) {
            (PartState::NeedsYou, _) => format!("{} (needs your yes)", part.words),
            (_, "") => format!("{} (did not finish)", part.words),
            (_, why) => format!("{} ({why})", part.words),
        })
        .collect();
    if open.is_empty() {
        return said.to_owned();
    }
    let rest = format!("Not finished: {}.", open.join("; "));
    match said.is_empty() {
        true => rest,
        false => format!("{said}\n{rest}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = r#"{"parts":[{"words":"move my 3 pm"},{"words":"tell the team the new time","after":[1]},{"words":"mute Slack until 4"}]}"#;

    fn done(report: &str) -> Action {
        Action {
            verb: "any".into(),
            input: "{}".into(),
            report: report.into(),
            done: true,
            changed: false,
        }
    }

    fn failed(report: &str) -> Action {
        Action {
            done: false,
            ..done(report)
        }
    }

    /// A request run the way answer.rs runs it: each call through `before`,
    /// then `after` when it was allowed to run.
    struct Day {
        parts: Parts,
        lines: Vec<Line>,
        ran: Vec<String>,
    }

    impl Day {
        fn new() -> Self {
            let mut day = Self {
                parts: Parts::default(),
                lines: Vec::new(),
                ran: Vec::new(),
            };
            let said = day.parts.mark(part::DECLARE, LIST, &mut day.lines);
            assert!(said.done, "{}", said.report);
            day
        }

        fn begin(&mut self, n: usize) {
            let input = format!(r#"{{"n":{n}}}"#);
            assert!(self.parts.mark(part::BEGIN, &input, &mut self.lines).done);
        }

        /// Calls `verb`, which `then` says what comes of when it runs.
        fn call(&mut self, verb: &str, then: Action, declined: bool) -> Action {
            if let Some(refusal) = self.parts.before(verb, "{}", &mut self.lines) {
                return refusal;
            }
            self.ran.push(verb.into());
            self.parts.after(&then, declined, &mut self.lines);
            then
        }

        fn states(&self) -> Vec<PartState> {
            self.lines
                .iter()
                .filter_map(|line| match line {
                    Line::Part { state, .. } => Some(*state),
                    _ => None,
                })
                .collect()
        }
    }

    use PartState::{Done, Failed, NeedsYou, Running, Waiting};

    #[test]
    fn the_parts_are_shown_at_once_each_waiting() {
        let day = Day::new();
        assert_eq!(day.states(), vec![Waiting, Waiting, Waiting]);
    }

    #[test]
    fn parts_run_in_order_and_each_ends_when_the_next_begins() {
        let mut day = Day::new();
        day.begin(1);
        day.call("move-event", done("Moved."), false);
        assert_eq!(day.states(), vec![Running, Waiting, Waiting]);
        day.begin(2);
        assert_eq!(day.states()[0], Done);
        day.call("send-message", done("Sent."), false);
        day.begin(3);
        day.call("mute", done("Muted."), false);
        let ended = day.parts.finish(&mut day.lines);
        assert!(ended.iter().all(|p| p.state == Done));
        assert_eq!(day.states(), vec![Done, Done, Done]);
        assert_eq!(day.ran, vec!["move-event", "send-message", "mute"]);
    }

    #[test]
    fn a_part_that_needs_another_waits_for_it_and_does_not_run_after_its_failure() {
        let mut day = Day::new();
        day.begin(1);
        day.call("move-event", failed("The calendar is closed."), false);
        day.begin(2);
        let skipped = day.call("send-message", done("Sent."), false);
        assert!(!skipped.done);
        assert!(skipped.report.starts_with("Not run: part 2 needs part 1"));
        assert_eq!(day.ran, vec!["move-event"], "the message never went out");
        assert_eq!(day.states(), vec![Failed, Failed, Waiting]);
    }

    #[test]
    fn a_part_that_fails_does_not_stop_the_parts_that_do_not_need_it() {
        let mut day = Day::new();
        day.begin(1);
        day.call("move-event", failed("The calendar is closed."), false);
        day.begin(2);
        day.call("send-message", done("Sent."), false);
        day.begin(3);
        day.call("mute", done("Muted."), false);
        let ended = day.parts.finish(&mut day.lines);
        assert_eq!(ended[2].state, Done);
        assert_eq!(day.ran, vec!["move-event", "mute"]);
    }

    #[test]
    fn a_no_from_the_user_needs_them_and_holds_back_what_depends_on_it() {
        let mut day = Day::new();
        day.begin(1);
        day.call("move-event", failed("The user chose not to."), true);
        day.begin(2);
        let held = day.call("send-message", done("Sent."), false);
        assert!(held.report.contains("waiting for the user's yes"));
        assert_eq!(day.states(), vec![NeedsYou, NeedsYou, Waiting]);
        day.begin(3);
        day.call("mute", done("Muted."), false);
        let ended = day.parts.finish(&mut day.lines);
        assert_eq!(ended[2].state, Done);
    }

    #[test]
    fn a_part_tried_again_and_done_unblocks_what_needs_it() {
        let mut day = Day::new();
        day.begin(1);
        day.call("move-event", failed("Busy."), false);
        day.call("move-event", done("Moved."), false);
        day.begin(2);
        let sent = day.call("send-message", done("Sent."), false);
        assert!(sent.done);
    }

    #[test]
    fn the_outcome_names_what_did_not_finish() {
        let run = |words: &str, state, why: &str| PartRun {
            words: words.into(),
            state,
            why: why.into(),
        };
        let all = [run("a", Done, ""), run("b", Done, "")];
        assert_eq!(outcome(&all, " Moved and told. "), "Moved and told.");
        let some = [
            run("move my 3 pm", NeedsYou, ""),
            run(
                "tell the team",
                Failed,
                "it needs \u{201c}move my 3 pm\u{201d}",
            ),
            run("mute Slack until 4", Done, ""),
        ];
        assert_eq!(
            outcome(&some, "Muted Slack until 4."),
            "Muted Slack until 4.\nNot finished: move my 3 pm (needs your yes); tell the team \
             (it needs \u{201c}move my 3 pm\u{201d})."
        );
        assert_eq!(
            outcome(&some[..1], ""),
            "Not finished: move my 3 pm (needs your yes)."
        );
    }

    #[test]
    fn a_request_that_was_not_split_is_left_alone() {
        let mut parts = Parts::default();
        let mut lines = Vec::new();
        assert!(parts.before("mute", "{}", &mut lines).is_none());
        parts.after(&done("Muted."), false, &mut lines);
        assert!(parts.finish(&mut lines).is_empty());
        assert!(lines.is_empty());
        assert_eq!(outcome(&[], "Done."), "Done.");
        assert!(!parts.mark(part::BEGIN, r#"{"n":1}"#, &mut lines).done);
    }

    #[test]
    fn the_calls_are_offered_in_both_formats() {
        let claude = tools(true);
        assert_eq!(claude[0]["name"], part::DECLARE);
        assert_eq!(claude[1]["input_schema"]["required"][0], "n");
        let openai = tools(false);
        assert_eq!(openai[1]["function"]["name"], part::BEGIN);
    }

    #[test]
    fn a_no_is_noticed_while_a_verb_asks() {
        let yes: Ask = Arc::new(|_| true);
        let (ask, declined) = watching(&yes);
        let consent = trice_verbs::Consent {
            class: trice_core::ActionClass::Shared,
            question: String::new(),
            consequence: String::new(),
            act: String::new(),
            exact: None,
            outside: false,
            changeable: None,
            changed: Default::default(),
        };
        assert!(ask(&consent));
        assert!(!declined.said());
        let no: Ask = Arc::new(|_| false);
        let (ask, declined) = watching(&no);
        assert!(!ask(&consent));
        assert!(declined.said());
    }
}

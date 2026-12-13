//! Paths: several steps the model chose, learned from checked runs, run
//! later without it (ADR 0026).
//!
//! A path generalises an action convention (ADR 0014). It is built from
//! episodes in which the model answered requests of the same shape with the
//! same verbs, differing only in values the user said, such as which app to
//! open. Each such value becomes a slot, filled from the new request, and
//! everything else is a constant. Nothing else is stored: no text an app, a
//! page or a file wrote, and no model words.
//!
//! A path is not stored. It is built from the log again each time, and what
//! became of it, its stage and its evidence, follows from the ledger. A
//! path starts as a candidate that must stand unchallenged for a day, then
//! watches the model in shadow, comparing what it would have done with what
//! the model did, and runs on its own only after enough agreement.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde_json::{Number, Value};

use crate::convention::ask_tokens;
use crate::ledger::{Entry, What, Why};
use crate::{Episode, Reaction, Verdict, fingerprint};

mod grown;

pub use grown::{Grown, MOST_OFFERED};

/// A source episode must stand this long without an undo before the path
/// starts to watch the model.
const OBSERVE_MS: u64 = 24 * 60 * 60 * 1000;

/// Episodes count as evidence for this long.
const EVIDENCE_MS: u64 = 90 * 24 * 60 * 60 * 1000;

/// Agreements in a row that let a path run on its own.
pub const PROMOTE_AFTER: usize = 3;

/// The most steps a path has.
const MOST_STEPS: usize = 8;

/// The most words a slot takes.
const MOST_SLOT_WORDS: usize = 4;

/// The most paths kept.
const BUDGET: usize = 64;

/// What Trice knows about the verbs, which the core does not.
pub struct Rules<'a> {
    /// Whether the verb does something, rather than finding something out.
    pub acts: &'a dyn Fn(&str) -> bool,
    /// Whether the verb may run without the user's word: it needs no
    /// consent, confirms its own effect and reads nothing from outside.
    pub alone: &'a dyn Fn(&str) -> bool,
}

/// How far a path has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Built, and waiting out the observation window.
    Candidate,
    /// Comparing what it would do with what the model does.
    Shadow,
    /// Runs without the model.
    Active,
}

/// What a path has been through, as the ledger tells it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Evidence {
    /// Times the model did what the path would have done.
    pub agreed: usize,
    /// Times it did something else.
    pub differed: usize,
    /// Times the path ran.
    pub ran: usize,
    /// Of those, the ones that held up.
    pub done: usize,
    /// Times the user undid what it or the model did the same.
    pub undone: usize,
    /// Times the model had to take over.
    pub handed: usize,
    /// Times it went back to shadow.
    pub demoted: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Piece {
    Word(String),
    Slot(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Slot {
    name: String,
    number: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Arg {
    Constant(Value),
    Slot(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Step {
    verb: String,
    /// Where in the input, by the names of the fields leading to it.
    args: Vec<(Vec<String>, Arg)>,
}

/// A learned path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LearnedPath {
    id: u64,
    app: Option<String>,
    template: Vec<Piece>,
    slots: Vec<Slot>,
    steps: Vec<Step>,
    /// The episodes it was built from, by when they started.
    sources: Vec<u64>,
    /// Where the app ran from when it last agreed.
    build: Option<String>,
    status: Status,
    agreed_since: usize,
    evidence: Evidence,
    /// The model episodes whose agreement counted for it.
    agreed_with: Vec<u64>,
}

/// What a path does for one request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// The path, by its id.
    pub path: u64,
    /// The verbs to run, in order, each with its input as JSON.
    pub runs: Vec<(String, String)>,
}

/// The paths the user's episodes support.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LearnedPaths {
    paths: Vec<LearnedPath>,
}

/// One value of a verb's input, with the names of the fields leading to it.
type Leaf = (Vec<String>, Value);

/// An episode of the model's, read for what a path may be built from.
struct Seen<'a> {
    episode: &'a Episode,
    tokens: Vec<(String, String)>,
    calls: Vec<(String, Vec<Leaf>)>,
}

/// The episodes the ledger says learning may no longer use.
pub fn excluded(entries: &[Entry]) -> BTreeSet<u64> {
    entries
        .iter()
        .filter_map(|entry| match &entry.what {
            What::Forgot { excluded } => Some(excluded.iter().copied()),
            _ => None,
        })
        .flatten()
        .collect()
}

impl LearnedPaths {
    /// Builds the paths that `episodes` support at `now_ms`, applies what
    /// the ledger `entries` say became of them, and returns with it the
    /// entries still to record: what `episodes` show that the ledger does
    /// not know yet.
    pub fn learn(
        episodes: &[Episode],
        entries: &[Entry],
        now_ms: u64,
        rules: &Rules,
    ) -> (Self, Vec<Entry>) {
        let skip = excluded(entries);
        let recent = |e: &&Episode| {
            now_ms.saturating_sub(e.started_at_ms) <= EVIDENCE_MS
                && !skip.contains(&e.started_at_ms)
        };
        let seen: Vec<Seen> = episodes
            .iter()
            .filter(recent)
            .filter_map(|e| seen(e, rules))
            .collect();
        let by_start: BTreeMap<u64, &Episode> =
            episodes.iter().map(|e| (e.started_at_ms, e)).collect();

        let mut pending = Vec::new();
        let mut paths = Vec::new();
        for mut path in build(seen) {
            let id = path.id;
            let mut state = match Fold::of(id, entries) {
                Some(state) => state,
                None => {
                    let entry = Entry {
                        at_ms: now_ms,
                        path: id,
                        what: What::Learned {
                            sources: path.sources.clone(),
                        },
                    };
                    let state = Fold::new(&entry);
                    pending.push(entry);
                    state
                }
            };
            let mut record = |state: &mut Fold, what: What| {
                let entry = Entry {
                    at_ms: now_ms,
                    path: id,
                    what,
                };
                state.apply(&entry);
                pending.push(entry);
            };
            // What the path stands on and the user has since undone.
            let undone = |state: &Fold| -> Vec<u64> {
                state
                    .backed
                    .iter()
                    .filter(|at| {
                        by_start
                            .get(at)
                            .is_some_and(|e| e.reaction == Some(Reaction::Undone))
                    })
                    .filter(|at| !state.demoted_for.contains(at))
                    .copied()
                    .collect()
            };
            for at in undone(&state) {
                record(
                    &mut state,
                    What::Demoted {
                        why: Why::Undone(at),
                    },
                );
            }
            let verb = path.verb();
            let newest = path.sources.iter().max().copied().unwrap_or_default();
            if state.status == Status::Candidate && now_ms >= newest + OBSERVE_MS {
                record(&mut state, What::Shadowing);
            }
            let mut build = path
                .sources
                .iter()
                .filter(|at| **at <= state.learned_at)
                .max()
                .and_then(|at| by_start.get(at))
                .and_then(|e| e.trail.build.clone());
            for e in episodes {
                let at = e.started_at_ms;
                if at <= state.learned_at || state.handled.contains(&at) || skip.contains(&at) {
                    continue;
                }
                // The model may call the path's verb in any app (ADR 0031).
                let called = e.actions.iter().any(|a| a.verb == verb);
                if e.app != path.app && !called {
                    continue;
                }
                if let Some(now) = e.trail.build.as_ref().filter(|_| e.app == path.app) {
                    let moved = build.as_ref().is_some_and(|before| before != now);
                    if moved
                        && state.status != Status::Candidate
                        && !state.demoted_for.contains(&at)
                    {
                        record(
                            &mut state,
                            What::Demoted {
                                why: Why::AppChanged(at),
                            },
                        );
                    }
                    build = Some(now.clone());
                }
                if e.trail.path == Some(id) || called {
                    let done = e.verified();
                    record(&mut state, What::Used { episode: at, done });
                    if !done {
                        let why = match e.check.as_ref().map(|check| check.verdict) {
                            Some(Verdict::NotDone) => Why::NotDone(at),
                            _ => Why::Failed(at),
                        };
                        record(&mut state, What::Demoted { why });
                    }
                } else if e.asked && !e.by_convention && path.bind(&e.text).is_some() {
                    let episode = at;
                    match state.status {
                        Status::Active => record(&mut state, What::Handoff { episode }),
                        Status::Shadow => {
                            let what = match e.verified() && path.would_do(e, rules) {
                                true => What::Agreed { episode },
                                false => What::Differed { episode },
                            };
                            record(&mut state, what);
                        }
                        Status::Candidate => {}
                    }
                }
            }
            if state.status == Status::Shadow
                && state.agreed_since >= PROMOTE_AFTER
                && path.steps.iter().all(|s| (rules.alone)(&s.verb))
            {
                record(&mut state, What::Promoted);
            }
            for at in undone(&state) {
                record(
                    &mut state,
                    What::Demoted {
                        why: Why::Undone(at),
                    },
                );
            }
            path.status = state.status;
            path.agreed_since = state.agreed_since;
            path.evidence = state.evidence;
            path.agreed_with = state.agreed_with;
            path.build = build;
            paths.push(path);
        }
        paths.sort_by_key(|p| (p.app.clone(), p.said(), p.id));
        (Self { paths }, pending)
    }

    /// What the one active path that matches `text`, asked in `app`, which
    /// ran from `build`, does for it; `None` when none matches or several
    /// do, since Trice never guesses between paths.
    pub fn matching(&self, text: &str, app: Option<&str>, build: Option<&str>) -> Option<Plan> {
        let mut found = self.paths.iter().filter_map(|path| {
            let alike = match (&path.build, build) {
                (Some(known), Some(now)) => known == now,
                _ => true,
            };
            let ready = path.status == Status::Active && path.app.as_deref() == app && alike;
            ready.then(|| path.plan(text)).flatten()
        });
        let plan = found.next()?;
        found.next().is_none().then_some(plan)
    }

    /// The path that stands at number `n` in the listing, counted from 1.
    pub fn get(&self, n: usize) -> Option<&LearnedPath> {
        self.paths.get(n.checked_sub(1)?)
    }

    /// The ledger entry that forgets the path at number `n`: it and
    /// every episode it was built from or agreed with go. Learning may not
    /// use those episodes again, so nothing derived from them returns.
    pub fn forget(&self, n: usize, now_ms: u64) -> Option<Entry> {
        let path = self.get(n)?;
        let mut excluded = path.sources.clone();
        excluded.extend(&path.agreed_with);
        excluded.sort_unstable();
        excluded.dedup();
        Some(Entry {
            at_ms: now_ms,
            path: path.id,
            what: What::Forgot { excluded },
        })
    }

    /// The paths, ordered by app.
    pub fn iter(&self) -> impl Iterator<Item = &LearnedPath> {
        self.paths.iter()
    }

    /// How many paths there are.
    pub fn len(&self) -> usize {
        self.paths.len()
    }

    /// Whether there are none.
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }
}

impl LearnedPath {
    /// Its id, which names it in the ledger.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// How far it has come.
    pub fn status(&self) -> Status {
        self.status
    }

    /// What it has been through.
    pub fn evidence(&self) -> Evidence {
        self.evidence
    }

    /// The app it was learned in.
    pub fn app(&self) -> Option<&str> {
        self.app.as_deref()
    }

    /// The requests it answers, with the slots in braces.
    pub fn said(&self) -> String {
        let words: Vec<String> = self
            .template
            .iter()
            .map(|piece| match piece {
                Piece::Word(word) => word.clone(),
                Piece::Slot(slot) => format!("{{{}}}", self.slots[*slot].name),
            })
            .collect();
        words.join(" ")
    }

    /// The steps in words: the verb, then what it is given.
    pub fn steps_said(&self) -> Vec<String> {
        self.steps
            .iter()
            .map(|step| {
                let args: Vec<String> = step
                    .args
                    .iter()
                    .filter(|(key, _)| !key.is_empty())
                    .map(|(key, arg)| {
                        let value = match arg {
                            Arg::Constant(Value::String(text)) => format!("\"{text}\""),
                            Arg::Constant(value) => value.to_string(),
                            Arg::Slot(slot) => format!("{{{}}}", self.slots[*slot].name),
                        };
                        format!("{} {value}", key.join("."))
                    })
                    .collect();
                match args.is_empty() {
                    true => step.verb.clone(),
                    false => format!("{} with {}", step.verb, args.join(", ")),
                }
            })
            .collect()
    }

    /// How many requests of the user's it was built from.
    pub fn sources(&self) -> usize {
        self.sources.len()
    }

    /// What it does for `text`, if `text` is one of its requests.
    fn plan(&self, text: &str) -> Option<Plan> {
        let bound = self.bind(text)?;
        let runs = self
            .steps
            .iter()
            .map(|step| (step.verb.clone(), self.input(step, &bound).to_string()))
            .collect();
        Some(Plan {
            path: self.id,
            runs,
        })
    }

    /// The input of `step` with the slots filled from `bound`.
    fn input(&self, step: &Step, bound: &[Value]) -> Value {
        let mut input = Value::Null;
        for (key, arg) in &step.args {
            let value = match arg {
                Arg::Constant(value) => value.clone(),
                Arg::Slot(slot) => bound[*slot].clone(),
            };
            set(&mut input, key, value);
        }
        input
    }

    /// The values `text` gives the slots, if it is one of the path's
    /// requests in exactly one way.
    fn bind(&self, text: &str) -> Option<Vec<Value>> {
        let tokens = ask_tokens(text);
        let mut found = Vec::new();
        let mut bound = vec![Value::Null; self.slots.len()];
        self.walk(0, 0, &tokens, &mut bound, &mut found);
        match found.len() {
            1 => found.pop(),
            _ => None,
        }
    }

    fn walk(
        &self,
        piece: usize,
        at: usize,
        tokens: &[(String, String)],
        bound: &mut Vec<Value>,
        found: &mut Vec<Vec<Value>>,
    ) {
        if found.len() > 1 {
            return;
        }
        match self.template.get(piece) {
            None if at == tokens.len() => found.push(bound.clone()),
            None => {}
            Some(Piece::Word(word)) => {
                if tokens.get(at).is_some_and(|(_, key)| key == word) {
                    self.walk(piece + 1, at + 1, tokens, bound, found);
                }
            }
            Some(Piece::Slot(slot)) => {
                for len in 1..=MOST_SLOT_WORDS.min(tokens.len().saturating_sub(at)) {
                    let raw: Vec<&str> = tokens[at..at + len]
                        .iter()
                        .map(|(r, _)| r.as_str())
                        .collect();
                    let value = match self.slots[*slot].number {
                        true => number(&raw.join(" ")),
                        false => Some(Value::String(raw.join(" "))),
                    };
                    if let Some(value) = value {
                        let before = std::mem::replace(&mut bound[*slot], value);
                        self.walk(piece + 1, at + len, tokens, bound, found);
                        bound[*slot] = before;
                    }
                }
            }
        }
    }

    /// Whether the model, in `episode`, did what the path would have done
    /// for the same request.
    fn would_do(&self, episode: &Episode, rules: &Rules) -> bool {
        let Some(bound) = self.bind(&episode.text) else {
            return false;
        };
        let did: Vec<(&str, Value)> = episode
            .actions
            .iter()
            .filter(|a| (rules.acts)(&a.verb))
            .map(|a| (a.verb.as_str(), parse(&a.input)))
            .collect();
        did.len() == self.steps.len()
            && self.steps.iter().zip(&did).all(|(step, (verb, input))| {
                step.verb == *verb && alike(&self.input(step, &bound), input)
            })
    }
}

impl fmt::Display for LearnedPaths {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut app = None;
        for (at, path) in self.paths.iter().enumerate() {
            if at == 0 || app != Some(&path.app) {
                app = Some(&path.app);
                if at > 0 {
                    writeln!(f)?;
                }
                writeln!(f, "{}", path.app.as_deref().unwrap_or("Any app"))?;
            }
            writeln!(f, "  {}. \u{201c}{}\u{201d}", at + 1, path.said())?;
            for (i, step) in path.steps_said().iter().enumerate() {
                writeln!(f, "       step {}: {step}", i + 1)?;
            }
            writeln!(f, "       {}", path.standing())?;
            if path.grows() {
                writeln!(f, "       offered to the model as the verb {}", path.verb())?;
            }
        }
        Ok(())
    }
}

impl LearnedPath {
    /// Where it stands and what shows it, in a line.
    fn standing(&self) -> String {
        let e = &self.evidence;
        let from = format!("from {} of your requests", self.sources.len());
        match self.status {
            Status::Candidate => format!("waiting a day to see whether you undo anything, {from}"),
            Status::Shadow => format!(
                "watching the model, agreed {} of {} times in a row, {} differences so far, {from}",
                self.agreed_since, PROMOTE_AFTER, e.differed
            ),
            Status::Active => format!(
                "runs on its own: ran {} times, {} checks passed, {} undone, {} handed back, {from}",
                e.ran, e.done, e.undone, e.handed
            ),
        }
    }
}

/// What the ledger says of one path so far.
#[derive(Debug, Clone)]
struct Fold {
    learned_at: u64,
    status: Status,
    agreed_since: usize,
    evidence: Evidence,
    /// Episodes that already count for or against the path.
    handled: BTreeSet<u64>,
    /// Episodes whose agreement or run the path stands on.
    backed: BTreeSet<u64>,
    /// Episodes a demotion already answers.
    demoted_for: BTreeSet<u64>,
    agreed_with: Vec<u64>,
}

impl Fold {
    fn new(learned: &Entry) -> Self {
        Self {
            learned_at: learned.at_ms,
            status: Status::Candidate,
            agreed_since: 0,
            evidence: Evidence::default(),
            handled: BTreeSet::new(),
            backed: BTreeSet::new(),
            demoted_for: BTreeSet::new(),
            agreed_with: Vec::new(),
        }
    }

    /// What the entries for `path` say, `None` while it is not learned
    /// (or was forgotten since).
    fn of(path: u64, entries: &[Entry]) -> Option<Self> {
        let mut fold: Option<Self> = None;
        for entry in entries.iter().filter(|e| e.path == path) {
            match (&entry.what, &mut fold) {
                (What::Learned { .. }, None) => fold = Some(Self::new(entry)),
                (What::Learned { .. }, Some(_)) => {}
                (What::Forgot { .. }, _) => fold = None,
                (_, Some(fold)) => fold.apply(entry),
                (_, None) => {}
            }
        }
        fold
    }

    /// Takes in one entry. One that says again what an episode already
    /// counted for is ignored, so a doubled line counts once.
    fn apply(&mut self, entry: &Entry) {
        if let What::Agreed { episode }
        | What::Differed { episode }
        | What::Used { episode, .. }
        | What::Handoff { episode } = &entry.what
            && self.handled.contains(episode)
        {
            return;
        }
        if let What::Demoted { why } = &entry.what
            && let Why::Undone(at) | Why::NotDone(at) | Why::Failed(at) | Why::AppChanged(at) = why
            && self.demoted_for.contains(at)
        {
            return;
        }
        let e = &mut self.evidence;
        match &entry.what {
            What::Learned { .. } | What::Forgot { .. } => {}
            What::Shadowing => self.status = Status::Shadow,
            What::Agreed { episode } => {
                e.agreed += 1;
                self.agreed_since += 1;
                self.handled.insert(*episode);
                self.backed.insert(*episode);
                self.agreed_with.push(*episode);
            }
            What::Differed { episode } => {
                e.differed += 1;
                self.agreed_since = 0;
                self.handled.insert(*episode);
            }
            What::Promoted => {
                self.status = Status::Active;
                self.agreed_since = 0;
            }
            What::Used { episode, done } => {
                e.ran += 1;
                e.done += usize::from(*done);
                self.handled.insert(*episode);
                self.backed.insert(*episode);
            }
            What::Handoff { episode } => {
                e.handed += 1;
                self.handled.insert(*episode);
            }
            What::Demoted { why } => {
                e.demoted += 1;
                self.agreed_since = 0;
                if self.status == Status::Active {
                    self.status = Status::Shadow;
                }
                let (Why::Undone(at) | Why::NotDone(at) | Why::Failed(at) | Why::AppChanged(at)) =
                    why;
                self.demoted_for.insert(*at);
                match why {
                    Why::Undone(_) => e.undone += 1,
                    Why::NotDone(_) | Why::Failed(_) => e.handed += 1,
                    Why::AppChanged(_) => {}
                }
            }
        }
    }
}

/// Reads `episode` as something a path may be built from: the model's own
/// checked, untainted, undone-by-nobody run of verbs the user asked for.
fn seen<'a>(episode: &'a Episode, rules: &Rules) -> Option<Seen<'a>> {
    if !(episode.asked
        && !episode.by_convention
        && episode.trail.clean()
        && episode.verified()
        && episode.trail.path.is_none()
        && !episode.actions.iter().any(|a| a.changed))
    {
        return None;
    }
    let calls: Vec<_> = episode
        .actions
        .iter()
        .filter(|a| (rules.acts)(&a.verb))
        .map(|a| {
            let mut leaves = Vec::new();
            flatten(&parse(&a.input), &mut Vec::new(), &mut leaves);
            (a.verb.clone(), leaves)
        })
        .collect();
    (1..=MOST_STEPS).contains(&calls.len()).then(|| Seen {
        episode,
        tokens: ask_tokens(&episode.text),
        calls,
    })
}

/// The paths that groups of episodes agree on, strongest first.
fn build(mut seen: Vec<Seen>) -> Vec<LearnedPath> {
    seen.sort_by_key(|s| std::cmp::Reverse(s.episode.started_at_ms));
    let mut groups: BTreeMap<(Option<&str>, Vec<&str>), Vec<&Seen>> = BTreeMap::new();
    for s in &seen {
        let verbs = s.calls.iter().map(|(verb, _)| verb.as_str()).collect();
        groups
            .entry((s.episode.app.as_deref(), verbs))
            .or_default()
            .push(s);
    }
    let mut paths: Vec<LearnedPath> = Vec::new();
    for mut pool in groups.into_values() {
        while !pool.is_empty() {
            let mut cluster = vec![pool.remove(0)];
            let mut found = None;
            let mut rest = Vec::new();
            for s in pool {
                let mut more = cluster.clone();
                more.push(s);
                match derive(&more) {
                    Some(path) => {
                        cluster = more;
                        found = Some(path);
                    }
                    None => rest.push(s),
                }
            }
            pool = rest;
            if let Some(path) = found
                && !paths.iter().any(|p| p.id == path.id)
            {
                paths.push(path);
            }
        }
    }
    paths.sort_by(|a, b| b.sources.len().cmp(&a.sources.len()).then(a.id.cmp(&b.id)));
    paths.truncate(BUDGET);
    paths
}

/// The path that `cluster` agrees on: the same verbs and the same fields,
/// differing only in values the user said in the same place in the same
/// words. `None` where they disagree, or nothing differs.
fn derive(cluster: &[&Seen]) -> Option<LearnedPath> {
    let first = cluster[0];
    for s in cluster {
        let same_shape = s.calls.len() == first.calls.len()
            && s.calls.iter().zip(&first.calls).all(|((v, a), (w, b))| {
                v == w && a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.0 == y.0)
            });
        if !same_shape || s.episode.app != first.episode.app {
            return None;
        }
    }
    // Leaves that differ become slots; leaves that differ alike share one.
    let mut slots: Vec<Slot> = Vec::new();
    let mut by_values: BTreeMap<String, usize> = BTreeMap::new();
    let mut values: Vec<Vec<&Value>> = Vec::new();
    let mut steps = Vec::new();
    for (i, (verb, leaves)) in first.calls.iter().enumerate() {
        let mut args = Vec::new();
        for (j, (key, value)) in leaves.iter().enumerate() {
            let all: Vec<&Value> = cluster.iter().map(|s| &s.calls[i].1[j].1).collect();
            if all.iter().all(|v| *v == value) {
                args.push((key.clone(), Arg::Constant(value.clone())));
                continue;
            }
            let number = all.iter().all(|v| v.is_number());
            if !number && !all.iter().all(|v| v.is_string()) {
                return None;
            }
            let at = *by_values
                .entry(serde_json::to_string(&all).ok()?)
                .or_insert_with(|| {
                    let base = key.last().cloned().unwrap_or_else(|| "value".into());
                    let name = match slots.iter().any(|s| s.name == base) {
                        true => format!("{base}{}", slots.len() + 1),
                        false => base,
                    };
                    slots.push(Slot { name, number });
                    values.push(all.clone());
                    slots.len() - 1
                });
            args.push((key.clone(), Arg::Slot(at)));
        }
        steps.push(Step {
            verb: verb.clone(),
            args,
        });
    }
    if slots.is_empty() {
        return None;
    }

    // Where the user said each value, and what stays the same around it.
    let mut template: Option<Vec<Piece>> = None;
    for (k, s) in cluster.iter().enumerate() {
        let norm: Vec<&str> = s.tokens.iter().map(|(_, key)| key.as_str()).collect();
        let mut spans: Vec<(usize, usize, usize)> = Vec::new();
        for (slot, all) in values.iter().enumerate() {
            let said: Vec<String> = match all[k] {
                Value::String(text) => ask_tokens(text).into_iter().map(|(_, key)| key).collect(),
                other => vec![other.to_string()],
            };
            if said.is_empty() || said.len() > MOST_SLOT_WORDS {
                return None;
            }
            let at = (0..=norm.len().checked_sub(said.len())?).find(|&at| {
                norm[at..at + said.len()]
                    .iter()
                    .zip(&said)
                    .all(|(a, b)| a == b)
                    && spans
                        .iter()
                        .all(|&(from, to, _)| at + said.len() <= from || to <= at)
            })?;
            spans.push((at, at + said.len(), slot));
        }
        spans.sort_unstable();
        let mut pieces = Vec::new();
        let mut at = 0;
        for (from, to, slot) in spans {
            pieces.extend(norm[at..from].iter().map(|w| Piece::Word((*w).to_owned())));
            pieces.push(Piece::Slot(slot));
            at = to;
        }
        pieces.extend(norm[at..].iter().map(|w| Piece::Word((*w).to_owned())));
        match &template {
            None => template = Some(pieces),
            Some(known) if *known == pieces => {}
            Some(_) => return None,
        }
    }
    let template = template?;
    let words = template
        .iter()
        .filter(|p| matches!(p, Piece::Word(_)))
        .count();
    let adjacent = template
        .windows(2)
        .any(|w| matches!(w, [Piece::Slot(_), Piece::Slot(_)]));
    if words == 0 || adjacent {
        return None;
    }

    let mut sources: Vec<u64> = cluster.iter().map(|s| s.episode.started_at_ms).collect();
    sources.sort_unstable();
    let app = first.episode.app.clone();
    let id = {
        let text = format!("{app:?}|{template:?}|{slots:?}|{steps:?}");
        u64::from_str_radix(&fingerprint(&text), 16).ok()?
    };
    Some(LearnedPath {
        id,
        app,
        template,
        slots,
        steps,
        sources,
        build: None,
        status: Status::Candidate,
        agreed_since: 0,
        evidence: Evidence::default(),
        agreed_with: Vec::new(),
    })
}

/// An input as JSON; text that is not JSON stands for itself.
fn parse(input: &str) -> Value {
    serde_json::from_str(input).unwrap_or_else(|_| Value::String(input.to_owned()))
}

/// Every value in `value` that is not an object with fields, with the
/// names of the fields leading to it.
fn flatten(value: &Value, at: &mut Vec<String>, out: &mut Vec<(Vec<String>, Value)>) {
    match value {
        Value::Object(fields) if !fields.is_empty() => {
            for (name, value) in fields {
                at.push(name.clone());
                flatten(value, at, out);
                at.pop();
            }
        }
        other => out.push((at.clone(), other.clone())),
    }
}

/// Puts `value` into `into` at the fields named by `key`.
fn set(into: &mut Value, key: &[String], value: Value) {
    let Some((name, deeper)) = key.split_first() else {
        *into = value;
        return;
    };
    if !into.is_object() {
        *into = Value::Object(serde_json::Map::new());
    }
    if let Value::Object(fields) = into {
        set(
            fields.entry(name.clone()).or_insert(Value::Null),
            deeper,
            value,
        );
    }
}

/// A number said in digits.
fn number(text: &str) -> Option<Value> {
    if let Ok(whole) = text.parse::<i64>() {
        return Some(Value::Number(whole.into()));
    }
    text.parse::<f64>()
        .ok()
        .and_then(Number::from_f64)
        .map(Value::Number)
}

/// Whether two inputs are the same, text compared without regard to case.
fn alike(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::String(a), Value::String(b)) => a.trim().to_lowercase() == b.trim().to_lowercase(),
        (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(name, a)| b.get(name).is_some_and(|b| alike(a, b)))
        }
        _ => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, Check, Outcome, Tokens, Trail};

    const HOUR: u64 = 60 * 60 * 1000;
    const DAY: u64 = 24 * HOUR;
    const NOW: u64 = 100 * DAY;

    fn acts(verb: &str) -> bool {
        matches!(verb, "open-app" | "media" | "volume" | "compose-mail")
    }

    fn alone(verb: &str) -> bool {
        acts(verb) && verb != "compose-mail"
    }

    fn rules() -> Rules<'static> {
        Rules {
            acts: &acts,
            alone: &alone,
        }
    }

    fn action(verb: &str, input: &str) -> Action {
        Action {
            verb: verb.into(),
            input: input.into(),
            report: "ok".into(),
            done: true,
            changed: false,
        }
    }

    /// An ask the model answered with `calls`, `days` days before NOW.
    fn asked(text: &str, calls: &[(&str, &str)], days: u64) -> Episode {
        Episode {
            started_at_ms: NOW - days * DAY,
            held_ms: 0,
            latency_ms: 4_000,
            app: Some("Spotify".into()),
            asked: true,
            text: text.into(),
            outcome: Outcome::Acted,
            actions: calls.iter().map(|(v, i)| action(v, i)).collect(),
            by_convention: false,
            by_routine: false,
            pace: Default::default(),
            reaction: None,
            check: None,
            tokens: Tokens {
                input: 1_000,
                cached: 0,
                output: 100,
            },
            answer: None,
            trail: Trail {
                taint: Some(crate::Taint::Clean),
                ..Trail::default()
            },
        }
    }

    fn open_and_play(app: &str, days: u64) -> Episode {
        asked(
            &format!("open {app} and play"),
            &[
                ("open-app", &format!(r#"{{"name":"{app}"}}"#)),
                ("media", r#"{"act":"play"}"#),
            ],
            days,
        )
    }

    fn sources() -> Vec<Episode> {
        let mut first = open_and_play("Spotify", 0);
        first.started_at_ms = NOW - 2 * HOUR;
        let mut second = open_and_play("Tidal", 0);
        second.started_at_ms = NOW - HOUR;
        vec![first, second]
    }

    fn learn(episodes: &[Episode], entries: &[Entry], now: u64) -> (LearnedPaths, Vec<Entry>) {
        LearnedPaths::learn(episodes, entries, now, &rules())
    }

    /// Learns, records what is pending, and learns again at `now`.
    fn settle(episodes: &[Episode], ledger: &mut Vec<Entry>, now: u64) -> LearnedPaths {
        let (_, pending) = learn(episodes, ledger, now);
        ledger.extend(pending);
        let (paths, pending) = learn(episodes, ledger, now);
        assert!(pending.is_empty(), "settled: {pending:?}");
        paths
    }

    #[test]
    fn two_agreeing_episodes_with_different_values_make_a_path_with_a_slot() {
        let (paths, pending) = learn(&sources(), &[], NOW);
        assert_eq!(paths.len(), 1);
        let path = paths.get(1).unwrap();
        assert_eq!(path.said(), "open {name} and play");
        assert_eq!(
            path.steps_said(),
            vec!["open-app with name {name}", "media with act \"play\""]
        );
        assert_eq!(path.status(), Status::Candidate);
        assert_eq!(pending.len(), 1);
        assert!(matches!(&pending[0].what, What::Learned { sources } if sources.len() == 2));
    }

    #[test]
    fn the_same_words_twice_are_a_convention_not_a_path() {
        let same = vec![open_and_play("Spotify", 10), open_and_play("Spotify", 9)];
        assert!(learn(&same, &[], NOW).0.is_empty());
    }

    #[test]
    fn a_value_the_user_did_not_say_cannot_become_a_slot() {
        let a = asked("play my music", &[("open-app", r#"{"name":"Spotify"}"#)], 3);
        let b = asked("play my music", &[("open-app", r#"{"name":"Tidal"}"#)], 2);
        assert!(learn(&[a, b], &[], NOW).0.is_empty());
    }

    #[test]
    fn different_verbs_or_constants_do_not_agree() {
        let mut other = open_and_play("Tidal", 9);
        other.actions[1] = action("media", r#"{"act":"pause"}"#);
        assert!(
            learn(&[open_and_play("Spotify", 10), other], &[], NOW)
                .0
                .is_empty()
        );
    }

    #[test]
    fn numbers_are_slots_too() {
        let a = asked("volume to 30", &[("volume", r#"{"level":30}"#)], 3);
        let b = asked("volume to 55", &[("volume", r#"{"level":55}"#)], 2);
        let (paths, _) = learn(&[a, b], &[], NOW);
        assert_eq!(paths.get(1).unwrap().said(), "volume to {level}");
        let plan = paths.get(1).unwrap().plan("Volume to 80").unwrap();
        assert_eq!(plan.runs, vec![("volume".into(), r#"{"level":80}"#.into())]);
        assert!(paths.get(1).unwrap().plan("volume to loud").is_none());
    }

    #[test]
    fn tainted_undone_unchecked_or_failed_episodes_never_make_a_path() {
        let spoil: [fn(&mut Episode); 6] = [
            |e| e.trail.taint = Some(crate::Taint::Outside),
            |e| e.trail = Trail::default(),
            |e| e.reaction = Some(Reaction::Undone),
            |e| {
                e.check = Some(Check {
                    verdict: Verdict::NotDone,
                    why: String::new(),
                })
            },
            |e| e.actions[1].done = false,
            |e| e.by_convention = true,
        ];
        for spoil in spoil {
            let mut bad = open_and_play("Tidal", 9);
            spoil(&mut bad);
            assert!(
                learn(&[open_and_play("Spotify", 10), bad], &[], NOW)
                    .0
                    .is_empty()
            );
        }
    }

    #[test]
    fn a_path_must_be_sure_in_its_requests_slots_and_words() {
        // A request that is only a slot would match anything.
        let a = asked("Spotify", &[("open-app", r#"{"name":"Spotify"}"#)], 3);
        let b = asked("Tidal", &[("open-app", r#"{"name":"Tidal"}"#)], 2);
        assert!(learn(&[a, b], &[], NOW).0.is_empty());
    }

    #[test]
    fn a_candidate_watches_after_a_day_then_runs_after_three_agreements() {
        let mut episodes = sources();
        let mut ledger = Vec::new();
        let paths = settle(&episodes, &mut ledger, NOW);
        assert_eq!(paths.get(1).unwrap().status(), Status::Candidate);

        // Not yet a day since the newest source.
        let paths = settle(&episodes, &mut ledger, NOW + DAY / 2);
        assert_eq!(paths.get(1).unwrap().status(), Status::Candidate);
        let paths = settle(&episodes, &mut ledger, NOW + DAY);
        assert_eq!(paths.get(1).unwrap().status(), Status::Shadow);

        for (n, app) in ["Deezer", "Qobuz", "Napster"].into_iter().enumerate() {
            let mut e = open_and_play(app, 0);
            e.started_at_ms = NOW + 11 * DAY + n as u64;
            episodes.push(e);
            let paths = settle(&episodes, &mut ledger, NOW + 12 * DAY + n as u64);
            let path = paths.get(1).unwrap();
            let want = if n < 2 {
                Status::Shadow
            } else {
                Status::Active
            };
            assert_eq!(path.status(), want, "after {} agreements", n + 1);
        }
        assert!(ledger.iter().any(|e| e.what == What::Promoted));
        let paths = settle(&episodes, &mut ledger, NOW + 13 * DAY);
        let plan = paths
            .matching("open Spotify and play", Some("Spotify"), None)
            .unwrap();
        assert_eq!(
            plan.runs,
            vec![
                ("open-app".into(), r#"{"name":"Spotify"}"#.into()),
                ("media".into(), r#"{"act":"play"}"#.into())
            ]
        );
        assert!(
            paths
                .matching("open Spotify and play", Some("Mail"), None)
                .is_none()
        );
        assert!(
            paths
                .matching("open and play", Some("Spotify"), None)
                .is_none()
        );
    }

    #[test]
    fn disagreement_in_shadow_starts_the_count_over() {
        let mut episodes = sources();
        let mut ledger = Vec::new();
        settle(&episodes, &mut ledger, NOW);
        settle(&episodes, &mut ledger, NOW + 10 * DAY);
        let mut at = NOW + 11 * DAY;
        for (app, agree) in [("A1", true), ("A2", true), ("A3", false), ("A4", true)] {
            let mut e = open_and_play(app, 0);
            e.started_at_ms = at;
            at += 1;
            if !agree {
                e.actions[1] = action("media", r#"{"act":"pause"}"#);
            }
            episodes.push(e);
            settle(&episodes, &mut ledger, at);
        }
        let paths = settle(&episodes, &mut ledger, at);
        let path = paths.get(1).unwrap();
        assert_eq!(path.status(), Status::Shadow);
        assert_eq!(path.evidence().differed, 1);
        assert_eq!(path.agreed_since, 1);
    }

    #[test]
    fn a_step_that_needs_consent_never_runs_alone() {
        let mail = |to: &str, days| {
            asked(
                &format!("write to {to}"),
                &[("compose-mail", &format!(r#"{{"to":"{to}"}}"#))],
                days,
            )
        };
        let mut episodes = vec![mail("ann", 10), mail("bob", 9)];
        let mut ledger = Vec::new();
        settle(&episodes, &mut ledger, NOW);
        settle(&episodes, &mut ledger, NOW + 10 * DAY);
        for (n, to) in ["cy", "di", "ed", "flo"].into_iter().enumerate() {
            let mut e = mail(to, 0);
            e.started_at_ms = NOW + 11 * DAY + n as u64;
            episodes.push(e);
            settle(&episodes, &mut ledger, NOW + 12 * DAY);
        }
        let paths = settle(&episodes, &mut ledger, NOW + 12 * DAY);
        assert_eq!(paths.get(1).unwrap().status(), Status::Shadow);
        assert!(paths.get(1).unwrap().evidence().agreed >= PROMOTE_AFTER);
    }

    /// An active path, and the episodes and ledger that made it.
    fn active() -> (Vec<Episode>, Vec<Entry>, u64) {
        let mut episodes = sources();
        let mut ledger = Vec::new();
        settle(&episodes, &mut ledger, NOW);
        settle(&episodes, &mut ledger, NOW + 10 * DAY);
        for (n, app) in ["Deezer", "Qobuz", "Napster"].into_iter().enumerate() {
            let mut e = open_and_play(app, 0);
            e.started_at_ms = NOW + 11 * DAY + n as u64;
            episodes.push(e);
            settle(&episodes, &mut ledger, NOW + 12 * DAY);
        }
        let paths = settle(&episodes, &mut ledger, NOW + 12 * DAY);
        assert_eq!(paths.get(1).unwrap().status(), Status::Active);
        (episodes, ledger, NOW + 12 * DAY)
    }

    fn run_of(paths: &LearnedPaths, app: &str, at: u64) -> Episode {
        let plan = paths
            .matching(&format!("open {app} and play"), Some("Spotify"), None)
            .unwrap();
        let mut e = open_and_play(app, 0);
        e.started_at_ms = at;
        e.by_convention = true;
        e.tokens = Tokens::default();
        e.trail.path = Some(plan.path);
        e
    }

    #[test]
    fn a_run_is_counted_and_an_undo_demotes() {
        let (mut episodes, mut ledger, now) = active();
        let paths = settle(&episodes, &mut ledger, now);
        episodes.push(run_of(&paths, "Plex", now + 5));
        let paths = settle(&episodes, &mut ledger, now + 6);
        let path = paths.get(1).unwrap();
        assert_eq!(
            (path.status(), path.evidence().ran, path.evidence().done),
            (Status::Active, 1, 1)
        );

        episodes.last_mut().unwrap().reaction = Some(Reaction::Undone);
        let paths = settle(&episodes, &mut ledger, now + 7);
        let path = paths.get(1).unwrap();
        assert_eq!(path.status(), Status::Shadow);
        assert_eq!(path.evidence().undone, 1);
        assert!(
            paths
                .matching("open Plex and play", Some("Spotify"), None)
                .is_none()
        );
    }

    #[test]
    fn a_failed_step_or_a_not_done_check_demotes() {
        let (mut episodes, mut ledger, now) = active();
        let paths = settle(&episodes, &mut ledger, now);
        let mut failed = run_of(&paths, "Plex", now + 5);
        failed.actions[1].done = false;
        episodes.push(failed);
        let paths = settle(&episodes, &mut ledger, now + 6);
        assert_eq!(paths.get(1).unwrap().status(), Status::Shadow);
        assert!(ledger.iter().any(|e| matches!(
            e.what,
            What::Demoted {
                why: Why::Failed(_)
            }
        )));
    }

    #[test]
    fn a_changed_app_sends_the_path_back_to_shadow() {
        let (mut episodes, mut ledger, now) = active();
        for e in &mut episodes {
            e.trail.build = Some("v1".into());
        }
        let paths = settle(&episodes, &mut ledger, now);
        assert!(
            paths
                .matching("open Plex and play", Some("Spotify"), Some("v1"))
                .is_some()
        );
        assert!(
            paths
                .matching("open Plex and play", Some("Spotify"), Some("v2"))
                .is_none(),
            "a path does not run from an app it was not learned in"
        );
        let mut model = open_and_play("Plex", 0);
        model.started_at_ms = now + 5;
        model.trail.build = Some("v2".into());
        episodes.push(model);
        let paths = settle(&episodes, &mut ledger, now + 6);
        assert_eq!(paths.get(1).unwrap().status(), Status::Shadow);
        assert!(ledger.iter().any(|e| matches!(
            e.what,
            What::Demoted {
                why: Why::AppChanged(_)
            }
        )));
    }

    #[test]
    fn a_request_the_model_took_while_the_path_was_active_is_a_handoff() {
        let (mut episodes, mut ledger, now) = active();
        let mut model = open_and_play("Plex", 0);
        model.started_at_ms = now + 5;
        episodes.push(model);
        let paths = settle(&episodes, &mut ledger, now + 6);
        assert_eq!(paths.get(1).unwrap().evidence().handed, 1);
    }

    #[test]
    fn forgetting_takes_the_path_and_the_episodes_it_stands_on() {
        let (episodes, mut ledger, now) = active();
        let paths = settle(&episodes, &mut ledger, now);
        let forgot = paths.forget(1, now + 1).unwrap();
        let What::Forgot { excluded } = &forgot.what else {
            panic!("not a forget");
        };
        // Two sources and three agreements.
        assert_eq!(excluded.len(), 5);
        ledger.push(forgot);
        let (paths, pending) = learn(&episodes, &ledger, now + 2);
        assert!(paths.is_empty(), "nothing is left to build it from");
        assert!(pending.is_empty());
        assert_eq!(excluded_of(&ledger).len(), 5);
        assert!(paths.forget(1, 0).is_none());
    }

    fn excluded_of(ledger: &[Entry]) -> BTreeSet<u64> {
        excluded(ledger)
    }

    #[test]
    fn newer_episodes_after_a_forget_start_a_path_over() {
        let (mut episodes, mut ledger, now) = active();
        let forgot = settle(&episodes, &mut ledger, now)
            .forget(1, now + 1)
            .unwrap();
        ledger.push(forgot);
        for (n, app) in ["Plex", "Roon"].into_iter().enumerate() {
            let mut e = open_and_play(app, 0);
            e.started_at_ms = now + 10 + n as u64;
            episodes.push(e);
        }
        let paths = settle(&episodes, &mut ledger, now + 20);
        assert_eq!(paths.get(1).unwrap().status(), Status::Candidate);
        assert_eq!(paths.get(1).unwrap().evidence(), Evidence::default());
    }

    #[test]
    fn two_paths_that_both_match_never_run() {
        let a = LearnedPath {
            status: Status::Active,
            ..settle_one()
        };
        let b = LearnedPath {
            id: a.id + 1,
            ..a.clone()
        };
        let both = LearnedPaths { paths: vec![a, b] };
        assert!(
            both.matching("open Plex and play", Some("Spotify"), None)
                .is_none()
        );
    }

    fn settle_one() -> LearnedPath {
        learn(&sources(), &[], NOW).0.paths.remove(0)
    }

    #[test]
    fn the_listing_says_what_each_path_does_and_where_it_stands() {
        let mut ledger = Vec::new();
        let shown = settle(&sources(), &mut ledger, NOW).to_string();
        assert!(shown.contains("Spotify\n  1. \u{201c}open {name} and play\u{201d}"));
        assert!(shown.contains("step 1: open-app with name {name}"));
        assert!(shown.contains("waiting a day"));
    }
}

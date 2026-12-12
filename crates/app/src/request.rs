//! A request made on the command line: `trice do "…"`. The same agent as a
//! gesture, with the terminal in place of the Island: it says what it does
//! step by step, asks for consent here, checks its work, and logs the
//! episode. It ends in failure when the task was not done, so scripts and
//! the benchmark can tell.

use std::io::{BufRead, Write};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use trice_core::{Episode, Log, Outcome, Trail, Verdict};
use trice_verbs::{Ask, Consent, Contract, Verbs};

use crate::Paths;
use crate::answer::{Line, Provider, Question, Reply, Run, Step};
use crate::gesture::{Chore, Desktop, Hands, Keys};
use crate::insert::Inserter;
use crate::parts::PartState;
use crate::{learned, servers, settings};

/// What the request comes from, as the model hears it.
const FROM: &str = "Trice's command line";

/// What the main thread, which types, is sent while the request runs.
enum Message {
    Chore(Chore),
    Done(Box<Reply>, bool, Trail),
}

/// Does what `text` asks, and says whether it was done.
pub fn run(paths: &Paths, text: &str) -> Result<(), String> {
    let provider = Provider::configured(paths)
        .map_err(|unset| format!("{} {}", unset.text, crate::doctor::plain(unset.fix)))?;
    let autonomy = settings::autonomy(paths)?;
    let mut log = Log::open(&paths.log).map_err(|e| e.to_string())?;
    let (send, messages) = mpsc::channel();
    let chores = send.clone();
    let hands: Hands = Box::new(move |chore| chores.send(Message::Chore(chore)).is_ok());
    let verbs = Verbs::builtin_cached(
        Arc::new(Desktop::new(None, Some(hands))),
        &paths.root.join("compiled"),
    )
    .map_err(|e| format!("the verbs could not load: {e}"))?;
    let verbs = verbs.with_remotes(&servers::load(
        paths,
        &(Arc::new(servers::System) as Arc<dyn servers::Keychain>),
    ));
    let verbs = match autonomy.acts() {
        true => verbs,
        false => verbs.finding_out(),
    };
    let ask: Ask = Arc::new(move |consent: &Consent| !consent.asks(autonomy) || asked(consent));
    let started = Instant::now();
    let started_at_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_millis() as u64)
        .unwrap_or_default();
    let request = text.to_owned();
    thread::Builder::new()
        .name("trice-answer".into())
        .spawn(move || {
            let question = Question {
                text: &request,
                app: FROM,
                title: "",
                selected: None,
                autonomy,
                plan: None,
            };
            let mut shown = 0;
            let mut out = std::io::stdout();
            let reply = provider.answer(&question, Some(&verbs), &ask, |run| {
                shown = show(run, shown, false, &mut out);
            });
            show(&reply.run, shown, true, &mut out);
            // As for a gesture: what a verb did stands even if the words
            // after it failed.
            let acted = !reply.undo.is_empty()
                || reply.actions.iter().any(|action| {
                    action.done && verbs.contract(&action.verb).is_some_and(Contract::acts)
                });
            let trail = learned::trail(Some(&verbs), &request, "", &reply.actions);
            let _ = send.send(Message::Done(Box::new(reply), acted, trail));
        })
        .map_err(|e| format!("the answer could not start: {e}"))?;
    // Keys go out from this thread, which on macOS has to be the main one.
    let mut inserter = None;
    let (reply, acted, trail) = loop {
        match messages.recv() {
            Ok(Message::Chore(chore)) => chore_for(&mut inserter, chore),
            Ok(Message::Done(reply, acted, trail)) => break (*reply, acted, trail),
            Err(_) => return Err("Trice stopped before it was done.".into()),
        }
    };
    if !reply.tokens.is_empty() {
        let cached = 100 * reply.tokens.cached / reply.tokens.input.max(1);
        println!(
            "Tokens: {} read ({cached}% from the cache), {} written.",
            reply.tokens.input, reply.tokens.output
        );
    }
    let unfinished = match (&reply.text, &reply.check) {
        (Err(why), _) => Some(why.clone()),
        (_, Some(check)) if check.verdict == Verdict::NotDone => {
            Some(format!("not done: {}", check.why))
        }
        (_, Some(check)) if check.verdict == Verdict::Unsure => {
            Some("Trice could not tell whether it worked".into())
        }
        _ => None,
    };
    let answer = match (&reply.text, acted) {
        (Ok(words), true) => trice_core::closing_words(words),
        (Err(why), true) => trice_core::closing_words(&format!("Stopped: {why}")),
        _ => None,
    };
    let outcome = match reply.text {
        _ if acted => Outcome::Acted,
        Ok(words) => Outcome::Answered(words),
        Err(why) => Outcome::Failed(why),
    };
    let episode = Episode {
        started_at_ms,
        held_ms: 0,
        latency_ms: started.elapsed().as_millis() as u64,
        app: None,
        asked: true,
        text: text.to_owned(),
        outcome,
        actions: reply.actions,
        by_convention: false,
        by_routine: false,
        reaction: None,
        check: reply.check,
        tokens: reply.tokens,
        pace: reply.pace,
        answer,
        trail,
    };
    if let Err(e) = log.append(&episode) {
        eprintln!("trice: the log could not be written: {e}");
    }
    match unfinished {
        Some(why) => Err(why),
        None => Ok(()),
    }
}

/// Writes the lines of `run` from number `from` on that will not change
/// any more, or all of them once it is `over`; returns how many are out.
fn show(run: &Run, from: usize, over: bool, out: &mut impl Write) -> usize {
    let mut shown = from;
    for (at, line) in run.lines.iter().enumerate().skip(from) {
        let last = at + 1 == run.lines.len();
        let text = match line {
            Line::Said { .. } if last && !over => break,
            Line::Step {
                state: Step::Running,
                ..
            } if !over => break,
            Line::Part { text, state } => {
                let state = match state {
                    PartState::Waiting => "waiting",
                    PartState::Running => "running",
                    PartState::Done => "done",
                    PartState::NeedsYou => "needs you",
                    PartState::Failed => "failed",
                };
                format!("{text} ({state})")
            }
            Line::Said { text } => text.trim().to_owned(),
            Line::Step { text, state } => {
                let mark = match state {
                    Step::Done => '✓',
                    Step::Failed => '✗',
                    Step::Running => '…',
                };
                format!("  {mark} {text}")
            }
        };
        if !text.is_empty() {
            let _ = writeln!(out, "{text}");
        }
        shown = at + 1;
    }
    let _ = out.flush();
    shown
}

/// Asks in the terminal; anything but yes, and no answer at all, is no.
fn asked(consent: &Consent) -> bool {
    {
        let mut out = std::io::stdout().lock();
        let exact = match &consent.exact {
            Some(exact) => format!("\n    {}\n", exact.replace('\n', "\n    ")),
            None => " ".into(),
        };
        let _ = write!(
            out,
            "{}{exact}{}\n{}? Type yes to go ahead: ",
            consent.question, consent.consequence, consent.act
        );
        let _ = out.flush();
    }
    let mut answer = String::new();
    match std::io::stdin().lock().read_line(&mut answer) {
        Ok(0) | Err(_) => {
            println!();
            false
        }
        Ok(_) => matches!(answer.trim().to_lowercase().as_str(), "y" | "yes"),
    }
}

/// Does what a verb needs the main thread for.
fn chore_for(inserter: &mut Option<Inserter>, chore: Chore) {
    match chore {
        Chore::Write { reply, .. } => {
            let _ = reply.send(Err(
                "Asked on the command line, Trice does not know where the user was working; \
                 look at the app the text is for and type into its field."
                    .into(),
            ));
        }
        Chore::Keys { keys, reply } => {
            let typed = match inserter {
                Some(inserter) => Ok(inserter),
                None => Inserter::new().map(|made| inserter.insert(made)),
            }
            .and_then(|inserter| match keys {
                Keys::Text(text) => inserter.insert(&text, &[]),
                Keys::Chord(keys) => inserter.press(&keys),
            });
            let _ = reply.send(typed);
        }
        Chore::Where { reply } => {
            let _ = reply.send(None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_shown_once_it_stops_changing() {
        let said = |text: &str| Line::Said { text: text.into() };
        let step = |text: &str, state| Line::Step {
            text: text.into(),
            state,
        };
        let mut run = Run {
            parts: Default::default(),
            lines: vec![said("Opening it."), step("Opening the page", Step::Running)],
        };
        let mut out = Vec::new();
        let shown = show(&run, 0, false, &mut out);
        assert_eq!(shown, 1, "the running step may still change");
        run.lines[1] = step("Opened the page", Step::Done);
        run.lines.push(said("It is open"));
        let shown = show(&run, shown, false, &mut out);
        assert_eq!(shown, 2, "the words may still grow");
        run.lines[2] = said("It is open.");
        show(&run, shown, true, &mut out);
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "Opening it.\n  ✓ Opened the page\nIt is open.\n"
        );
    }
}

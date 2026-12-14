//! A request made on the command line: `trice do "…"`. The same agent as a
//! gesture, with the terminal in place of the Island: it says what it does
//! step by step, asks for consent here, checks its work, and logs the
//! episode. It ends in failure when the task was not done, so scripts and
//! the benchmark can tell.

use std::io::{BufRead, IsTerminal, Write};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::thread;

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use trice_core::{Episode, Log, Outcome, Place, Trail, Verdict};
use trice_verbs::{Ask, Consent, Contract, Lasts, Screen, Verbs};

use crate::Paths;
use crate::answer::{Line, Provider, Question, Reply, Run, Step};
use crate::gesture::{Chore, Desktop, Hands, Keys};
use crate::insert::Inserter;
use crate::parts::PartState;
use crate::plan::{self, Plan};
use crate::reminders::Reminders;
use crate::routines::{Clock, Routines};
use crate::term::{self, Tone};
use crate::{learned, servers, settings};

/// The longest a request may run before Trice stops and says what it was
/// waiting for.
const LIMIT: Duration = Duration::from_secs(10 * 60);

/// What the request comes from, as the model hears it.
const FROM: &str = "Trice's command line";

/// The desktop a request works on. While Trice runs in the background, the
/// request keeps reminders and routines in the files that instance watches,
/// and it hands them over when their time comes; without it there is no one
/// to, and the verbs say so.
fn desktop(paths: &Paths, hands: Hands) -> Desktop {
    if !matches!(
        crate::background::state(paths),
        crate::background::State::Running(_)
    ) {
        return Desktop::new(None, Some(hands));
    }
    let reminders = Reminders::open(paths.reminders.clone());
    let routines = Routines::open(paths.routines.clone(), Clock::system());
    Desktop::new(Some(Arc::new(reminders)), Some(hands)).with_routines(Arc::new(routines))
}

/// What the main thread, which types, is sent while the request runs.
enum Message {
    Chore(Chore),
    Done(Box<Reply>, bool, Trail),
}

/// What the command line says about how a request runs.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// Whether to show the tokens it used.
    pub verbose: bool,
    /// Where Trice works, if the command line says; else the setting does.
    pub place: Option<Place>,
}

/// The options at the front of `args` and the words of the request after
/// them.
pub fn options<'a>(args: &'a [&'a str]) -> (Options, &'a [&'a str]) {
    let mut options = Options::default();
    let mut rest = args;
    while let [flag, after @ ..] = rest {
        match *flag {
            "--verbose" => options.verbose = true,
            "--background" => options.place = Some(Place::Background),
            "--in-view" => options.place = Some(Place::InView),
            _ => break,
        }
        rest = after;
    }
    (options, rest)
}

/// Does what `text` asks, and says whether it was done.
///
/// On a terminal it shows a status line while it works, ends on a line that
/// says whether the task was done, and leaves the tokens to `verbose`. When
/// standard output is a file or a pipe, as for a script or the benchmark, it
/// prints plain lines and always the tokens.
pub fn run(paths: &Paths, text: &str, options: Options) -> Result<(), String> {
    let verbose = options.verbose;
    let tty = std::io::stdout().is_terminal();
    let color = term::stdout_color();
    let provider = Provider::configured(paths)
        .map_err(|unset| format!("{} {}", unset.text, crate::doctor::plain(unset.fix)))?;
    let autonomy = settings::autonomy(paths)?;
    let mut log = Log::open(&paths.log).map_err(|e| e.to_string())?;
    let (send, messages) = mpsc::channel();
    let chores = send.clone();
    let hands: Hands = Box::new(move |chore| chores.send(Message::Chore(chore)).is_ok());
    // The flag wins; else the setting says; else Trice works in view, as the
    // benchmark expects (ADR 0039).
    let place = match options.place {
        Some(place) => place,
        None => settings::place(paths)?,
    };
    let screen = Arc::new(Screen::new(place, Lasts::Job));
    let verbs = Verbs::builtin_cached(
        Arc::new(desktop(paths, hands).with_screen(screen)),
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
    let plan = Plan::for_apps(autonomy);
    let started = Instant::now();
    let started_at_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_millis() as u64)
        .unwrap_or_default();
    let request = text.to_owned();
    let doing = Arc::new(Mutex::new(String::from("the model\'s first answer")));
    let noting = Arc::clone(&doing);
    let title = open_windows();
    let _live = Live::start(tty && std::io::stderr().is_terminal());
    thread::Builder::new()
        .name("trice-answer".into())
        .spawn(move || {
            let question = Question {
                text: &request,
                app: FROM,
                title: &title,
                selected: None,
                autonomy,
                plan: Some(&plan),
            };
            let mut shown = 0;
            let mut out = std::io::stdout();
            let mut reply = provider.answer(&question, Some(&verbs), &ask, |run| {
                let mut live = Live::lock();
                live.clear();
                shown = show(&run.lines, shown, false, color, &mut out);
                live.text = status_text(run);
                live.draw();
                drop(live);
                *noting.lock().unwrap_or_else(|e| e.into_inner()) = waiting_for(run);
            });
            // What needs a yes is asked once, as a plan (ADR 0029).
            if plan.waits() {
                shown = show_now(&reply.run, shown, color, &mut out);
                let approved = approved(&plan.consents());
                let said = reply.text.clone();
                plan.resolve(&mut reply, &verbs, approved, &ask);
                // The model's words may answer a question the request held;
                // the steps' reports follow them.
                if let (Ok(said), Ok(reports)) = (said, &mut reply.text)
                    && !said.trim().is_empty()
                {
                    *reports = format!("{}\n{reports}", said.trim());
                }
                if approved {
                    let (actions, run, tokens) =
                        (&reply.actions, &mut reply.run, &mut reply.tokens);
                    let checked =
                        provider.check_plan(&question, &verbs, actions, run, tokens, |_| {});
                    reply.check = checked.or(reply.check);
                    // The model answers from what the steps reported, with
                    // no tools: a request may ask what only their output
                    // tells, such as what a command printed (ADR 0029).
                    if reply.text.is_ok()
                        && let Some(words) = provider.last_words(
                            &question,
                            &reply.actions,
                            &mut reply.run,
                            &mut reply.tokens,
                        )
                    {
                        reply.text = Ok(words);
                    }
                }
            }
            show_end(&reply.run, shown, color, &mut out);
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
        match messages.recv_timeout(LIMIT.saturating_sub(started.elapsed())) {
            Ok(Message::Chore(chore)) => chore_for(&mut inserter, chore),
            Ok(Message::Done(reply, acted, trail)) => break (*reply, acted, trail),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                let last = doing.lock().unwrap_or_else(|e| e.into_inner()).clone();
                return Err(format!(
                    "Trice stopped after {} minutes. It was waiting for {last}.",
                    LIMIT.as_secs() / 60
                ));
            }
            Err(_) => return Err("Trice stopped before it was done.".into()),
        }
    };
    Live::stop();
    // Tokens are developer data: a person at a terminal asks for them, and
    // what reads the output (a script, the benchmark) always gets them.
    if !reply.tokens.is_empty() && (verbose || !tty) {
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
    let steps = reply
        .run
        .lines
        .iter()
        .filter(|line| matches!(line, Line::Step { .. }))
        .count();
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
        None => {
            if tty {
                println!("{}", done_line(started.elapsed(), steps, color));
            }
            Ok(())
        }
    }
}

/// The last line of a request that was done: "✓ Done in 12 s · 4 steps".
fn done_line(elapsed: Duration, steps: usize, color: bool) -> String {
    let mut line = format!("Done in {}", term::duration(elapsed));
    if steps > 0 {
        line.push_str(&format!(" · {}", term::count(steps, "step", "steps")));
    }
    format!("{} {line}", term::paint("✓", Tone::Good, color))
}

/// The last line of a request that was not done: "✗ Not done: why".
pub(crate) fn not_done_line(why: &str, color: bool) -> String {
    let why = why.trim();
    let why = match why.get(..9) {
        Some(prefix) if prefix.eq_ignore_ascii_case("not done:") => why[9..].trim(),
        _ => why,
    };
    format!("{} Not done: {why}", term::paint("✗", Tone::Problem, color))
}

/// What the status line says Trice is doing: the step that runs, or that it
/// is thinking.
fn status_text(run: &Run) -> String {
    match run.lines.last() {
        Some(Line::Step {
            text,
            state: Step::Running,
        })
        | Some(Line::Part {
            text,
            state: PartState::Running,
        }) => text.clone(),
        _ => "Thinking".into(),
    }
}

/// How wide the status line may be: the terminal's width less one column,
/// so that it never wraps (the last column wraps on some consoles), and 72
/// where the terminal cannot say. Never less than 20.
fn status_width() -> usize {
    width_for(trice_desktop::terminal_columns())
}

fn width_for(columns: Option<usize>) -> usize {
    columns.map_or(72, |columns| columns.saturating_sub(1).max(20))
}

/// The status line: "… Opening the page · 12 s", cut to fit `width`.
fn live_line(text: &str, waited: Duration, width: usize) -> String {
    let tail = format!(" · {}", term::whole(waited.as_secs()));
    let room = width.saturating_sub(tail.chars().count() + 2);
    let text = match text.chars().count() > room {
        true => format!(
            "{}…",
            text.chars()
                .take(room.saturating_sub(1))
                .collect::<String>()
        ),
        false => text.to_owned(),
    };
    format!("… {text}{tail}")
}

/// The line under the steps that says what Trice does now and for how
/// long, on a terminal only. It is erased before anything else is printed.
struct Live {
    on: bool,
    /// A question is on screen; the line stays out of its way.
    paused: bool,
    text: String,
    since: Option<Instant>,
    /// How many columns the line last took.
    width: usize,
}

static LIVE: Mutex<Live> = Mutex::new(Live {
    on: false,
    paused: false,
    text: String::new(),
    since: None,
    width: 0,
});

impl Live {
    fn lock() -> MutexGuard<'static, Live> {
        LIVE.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Turns the line on (if `on`) and redraws it twice a second, so the
    /// time keeps counting while a step runs. Dropping the result turns it off.
    fn start(on: bool) -> LiveGuard {
        if on {
            let mut live = Self::lock();
            live.on = true;
            live.text = "Thinking".into();
            live.since = Some(Instant::now());
            live.draw();
            thread::spawn(|| {
                loop {
                    thread::sleep(Duration::from_millis(500));
                    let mut live = Live::lock();
                    if !live.on {
                        break;
                    }
                    live.draw();
                }
            });
        }
        LiveGuard
    }

    fn stop() {
        let mut live = Self::lock();
        live.clear();
        live.on = false;
    }

    fn clear(&mut self) {
        if self.width > 0 {
            eprint!("\r{}\r", " ".repeat(self.width));
            let _ = std::io::stderr().flush();
            self.width = 0;
        }
    }

    fn draw(&mut self) {
        let Some(since) = self.since.filter(|_| self.on && !self.paused) else {
            return;
        };
        let line = live_line(&self.text, since.elapsed(), status_width());
        let columns = line.chars().count();
        eprint!("\r{line}{}", " ".repeat(self.width.saturating_sub(columns)));
        let _ = std::io::stderr().flush();
        self.width = self.width.max(columns);
    }
}

/// Turns the status line off when the request ends, however it ends.
struct LiveGuard;

impl Drop for LiveGuard {
    fn drop(&mut self) {
        Live::stop();
    }
}

/// What a run waits for now, in words: its last line.
fn waiting_for(run: &Run) -> String {
    match run.lines.last() {
        Some(Line::Step {
            text,
            state: Step::Running,
        }) => format!("the step \"{text}\" to end"),
        Some(Line::Step { text, .. }) => format!("the model to go on after \"{text}\""),
        Some(Line::Said { .. }) => "the model to finish speaking".into(),
        Some(Line::Part { text, .. }) => format!("the part \"{text}\""),
        None => "the model's first answer".into(),
    }
}

/// What the model is told of the windows open, since on the command line
/// there is no window the user came from: "this form" or "that email" is
/// one of them.
fn open_windows() -> String {
    let windows: Vec<String> = trice_desktop::open_windows()
        .into_iter()
        .take(30)
        .map(|(app, title)| match title.is_empty() {
            true => app,
            false => format!("{app}: {title}"),
        })
        .collect();
    match windows.is_empty() {
        true => String::new(),
        false => format!("none; open windows are {}", windows.join(" | ")),
    }
}

/// Writes what is left of `run` once it is over, under the status line.
fn show_now(run: &Run, from: usize, color: bool, out: &mut impl Write) -> usize {
    let mut live = Live::lock();
    live.clear();
    show(&run.lines, from, true, color, out)
}

/// Writes what is left of `run` once it is over, and how each part of a
/// split request came out, before the closing words. A part changes while
/// the run goes on, so the parts wait for its end.
fn show_end(run: &Run, from: usize, color: bool, out: &mut impl Write) {
    let mut live = Live::lock();
    live.clear();
    end(run, from, color, out);
}

fn end(run: &Run, from: usize, color: bool, out: &mut impl Write) {
    let lines = &run.lines;
    let closing = from < lines.len() && matches!(lines.last(), Some(Line::Said { .. }));
    let body = lines.len() - usize::from(closing);
    show(&lines[..body], from, true, color, out);
    for line in lines {
        if let Line::Part { text, state } = line {
            let state = match state {
                PartState::Waiting => "waiting",
                PartState::Running => "running",
                PartState::Done => "done",
                PartState::NeedsYou => "needs you",
                PartState::Failed => "failed",
            };
            let _ = writeln!(out, "{text} ({state})");
        }
    }
    show(lines, body, true, color, out);
}

/// Writes the lines from number `from` on that will not change any more,
/// or all of them once it is `over`; returns how many are out. `color`
/// marks the steps in green and amber. Parts are left to [`show_end`].
fn show(lines: &[Line], from: usize, over: bool, color: bool, out: &mut impl Write) -> usize {
    let mut shown = from;
    for (at, line) in lines.iter().enumerate().skip(from) {
        let last = at + 1 == lines.len();
        let text = match line {
            Line::Said { .. } if last && !over => break,
            Line::Step {
                state: Step::Running,
                ..
            } if !over => break,
            Line::Part { .. } => String::new(),
            Line::Said { text } => text.trim().to_owned(),
            Line::Step { text, state } => {
                let mark = match state {
                    Step::Done => term::paint("✓", Tone::Good, color),
                    Step::Failed => term::paint("✗", Tone::Problem, color),
                    Step::Running => term::paint("…", Tone::Quiet, color),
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

/// Asks once in the terminal for the whole plan: what each step will do,
/// then one question.
fn approved(consents: &[Consent]) -> bool {
    let mut said = String::from("Trice will do this:\n");
    for consent in consents {
        said.push_str(&format!(
            "  {}{}\n",
            consent.question,
            consent_detail(consent)
        ));
    }
    said.push_str(&format!(
        "{}? Type yes to go ahead: ",
        plan::button(consents)
    ));
    confirm(&said)
}

/// The exact text and the consequence of a consent, as it is shown.
fn consent_detail(consent: &Consent) -> String {
    let exact = match &consent.exact {
        Some(exact) => format!("\n    {}\n", exact.replace('\n', "\n    ")),
        None => " ".into(),
    };
    format!("{exact}{}", consent.consequence)
}

/// Asks in the terminal; anything but yes, and no answer at all, is no.
fn asked(consent: &Consent) -> bool {
    confirm(&format!(
        "{}{}\n{}? Type yes to go ahead: ",
        consent.question,
        consent_detail(consent),
        consent.act
    ))
}

/// Writes `question` and reads the answer; only yes is yes.
fn confirm(question: &str) -> bool {
    {
        let mut live = Live::lock();
        live.clear();
        live.paused = true;
    }
    let answer = ask_in_terminal(question);
    Live::lock().paused = false;
    answer
}

fn ask_in_terminal(question: &str) -> bool {
    {
        let mut out = std::io::stdout().lock();
        let _ = write!(out, "{question}");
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
                Keys::Cells(text) => inserter.insert_cells(&text),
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
        let shown = show(&run.lines, 0, false, false, &mut out);
        assert_eq!(shown, 1, "the running step may still change");
        run.lines[1] = step("Opened the page", Step::Done);
        run.lines.push(said("It is open"));
        let shown = show(&run.lines, shown, false, false, &mut out);
        assert_eq!(shown, 2, "the words may still grow");
        run.lines[2] = said("It is open.");
        show(&run.lines, shown, true, false, &mut out);
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "Opening it.\n  ✓ Opened the page\nIt is open.\n"
        );
    }

    #[test]
    fn the_parts_are_shown_at_the_end_as_they_came_out() {
        let part = |text: &str, state| Line::Part {
            text: text.into(),
            state,
        };
        let step = |text: &str| Line::Step {
            text: text.into(),
            state: Step::Done,
        };
        let mut run = Run {
            parts: Default::default(),
            lines: vec![
                step("It is 18:59 in Tokyo."),
                part("The time in Tokyo", PartState::Done),
                part("250 euros in yen", PartState::Running),
                step("250 EUR is 43,602.50 JPY."),
            ],
        };
        let mut out = Vec::new();
        let shown = show(&run.lines, 0, false, false, &mut out);
        run.lines[2] = part("250 euros in yen", PartState::Done);
        run.lines.push(Line::Said {
            text: "It is 18:59 there, and 250 euros are 43,602.50 yen.".into(),
        });
        end(&run, shown, false, &mut out);
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "  ✓ It is 18:59 in Tokyo.
  ✓ 250 EUR is 43,602.50 JPY.
\
             The time in Tokyo (done)
250 euros in yen (done)
\
             It is 18:59 there, and 250 euros are 43,602.50 yen.
"
        );
    }

    #[test]
    fn steps_are_colored_only_when_asked() {
        let run = Run {
            parts: Default::default(),
            lines: vec![
                Line::Step {
                    text: "Opened the page".into(),
                    state: Step::Done,
                },
                Line::Step {
                    text: "Clicked Save".into(),
                    state: Step::Failed,
                },
            ],
        };
        let mut plain = Vec::new();
        show(&run.lines, 0, true, false, &mut plain);
        assert_eq!(
            String::from_utf8(plain).unwrap(),
            "  ✓ Opened the page\n  ✗ Clicked Save\n"
        );
        let mut colored = Vec::new();
        show(&run.lines, 0, true, true, &mut colored);
        assert_eq!(
            String::from_utf8(colored).unwrap(),
            "  \x1b[32m✓\x1b[0m Opened the page\n  \x1b[33m✗\x1b[0m Clicked Save\n"
        );
    }

    #[test]
    fn a_request_ends_on_one_verdict() {
        let secs = Duration::from_secs;
        assert_eq!(done_line(secs(12), 4, false), "✓ Done in 12 s · 4 steps");
        assert_eq!(
            done_line(secs(65), 1, false),
            "✓ Done in 1 min 5 s · 1 step"
        );
        assert_eq!(
            done_line(Duration::from_millis(2_400), 0, false),
            "✓ Done in 2.4 s",
            "an answer without steps names none"
        );
        assert_eq!(
            not_done_line("not done: the file is still open", false),
            "✗ Not done: the file is still open"
        );
        assert_eq!(
            not_done_line("No model is connected.", false),
            "✗ Not done: No model is connected."
        );
        assert_eq!(not_done_line("x", true), "\x1b[33m✗\x1b[0m Not done: x");
    }

    #[test]
    fn the_status_line_names_the_step_and_the_wait_within_its_width() {
        let waited = Duration::from_secs(12);
        assert_eq!(
            live_line("Reading 14 messages", waited, 72),
            "… Reading 14 messages · 12 s"
        );
        let cut = live_line(&"word ".repeat(30), waited, 40);
        assert!(cut.chars().count() <= 40, "{cut}");
        assert!(cut.ends_with("… · 12 s"), "{cut}");
    }

    #[test]
    fn the_status_line_fits_the_terminal() {
        assert_eq!(width_for(None), 72);
        assert_eq!(width_for(Some(80)), 79);
        assert_eq!(width_for(Some(30)), 29);
        assert_eq!(width_for(Some(5)), 20);
    }

    #[test]
    fn the_status_follows_the_last_line_of_the_run() {
        let mut run = Run {
            parts: Default::default(),
            lines: vec![],
        };
        assert_eq!(status_text(&run), "Thinking");
        run.lines.push(Line::Step {
            text: "Opening the page".into(),
            state: Step::Running,
        });
        assert_eq!(status_text(&run), "Opening the page");
        run.lines[0] = Line::Step {
            text: "Opened the page".into(),
            state: Step::Done,
        };
        assert_eq!(status_text(&run), "Thinking");
    }
}

#[cfg(test)]
mod option_tests {
    use super::*;

    #[test]
    fn options_come_before_the_request_and_never_inside_it() {
        let args = ["--background", "--verbose", "mute", "--in-view"];
        let (options, words) = options(&args);
        assert_eq!(
            options,
            Options {
                verbose: true,
                place: Some(Place::Background)
            }
        );
        assert_eq!(words, ["mute", "--in-view"]);
        let (none, words) = super::options(&["open", "Paint"]);
        assert_eq!(none, Options::default());
        assert_eq!(words.len(), 2);
    }
}

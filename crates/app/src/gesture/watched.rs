//! "Watch how I do this one" (ADR 0034): watching the user do a job once,
//! keeping it as a demonstration, and doing it again for other values.
//!
//! The words that start and stop watching and ask for a repeat are read
//! here, without the model, so a demonstration never reaches it. Saved
//! demonstrations are plain JSON files in the `watched` folder of Trice's
//! data folder, one per job.

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use trice_core::{Act, ActionClass, Demonstration, Look, Missing, Planned, locate, rows};
use trice_desktop::Recorder;
use trice_verbs::{Ask, Consent};

use super::{Desktop, Event, Gesture};
use crate::Paths;
use crate::answer::{Line, Run, Step};
use crate::island::{Mark, View};

/// How long a control or a window that is still opening gets to appear.
const PATIENCE: Duration = Duration::from_secs(3);
/// How often Trice looks again while it waits.
const GLANCE: Duration = Duration::from_millis(300);

/// The recording under way. While it lives Trice only listens (ADR 0003).
pub(super) struct Watching {
    recorder: Recorder,
}

/// What the user's words ask for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Wish {
    /// Start watching.
    Start,
    /// Stop watching, and keep the job under `name` if one was given.
    Stop { name: Option<String> },
    /// Do the saved job `job` once for each row of values.
    Repeat {
        /// Which of the saved jobs.
        job: usize,
        /// One row of values per run.
        rows: Vec<Vec<String>>,
    },
}

/// Lowercase words only, so "Done!" and "done" read alike.
fn plain(text: &str) -> String {
    let words: Vec<String> = text
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect();
    words.join(" ")
}

/// What `text` asks for, given the saved `jobs` and whether Trice is
/// watching. Only watching is stopped, and only when not watching does
/// anything start or repeat.
pub(super) fn wish(text: &str, jobs: &[Demonstration], watching: bool) -> Option<Wish> {
    let plain_text = plain(text);
    if watching {
        let stops = [
            "done",
            "i m done",
            "stop watching",
            "that s it",
            "that is it",
        ];
        if !stops.iter().any(|stop| plain_text.starts_with(stop)) {
            return None;
        }
        let lower = text.to_lowercase();
        let name = ["call it ", "called ", "name it "]
            .iter()
            .find_map(|marker| lower.split_once(marker).map(|(_, rest)| rest.trim()))
            .map(|name| name.trim_end_matches(['.', '!']).to_owned())
            .filter(|name| !name.is_empty());
        return Some(Wish::Stop { name });
    }
    let starts = [
        "watch how i do",
        "watch me",
        "watch this",
        "watch what i do",
    ];
    if starts.iter().any(|start| plain_text.starts_with(start)) {
        return Some(Wish::Start);
    }
    let asks = ["do ", "run ", "now do ", "repeat ", "again "];
    if !asks.iter().any(|ask| plain_text.starts_with(ask)) {
        return None;
    }
    // The longest name that the words contain, else the newest job for
    // "do the rest".
    let named = jobs
        .iter()
        .enumerate()
        .filter(|(_, job)| !plain(&job.name).is_empty() && plain_text.contains(&plain(&job.name)))
        .max_by_key(|(_, job)| plain(&job.name).len())
        .map(|(i, _)| i);
    let job = named.or_else(|| {
        let rest = plain_text.contains("the rest") || plain_text.contains("same way");
        (rest && !jobs.is_empty()).then(|| jobs.len() - 1)
    })?;
    let values = text
        .split_once(':')
        .map(|(_, values)| values)
        .or_else(|| text.split_once(" with ").map(|(_, values)| values))
        .or_else(|| text.split_once(" for ").map(|(_, values)| values))
        .unwrap_or_default();
    Some(Wish::Repeat {
        job,
        rows: rows(values),
    })
}

fn folder(paths: &Paths) -> PathBuf {
    paths.root.join("watched")
}

/// A file name for a job: its words, lowercase, joined by dashes.
fn file_name(name: &str) -> String {
    let slug = plain(name).replace(' ', "-");
    format!("{}.json", if slug.is_empty() { "job" } else { &slug })
}

/// Keeps `demo` in the folder, replacing a job of the same name.
fn save(folder: &Path, demo: &Demonstration) -> std::io::Result<()> {
    fs::create_dir_all(folder)?;
    let json = serde_json::to_string_pretty(demo).map_err(std::io::Error::other)?;
    fs::write(folder.join(file_name(&demo.name)), json)
}

/// The saved jobs, oldest first; a file that does not read is left out.
fn load(folder: &Path) -> Vec<Demonstration> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut found: Vec<(std::time::SystemTime, Demonstration)> = entries
        .flatten()
        .filter_map(|entry| {
            let made = entry.metadata().ok()?.modified().ok()?;
            let text = fs::read_to_string(entry.path()).ok()?;
            Some((made, serde_json::from_str(&text).ok()?))
        })
        .collect();
    found.sort_by_key(|(made, _)| *made);
    found.into_iter().map(|(_, demo)| demo).collect()
}

/// A name for a job the user did not name: the first words they said, else
/// the app.
fn name_for(demo: &Demonstration) -> String {
    let said = demo
        .steps
        .iter()
        .find_map(|step| step.said.as_deref())
        .or(demo.notes.first().map(String::as_str));
    match said {
        Some(said) => said
            .split_whitespace()
            .take(5)
            .collect::<Vec<_>>()
            .join(" "),
        None => format!("{} job", demo.app),
    }
}

// ---- Doing a job again ----

/// What replay needs of the desktop: a fresh look at an app's window, and
/// the two things it does.
trait Hands {
    fn look(&self, app: &str) -> Result<Look, String>;
    fn click(&self, number: u32) -> Result<(), String>;
    fn type_into(&self, number: u32, text: &str) -> Result<(), String>;
}

impl<T: trice_verbs::Desktop> Hands for T {
    fn look(&self, app: &str) -> Result<Look, String> {
        trice_verbs::Desktop::look(self, Some(app))
    }

    fn click(&self, number: u32) -> Result<(), String> {
        trice_verbs::Desktop::click(self, number).map(|_| ())
    }

    fn type_into(&self, number: u32, text: &str) -> Result<(), String> {
        trice_verbs::Desktop::type_into(self, number, text).map(|_| ())
    }
}

/// Where a replay stopped and why.
#[derive(Debug, PartialEq, Eq)]
struct Stopped {
    /// Rows done completely.
    done: usize,
    why: String,
}

/// Does `demo` once for each row. Every row is checked against the job
/// before anything is touched. Each step finds its control in a fresh look
/// and checks it is there, enabled, and a field where text goes; a step
/// that may send or delete asks through `ask` (ADR 0018). The first thing
/// that does not hold ends the run, with what was done up to then.
fn run(
    hands: &dyn Hands,
    demo: &Demonstration,
    rows: &[Vec<String>],
    ask: &Ask,
    patience: Duration,
    mut progress: impl FnMut(&str),
) -> Result<usize, Stopped> {
    let plans = rows
        .iter()
        .map(|row| demo.plan(row))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|why| Stopped {
            done: 0,
            why: why.to_string(),
        })?;
    let words = demo.describe();
    for (done, plan) in plans.iter().enumerate() {
        for step in plan {
            progress(&format!(
                "Row {} of {}: {}",
                done + 1,
                plans.len(),
                words[step.step]
            ));
            do_step(hands, step, ask, patience).map_err(|why| Stopped { done, why })?;
        }
    }
    Ok(plans.len())
}

fn do_step(hands: &dyn Hands, step: &Planned, ask: &Ask, patience: Duration) -> Result<(), String> {
    let anchor = &step.anchor;
    if step.act == Act::Yours {
        return Err(format!(
            "The next step is yours, a field that may take a password: the {} in {}. \
             Do it, and Trice stops here.",
            anchor.control, anchor.app
        ));
    }
    let until = Instant::now() + patience;
    let (look, number) = loop {
        let look = hands.look(&anchor.app)?;
        match locate(&look, step) {
            Ok(number) => break (look, number),
            Err(Missing::Gone) if Instant::now() < until => thread::sleep(GLANCE.min(patience)),
            Err(missing) => return Err(missing.said(anchor)),
        }
    };
    if let (Act::Click | Act::Choose, Some(control)) = (step.act, look.control(number)) {
        let class = match trice_core::reach(trice_core::Operation::Click(control)) {
            trice_core::Reach::Own => None,
            trice_core::Reach::Others => Some(ActionClass::Shared),
            trice_core::Reach::ForGood | trice_core::Reach::Unknown => {
                Some(ActionClass::Irreversible)
            }
        };
        if let Some(class) = class {
            let consent = Consent {
                question: format!("Use the {}?", control.called()),
                consequence: "It may send or share something, or change something for good.".into(),
                act: "Use it".into(),
                class,
                exact: None,
                outside: false,
                changeable: None,
                changed: Default::default(),
            };
            if !ask(&consent) {
                return Err("You said no, so Trice stopped there.".into());
            }
        }
    }
    match (step.act, step.text.as_deref()) {
        (Act::Type { .. }, Some(text)) => hands.type_into(number, text)?,
        _ => hands.click(number)?,
    }
    if let Some(title) = &step.expect {
        let want = title.to_lowercase();
        let until = Instant::now() + patience;
        while !hands
            .look(&anchor.app)
            .is_ok_and(|look| look.title.to_lowercase().contains(&want))
        {
            if Instant::now() >= until {
                return Err(format!("The window “{title}” did not open."));
            }
            thread::sleep(GLANCE.min(patience));
        }
    }
    Ok(())
}

// ---- The gesture's side ----

impl Gesture {
    /// Handles `text` if it is about watching or repeating a watched job;
    /// false when it is for the model.
    pub(super) fn watched(&mut self, text: &str) -> bool {
        let jobs = load(&folder(&self.paths));
        match wish(text, &jobs, self.watching.is_some()) {
            None => false,
            Some(Wish::Start) => {
                self.start_watching();
                true
            }
            Some(Wish::Stop { name }) => {
                self.stop_watching(name);
                true
            }
            Some(Wish::Repeat { job, rows }) => {
                self.repeat(jobs[job].clone(), rows, text);
                true
            }
        }
    }

    /// Words spoken while watching: they stop it, or are kept with the step
    /// they were said at.
    pub(super) fn heard_while_watching(&mut self, text: &str) {
        match wish(text, &[], true) {
            Some(Wish::Stop { name }) => self.stop_watching(name),
            _ => {
                if let Some(watching) = &self.watching {
                    watching.recorder.say(text);
                }
                self.island.show(&View::Watching);
            }
        }
    }

    fn start_watching(&mut self) {
        self.close_panel();
        match Recorder::start() {
            Ok(recorder) => {
                self.watching = Some(Watching { recorder });
                self.island.show(&View::Watching);
            }
            Err(why) => self.island.show(&View::Problem {
                text: &why,
                fix: "Ask for the job in words instead.",
                key: false,
            }),
        }
    }

    /// Ends watching and keeps what was seen as a demonstration.
    pub(super) fn stop_watching(&mut self, name: Option<String>) {
        let Some(watching) = self.watching.take() else {
            return;
        };
        let events = watching.recorder.finish();
        let (mark, label, took) =
            match Demonstration::from_events(name.as_deref().unwrap_or_default(), &events) {
                Ok(mut demo) => {
                    if demo.name.is_empty() {
                        demo.name = name_for(&demo);
                    }
                    let took = format!(
                        "{} steps, {} values per row",
                        demo.steps.len(),
                        demo.slots.len()
                    );
                    match save(&folder(&self.paths), &demo) {
                        Ok(()) => (
                            Mark::Inserted,
                            format!("Learned “{}”", demo.name),
                            Some(took),
                        ),
                        Err(why) => (Mark::Failed, format!("Could not keep it: {why}"), None),
                    }
                }
                Err(why) => (Mark::Nothing, why.to_string(), None),
            };
        self.island.show(&View::Outcome {
            mark,
            label: &label,
            took: took.as_deref(),
            next: None,
            learned: false,
        });
    }

    /// Does `demo` for `rows` on a thread of its own, after showing the
    /// steps and asking, if Trice has not done it before.
    fn repeat(&mut self, demo: Demonstration, rows: Vec<Vec<String>>, text: &str) {
        let Some(panel) = &mut self.panel else {
            return;
        };
        panel.answer = None;
        panel.actions.clear();
        panel.run = Run::default();
        panel.consent = None;
        self.questions += 1;
        panel.generation = self.questions;
        panel.question = text.to_owned();
        panel.asked = Instant::now();
        let generation = panel.generation;
        let autonomy = self.autonomy();
        let proxy = self.proxy.clone();
        if !autonomy.acts() {
            let _ = proxy.send_event(Event::Answered {
                generation,
                text: "Autonomy is set to look, so Trice does not do it. \
                       Here is what it would do:\n"
                    .to_owned()
                    + &demo.describe().join("\n"),
                actions: Vec::new(),
                credit: None,
                tokens: Default::default(),
                pace: Default::default(),
                run: Run::default(),
            });
            return;
        }
        let folder = folder(&self.paths);
        let forward = proxy.clone();
        let asking: Ask = std::sync::Arc::new(move |consent: &Consent| {
            let (reply, answer) = std::sync::mpsc::channel();
            let asked = Event::Asked {
                generation,
                consent: consent.clone(),
                reply,
            };
            forward.send_event(asked).is_ok()
                && answer
                    .recv()
                    .is_ok_and(|approval| approval.answers(consent))
        });
        let gated = {
            let asking = asking.clone();
            std::sync::Arc::new(move |consent: &Consent| {
                !autonomy.asks(consent.class) || asking(consent)
            }) as Ask
        };
        thread::Builder::new()
            .name("trice-watched".into())
            .spawn(move || {
                let said = repeated(&demo, &rows, &asking, &gated, &proxy, generation);
                let mut demo = demo;
                if said.1 {
                    demo.runs += 1;
                    let _ = save(&folder, &demo);
                }
                let _ = proxy.send_event(Event::Answered {
                    generation,
                    text: said.0,
                    actions: Vec::new(),
                    credit: None,
                    tokens: Default::default(),
                    pace: Default::default(),
                    run: Run::default(),
                });
            })
            .expect("the watched-job thread could not start");
        self.island.show(&View::Thinking);
    }
}

/// Shows the steps and asks if this is the first run, then runs. Returns
/// what to tell the user and whether the job was done.
fn repeated(
    demo: &Demonstration,
    rows: &[Vec<String>],
    first: &Ask,
    gated: &Ask,
    proxy: &tao::event_loop::EventLoopProxy<Event>,
    generation: u64,
) -> (String, bool) {
    if rows.is_empty() {
        let slots: Vec<&str> = demo.slots.iter().map(|s| s.label.as_str()).collect();
        return (
            format!(
                "Tell me the values for each row, in the order {}. Separate values with commas \
                 and rows with semicolons.",
                slots.join(", ")
            ),
            false,
        );
    }
    if demo.runs == 0 {
        let consent = Consent {
            question: format!("Do “{}” {}?", demo.name, times(rows.len())),
            consequence: format!(
                "Trice has not done this one before. It will: {}.",
                demo.describe().join("; ")
            ),
            act: "Do it".into(),
            class: ActionClass::Shared,
            exact: None,
            outside: false,
            changeable: None,
            changed: Default::default(),
        };
        if !first(&consent) {
            return ("Nothing done.".into(), false);
        }
    }
    let forward = proxy.clone();
    let hands = Desktop::new(
        None,
        Some(Box::new(move |chore| {
            forward.send_event(Event::Chore(chore)).is_ok()
        })),
    );
    let shown = |text: &str| {
        let line = Line::Step {
            text: text.to_owned(),
            state: Step::Running,
        };
        let _ = proxy.send_event(Event::Answering {
            generation,
            run: Run {
                lines: vec![line],
                ..Run::default()
            },
        });
    };
    match run(&hands, demo, rows, gated, PATIENCE, shown) {
        Ok(done) => (format!("Did “{}” {}.", demo.name, times(done)), true),
        Err(Stopped { done, why }) => (
            format!("Stopped after {} of {} rows. {why}", done, rows.len()),
            false,
        ),
    }
}

fn times(n: usize) -> String {
    match n {
        1 => "once".into(),
        n => format!("for {n} rows"),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::sync::Arc;

    use trice_core::{Anchor, Control, Kind, State, Watched};

    use super::*;

    fn at(control: &str, name: &str) -> Anchor {
        Anchor {
            app: "Orders".into(),
            window: "Orders".into(),
            control: control.into(),
            name: name.into(),
            ..Anchor::default()
        }
    }

    fn demo() -> Demonstration {
        let events = [
            Watched::Typed {
                anchor: at("field", "Name"),
                text: "Anna".into(),
            },
            Watched::Typed {
                anchor: at("field", "City"),
                text: "Leipzig".into(),
            },
            Watched::Invoked {
                anchor: at("button", "Add"),
            },
        ];
        let mut demo = Demonstration::from_events("add customer", &events).unwrap();
        demo.runs = 1;
        demo
    }

    fn control(kind: Kind, name: &str, editable: bool) -> Control {
        Control {
            depth: 0,
            kind,
            role: String::new(),
            name: name.into(),
            value: None,
            state: State {
                enabled: true,
                editable,
                ..State::default()
            },
        }
    }

    /// A window with the three controls, writing down what was done to it.
    struct Window {
        controls: Vec<Control>,
        done: RefCell<Vec<String>>,
    }

    impl Window {
        fn orders() -> Self {
            Self {
                controls: vec![
                    control(Kind::Field, "Name", true),
                    control(Kind::Field, "City", true),
                    control(Kind::Button, "Add", false),
                ],
                done: RefCell::default(),
            }
        }
    }

    impl Hands for Window {
        fn look(&self, app: &str) -> Result<Look, String> {
            Ok(Look {
                app: app.into(),
                title: "Orders".into(),
                controls: self.controls.clone(),
                more: 0,
            })
        }

        fn click(&self, number: u32) -> Result<(), String> {
            self.done.borrow_mut().push(format!("click {number}"));
            Ok(())
        }

        fn type_into(&self, number: u32, text: &str) -> Result<(), String> {
            self.done.borrow_mut().push(format!("type {number} {text}"));
            Ok(())
        }
    }

    fn yes() -> Ask {
        Arc::new(|_| true)
    }

    fn two_rows() -> Vec<Vec<String>> {
        rows("Ben Roth, Bonn; Eva Lutz, Köln")
    }

    #[test]
    fn a_job_runs_once_for_each_row_in_order() {
        let window = Window::orders();
        let done = run(
            &window,
            &demo(),
            &two_rows(),
            &yes(),
            Duration::ZERO,
            |_| {},
        );
        assert_eq!(done, Ok(2));
        assert_eq!(
            *window.done.borrow(),
            [
                "type 1 Ben Roth",
                "type 2 Bonn",
                "click 3",
                "type 1 Eva Lutz",
                "type 2 Köln",
                "click 3"
            ]
        );
    }

    #[test]
    fn a_wrong_row_stops_the_run_before_anything_is_done() {
        let window = Window::orders();
        let rows = rows("Ben Roth, Bonn; Eva Lutz");
        let stopped = run(&window, &demo(), &rows, &yes(), Duration::ZERO, |_| {}).unwrap_err();
        assert_eq!(stopped.done, 0);
        assert!(stopped.why.contains("2 values"), "{}", stopped.why);
        assert!(window.done.borrow().is_empty());
    }

    #[test]
    fn a_missing_control_stops_the_run_and_says_where() {
        let mut window = Window::orders();
        window.controls.pop();
        let stopped = run(
            &window,
            &demo(),
            &two_rows(),
            &yes(),
            Duration::ZERO,
            |_| {},
        )
        .unwrap_err();
        assert_eq!(stopped.done, 0);
        assert!(stopped.why.contains("button “Add”"), "{}", stopped.why);
        assert_eq!(window.done.borrow().len(), 2);
    }

    #[test]
    fn a_step_that_may_send_asks_and_no_ends_the_run() {
        let events = [Watched::Invoked {
            anchor: at("button", "Send"),
        }];
        let demo = Demonstration::from_events("send", &events).unwrap();
        let mut window = Window::orders();
        window.controls = vec![control(Kind::Button, "Send", false)];
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        let kept = Arc::clone(&asked);
        let no: Ask = Arc::new(move |consent| {
            kept.lock().unwrap().push(consent.class);
            false
        });
        let stopped = run(&window, &demo, &[vec![]], &no, Duration::ZERO, |_| {}).unwrap_err();
        assert!(stopped.why.contains("said no"));
        assert_eq!(*asked.lock().unwrap(), [ActionClass::Shared]);
        assert!(window.done.borrow().is_empty());
    }

    #[test]
    fn a_password_step_is_left_to_the_user() {
        let events = [
            Watched::Typed {
                anchor: at("field", "Password"),
                text: "secret".into(),
            },
            Watched::Invoked {
                anchor: at("button", "Add"),
            },
        ];
        let demo = Demonstration::from_events("login", &events).unwrap();
        let window = Window::orders();
        let stopped = run(&window, &demo, &[vec![]], &yes(), Duration::ZERO, |_| {}).unwrap_err();
        assert!(stopped.why.contains("yours"), "{}", stopped.why);
        assert!(window.done.borrow().is_empty());
    }

    #[test]
    fn progress_names_the_row_and_the_step() {
        let window = Window::orders();
        let mut seen = Vec::new();
        run(
            &window,
            &demo(),
            &two_rows(),
            &yes(),
            Duration::ZERO,
            |text| {
                seen.push(text.to_owned());
            },
        )
        .unwrap();
        assert_eq!(seen[0], "Row 1 of 2: Type the Name into the field “Name”");
        assert_eq!(seen.len(), 6);
    }

    #[test]
    fn the_words_start_stop_and_repeat() {
        let jobs = [demo()];
        assert_eq!(
            wish("Watch how I do this one", &jobs, false),
            Some(Wish::Start)
        );
        assert_eq!(wish("Watch how I do this one", &jobs, true), None);
        assert_eq!(
            wish("Done, call it add customer.", &jobs, true),
            Some(Wish::Stop {
                name: Some("add customer".into())
            })
        );
        assert_eq!(wish("done", &jobs, true), Some(Wish::Stop { name: None }));
        assert_eq!(wish("done", &jobs, false), None);
        assert_eq!(
            wish(
                "Do add customer for Ben Roth, Bonn; Eva Lutz, Köln",
                &jobs,
                false
            ),
            Some(Wish::Repeat {
                job: 0,
                rows: two_rows()
            })
        );
        assert_eq!(
            wish("Now do the rest: Tom, Ulm", &jobs, false),
            Some(Wish::Repeat {
                job: 0,
                rows: vec![vec!["Tom".into(), "Ulm".into()]]
            })
        );
        assert_eq!(wish("Open Spotify", &jobs, false), None);
        assert_eq!(wish("Do the dishes", &[], false), None);
    }

    #[test]
    fn jobs_are_kept_as_plain_files() {
        let dir = std::env::temp_dir().join(format!("trice-watched-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        assert!(load(&dir).is_empty());
        save(&dir, &demo()).unwrap();
        assert!(dir.join("add-customer.json").exists());
        assert_eq!(load(&dir), [demo()]);
        let _ = fs::remove_dir_all(&dir);
    }
}

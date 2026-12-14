//! The gesture loop.
//!
//! Hold the key and speak, or tap it and type: Trice does what was said.
//! The Island opens a panel where Trice first says what it will do, then
//! shows each step as the model runs verbs, such as opening an app or
//! typing text where the user was working, and ends with what happened.
//! An answer in words can be sent to the app the user came from. Every
//! finished gesture is logged, and so is what the user then did with text
//! Trice typed, once Trice sees it; that text is written the way the
//! conventions learned from the log say.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use tao::event::{Event as LoopEvent, StartCause};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use trice_core::part::is_marker;
use trice_core::{
    Action, Autonomy, Check, Conventions, Episode, Gate, LearnedPath, LearnedPaths, Log, Origin,
    Outcome, Pace, Place, Reaction, Status, Tokens, Trail, Verdict, gate,
};
use trice_core::{Grid, Look};
use trice_desktop::{Focus, Input, Selected, Shot, Typed, Window};
use trice_verbs::{Ask, Consent, Contract, Lasts, Screen, Step, Undo, Verbs};
use trice_voice::{Audio, Microphone, default_microphone};

use crate::answer::{Line, Provider, Question, Run, Unset};
use crate::insert::Inserter;
use crate::island::{
    Due, Island, Mark, Message, Offer, Planned, Reach, Secret, Teaching, View, escape,
};
use crate::learned;
use crate::plan::{self, Approval, Plan};
use crate::reaction::Reactions;
use crate::reminders::{Reminder, Reminders};
use crate::routines::{Clock, Due as RoutineDue, Queue, Routines};
use crate::{Paths, Result, download_model, load_model};
use crate::{background, servers, settings};

mod watched;

/// The gesture key unless `TRICE_HOTKEY` names another, such as "ctrl+alt+space".
const DEFAULT_HOTKEY: &str = "ctrl+shift+space";

/// A press shorter than this is a tap: it opens or closes the panel.
const MIN_HOLD: Duration = Duration::from_millis(250);

/// How often the bars take in the microphone's loudness.
const METER: Duration = Duration::from_millis(33);

/// Time for the app the user came from to take the keyboard back before
/// anything is typed into it.
const REFOCUS: Duration = Duration::from_millis(120);

/// Names a WAV file that stands in for the microphone, so the whole gesture
/// can be driven end to end without anyone speaking.
const REPLAY_VAR: &str = "TRICE_REPLAY_WAV";

/// Where a routine's request comes from, as the model hears it.
const ROUTINE_FROM: &str = "a routine the user set up; they may be away from the computer";

/// How long a routine waits for the user's answer to a question for
/// consent, while they may be away. After that the answer is no.
const ROUTINE_WAITS: Duration = Duration::from_secs(30 * 60);

/// The longest outcome the Island shows, in characters.
const LABEL: usize = 60;

/// Last words longer than this move to the panel, which stays open, since
/// the pill is on screen too briefly to read them.
const PANEL_OVER: usize = 40;

/// The panel shows examples of what to ask until the user has made this
/// many gestures.
const TEACH_FOR: u64 = 5;

/// The gesture key as people write it ("Ctrl+Shift+Space"), and parsed.
pub fn hotkey(paths: &Paths) -> Result<(String, HotKey)> {
    let spec = settings::get(paths, "TRICE_HOTKEY").unwrap_or_else(|| DEFAULT_HOTKEY.into());
    let hotkey = spec
        .parse()
        .map_err(|e| format!("TRICE_HOTKEY {spec:?} is not a hotkey: {e}"))?;
    Ok((key_name(&spec), hotkey))
}

/// How many gestures the log holds, as lines.
fn logged(log: &std::path::Path) -> u64 {
    use std::io::{BufRead, BufReader};
    std::fs::File::open(log).map_or(0, |file| BufReader::new(file).lines().count() as u64)
}

/// "ctrl+shift+space" as "Ctrl+Shift+Space".
fn key_name(spec: &str) -> String {
    spec.split('+')
        .map(|part| {
            let part = part.trim();
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().chain(chars).collect(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join("+")
}

pub fn run(paths: &Paths) -> Result {
    background::claim(paths)?;
    download_model(paths)?;
    let log = Log::open(&paths.log)?;
    let (spec, hotkey) = hotkey(paths)?;
    let replay = std::env::var_os(REPLAY_VAR).map(PathBuf::from);
    // A replayed file stands in for the microphone, so a machine without
    // one, such as a test runner, can still drive the gesture.
    let microphone = match (default_microphone(), &replay) {
        (Some(name), _) => name,
        (None, Some(_)) => "none".into(),
        (None, None) => return Err("no microphone is set as the default input".into()),
    };
    let provider = Provider::configured(paths).map(Arc::new);

    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
    let mut event_loop = EventLoopBuilder::<Event>::with_user_event().build();
    #[cfg(target_os = "macos")]
    {
        // An accessory app has no Dock icon and is not activated by showing
        // its window, so the user's app keeps the keyboard.
        use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
        event_loop.set_activation_policy(ActivationPolicy::Accessory);
        event_loop.set_activate_ignoring_other_apps(false);
    }
    // macOS lists Trice under Accessibility and asks the user to allow it.
    trice_desktop::may_type(true);
    let hotkeys = GlobalHotKeyManager::new()?;
    hotkeys.register(hotkey)?;
    let proxy = event_loop.create_proxy();
    let forward = proxy.clone();
    GlobalHotKeyEvent::set_event_handler(Some(move |event| {
        let _ = forward.send_event(Event::Hotkey(event));
    }));
    let forward = proxy.clone();
    let island = Island::new(&event_loop, move |message| {
        let _ = forward.send_event(Event::Island(message));
    })?;

    let forward = proxy.clone();
    let lost = proxy.clone();
    let reactions = Reactions::start(
        move |episode, reaction| {
            let _ = forward.send_event(Event::Reacted { episode, reaction });
        },
        move |episode, text| {
            let _ = lost.send_event(Event::Missing { episode, text });
        },
    );
    let forward = proxy.clone();
    let reminders = Arc::new(Reminders::start(paths.reminders.clone(), move |reminder| {
        let _ = forward.send_event(Event::Reminded(reminder));
    }));
    let forward = proxy.clone();
    let routines = Arc::new(Routines::start(
        paths.routines.clone(),
        Clock::system(),
        move |due| {
            let _ = forward.send_event(Event::Routine(due));
        },
    ));
    let forward = proxy.clone();
    let hands: Hands = Box::new(move |chore| forward.send_event(Event::Chore(chore)).is_ok());
    // A setting Trice does not understand is the background, not the
    // mouse and the keyboard (ADR 0039).
    let (place, place_note) = settings::place_safely(paths);
    if let Some(note) = &place_note {
        eprintln!("trice: {note}");
    }
    let screen = Arc::new(Screen::new(place, Lasts::Job));
    let desktop = Desktop::new(Some(Arc::clone(&reminders)), Some(hands))
        .with_routines(Arc::clone(&routines))
        .with_screen(Arc::clone(&screen));
    let verbs = match Verbs::builtin_cached(Arc::new(desktop), &paths.root.join("compiled")) {
        Ok(verbs) => {
            let keys: Arc<dyn servers::Keychain> = Arc::new(servers::System);
            let remotes = servers::load(paths, &keys);
            servers::refresh_later(paths, keys);
            Some(Arc::new(verbs.with_remotes(&remotes)))
        }
        Err(why) => {
            eprintln!("trice: the verbs could not be loaded, so answers only: {why}");
            None
        }
    };
    // A routine has verbs of its own: they never make more routines.
    let routine_verbs = verbs.as_ref().map(|verbs| {
        let desktop = routine_desktop(&reminders, proxy.clone());
        Arc::new(verbs.on(Arc::new(desktop)).without_routines())
    });

    let (conventions, learned) = learned::learn(paths, verbs.as_deref(), true)?;
    let mut gesture = Gesture {
        hotkey,
        key_name: spec.clone(),
        gestures: logged(&paths.log),
        reactions,
        conventions,
        learned,
        learning: 0,
        paths: paths.clone(),
        microphone: Microphone::new(),
        inserter: Inserter::new()?,
        transcriber: spawn_transcriber(paths, proxy.clone()),
        proxy,
        provider,
        verbs,
        routines,
        screen,
        place_told: place_note.is_some(),
        place_note,
        routine_verbs,
        queue: Queue::default(),
        routine: None,
        routine_runs: 0,
        questions: 0,
        consents: 0,
        undoable: None,
        due: Vec::new(),
        log,
        island,
        press: None,
        panel: None,
        replay,
        watching: None,
    };
    if let Some(file) = &gesture.replay {
        println!("Replaying {} instead of the microphone.", file.display());
    }
    println!("Microphone: {microphone}");
    println!(
        "Conventions: {} for dictation, {} for asks",
        gesture.conventions.iter().count(),
        gesture.conventions.actions().count()
    );
    match settings::autonomy(paths) {
        Ok(autonomy) => println!("Autonomy: {}", autonomy.name()),
        Err(why) => eprintln!("trice: {why}; Trice asks first"),
    }
    match &gesture.provider {
        Ok(provider) => println!("Model: {}", provider.model()),
        Err(unset) => println!("Model: none. {}", unset.text),
    }
    println!("Ready. Hold {spec} and say what to do, or tap it and type. Ctrl+C quits.");

    let failure_paths = paths.clone();
    event_loop.run(move |event, _, control_flow| {
        // The manager unregisters the hotkey when dropped; the loop owns it.
        let _ = &hotkeys;
        match event {
            LoopEvent::UserEvent(Event::ModelFailed(why)) => {
                let why = format!("the speech model could not be loaded: {why}");
                eprintln!("trice: {why}");
                background::record_failure(&failure_paths, &why);
                *control_flow = ControlFlow::ExitWithCode(1);
                return;
            }
            LoopEvent::UserEvent(event) => gesture.handle(event),
            LoopEvent::NewEvents(StartCause::ResumeTimeReached { .. }) => gesture.meter(),
            _ => return,
        }
        *control_flow = match gesture.press {
            Some(_) => ControlFlow::WaitUntil(Instant::now() + METER),
            None => ControlFlow::Wait,
        };
    })
}

enum Event {
    Hotkey(GlobalHotKeyEvent),
    Transcribed(Job, std::result::Result<String, String>),
    /// The speech model could not be loaded, so no gesture can work.
    ModelFailed(String),
    Island(Message),
    /// What the panel's question number `generation` has come to so far.
    Answering {
        generation: u64,
        run: Run,
    },
    /// The whole answer, with what the verbs looked up for it and who the
    /// data they found comes from.
    Answered {
        generation: u64,
        text: String,
        actions: Vec<Action>,
        credit: Option<String>,
        tokens: Tokens,
        pace: Pace,
        run: Run,
    },
    AnswerFailed {
        generation: u64,
        why: String,
    },
    /// The model did what the panel's question number `generation` asked
    /// with verbs, at least one of which worked.
    Acted {
        generation: u64,
        timing: Timing,
        question: String,
        actions: Vec<Action>,
        /// Whether a convention chose them, rather than the model.
        by_convention: bool,
        /// The learned path that chose them, rather than the model.
        path: Option<u64>,
        /// What they changed, so it can be undone.
        undo: Undo,
        /// The model's last words, or why it stopped.
        ended: std::result::Result<String, String>,
        /// What Trice found when it checked the result itself.
        check: Option<Check>,
        /// What the model read and wrote for it.
        tokens: Tokens,
        /// Where the time of the request went.
        pace: Pace,
        /// What the user saw of it.
        run: Run,
    },
    /// A verb needs the event loop: to type, to press keys, or to know
    /// where the user was working.
    Chore(Chore),
    /// The job of episode `episode` is being put back: the user said yes,
    /// or nothing stays.
    Undoing {
        episode: u64,
    },
    /// The user did not want the job put back as far as it can be; the
    /// panel `generation` offers it again.
    Kept {
        generation: u64,
    },
    /// Undoing the job that ended episode `episode` came to `said`.
    Undid {
        episode: u64,
        said: std::result::Result<String, String>,
    },
    /// The panel's question number `generation` led to an effect that
    /// needs the user's consent; `reply` carries their answer to it.
    Asked {
        generation: u64,
        consent: Consent,
        reply: mpsc::Sender<Approval>,
    },
    /// The panel's question number `generation` ended with steps that wait
    /// for the user's yes; `reply` carries their answer to the whole plan.
    Planned {
        generation: u64,
        consents: Vec<Consent>,
        reply: mpsc::Sender<Approval>,
    },
    /// A reminder came due.
    Reminded(Reminder),
    /// A routine came due.
    Routine(RoutineDue),
    /// What routine run `id` has come to so far.
    Routining {
        id: u64,
        run: Run,
    },
    /// Routine run `id` needs the user's consent; `reply` carries their
    /// answer.
    RoutineAsked {
        id: u64,
        consent: Consent,
        reply: mpsc::Sender<Approval>,
    },
    /// Nobody answered routine run `id`'s question in time.
    RoutineUnasked {
        id: u64,
    },
    /// Routine run `id` is over.
    Routined {
        id: u64,
        done: Done,
    },
    /// What the user did with the text of the episode that started at
    /// `episode`.
    Reacted {
        episode: u64,
        reaction: Reaction,
    },
    /// The text of the episode that started at `episode` never showed up
    /// in the field it was typed into.
    Missing {
        episode: u64,
        text: String,
    },
    /// The conventions learned again, by learning number `generation`.
    Learned {
        generation: u64,
        conventions: Conventions,
        paths: LearnedPaths,
    },
}

/// The key is down.
struct Press {
    at: Instant,
    unix_ms: u64,
    /// The app the user was in, read at the press; `None` while the panel
    /// is open, since the panel already knows.
    focus: Option<Focus>,
    /// What the user had selected there.
    selection: Selection,
}

/// What the user had selected when they pressed the key, read on a thread
/// of its own, since an app that hangs would stall the reading.
#[derive(Default)]
struct Selection {
    reading: Option<thread::JoinHandle<Option<Selected>>>,
    read: Option<Selected>,
}

impl Selection {
    /// Starts reading what is selected in the app that has the keyboard.
    fn read() -> Self {
        let reading = thread::Builder::new()
            .name("trice-selection".into())
            .spawn(trice_desktop::selected)
            .ok();
        Self {
            reading,
            read: None,
        }
    }

    /// What was selected, once it has been read.
    fn get(&mut self) -> Option<&Selected> {
        if let Some(reading) = self.reading.take() {
            self.read = reading.join().ok().flatten();
        }
        self.read.as_ref()
    }
}

/// When and where a gesture happened, as the episode records it.
struct Timing {
    started_unix_ms: u64,
    /// The app the gesture was made in.
    app: Option<String>,
    held: Duration,
    released: Instant,
}

/// Speech waiting for the transcriber, and where its text goes.
struct Job {
    audio: Audio,
    timing: Timing,
    into_panel: bool,
    /// The app the user was in, for speech made outside the panel.
    focus: Option<Focus>,
    selection: Selection,
}

/// The open panel.
struct Panel {
    /// The app the panel was opened from, where its jobs act.
    focus: Option<Focus>,
    /// What the user had selected there, which goes along with every
    /// question of the panel.
    selection: Selection,
    started_unix_ms: u64,
    /// The number of the panel's latest question, so a late answer to an
    /// earlier one is ignored; 0 before the first.
    generation: u64,
    /// The latest question, and the answer to it once one came.
    question: String,
    /// When the latest question was asked: sent, or for speech, when the
    /// key was let go. What the user waits through is measured from here.
    asked: Instant,
    answer: Option<String>,
    /// What verbs looked up for the answer.
    actions: Vec<Action>,
    /// What the model read and wrote for the answer.
    tokens: Tokens,
    /// Where the time of the answer went.
    pace: Pace,
    /// What the user has seen of the latest question so far.
    run: Run,
    /// Words of Trice's own to show above it, such as that a setting was
    /// not understood.
    notice: Option<String>,
    /// What Trice asks consent for, if it does. Dropping it, as closing
    /// the panel does, says no.
    consent: Option<Asking>,
}

impl Panel {
    /// Puts the notice, if there is one, before what the run says.
    fn show_notice(&mut self) {
        if let Some(text) = self.notice.clone() {
            self.run.lines.insert(0, Line::Said { text });
        }
    }
}

/// An action the panel offers to undo (ADR 0015).
struct Undoable {
    /// The episode it ended, named by when it started.
    episode: u64,
    /// What it did, as its verbs reported it.
    said: String,
    /// What it changed.
    undo: Undo,
    /// When it was done.
    at: Instant,
}

/// How long after an action the panel offers to undo it.
const UNDO_FOR: Duration = Duration::from_secs(10 * 60);

/// The routine that runs, as the Island shows it.
struct Running {
    id: u64,
    request: String,
    /// What Trice has said and done for it so far.
    run: Run,
    /// A question for consent that waits for the user, who may be away.
    waiting: Option<Waiting>,
    started_ms: u64,
    started: Instant,
}

/// A routine's question and where its answer goes.
struct Waiting {
    asking: Asking,
    consent: Consent,
}

/// A question for consent that waits for its answer.
struct Asking {
    id: u64,
    /// The question and its consequence, for the record.
    said: String,
    /// Where the user's answer goes.
    reply: mpsc::Sender<Approval>,
}

/// Brings `window` in front of the others, where keys reach it.
fn forward(window: &Window) -> std::result::Result<(), String> {
    if !window.bring_forward() {
        return Err(format!(
            "{} could not be brought to the front.",
            window.look().app
        ));
    }
    thread::sleep(FORWARD);
    Ok(())
}

/// What came of a question the model, or a convention, acted on.
struct Done {
    actions: Vec<Action>,
    /// Whether a convention chose them, rather than the model.
    by_convention: bool,
    /// The learned path that chose them, rather than the model.
    path: Option<u64>,
    /// What they changed, so it can be undone.
    undo: Undo,
    /// The model's last words, or why it stopped.
    ended: std::result::Result<String, String>,
    /// What Trice found when it checked the result itself.
    check: Option<Check>,
    /// What the model read and wrote for it.
    tokens: Tokens,
    /// Where the time of the request went.
    pace: Pace,
    /// What the user saw of it.
    run: Run,
}

/// How a gesture without text ended, for the log and for the Island.
struct Ending<'a> {
    outcome: Outcome,
    mark: Mark,
    label: &'a str,
    /// What the user can do about it.
    next: &'a str,
}

struct Gesture {
    hotkey: HotKey,
    /// The gesture key as people write it, for the Island to name.
    key_name: String,
    /// Gestures the log holds, to know whether the user is still new.
    gestures: u64,
    microphone: Microphone,
    inserter: Inserter,
    reactions: Reactions,
    conventions: Conventions,
    /// The paths learned from the model's checked work (ADR 0026).
    learned: LearnedPaths,
    /// How many times the conventions were learned again since start.
    learning: u64,
    /// Where Trice keeps its settings, read again for every question.
    paths: Paths,
    transcriber: mpsc::Sender<Job>,
    proxy: EventLoopProxy<Event>,
    provider: std::result::Result<Arc<Provider>, Unset>,
    /// What the model may do besides answering; `None` if they failed to load.
    verbs: Option<Arc<Verbs>>,
    /// Questions asked since start.
    questions: u64,
    /// Questions for consent asked since start.
    consents: u64,
    /// The latest action, while it can be undone from the panel.
    undoable: Option<Undoable>,
    /// Reminders that came due and are not yet seen: on the Island, or
    /// waiting for the gesture under way to end. What routines came to
    /// is among them.
    due: Vec<Reminder>,
    routines: Arc<Routines>,
    /// Where Trice works for the panel's jobs, and whether the screen is lent.
    screen: Arc<Screen>,
    /// What to tell the user, once, about a `TRICE_PLACE` Trice does not
    /// understand; it waits for the panel's next job.
    place_note: Option<String>,
    /// Whether the user was told of it.
    place_told: bool,
    /// What a routine may do: the verbs, without those that make routines.
    routine_verbs: Option<Arc<Verbs>>,
    /// Routines that came due and wait for the Island, and the one that runs.
    queue: Queue,
    /// The routine that runs.
    routine: Option<Running>,
    /// Routines run since start.
    routine_runs: u64,
    log: Log,
    island: Island,
    press: Option<Press>,
    panel: Option<Panel>,
    replay: Option<PathBuf>,
    /// The job the user is showing Trice, while they do (ADR 0034).
    watching: Option<watched::Watching>,
}

impl Gesture {
    fn handle(&mut self, event: Event) {
        match event {
            Event::Hotkey(event) if event.id == self.hotkey.id() => match event.state {
                HotKeyState::Pressed => self.down(),
                HotKeyState::Released => self.up(),
            },
            Event::Hotkey(_) | Event::ModelFailed(_) => {}
            Event::Transcribed(job, text) => self.transcribed(job, text),
            Event::Island(message) => self.message(message),
            Event::Answering { generation, run } => self.answering(generation, run),
            Event::Answered {
                generation,
                text,
                actions,
                credit,
                tokens,
                pace,
                run,
            } => {
                let used = (tokens, pace);
                self.answered(generation, text, actions, credit.as_deref(), used, run);
            }
            Event::AnswerFailed { generation, why } => self.answer_failed(generation, why),
            Event::Acted {
                generation,
                timing,
                question,
                actions,
                by_convention,
                path,
                undo,
                ended,
                check,
                tokens,
                pace,
                run,
            } => {
                let done = Done {
                    actions,
                    by_convention,
                    path,
                    undo,
                    ended,
                    check,
                    tokens,
                    pace,
                    run,
                };
                self.acted(generation, &timing, question, done);
            }
            Event::Chore(chore) => self.chore(chore),
            Event::Undoing { episode } => self.undoing(episode),
            Event::Kept { generation } => self.kept(generation),
            Event::Undid { episode, said } => self.undid(episode, said),
            Event::Reacted { episode, reaction } => self.reacted(episode, &reaction),
            Event::Missing { episode, text } => self.missing(episode, text),
            Event::Asked {
                generation,
                consent,
                reply,
            } => self.asked(generation, &consent, reply),
            Event::Planned {
                generation,
                consents,
                reply,
            } => self.planned(generation, &consents, reply),
            Event::Reminded(reminder) => self.reminded(reminder),
            Event::Routine(due) => {
                println!("trice: routine due: {}", due.routine.request);
                self.queue.push(due);
                self.start_routine();
            }
            Event::Routining { id, run } => self.routining(id, run),
            Event::RoutineAsked { id, consent, reply } => self.routine_asked(id, &consent, reply),
            Event::RoutineUnasked { id } => self.routine_unasked(id),
            Event::Routined { id, done } => self.routined(id, done),
            Event::Learned {
                generation,
                conventions,
                paths,
            } => self.learned(generation, conventions, paths),
        }
    }

    fn meter(&mut self) {
        if self.press.is_some() {
            self.island.level(self.microphone.level());
        }
    }

    fn down(&mut self) {
        if self.press.is_some() {
            return; // the key repeats while held
        }
        if self.routine_asks() {
            // What waits for the user comes first, wherever the Island was:
            // the question shows, and the key answers it.
            self.paint_routine();
            self.island.take_keyboard();
            return;
        }
        if self.island.idle() && self.routine.is_none() {
            // The reminders on the Island have been seen.
            self.due.clear();
        }
        self.microphone.start();
        let (focus, selection) = if self.panel.is_some() {
            self.island.show(&View::AskListening);
            (None, Selection::default())
        } else {
            self.island.show(&View::Listening);
            self.reactions.pressed();
            (Focus::current(), Selection::read())
        };
        self.press = Some(Press {
            at: Instant::now(),
            unix_ms: unix_ms(),
            focus,
            selection,
        });
    }

    fn up(&mut self) {
        let Some(press) = self.press.take() else {
            return;
        };
        let timing = Timing {
            started_unix_ms: press.unix_ms,
            app: press.focus.as_ref().map(|f| f.app().to_owned()),
            held: press.at.elapsed(),
            released: Instant::now(),
        };
        let audio = self.microphone.stop();
        let into_panel = self.panel.is_some();

        // A tap while watching is the same key again: it stops.
        if timing.held < MIN_HOLD && self.watching.is_some() {
            return self.stop_watching(None);
        }
        if timing.held < MIN_HOLD {
            return match into_panel {
                true => self.close_panel(),
                false => self.open_panel(press.focus, press.selection, press.unix_ms),
            };
        }
        let audio = match &self.replay {
            Some(file) => Audio::from_wav(file),
            None => audio,
        };
        let audio = match audio {
            Ok(audio) if audio.is_silent() => {
                let why = "the microphone picked up only silence; check that it is not muted";
                let ending = Ending {
                    outcome: Outcome::Failed(why.into()),
                    mark: Mark::Muted,
                    label: "No sound from the microphone",
                    next: "Check that it is not muted",
                };
                return self.conclude(&timing, ending, into_panel);
            }
            Ok(audio) => audio,
            Err(e) => {
                let ending = Ending {
                    outcome: Outcome::Failed(e.to_string()),
                    mark: Mark::Failed,
                    label: "Microphone unavailable",
                    next: "Check the microphone in your system settings",
                };
                return self.conclude(&timing, ending, into_panel);
            }
        };
        self.island.show(match into_panel {
            true => &View::Thinking,
            false => &View::Working,
        });
        let job = Job {
            audio,
            timing,
            into_panel,
            focus: press.focus,
            selection: press.selection,
        };
        if let Err(mpsc::SendError(job)) = self.transcriber.send(job) {
            let ending = Ending {
                outcome: Outcome::Failed("the transcriber stopped".into()),
                mark: Mark::Failed,
                label: "Speech model stopped",
                next: "Run trice doctor to check it",
            };
            self.conclude(&job.timing, ending, into_panel);
        }
    }

    fn transcribed(&mut self, job: Job, text: std::result::Result<String, String>) {
        let text = match text {
            Ok(text) if text.is_empty() => {
                let ending = Ending {
                    outcome: Outcome::Empty,
                    mark: Mark::Nothing,
                    label: "Didn't catch that",
                    next: "Hold the key while you speak",
                };
                return self.conclude(&job.timing, ending, job.into_panel);
            }
            Ok(text) => text,
            Err(e) => {
                let ending = Ending {
                    outcome: Outcome::Failed(e),
                    mark: Mark::Failed,
                    label: "Speech model failed",
                    next: "Run trice doctor to check it",
                };
                return self.conclude(&job.timing, ending, job.into_panel);
            }
        };
        if self.watching.is_some() {
            return self.heard_while_watching(&text);
        }
        if job.into_panel && self.panel.is_none() {
            return;
        }
        // Speech outside the panel is for Trice to carry out: the panel
        // opens with what was heard, and Trice gets to work.
        if self.panel.is_none() {
            self.open_panel(job.focus, job.selection, job.timing.started_unix_ms);
        }
        self.island.show(&View::AskText { text: &text });
        // Asked when the key was let go: what the user waits through
        // starts there, not when the speech became text.
        self.submit(text, job.timing.released);
    }

    /// Ends a gesture that produced no text: logs it, and shows it in the
    /// pill or, when the panel is open, in the panel.
    fn conclude(&mut self, timing: &Timing, ending: Ending, into_panel: bool) {
        if into_panel && self.panel.is_some() {
            let fix = match ending.mark {
                Mark::Muted => {
                    "Unmute it, or allow apps to use it in the privacy settings. Then hold the \
                     key and speak again."
                }
                _ => "Hold the key and speak again, or type instead.",
            };
            self.island.show(&View::Problem {
                text: ending.label,
                fix,
                key: false,
            });
        } else {
            self.island.show(&View::Outcome {
                mark: ending.mark,
                label: ending.label,
                took: None,
                next: Some(ending.next),
                learned: false,
            });
        }
        self.record(timing, String::new(), ending.outcome, into_panel);
    }

    fn message(&mut self, message: Message) {
        match message {
            Message::Submit { text } => self.submit(text, Instant::now()),
            Message::Dismiss => self.close_panel(),
            Message::Undo => self.undo(),
            Message::SaveKey { key } => self.save_key(&key),
            Message::Faded
                if self.panel.is_none() && self.press.is_none() && !self.island.idle() =>
            {
                self.rest()
            }
            Message::Faded => {}
            Message::Ready => self.island.loaded(),
            Message::Asking { id } => {
                if let Some(asking) = self.asking(id) {
                    println!("trice: asks: {}", asking.said);
                }
            }
            Message::Consent { id, given, changes } => {
                self.consented(id, Approval { given, changes })
            }
            Message::Size { height } => self.island.fit(height),
        }
    }

    /// Keeps the API key the panel was given, where `trice config set`
    /// keeps it, and asks the question again that found no model. The key
    /// goes nowhere else: it is not printed, logged or sent back.
    fn save_key(&mut self, key: &Secret) {
        let saved = !key.expose().trim().is_empty()
            && settings::set(&self.paths, "ANTHROPIC_API_KEY", key.expose()).is_ok();
        if saved {
            self.provider = Provider::configured(&self.paths).map(Arc::new);
            println!("Model: connected from the panel");
        } else {
            eprintln!("trice: the key from the panel was not saved");
        }
        self.island.key_saved(saved);
        let question = self.panel.as_ref().map(|panel| panel.question.clone());
        if saved && let Some(question) = question.filter(|question| !question.is_empty()) {
            self.submit(question, Instant::now());
        }
    }

    fn open_panel(&mut self, focus: Option<Focus>, mut selection: Selection, started_unix_ms: u64) {
        // The app tells what is selected only while it has the keyboard,
        // which the panel is about to take.
        selection.get();
        let app = focus
            .as_ref()
            .map(Focus::app)
            .unwrap_or_default()
            .to_owned();
        self.panel = Some(Panel {
            focus,
            selection,
            started_unix_ms,
            asked: Instant::now(),
            generation: 0,
            question: String::new(),
            answer: None,
            actions: Vec::new(),
            tokens: Tokens::default(),
            pace: Pace::default(),
            run: Run::default(),
            notice: None,
            consent: None,
        });
        let undo = self
            .undoable
            .as_ref()
            .filter(|undoable| undoable.at.elapsed() < UNDO_FOR)
            .map(|undoable| undoable.said.clone());
        let teaching = Teaching {
            hotkey: &self.key_name,
            examples: self.gestures < TEACH_FOR,
            learned: self.conventions.actions().count(),
        };
        self.island.ask(&app, undo.as_deref(), teaching);
    }

    /// Undoes the latest job, as the panel offered, on a thread of its
    /// own. If some of it cannot come back, the panel names that first and
    /// waits for the user's yes (ADR 0033).
    fn undo(&mut self) {
        let Some(verbs) = self.verbs.clone() else {
            return;
        };
        let Some(undoable) = self.undoable.as_ref() else {
            return;
        };
        let (episode, undo) = (undoable.episode, undoable.undo.clone());
        let generation = self.panel.as_ref().map_or(0, |panel| panel.generation);
        let proxy = self.proxy.clone();
        thread::Builder::new()
            .name("trice-undo".into())
            .spawn(move || {
                let plan = verbs.plan(&undo);
                if !plan.is_clear() {
                    let (reply, answer) = mpsc::channel();
                    let consent = plan.consent();
                    if proxy
                        .send_event(Event::Asked {
                            generation,
                            consent,
                            reply,
                        })
                        .is_err()
                        || !answer.recv().is_ok_and(|a| a.given)
                    {
                        let _ = proxy.send_event(Event::Kept { generation });
                        return;
                    }
                }
                let _ = proxy.send_event(Event::Undoing { episode });
                let said = verbs.undo(&undo);
                let _ = proxy.send_event(Event::Undid { episode, said });
            })
            .expect("the undo thread could not start");
    }

    /// Nothing was undone: the panel offers it again, if it is still there.
    fn kept(&mut self, generation: u64) {
        let (Some(panel), Some(undoable)) = (&self.panel, &self.undoable) else {
            return;
        };
        if panel.generation == generation {
            let app = panel.focus.as_ref().map(Focus::app).unwrap_or_default();
            let teaching = Teaching {
                hotkey: &self.key_name,
                examples: self.gestures < TEACH_FOR,
                learned: self.conventions.actions().count(),
            };
            self.island.ask(app, Some(&undoable.said), teaching);
        }
    }

    /// Undoing begins: the panel closes into the pill, as after an action.
    /// That the user wanted the job undone is their reaction to it, however
    /// undoing goes.
    fn undoing(&mut self, episode: u64) {
        if self.undoable.take_if(|u| u.episode == episode).is_none() {
            return;
        }
        if let Err(e) = self.log.react(episode, &Reaction::Undone) {
            eprintln!("trice: the log could not be written: {e}");
        }
        self.relearn();
        if let Some(panel) = self.panel.take() {
            let kept = self.island.has_keyboard();
            self.island.release();
            if kept && let Some(focus) = &panel.focus {
                focus.restore();
            }
        }
        self.island.show(&View::Working);
    }

    /// Undoing is done: the pill says what came of it, unless a new
    /// gesture has begun meanwhile.
    fn undid(&mut self, episode: u64, said: std::result::Result<String, String>) {
        println!(
            "  undone {episode}: {}",
            said.as_ref().unwrap_or_else(|why| why)
        );
        if self.panel.is_some() || self.press.is_some() {
            return;
        }
        let (mark, label) = match &said {
            Ok(done) => (Mark::Inserted, done),
            Err(why) => (Mark::Failed, why),
        };
        self.island.show(&View::Outcome {
            mark,
            label: &shorten(label, LABEL),
            took: None,
            next: None,
            learned: false,
        });
    }

    fn close_panel(&mut self) {
        let Some(panel) = self.panel.take() else {
            return;
        };
        if let Some(episode) = self.read(&panel) {
            self.log_episode(episode);
        }
        self.rest();
        if let Some(focus) = &panel.focus {
            focus.restore();
        }
    }

    /// Asks the user for consent in the panel, if the question it is for
    /// is still the panel's; otherwise the answer is no.
    fn asked(&mut self, generation: u64, consent: &Consent, reply: mpsc::Sender<Approval>) {
        let Some(panel) = &mut self.panel else {
            return;
        };
        if panel.generation != generation {
            return;
        }
        self.consents += 1;
        let id = self.consents;
        panel.consent = Some(Asking {
            id,
            said: format!("{} {}", consent.question, consent.consequence),
            reply,
        });
        self.island.show(&View::Consent {
            id,
            question: &consent.question,
            exact: consent.exact.as_deref(),
            consequence: &consent.consequence,
            act: &consent.act,
            reach: Reach::of(consent.class),
            change: Offer::of(consent),
            routine: false,
        });
        // Trice may have brought an app to the front; the answer is the
        // user's to give from the keyboard too.
        self.island.take_keyboard();
    }

    /// Shows the plan in the panel, if the question it is for is still the
    /// panel's; otherwise the answer is no. One yes or no covers all of it.
    fn planned(&mut self, generation: u64, consents: &[Consent], reply: mpsc::Sender<Approval>) {
        let Some(panel) = &mut self.panel else {
            return;
        };
        if panel.generation != generation {
            return;
        }
        self.consents += 1;
        let id = self.consents;
        let said: Vec<String> = (consents.iter())
            .map(|consent| format!("{} {}", consent.question, consent.consequence))
            .collect();
        panel.consent = Some(Asking {
            id,
            said: said.join(" "),
            reply,
        });
        self.island.show(&View::Plan {
            id,
            steps: consents.iter().map(Planned::from).collect(),
            act: &plan::button(consents),
        });
        self.island.take_keyboard();
    }

    /// The question for consent `id`, if it still waits for its answer.
    fn asking(&self, id: u64) -> Option<&Asking> {
        let panel = self.panel.as_ref().and_then(|panel| panel.consent.as_ref());
        let routine = (self.routine.as_ref())
            .and_then(|running| running.waiting.as_ref())
            .map(|waiting| &waiting.asking);
        panel
            .into_iter()
            .chain(routine)
            .find(|asking| asking.id == id)
    }

    /// The user answered the question `id`; the model goes on. An answer
    /// to a question that no longer waits reaches nothing.
    fn consented(&mut self, id: u64, approval: Approval) {
        let given = approval.given;
        let routine = (self.routine.as_mut())
            .filter(|running| running.waiting.as_ref().is_some_and(|w| w.asking.id == id))
            .and_then(|running| running.waiting.take());
        if let Some(waiting) = routine {
            println!(
                "trice: routine consent {}",
                if given { "given" } else { "refused" }
            );
            let _ = waiting.asking.reply.send(approval);
            self.count_needs();
            self.island.release();
            if self.press.is_none() && self.panel.is_none() {
                self.paint_routine();
            }
            return;
        }
        if self.asking(id).is_none() {
            return;
        }
        let Some(asking) = self.panel.as_mut().and_then(|panel| panel.consent.take()) else {
            return;
        };
        println!("trice: consent {}", if given { "given" } else { "refused" });
        let _ = asking.reply.send(approval);
        match &self.panel {
            Some(panel) if !panel.run.lines.is_empty() => self.island.show(&View::Answer {
                lines: &panel.run.lines,
                done: false,
                took: None,
                credit: None,
            }),
            _ => self.island.show(&View::Thinking),
        }
    }

    /// A reminder came due. A gesture under way, down to the note of how
    /// it ended, keeps the Island until it is over; otherwise the reminder
    /// shows at once, with any others not yet seen, until the next gesture.
    fn reminded(&mut self, reminder: Reminder) {
        println!("trice: reminder: {}", reminder.text);
        self.due.push(reminder);
        if self.press.is_none()
            && self.panel.is_none()
            && self.routine.is_none()
            && self.island.idle()
        {
            self.remind();
        }
    }

    /// The gesture is over: the Island shows the reminders that came due
    /// meanwhile, or hides.
    fn rest(&mut self) {
        if self.watching.is_some() {
            return self.island.show(&View::Watching);
        }
        match self.due.is_empty() {
            true => self.island.hide(),
            false => self.remind(),
        }
        // A routine that runs has the Island again, and the next waits no
        // longer.
        self.show_routine();
        self.start_routine();
    }

    fn remind(&mut self) {
        let due: Vec<Due> = self
            .due
            .iter()
            .map(|reminder| Due {
                text: reminder.text.clone(),
                at: reminder.time(),
            })
            .collect();
        self.island.release();
        self.island.show(&View::Reminders { due: &due });
    }

    /// Whether a routine's question is on the Island, the panel is not open
    /// and the question does not have the keyboard yet, so the key gives it
    /// the keyboard instead of starting a gesture. Once it has it, or while
    /// the question is not on screen, the key starts a gesture as always: a
    /// question that waits is reached through the count or by opening the
    /// panel, and never keeps the key from its work.
    fn routine_asks(&self) -> bool {
        self.panel.is_none()
            && self.needs_you() > 0
            && !self.island.idle()
            && !self.island.has_keyboard()
    }

    /// How many questions wait for the user: those a routine has asked and
    /// nobody has answered. The routines' own queue is all there is; a
    /// question of the panel is answered where the user is.
    fn needs_you(&self) -> usize {
        usize::from((self.routine.as_ref()).is_some_and(|running| running.waiting.is_some()))
    }

    /// Tells the Island the count of questions that wait.
    fn count_needs(&self) {
        self.island.needs(self.needs_you());
    }

    /// Starts the routine that waits longest, if nothing else has the
    /// Island: no gesture, and no routine that runs. The run goes on a
    /// thread of its own, as a gesture's does, with the user's autonomy.
    fn start_routine(&mut self) {
        let free = self.press.is_none()
            && self.panel.is_none()
            && self.routine.is_none()
            && self.island.idle();
        let routines = Arc::clone(&self.routines);
        let now = i64::try_from(unix_ms()).unwrap_or(i64::MAX);
        let Some(due) = self
            .queue
            .next(now, free, |routine| routines.keeps(routine))
        else {
            return;
        };
        self.routine_runs += 1;
        let id = self.routine_runs;
        let request = due.routine.request;
        println!("trice: routine: {request}");
        self.routine = Some(Running {
            id,
            request: request.clone(),
            run: Run::default(),
            waiting: None,
            started_ms: unix_ms(),
            started: Instant::now(),
        });
        self.paint_routine();
        let provider = match &self.provider {
            Ok(provider) => Arc::clone(provider),
            Err(unset) => {
                let done = Done {
                    actions: Vec::new(),
                    by_convention: false,
                    path: None,
                    undo: Undo::default(),
                    ended: Err(unset.text.into()),
                    check: None,
                    tokens: Tokens::default(),
                    pace: Pace::default(),
                    run: Run::default(),
                };
                return self.routined(id, done);
            }
        };
        let autonomy = self.autonomy();
        let verbs = match autonomy.acts() {
            true => self.routine_verbs.clone(),
            false => (self.routine_verbs.as_ref()).map(|verbs| Arc::new(verbs.finding_out())),
        };
        let proxy = self.proxy.clone();
        let forward = self.proxy.clone();
        // The user may be away: a question waits for them, and no answer
        // in time is no (ADR 0022).
        let ask: Ask = Arc::new(move |consent: &Consent| {
            if !consent.asks(autonomy) {
                return true;
            }
            let (reply, answer) = mpsc::channel();
            let asked = Event::RoutineAsked {
                id,
                consent: consent.clone(),
                reply,
            };
            if forward.send_event(asked).is_err() {
                return false;
            }
            let given = answer
                .recv_timeout(ROUTINE_WAITS)
                .is_ok_and(|approval| approval.answers(consent));
            if !given {
                let _ = forward.send_event(Event::RoutineUnasked { id });
            }
            given
        });
        thread::Builder::new()
            .name("trice-routine".into())
            .spawn(move || {
                let question = Question {
                    text: &request,
                    app: ROUTINE_FROM,
                    title: "",
                    selected: None,
                    plan: None,
                    autonomy,
                };
                let verbs = verbs.as_deref();
                let reply = provider.answer(&question, verbs, &ask, |run| {
                    let _ = proxy.send_event(Event::Routining {
                        id,
                        run: run.clone(),
                    });
                });
                let done = Done {
                    actions: reply.actions,
                    by_convention: false,
                    path: None,
                    undo: reply.undo,
                    ended: reply.text,
                    check: reply.check,
                    tokens: reply.tokens,
                    pace: reply.pace,
                    run: reply.run,
                };
                let _ = proxy.send_event(Event::Routined { id, done });
            })
            .expect("the routine thread could not start");
    }

    /// What routine run `id` has come to so far shows, unless a gesture
    /// has the Island.
    fn routining(&mut self, id: u64, run: Run) {
        let Some(running) = self.routine.as_mut().filter(|running| running.id == id) else {
            return;
        };
        running.run = run;
        if running.waiting.is_none() {
            self.show_routine();
        }
    }

    /// The routine's question for consent, which waits for the user, who
    /// may be away. It shows once nothing else has the Island.
    fn routine_asked(&mut self, id: u64, consent: &Consent, reply: mpsc::Sender<Approval>) {
        let Some(running) = self.routine.as_mut().filter(|running| running.id == id) else {
            return;
        };
        self.consents += 1;
        let said = format!("{} {}", consent.question, consent.consequence);
        println!("trice: routine asks: {said}");
        running.waiting = Some(Waiting {
            asking: Asking {
                id: self.consents,
                said,
                reply,
            },
            consent: consent.clone(),
        });
        self.count_needs();
        self.show_routine();
    }

    /// The question went unanswered: the routine goes on with a no.
    fn routine_unasked(&mut self, id: u64) {
        let Some(running) = self.routine.as_mut().filter(|running| running.id == id) else {
            return;
        };
        if running.waiting.take().is_none() {
            return;
        }
        println!("trice: routine: no answer in time, so no");
        self.count_needs();
        self.island.release();
        if self.press.is_none() && self.panel.is_none() {
            self.paint_routine();
        }
    }

    /// Shows the routine that runs, if nothing else has the Island.
    fn show_routine(&mut self) {
        if self.press.is_none() && self.panel.is_none() && self.island.idle() {
            self.paint_routine();
        }
    }

    /// Shows the routine that runs: its question, or what it says and does.
    fn paint_routine(&mut self) {
        let Some(running) = &self.routine else {
            return;
        };
        let title = format!("Routine: {}", running.request);
        match &running.waiting {
            Some(Waiting { asking, consent }) => {
                let question = format!(
                    "Routine \u{201c}{}\u{201d}: {}",
                    shorten(&running.request, 40),
                    consent.question
                );
                self.island.show(&View::Consent {
                    id: asking.id,
                    question: &question,
                    exact: consent.exact.as_deref(),
                    consequence: &consent.consequence,
                    act: &consent.act,
                    reach: Reach::of(consent.class),
                    change: Offer::of(consent),
                    routine: true,
                });
                self.island.allow_clicks();
            }
            None => {
                let mut lines = vec![Line::Said { text: title }];
                lines.extend(running.run.lines.iter().cloned());
                self.island.show_idle(&View::Answer {
                    lines: &lines,
                    done: false,
                    took: None,
                    credit: None,
                });
            }
        }
    }

    /// The routine is over: it is logged, and what came of it waits on the
    /// Island with the reminders until the user's next gesture.
    fn routined(&mut self, id: u64, done: Done) {
        let Some(running) = self.routine.take_if(|running| running.id == id) else {
            return;
        };
        self.queue.finished();
        self.count_needs();
        let Done {
            actions,
            undo,
            ended,
            check,
            tokens,
            pace,
            ..
        } = done;
        // What it did can be put back from the panel, unless the user's own
        // latest gesture is still offered (ADR 0033).
        if !undo.is_empty()
            && self
                .undoable
                .as_ref()
                .is_none_or(|u| u.at.elapsed() >= UNDO_FOR)
        {
            self.undoable = Some(Undoable {
                episode: running.started_ms,
                said: undo.said(),
                undo: undo.clone(),
                at: Instant::now(),
            });
        }
        let acted = !undo.is_empty()
            || actions.iter().any(|action| {
                action.done
                    && (self.verbs.as_deref())
                        .and_then(|verbs| verbs.contract(&action.verb))
                        .is_some_and(Contract::acts)
            });
        let words = ended
            .as_deref()
            .map(str::trim)
            .unwrap_or_default()
            .to_owned();
        let shortfall = check
            .as_ref()
            .filter(|check| check.verdict != Verdict::Done)
            .map(|check| match check.verdict {
                Verdict::NotDone => format!("not done yet: {}", check.why),
                _ => "could not tell whether it worked".to_owned(),
            });
        let said = match (&ended, shortfall) {
            (Err(why), _) => format!("stopped: {why}"),
            (_, Some(shortfall)) => shortfall,
            (_, None) if !words.is_empty() => words.clone(),
            _ => actions
                .iter()
                .map(|action| action.report.as_str())
                .collect::<Vec<_>>()
                .join(" "),
        };
        let answer = acted.then(|| closing(&ended, &words)).flatten();
        let outcome = match (&ended, acted) {
            (_, true) => Outcome::Acted,
            (Ok(_), false) => Outcome::Answered(words),
            (Err(why), false) => Outcome::Failed(why.clone()),
        };
        let episode = Episode {
            started_at_ms: running.started_ms,
            held_ms: 0,
            latency_ms: millis(running.started.elapsed()),
            app: None,
            asked: true,
            text: running.request.clone(),
            outcome,
            actions,
            by_convention: false,
            by_routine: true,
            reaction: None,
            answer,
            trail: Trail::default(),
            check,
            tokens,
            pace,
        };
        if let Err(e) = self.log.append(&episode) {
            eprintln!("trice: the log could not be written: {e}");
        }
        println!("{}", describe(&episode));
        let text = format!("{}: {said}", shorten(&running.request, 40));
        let at_ms = i64::try_from(unix_ms()).unwrap_or(i64::MAX);
        self.due.push(Reminder {
            at_ms,
            text: shorten(&text, 220),
        });
        self.island.release();
        if self.press.is_none() && self.panel.is_none() && self.island.idle() {
            self.remind();
        }
        self.start_routine();
    }

    /// Asks the model on a thread of its own; the answer streams back as
    /// events.
    fn submit(&mut self, text: String, asked: Instant) {
        if self.watched(&text) {
            return;
        }
        let read = self.panel.as_ref().and_then(|panel| self.read(panel));
        if let Some(episode) = read {
            self.log_episode(episode);
        }
        let Some(panel) = &mut self.panel else {
            return;
        };
        panel.answer = None;
        panel.actions.clear();
        panel.tokens = Tokens::default();
        panel.pace = Pace::default();
        panel.run = Run::default();
        // A new question says no to what the last one asked consent for.
        panel.consent = None;
        // Counted across panels, so an answer to a question from a panel
        // closed meanwhile never passes for one to the panel open now.
        self.questions += 1;
        panel.generation = self.questions;
        panel.question.clone_from(&text);
        panel.asked = asked;
        let selected = panel.selection.get().cloned();
        let generation = panel.generation;
        let (app, title) = panel
            .focus
            .as_ref()
            .map(|f| (f.app().to_owned(), f.title().to_owned()))
            .unwrap_or_default();
        let build = panel.focus.as_ref().and_then(|f| learned::build(f.build()));
        // Actions happen even if the panel closes before the answer is
        // done, so the thread carries what their episode needs.
        let timing = Timing {
            started_unix_ms: panel.started_unix_ms,
            app: panel.focus.as_ref().map(|f| f.app().to_owned()),
            held: Duration::ZERO,
            released: asked,
        };
        let autonomy = self.autonomy();
        self.begin_job();
        let notice = self.place_note.take();
        if let Some(panel) = self.panel.as_mut() {
            panel.notice = notice;
        }
        let plan = Plan::new(autonomy);
        let forward = self.proxy.clone();
        let ask: Ask = Arc::new(move |consent: &Consent| {
            if !consent.asks(autonomy) {
                return true;
            }
            let (reply, answer) = mpsc::channel();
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
        // Words the model always answered alike need no model (ADR 0014),
        // unless they are about a selection, which differs each time.
        if autonomy.acts()
            && selected.is_none()
            && let Some(runs) = self.conventional(&text)
        {
            return self.run_convention(generation, timing, text, runs, None, ask);
        }
        // So do the steps it learned from its own checked work (ADR 0026).
        if autonomy.acts()
            && let Some((runs, path)) = self.walked(&text, timing.app.as_deref(), build.as_deref())
        {
            return self.run_convention(generation, timing, text, runs, Some(path), ask);
        }
        let provider = match &self.provider {
            Ok(provider) => Arc::clone(provider),
            Err(unset) => {
                return self.island.show(&View::Problem {
                    text: unset.text,
                    fix: unset.fix,
                    key: unset.key,
                });
            }
        };
        let verbs = match autonomy.acts() {
            true => self.offering(&text, timing.app.as_deref(), build.as_deref()),
            false => self
                .verbs
                .as_ref()
                .map(|verbs| Arc::new(verbs.finding_out())),
        };
        let proxy = self.proxy.clone();
        self.island.show(&View::Thinking);
        thread::Builder::new()
            .name("trice-answer".into())
            .spawn(move || {
                let question = Question {
                    text: &text,
                    app: &app,
                    title: &title,
                    selected: selected.as_ref(),
                    autonomy,
                    plan: Some(&plan),
                };
                let verbs = verbs.as_deref();
                let showing = |run: &Run| {
                    let _ = proxy.send_event(Event::Answering {
                        generation,
                        run: run.clone(),
                    });
                };
                let mut reply = provider.answer(&question, verbs, &ask, showing);
                // What needs the user's yes is asked once, as a plan (ADR 0029).
                if let (Some(verbs), true) = (verbs, plan.waits()) {
                    let (answer, approval) = mpsc::channel();
                    let consents = plan.consents();
                    let shown = Event::Planned {
                        generation,
                        consents,
                        reply: answer,
                    };
                    let answered = match proxy.send_event(shown).is_ok() {
                        true => approval.recv().unwrap_or_default(),
                        false => Approval::default(),
                    };
                    let approved = answered.given;
                    plan.change(&answered.changes);
                    plan.resolve(&mut reply, verbs, approved, &ask);
                    let (actions, run, tokens) =
                        (&reply.actions, &mut reply.run, &mut reply.tokens);
                    let checked = match approved {
                        true => {
                            provider.check_plan(&question, verbs, actions, run, tokens, showing)
                        }
                        false => None,
                    };
                    reply.check = checked.or(reply.check);
                }
                // Something done, such as a page opened, stands even if the
                // words after it failed, as does what a failed verb changed;
                // something found is for the answer.
                let acted = !reply.undo.is_empty()
                    || reply.actions.iter().any(|action| {
                        action.done
                            && verbs
                                .and_then(|verbs| verbs.contract(&action.verb))
                                .is_some_and(Contract::acts)
                    });
                let _ = proxy.send_event(match reply.text {
                    ended if acted => Event::Acted {
                        generation,
                        timing,
                        question: text,
                        actions: reply.actions,
                        by_convention: false,
                        path: None,
                        undo: reply.undo,
                        ended,
                        check: reply.check,
                        tokens: reply.tokens,
                        pace: reply.pace,
                        run: reply.run,
                    },
                    Ok(text) => Event::Answered {
                        generation,
                        text,
                        credit: credit(verbs, &reply.actions),
                        actions: reply.actions,
                        tokens: reply.tokens,
                        pace: reply.pace,
                        run: reply.run,
                    },
                    Err(why) => Event::AnswerFailed { generation, why },
                });
            })
            .expect("the answer thread could not start");
    }

    /// The verbs and inputs an action convention runs for `asked`, if one
    /// holds and every verb in it may run through a convention without a
    /// word from the user.
    fn conventional(&self, asked: &str) -> Option<Vec<(String, String)>> {
        let verbs = self.verbs.as_deref()?;
        let convention = self.conventions.acting(asked)?;
        let may = |verb: &String| {
            verbs.contract(verb).is_some_and(|contract| {
                contract.acts() && gate(contract.class, Origin::Convention) == Gate::Run
            })
        };
        convention
            .runs
            .iter()
            .all(|(verb, _)| may(verb))
            .then(|| convention.runs.clone())
    }

    /// The verbs, and with them the grown verbs of learned paths that fit
    /// `asked` (ADR 0031), unless the user has forgotten the path since.
    fn offering(&self, asked: &str, app: Option<&str>, build: Option<&str>) -> Option<Arc<Verbs>> {
        let verbs = self.verbs.as_ref()?;
        let grown: Vec<_> = (self.learned.grown(asked, app, build).into_iter())
            .filter(|g| !learned::forgotten(&self.paths, g.path()))
            .collect();
        Some(match grown.is_empty() {
            true => Arc::clone(verbs),
            false => Arc::new(verbs.with_grown(&grown)),
        })
    }

    /// The verbs and inputs the active learned path for `asked` runs, and
    /// the path's id, if one matches, the user has not forgotten it since,
    /// and every verb in it may still run without a word from the user.
    fn walked(
        &self,
        asked: &str,
        app: Option<&str>,
        build: Option<&str>,
    ) -> Option<(Vec<(String, String)>, u64)> {
        let verbs = self.verbs.as_deref()?;
        let plan = self.learned.matching(asked, app, build)?;
        let may = plan
            .runs
            .iter()
            .all(|(verb, _)| learned::alone(verbs, verb));
        (may && !learned::forgotten(&self.paths, plan.path)).then_some((plan.runs, plan.path))
    }

    /// Runs, on a thread of its own, the actions an action convention or a
    /// learned `path` chose for the panel's question `generation`, and ends
    /// the question as the model's actions would. The first that fails ends
    /// the run.
    fn run_convention(
        &mut self,
        generation: u64,
        timing: Timing,
        question: String,
        runs: Vec<(String, String)>,
        path: Option<u64>,
        ask: Ask,
    ) {
        let Some(verbs) = self.verbs.clone() else {
            return;
        };
        let proxy = self.proxy.clone();
        self.island.show(&View::Thinking);
        thread::Builder::new()
            .name("trice-convention".into())
            .spawn(move || {
                let mut actions = Vec::new();
                let mut undo = Undo::default();
                for (verb, input) in runs {
                    let ran = verbs.run_asking(&verb, &input, Arc::clone(&ask));
                    undo.then(ran.undo);
                    let (report, done) = match ran.said {
                        Ok(report) => (report, true),
                        Err(why) => (why, false),
                    };
                    actions.push(Action {
                        verb,
                        input,
                        report,
                        done,
                        changed: false,
                    });
                    if !done {
                        break;
                    }
                }
                let _ = proxy.send_event(Event::Acted {
                    generation,
                    timing,
                    question,
                    actions,
                    by_convention: true,
                    path,
                    undo,
                    ended: Ok(String::new()),
                    check: None,
                    tokens: Tokens::default(),
                    pace: Pace::default(),
                    run: Run::default(),
                });
            })
            .expect("the convention thread could not start");
    }

    /// The episode of the panel's answer in words, which the user read and
    /// is done with; none if there is no answer.
    fn read(&self, panel: &Panel) -> Option<Episode> {
        let answer = panel.answer.clone()?;
        let timing = Timing {
            started_unix_ms: panel.started_unix_ms,
            app: panel.focus.as_ref().map(|f| f.app().to_owned()),
            held: Duration::ZERO,
            released: panel.asked,
        };
        let mut episode = self.episode(
            &timing,
            panel.question.clone(),
            Outcome::Answered(answer),
            true,
        );
        episode.actions.clone_from(&panel.actions);
        episode.tokens = panel.tokens;
        Some(episode)
    }

    fn current(&mut self, generation: u64) -> Option<&mut Panel> {
        self.panel
            .as_mut()
            .filter(|panel| panel.generation == generation)
    }

    fn answering(&mut self, generation: u64, run: Run) {
        let Some(panel) = self.panel.as_mut().filter(|p| p.generation == generation) else {
            return;
        };
        panel.run = run;
        panel.show_notice();
        // A question for consent stays until it is answered.
        if panel.consent.is_none() {
            self.island.show(&View::Answer {
                lines: &panel.run.lines,
                done: false,
                took: None,
                credit: None,
            });
        }
    }

    fn answered(
        &mut self,
        generation: u64,
        text: String,
        actions: Vec<Action>,
        credit: Option<&str>,
        used: (Tokens, Pace),
        run: Run,
    ) {
        let Some(panel) = self.panel.as_mut().filter(|p| p.generation == generation) else {
            return;
        };
        if text.is_empty() {
            return self.island.show(&View::Problem {
                text: "The model sent back nothing.",
                fix: "Ask again, perhaps in other words.",
                key: false,
            });
        }
        panel.answer = Some(text);
        panel.actions = actions;
        (panel.tokens, panel.pace) = used;
        panel.run = run;
        panel.show_notice();
        let took = worked(panel);
        self.island.show(&View::Answer {
            lines: &panel.run.lines,
            done: true,
            took: took.as_deref(),
            credit,
        });
    }

    fn answer_failed(&mut self, generation: u64, why: String) {
        if self.current(generation).is_none() {
            return;
        }
        let fix = format!("{}. Ask again in a moment.", capitalise(&escape(&why)));
        self.island.show(&View::Problem {
            text: "Couldn't get an answer.",
            fix: &fix,
            key: false,
        });
    }

    /// The model, or a convention, did what was asked. If the question is
    /// still the panel's, the panel's work is done: it closes into a short
    /// note of what happened, and the keyboard stays where the action put
    /// it, such as in an app it opened. Last words too long for that note,
    /// or a model that stopped part way, keep the panel open with all it
    /// did, while it still has the keyboard to be closed with. The episode
    /// is logged either way.
    fn acted(&mut self, generation: u64, timing: &Timing, question: String, done: Done) {
        let Done {
            actions,
            by_convention,
            path,
            undo,
            ended,
            check,
            tokens,
            pace,
            mut run,
        } = done;
        // What the model read, for learning to keep out what could carry
        // instructions (ADR 0026). Where the window is gone, nothing is known.
        let trail = self
            .panel
            .as_ref()
            .filter(|panel| panel.generation == generation)
            .and_then(|panel| panel.focus.as_ref())
            .map(|focus| Trail {
                build: learned::build(focus.build()),
                path,
                ..learned::trail(self.verbs.as_deref(), &question, focus.title(), &actions)
            })
            .unwrap_or(Trail {
                path,
                ..Trail::default()
            });
        let failed: Vec<&str> = actions
            .iter()
            .filter(|action| !action.done)
            .map(|action| action.report.as_str())
            .collect();
        // Only a convention's actions can all fail: when the model's do, it
        // says why in words.
        let any_done = actions.iter().any(|action| action.done);
        let done = actions
            .iter()
            .filter(|action| action.done)
            .map(|action| action.report.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let current = self.panel.as_ref().map(|panel| panel.generation) == Some(generation);
        let kept = self.island.has_keyboard();
        let words = ended
            .as_deref()
            .map(str::trim)
            .unwrap_or_default()
            .to_owned();
        // What Trice found missing stays in view, with the step that says so.
        let shortfall = check
            .as_ref()
            .filter(|check| check.verdict != Verdict::Done)
            .map(|check| match check.verdict {
                Verdict::NotDone => format!("Not done yet: {}", check.why),
                _ => "Could not tell whether it worked".to_owned(),
            });
        let missing = shortfall.is_some();
        let stays =
            !by_convention && (ended.is_err() || missing || words.chars().count() > PANEL_OVER);
        if current
            && kept
            && stays
            && let Some(panel) = &mut self.panel
        {
            if let Err(why) = &ended {
                let text = format!("Trice stopped: {why}.");
                run.lines.push(Line::Said { text });
            }
            panel.run = run;
            let took = worked(panel);
            self.island.show(&View::Answer {
                lines: &panel.run.lines,
                done: true,
                took: took.as_deref(),
                credit: None,
            });
        } else if current && let Some(panel) = self.panel.take() {
            self.island.release();
            if kept && let Some(focus) = &panel.focus {
                focus.restore();
            }
            // A convention's actions stop at the first that fails, and no
            // model explains it, so its report shows.
            let all: Vec<&str> = actions.iter().map(|a| a.report.as_str()).collect();
            let (mark, said) = match (any_done, failed.is_empty()) {
                (true, _) if let Some(shortfall) = &shortfall => (Mark::Failed, shortfall.clone()),
                (true, _) if !words.is_empty() => (Mark::Inserted, words.clone()),
                (true, true) => (Mark::Inserted, done.clone()),
                (true, false) if !by_convention => (Mark::Inserted, done.clone()),
                (true, false) => (Mark::Failed, all.join(" ")),
                (false, _) => (Mark::Failed, failed.join(" ")),
            };
            let took = matches!(mark, Mark::Inserted).then(|| {
                took(
                    panel.asked.elapsed(),
                    actions.iter().filter(|a| !is_marker(&a.verb)).count(),
                )
            });
            // A failure the user can act on says what to do; one that
            // a convention or path produced without the model says so.
            let next = matches!(mark, Mark::Failed).then_some("Tap the key to ask again");
            let learned = by_convention && matches!(mark, Mark::Inserted);
            self.island.show(&View::Outcome {
                mark,
                label: &shorten(&said, LABEL),
                took: took.as_deref(),
                next,
                learned,
            });
        }
        let outcome = match any_done {
            true => Outcome::Acted,
            false => Outcome::Failed(failed.join(" ")),
        };
        let mut episode = self.episode(timing, question, outcome, true);
        if matches!(episode.outcome, Outcome::Acted) {
            episode.answer = closing(&ended, &words);
        }
        episode.actions = actions;
        episode.by_convention = by_convention;
        episode.check = check;
        episode.tokens = tokens;
        episode.pace = pace;
        episode.trail = trail;
        let undoable = (!undo.is_empty()).then(|| Undoable {
            episode: episode.started_at_ms,
            said: undo.said(),
            undo,
            at: Instant::now(),
        });
        self.log_episode(episode);
        self.undoable = undoable;
    }

    /// How much Trice does on its own, as the user set it now; asking
    /// first where the setting is not one Trice knows.
    fn autonomy(&self) -> Autonomy {
        settings::autonomy(&self.paths).unwrap_or_else(|why| {
            eprintln!("trice: {why}; Trice asks first");
            Autonomy::default()
        })
    }

    /// Where Trice works, as the user set it now; in the background where
    /// the setting is not one Trice knows. The user hears of it once.
    fn place(&mut self) -> Place {
        let (place, note) = settings::place_safely(&self.paths);
        if let Some(note) = note
            && !self.place_told
        {
            self.place_told = true;
            eprintln!("trice: {note}");
            self.place_note = Some(note);
        }
        place
    }

    /// A job of the panel begins: it works where the setting says, and what
    /// the user lent for an earlier job is taken back (ADR 0039).
    fn begin_job(&mut self) {
        let place = self.place();
        self.screen.begin(place);
    }

    /// Does what a verb needs of the event loop.
    fn chore(&mut self, chore: Chore) {
        match chore {
            Chore::Write { text, reply } => self.write(&text, reply),
            Chore::Keys { keys, reply } => {
                let done = match keys {
                    Keys::Text(text) => self.inserter.insert(&text, &[]),
                    Keys::Cells(text) => self.inserter.insert_cells(&text),
                    Keys::Chord(keys) => self.inserter.press(&keys),
                };
                let _ = reply.send(done);
            }
            Chore::Where { reply } => {
                let _ = reply.send(self.panel.as_ref().and_then(|panel| panel.focus.clone()));
            }
        }
    }

    /// Types `text` for a verb where the user was working when they
    /// asked: back in that app, written the way the conventions say.
    /// `reply` gets the app's name once the text shows up in its field, or
    /// why it did not.
    fn write(&mut self, text: &str, reply: mpsc::Sender<std::result::Result<String, String>>) {
        let refuse = |why: String| {
            let _ = reply.send(Err(why));
        };
        let (focus, episode) = match &self.panel {
            Some(panel) => match &panel.focus {
                Some(focus) => (focus.clone(), panel.started_unix_ms),
                None => return refuse("Trice does not know where you were working.".into()),
            },
            None => return refuse("The panel was closed, so Trice typed nothing.".into()),
        };
        if !focus.restore() {
            return refuse(format!(
                "{} could not be brought back to type into.",
                focus.app()
            ));
        }
        thread::sleep(REFOCUS);
        let written = self.conventions.apply(text, Some(focus.app()));
        if let Err(why) = self.inserter.insert(&written, &[]) {
            return refuse(why);
        }
        let app = focus.app().to_owned();
        self.reactions.written(episode, &written, move |arrived| {
            let _ = reply.send(match arrived {
                true => Ok(app),
                false => Err(format!(
                    "The text did not arrive in {app}, which may run as administrator. \
                     It is on the clipboard for the user to paste."
                )),
            });
        });
    }

    /// Logs a finished gesture: `text` is what the user said or typed,
    /// and `asked` whether they asked rather than dictated.
    fn record(&mut self, timing: &Timing, text: String, outcome: Outcome, asked: bool) {
        let episode = self.episode(timing, text, outcome, asked);
        self.log_episode(episode);
    }

    fn episode(&self, timing: &Timing, text: String, outcome: Outcome, asked: bool) -> Episode {
        Episode {
            started_at_ms: timing.started_unix_ms,
            held_ms: millis(timing.held),
            latency_ms: millis(timing.released.elapsed()),
            app: timing.app.clone(),
            asked,
            text,
            outcome,
            actions: Vec::new(),
            by_convention: false,
            by_routine: false,
            reaction: None,
            check: None,
            tokens: Tokens::default(),
            pace: Pace::default(),
            answer: None,
            trail: Trail::default(),
        }
    }

    fn log_episode(&mut self, episode: Episode) {
        self.gestures += 1;
        // Undo is offered for the latest episode only.
        self.undoable = None;
        if let Err(e) = self.log.append(&episode) {
            eprintln!("trice: the log could not be written: {e}");
        }
        println!("{}", describe(&episode));
        if let Outcome::Inserted(landed) = &episode.outcome {
            self.reactions.inserted(episode.started_at_ms, landed);
        }
        // Every ask is evidence for or against an action convention, and
        // moves the window its evidence comes from.
        if episode.asked {
            self.relearn();
        }
    }

    /// Text Trice typed never showed up in its field: it goes on the
    /// clipboard, for the user to paste. While a new gesture is under way,
    /// the clipboard and the Island are left to it.
    fn missing(&mut self, episode: u64, text: String) {
        println!("  the text of {episode} never showed up in its field");
        // Text a verb typed for the panel's own question is still copied;
        // the panel says so itself.
        let ours = self
            .panel
            .as_ref()
            .is_some_and(|panel| panel.started_unix_ms == episode);
        if self.press.is_some() || (self.panel.is_some() && !ours) {
            return;
        }
        let copied = arboard::Clipboard::new().and_then(|mut clipboard| clipboard.set_text(text));
        if ours {
            return;
        }
        let label = match copied {
            Ok(()) if cfg!(target_os = "macos") => "The text didn't arrive. Press ⌘V to paste it.",
            Ok(()) => "The text didn't arrive. Press Ctrl+V to paste it.",
            Err(_) => "The text didn't arrive in this app.",
        };
        self.island.show(&View::Outcome {
            mark: Mark::Failed,
            label,
            took: None,
            next: None,
            learned: false,
        });
    }

    fn reacted(&mut self, episode: u64, reaction: &Reaction) {
        if let Err(e) = self.log.react(episode, reaction) {
            eprintln!("trice: the log could not be written: {e}");
        }
        match reaction {
            Reaction::Accepted => println!("  the earlier text was kept"),
            Reaction::Edited { to } => println!("  the earlier text became: {to}"),
            Reaction::Undone => println!("  the earlier text was removed"),
        }
        self.relearn();
    }

    /// Learns the conventions and paths again from the log, which just
    /// gained a reaction. The log grows for months, so this runs off the
    /// event loop and never holds up a gesture.
    fn relearn(&mut self) {
        self.learning += 1;
        let generation = self.learning;
        let paths = self.paths.clone();
        let verbs = self.verbs.clone();
        let proxy = self.proxy.clone();
        thread::spawn(
            move || match learned::learn(&paths, verbs.as_deref(), true) {
                Ok((conventions, paths)) => {
                    let _ = proxy.send_event(Event::Learned {
                        generation,
                        conventions,
                        paths,
                    });
                }
                Err(why) => eprintln!("trice: {why}"),
            },
        );
    }

    /// Takes the conventions learned by learning number `generation`,
    /// unless a later learning has started since.
    fn learned(&mut self, generation: u64, learned: Conventions, paths: LearnedPaths) {
        if generation != self.learning {
            return;
        }
        for path in paths.iter() {
            let before = self.learned.iter().find(|p| p.id() == path.id());
            if before.map(LearnedPath::status) != Some(path.status()) {
                println!(
                    "  path {}: {}",
                    match path.status() {
                        Status::Candidate => "learned",
                        Status::Shadow => "watching the model",
                        Status::Active => "runs on its own",
                    },
                    path.said()
                );
            }
        }
        self.learned = paths;
        for convention in learned.iter() {
            if !self.conventions.iter().any(|c| c.said == convention.said) {
                println!(
                    "  learned: {} \u{2192} {}",
                    convention.said, convention.writes
                );
            }
        }
        for convention in learned.actions() {
            if self.conventions.acting(&convention.said).is_none() {
                let verbs: Vec<&str> = convention.runs.iter().map(|(v, _)| v.as_str()).collect();
                println!(
                    "  learned: {} \u{2192} {}",
                    convention.said,
                    verbs.join(", ")
                );
            }
        }
        self.conventions = learned;
    }
}

/// Loads the model and runs the transcriber on its own thread, so the key
/// works at once and the gesture loop never waits. Gestures made while the
/// model still loads wait in line.
fn spawn_transcriber(paths: &Paths, proxy: EventLoopProxy<Event>) -> mpsc::Sender<Job> {
    let (jobs, inbox) = mpsc::channel::<Job>();
    let model = paths.model.clone();
    thread::Builder::new()
        .name("trice-transcriber".into())
        .spawn(move || {
            let mut transcriber = match load_model(&model) {
                Ok(transcriber) => transcriber,
                Err(why) => {
                    let _ = proxy.send_event(Event::ModelFailed(why));
                    return;
                }
            };
            for job in inbox {
                let text = transcriber
                    .transcribe(&job.audio)
                    .map_err(|e| e.to_string());
                if proxy.send_event(Event::Transcribed(job, text)).is_err() {
                    break;
                }
            }
        })
        .expect("the transcriber thread could not start");
    jobs
}

fn describe(episode: &Episode) -> String {
    let timing = format!(
        "held {} ms, {} ms after release",
        episode.held_ms, episode.latency_ms
    );
    match &episode.outcome {
        Outcome::Inserted(landed) if *landed != episode.text => {
            format!("{timing}: {} \u{2192} {landed}", episode.text)
        }
        Outcome::Inserted(_) => format!("{timing}: {}", episode.text),
        Outcome::Acted => {
            let reports: Vec<&str> = episode.actions.iter().map(|a| a.report.as_str()).collect();
            let by = if episode.by_convention {
                " (by convention)"
            } else {
                ""
            };
            format!(
                "{timing}: {} \u{2192} {}{by}",
                episode.text,
                reports.join(" ")
            )
        }
        Outcome::Answered(answer) => format!(
            "{timing}: {} \u{2192} answered: {}",
            episode.text,
            shorten(answer, LABEL)
        ),
        Outcome::Empty => format!("{timing}: nothing recognised"),
        Outcome::Aborted => "too short, ignored".into(),
        Outcome::Failed(why) => format!("{timing}: failed, {why}"),
    }
}

fn capitalise(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// `text` cut to at most `limit` characters, with an ellipsis where it was cut.
/// How long a run took and how many steps it made, as the pill shows it
/// beside what was done: "4.2 s · 2 steps".
/// How long the panel's latest question took and in how many steps, for
/// a run that took any: the panel sums its steps up in this line.
fn worked(panel: &Panel) -> Option<String> {
    let steps = panel
        .run
        .lines
        .iter()
        .filter(|line| matches!(line, Line::Step { .. }))
        .count();
    (steps > 0).then(|| took(panel.asked.elapsed(), steps))
}

fn took(time: Duration, steps: usize) -> String {
    let seconds = time.as_secs_f64();
    let time = match seconds < 10.0 {
        true => format!("{seconds:.1} s"),
        false => format!("{} s", seconds.round()),
    };
    match steps {
        1 => format!("{time} · 1 step"),
        steps => format!("{time} · {steps} steps"),
    }
}

fn shorten(text: &str, limit: usize) -> String {
    match text.char_indices().nth(limit) {
        None => text.to_owned(),
        Some(_) => {
            let kept: String = text.chars().take(limit - 1).collect();
            format!("{}\u{2026}", kept.trim_end())
        }
    }
}

/// Who the data found by the verbs behind an answer comes from, each once.
fn credit(verbs: Option<&Verbs>, actions: &[Action]) -> Option<String> {
    let mut credits: Vec<&str> = Vec::new();
    for action in actions.iter().filter(|action| action.done) {
        if let Some(credit) = verbs
            .and_then(|verbs| verbs.contract(&action.verb))
            .and_then(|contract| contract.credit.as_deref())
            && !credits.contains(&credit)
        {
            credits.push(credit);
        }
    }
    (!credits.is_empty()).then(|| credits.join(" · "))
}

/// The desktop as verbs see it: the system's own ways to open things,
/// the reminders Trice keeps while it runs, and the windows of apps.
pub(crate) struct Desktop {
    reminders: Option<Arc<Reminders>>,
    routines: Option<Arc<Routines>>,
    hands: Option<Hands>,
    /// The window Trice looked at last, whose numbers the model goes by.
    seen: Mutex<Option<Window>>,
    /// The window Trice took a picture of last, with the picture, which
    /// clicking at a point goes by.
    sight: Mutex<Option<Arc<Sight>>>,
    /// When Trice last opened, clicked or pressed something.
    acted: Mutex<Option<Instant>>,
    /// What the steps since the last report did beyond what was asked.
    remarked: Mutex<Vec<&'static str>>,
    /// How many times a look made another window the latest look.
    looks: std::sync::atomic::AtomicU64,
    /// Where Trice works, and whether the user lent it the screen; none
    /// where it always works in view.
    screen: Option<Arc<Screen>>,
}

/// A window and the picture Trice took of it.
struct Sight {
    window: Window,
    shot: Shot,
}

impl Sight {
    /// The picture, as verbs and the model have it.
    fn picture(&self) -> trice_verbs::Picture {
        trice_verbs::Picture {
            app: self.shot.app.clone(),
            png: self.shot.png.clone(),
            width: self.shot.width,
            height: self.shot.height,
        }
    }
}

/// Hands a chore to the event loop, which has the keyboard and knows the
/// panel; false once Trice is closing.
pub(crate) type Hands = Box<dyn Fn(Chore) -> bool + Send + Sync>;

/// What a verb needs of the event loop, with where the result goes.
pub(crate) enum Chore {
    /// Type `text` where the user was working when they asked, and say in
    /// which app.
    Write {
        text: String,
        reply: mpsc::Sender<std::result::Result<String, String>>,
    },
    /// Type text, or press keys, where the keyboard is now.
    Keys {
        keys: Keys,
        reply: mpsc::Sender<std::result::Result<(), String>>,
    },
    /// Where the user was working when they asked.
    Where { reply: mpsc::Sender<Option<Focus>> },
}

/// The words of a run that acted, as its episode keeps them: what the model
/// said last, or why the run stopped.
fn closing(ended: &std::result::Result<String, String>, words: &str) -> Option<String> {
    match ended {
        Ok(_) => trice_core::closing_words(words),
        Err(why) => trice_core::closing_words(&format!("Stopped: {why}")),
    }
}

/// What Trice says when a control had moved and was found again.
const REFOUND: &str =
    "The control had moved in the window; Trice found it again by its kind and name.";

/// What Trice says when the window it looked at last could not be brought
/// forward, such as a dialog that has closed, and the app's front window
/// took the keys instead.
const MOVED_ON: &str =
    "The window looked at last could not be brought forward; the app's front window got the keys.";

/// What Trice says when a window showed an empty page until it came to the
/// front.
const UNHIDDEN: &str = "The page did not show while another window covered it, so Trice brought the window to the front and read it again.";

/// What Trice says when a covered browser shows no page in the background.
const COVERED: &str = "The page is missing from the look: a browser describes no page while another window covers it, and a picture shows at most what it last drew. In the background Trice does not bring windows forward; ask the user to bring the window to the front, or to let Trice work in view.";

/// What Trice says when it selected a field's old text before typing.
const REPLACED: &str = "The field kept its old text, so Trice selected it first and typed over it.";

/// The shortcut that selects all in a field.
const SELECT_ALL: &str = if cfg!(target_os = "macos") {
    "cmd+a"
} else {
    "ctrl+a"
};

/// What to put where the keyboard is.
pub(crate) enum Keys {
    /// Text, as typed.
    Text(String),
    /// Text for a grid of cells: a tab moves one cell right and a line
    /// break to the next row.
    Cells(String),
    /// A key or a shortcut, such as "ctrl+n".
    Chord(String),
}

/// How long a window gets to come to the front and give its control the
/// keyboard.
const FORWARD: Duration = Duration::from_millis(200);

/// How long an app just opened gets to show its window.
const OPENING: Duration = Duration::from_secs(5);

/// The longest Trice waits for the main thread to type, press keys or
/// say where the user was working, before it ends the step and says so.
const CHORE: Duration = Duration::from_secs(60);

/// How long a command may run before it is stopped.
const COMMAND: Duration = Duration::from_secs(60);

/// How long after a click or keys of Trice's what plays may still change,
/// as when a click starts a playlist.
const SETTLING: Duration = Duration::from_secs(3);

/// How long after Trice opened, clicked or pressed something a window it
/// looks at may still be changing, as a page that loads.
const RECENT: Duration = Duration::from_secs(10);

/// How long a look waits for such a window to stop changing.
const STEADY: Duration = Duration::from_secs(2);

/// How often a changing window is read again.
const REREAD: Duration = Duration::from_millis(250);

/// How long an app gets to react to a click, typing or keys before its
/// window is read to see what they changed.
const REACT: Duration = Duration::from_millis(300);

/// What clicking and typing say before any look.
const LOOK_FIRST: &str = "Look at the app first.";

/// What click-at and drag say before any picture.
const SEE_FIRST: &str = "See the app first.";

/// Why reminders and routines cannot be kept from `trice do`: no instance
/// runs in the background to hand them over. Said so that the model does
/// not ask again, which fails the same way.
const NOT_RUNNING: &str = "need Trice running in the background, and it is not running now: \
`trice start` starts it. Until then, asking again fails the same way.";

impl Desktop {
    /// The desktop, with `reminders` if Trice runs to deliver them, and
    /// `hands` if it runs to type and to know where the user was.
    pub(crate) fn new(reminders: Option<Arc<Reminders>>, hands: Option<Hands>) -> Self {
        Self {
            reminders,
            routines: None,
            hands,
            seen: Mutex::new(None),
            sight: Mutex::new(None),
            acted: Mutex::new(None),
            remarked: Mutex::new(Vec::new()),
            looks: std::sync::atomic::AtomicU64::new(0),
            screen: None,
        }
    }

    /// The same desktop, working where `screen` says (ADR 0039).
    pub(crate) fn with_screen(mut self, screen: Arc<Screen>) -> Self {
        self.screen = Some(screen);
        self
    }

    /// Whether Trice may fall back on the mouse and the keyboard to operate
    /// a control. The verbs ask the user before they let it (ADR 0039).
    fn input(&self) -> Input {
        match self.screen.as_deref().is_none_or(Screen::allows_input) {
            true => Input::Allowed,
            false => Input::Withheld,
        }
    }

    /// Refuses, in the background and unless the user lent the screen, any
    /// input that is not an accessibility action: keys, a pointer, a window
    /// brought forward. The verbs ask the user before they reach it; what
    /// reaches the desktop another way, as a learned path or a replayed
    /// demonstration does, stops here with the same answer (ADR 0039).
    fn allow_input(&self) -> std::result::Result<(), String> {
        match self.input() {
            Input::Allowed => Ok(()),
            Input::Withheld => Err(trice_core::needs_screen(
                "this step needs the mouse or the keyboard, or to bring a window to the front.",
            )),
        }
    }

    /// The same desktop, keeping routines in `routines`.
    pub(crate) fn with_routines(mut self, routines: Arc<Routines>) -> Self {
        self.routines = Some(routines);
        self
    }

    /// Notes what a step did beyond what was asked, for the report.
    fn remark(&self, said: &'static str) {
        let mut said_so = self.remarked.lock().unwrap_or_else(|e| e.into_inner());
        if !said_so.contains(&said) {
            said_so.push(said);
        }
    }

    /// Notes that Trice opened, clicked or pressed something just now.
    fn acted(&self) {
        *self.acted.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    }

    /// How long ago Trice last opened, clicked or pressed something.
    fn since_acted(&self) -> Option<Duration> {
        self.acted
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .map(|at| at.elapsed())
    }

    /// `window`, read again in front of the others where a browser's page
    /// was covered and Trice may bring it forward: a browser does not paint
    /// a page another window covers, nor describe it.
    fn unhidden(&self, window: Window) -> Window {
        if !window.unpainted() {
            return window;
        }
        // In the background no window comes forward (ADR 0039): the model
        // hears why the page is missing, so it does not guess.
        if self.input() != Input::Allowed {
            self.remark(COVERED);
            return window;
        }
        if forward(&window).is_err() {
            return window;
        }
        let mut window = window;
        let until = Instant::now() + STEADY;
        while let Ok(again) = window.again() {
            window = again;
            if window.look().shows_page() {
                self.remark(UNHIDDEN);
                break;
            }
            if Instant::now() >= until {
                break;
            }
            thread::sleep(REREAD);
        }
        window
    }

    /// `window`, read again until it stops changing while what Trice just
    /// did may still be changing it, so the model does not look at a page
    /// that is still loading.
    fn steady(&self, mut window: Window) -> Window {
        if self.since_acted().is_none_or(|since| since > RECENT) {
            return window;
        }
        // What is out of view, such as a page loading further below, does
        // not keep the look from being steady.
        let outline = |look: &Look| {
            let controls = look.controls.iter().filter(|c| !c.state.offscreen);
            let names: Vec<(trice_core::Kind, String)> =
                controls.map(|c| (c.kind, c.name.clone())).collect();
            (look.title.clone(), names)
        };
        let until = Instant::now() + STEADY;
        while Instant::now() < until {
            thread::sleep(REREAD);
            let Ok(again) = window.again() else { break };
            let same = outline(again.look()) == outline(window.look());
            window = again;
            if same {
                break;
            }
        }
        window
    }

    /// `window` as it is once what Trice just did to it has taken effect;
    /// `None` when it can no longer be read, as after it closed.
    fn settled(&self, window: &Window) -> Option<Window> {
        thread::sleep(REACT);
        let again = window.again().ok()?;
        Some(self.steady(again))
    }

    /// Makes `after` the window of the latest look, where there is one, and
    /// returns its look.
    fn keep(&self, after: Option<Window>) -> Option<Look> {
        let look = after.as_ref().map(|window| window.look().clone());
        if after.is_some() {
            *self.seen() = after;
        }
        look
    }

    /// Has the event loop do the chore `make` builds around where to reply,
    /// and waits for the result.
    fn chore<T>(
        &self,
        make: impl FnOnce(mpsc::Sender<T>) -> Chore,
    ) -> std::result::Result<T, String> {
        let hands = self
            .hands
            .as_ref()
            .ok_or("Trice has to be running to do this.")?;
        let (reply, result) = mpsc::channel();
        if !hands(make(reply)) {
            return Err("Trice is closing.".into());
        }
        result.recv_timeout(CHORE).map_err(|why| match why {
            mpsc::RecvTimeoutError::Timeout => format!(
                "Trice waited {} seconds for the keyboard or the window to answer, and stopped \
                 waiting; nothing more was typed.",
                CHORE.as_secs()
            ),
            mpsc::RecvTimeoutError::Disconnected => "Trice stopped before it was done.".into(),
        })
    }

    /// The window the user was working in when they asked.
    fn theirs(&self) -> std::result::Result<Window, String> {
        let focus = self
            .chore(|reply| Chore::Where { reply })?
            .ok_or("Trice does not know which app you were working in; name the app.")?;
        Window::of_focus(&focus)
    }

    /// The window Trice looked at last, locked for one use.
    fn seen(&self) -> std::sync::MutexGuard<'_, Option<Window>> {
        self.seen
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The window Trice took a picture of last, locked for one use.
    fn sight(&self) -> std::sync::MutexGuard<'_, Option<Arc<Sight>>> {
        self.sight
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The latest picture, taken out of its lock: a click or a drag can take
    /// seconds and must not keep a new look waiting meanwhile.
    fn latest_sight(&self) -> std::result::Result<Arc<Sight>, String> {
        self.sight().clone().ok_or_else(|| SEE_FIRST.to_owned())
    }

    /// Runs `with` on the window of the latest look, or else on the one
    /// the user was working in, in front of the others, where keys reach it.
    fn in_front<T>(
        &self,
        with: impl FnOnce(&Window) -> std::result::Result<T, String>,
    ) -> std::result::Result<T, String> {
        self.allow_input()?;
        let seen = self.seen();
        let theirs;
        let window = match seen.as_ref() {
            Some(window) => window,
            None => {
                theirs = self.theirs()?;
                &theirs
            }
        };
        let front;
        let window = match forward(window) {
            Ok(()) => window,
            // A dialog that closed takes its window with it: the keys go to
            // the app's front window instead, as they would for the user.
            Err(refused) => {
                front = Window::of_app(&window.look().app, Duration::ZERO)
                    .map_err(|_| refused.clone())?;
                forward(&front).map_err(|_| refused)?;
                self.remark(MOVED_ON);
                &front
            }
        };
        with(window)
    }

    fn routines(&self) -> std::result::Result<&Routines, String> {
        self.routines
            .as_deref()
            .ok_or_else(|| format!("Routines {NOT_RUNNING}"))
    }

    fn reminders(&self) -> std::result::Result<&Reminders, String> {
        self.reminders
            .as_deref()
            .ok_or_else(|| format!("Reminders {NOT_RUNNING}"))
    }
}

/// The desktop crate's name for one of the user's folders.
fn to_folder(folder: trice_verbs::Folder) -> trice_desktop::Folder {
    use trice_desktop::Folder as To;
    use trice_verbs::Folder::*;
    match folder {
        Home => To::Home,
        Desktop => To::Desktop,
        Documents => To::Documents,
        Downloads => To::Downloads,
        Pictures => To::Pictures,
        Music => To::Music,
        Videos => To::Videos,
    }
}

impl trice_verbs::Desktop for Desktop {
    fn screen(&self) -> Option<&Screen> {
        self.screen.as_deref()
    }

    fn open_link(&self, url: &str) -> std::result::Result<(), String> {
        trice_desktop::open_link(url)?;
        self.acted();
        Ok(())
    }

    fn open_app(&self, name: &str) -> std::result::Result<String, String> {
        let opened = trice_desktop::open_app(name)?;
        self.acted();
        Ok(opened)
    }

    fn write(&self, text: &str) -> std::result::Result<String, String> {
        self.allow_input()?;
        let text = text.to_owned();
        self.chore(|reply| Chore::Write { text, reply })?
    }

    fn look(&self, app: Option<&str>) -> std::result::Result<Look, String> {
        let window = match app {
            Some(app) => Window::of_app(app, OPENING)?,
            None => match self.theirs() {
                Ok(window) => window,
                // Asked from a terminal, the user was in no app: the one
                // Trice worked in last stands in, at its front window, such
                // as the dialog a key just opened.
                Err(why) => match self.latest() {
                    Some(last) => Window::of_app(&last.app, OPENING)?,
                    None => return Err(why),
                },
            },
        };
        let window = self.unhidden(self.steady(window));
        let look = window.look().clone();
        *self.seen() = Some(window);
        self.looks.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(look)
    }

    fn look_id(&self) -> u64 {
        self.looks.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn latest(&self) -> Option<Look> {
        self.seen().as_ref().map(|window| window.look().clone())
    }

    fn remarks(&self) -> Option<String> {
        let said = std::mem::take(&mut *self.remarked.lock().unwrap_or_else(|e| e.into_inner()));
        (!said.is_empty()).then(|| said.join(" "))
    }

    fn click(&self, number: u32) -> std::result::Result<Option<Look>, String> {
        self.step(Step::Click(number))?;
        self.settle()
    }

    fn type_into(&self, number: u32, text: &str) -> std::result::Result<Option<Look>, String> {
        self.step(Step::Type(number, text))?;
        self.settle()
    }

    fn bring_forward(&self) -> std::result::Result<Look, String> {
        self.in_front(|window| Ok(window.again()?.look().clone()))
    }

    fn press(&self, keys: &str) -> std::result::Result<Option<Look>, String> {
        self.step(Step::Press(keys))?;
        self.settle()
    }

    fn step(&self, step: Step<'_>) -> std::result::Result<(), String> {
        match step {
            Step::Click(number) => {
                let seen = self.seen();
                let window = seen.as_ref().ok_or(LOOK_FIRST)?;
                if window.click(number, self.input())?.refound {
                    self.remark(REFOUND);
                }
            }
            Step::Type(number, text) => {
                let seen = self.seen();
                let window = seen.as_ref().ok_or(LOOK_FIRST)?;
                if let Some(grid) = window.look().grid(number) {
                    // A grid takes its text as keys from the selected cell,
                    // as a person fills a sheet: a cell is chosen first, and
                    // a table types where its selection is (ADR 0042).
                    self.allow_input()?;
                    forward(window)?;
                    let operated = match grid {
                        Grid::Cell => window.click(number, self.input())?,
                        Grid::Table => window.focus(number, self.input())?,
                    };
                    if operated.refound {
                        self.remark(REFOUND);
                    }
                    let keys = Keys::Cells(text.to_owned());
                    self.chore(|reply| Chore::Keys { keys, reply })??;
                    self.acted();
                    return Ok(());
                }
                let first = window.type_into(number, text, self.input())?;
                if first.refound {
                    self.remark(REFOUND);
                }
                if first.typed != Typed::Set {
                    // The field takes keys only: it gets them once its window
                    // is in front and it has the keyboard again.
                    self.allow_input()?;
                    forward(window)?;
                    let again = window.type_into(number, text, self.input())?;
                    if again.typed == Typed::Replace || first.typed == Typed::Replace {
                        // The field kept its old text: typing alone would add
                        // to it, so the old text is selected and typed over.
                        let keys = Keys::Chord(SELECT_ALL.to_owned());
                        self.chore(|reply| Chore::Keys { keys, reply })??;
                        self.remark(REPLACED);
                    }
                    let keys = Keys::Text(text.to_owned());
                    self.chore(|reply| Chore::Keys { keys, reply })??;
                }
            }
            Step::Press(keys) => self.in_front(|_| {
                let keys = Keys::Chord(keys.to_owned());
                self.chore(|reply| Chore::Keys { keys, reply })?
            })?,
        }
        self.acted();
        Ok(())
    }

    fn settle(&self) -> std::result::Result<Option<Look>, String> {
        let after = {
            // Keys with no look before them went to the user's own window.
            let seen = self.seen();
            let theirs;
            let window = match seen.as_ref() {
                Some(window) => window,
                None => {
                    theirs = self.theirs()?;
                    &theirs
                }
            };
            self.settled(window)
        };
        Ok(self.keep(after))
    }

    fn see(&self, app: Option<&str>) -> std::result::Result<trice_verbs::Picture, String> {
        let window = match app {
            Some(app) => Window::of_app(app, OPENING)?,
            // The window of the latest look, else the user's.
            None => match self.seen().as_ref() {
                Some(seen) => seen.again()?,
                None => self.theirs()?,
            },
        };
        // A covered browser does not paint its page: in view, the picture
        // is taken once the page shows in front.
        let window = self.unhidden(window);
        let shot = window.see()?;
        let sight = Sight { window, shot };
        let picture = sight.picture();
        *self.sight() = Some(Arc::new(sight));
        Ok(picture)
    }

    fn latest_picture(&self) -> Option<trice_verbs::Picture> {
        self.sight().as_ref().map(|sight| sight.picture())
    }

    fn click_at(&self, x: u32, y: u32) -> std::result::Result<(), String> {
        self.allow_input()?;
        let sight = self.latest_sight()?;
        sight
            .window
            .click_at(&sight.shot, x, y, || forward(&sight.window))?;
        self.acted();
        Ok(())
    }

    fn drag(&self, stroke: &trice_core::Stroke) -> std::result::Result<(), String> {
        self.allow_input()?;
        let sight = self.latest_sight()?;
        sight
            .window
            .drag(&sight.shot, stroke, || forward(&sight.window))?;
        self.acted();
        Ok(())
    }

    fn shell(&self) -> Option<&'static str> {
        Some(trice_desktop::SHELL)
    }

    fn run_command(&self, command: &str) -> std::result::Result<trice_verbs::Printed, String> {
        let printed = trice_desktop::run_command(command, COMMAND)?;
        Ok(trice_verbs::Printed {
            code: printed.code,
            out: printed.out,
            err: printed.err,
        })
    }

    fn compose_mail(&self, mailto: &str) -> std::result::Result<(), String> {
        trice_desktop::compose_mail(mailto)
    }

    fn remind(&self, at: jiff::Timestamp, text: &str) -> std::result::Result<(), String> {
        self.reminders()?.add(Reminder {
            at_ms: at.as_millisecond(),
            text: text.into(),
        })
    }

    fn forget_reminder(
        &self,
        about: &str,
    ) -> std::result::Result<(jiff::Timestamp, String), String> {
        let forgotten = self.reminders()?.forget(about)?;
        let at = jiff::Timestamp::from_millisecond(forgotten.at_ms).map_err(|e| e.to_string())?;
        Ok((at, forgotten.text))
    }

    fn waiting(&self) -> Vec<String> {
        // Nothing waiting is said in words, so the model knows the list is
        // whole rather than guessing that it cannot see it.
        let none = |list: Option<String>| list.unwrap_or_else(|| "none".into());
        let reminders = self.reminders.as_deref().map(|r| none(r.listing()));
        let routines = self.routines.as_deref().map(|r| none(r.listing()));
        [
            reminders.map(|list| format!("Reminders waiting: {list}")),
            routines.map(|list| format!("Routines kept: {list}")),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    fn take_back_reminder(
        &self,
        at: jiff::Timestamp,
        text: &str,
    ) -> std::result::Result<bool, String> {
        self.reminders()?.take_back(&Reminder {
            at_ms: at.as_millisecond(),
            text: text.into(),
        })
    }

    fn repeat(
        &self,
        request: &str,
        schedule: &trice_verbs::Schedule,
    ) -> std::result::Result<jiff::Timestamp, String> {
        self.routines()?.add(request, schedule)
    }

    fn stop_repeating(
        &self,
        about: &str,
    ) -> std::result::Result<(String, trice_verbs::Schedule), String> {
        let stopped = self.routines()?.forget(about)?;
        Ok((stopped.request, stopped.schedule))
    }

    fn take_back_routine(
        &self,
        request: &str,
        schedule: &trice_verbs::Schedule,
    ) -> std::result::Result<bool, String> {
        self.routines()?.take_back(request, schedule)
    }

    fn trash(&self) -> std::result::Result<trice_verbs::Trash, String> {
        let (items, bytes) = trice_desktop::trash()?;
        Ok(trice_verbs::Trash {
            name: trice_desktop::TRASH,
            items,
            bytes,
        })
    }

    fn empty_trash(&self) -> std::result::Result<(), String> {
        trice_desktop::empty_trash()
    }

    fn sound(&self) -> std::result::Result<trice_verbs::Sound, String> {
        let (level, muted) = trice_desktop::sound()?;
        Ok(trice_verbs::Sound { level, muted })
    }

    fn set_sound(&self, sound: trice_verbs::Sound) -> std::result::Result<(), String> {
        trice_desktop::set_sound(sound.level, sound.muted)
    }

    fn folder_path(&self, folder: trice_verbs::Folder) -> Option<std::path::PathBuf> {
        trice_desktop::folder_path(to_folder(folder)).ok()
    }

    fn holders(&self, path: &std::path::Path) -> Vec<String> {
        trice_desktop::holders(path)
    }

    fn open_folder(&self, folder: trice_verbs::Folder) -> std::result::Result<(), String> {
        use trice_desktop::Folder as To;
        use trice_verbs::Folder::*;
        trice_desktop::open_folder(match folder {
            Home => To::Home,
            Desktop => To::Desktop,
            Documents => To::Documents,
            Downloads => To::Downloads,
            Pictures => To::Pictures,
            Music => To::Music,
            Videos => To::Videos,
        })
    }

    fn media(
        &self,
        act: Option<trice_verbs::Playback>,
    ) -> std::result::Result<Option<trice_verbs::Playing>, String> {
        use trice_desktop::Playback as To;
        use trice_verbs::Playback::*;
        let act = act.map(|act| match act {
            Play => To::Play,
            Pause => To::Pause,
            Next => To::Next,
            Previous => To::Previous,
        });
        let settle = match self.since_acted() {
            Some(since) => SETTLING.saturating_sub(since),
            None => Duration::ZERO,
        };
        Ok(
            trice_desktop::media(act, settle)?.map(|now| trice_verbs::Playing {
                app: now.app,
                title: now.title,
                artist: now.artist,
                playing: now.playing,
            }),
        )
    }

    fn dark(&self) -> std::result::Result<bool, String> {
        trice_desktop::dark()
    }

    fn set_dark(&self, dark: bool) -> std::result::Result<(), String> {
        trice_desktop::set_dark(dark)
    }
}

/// The desktop a routine's verbs act on. Nobody is working in an app for
/// it, so it has no app to write into or to look at without a name; keys
/// it presses go where the keyboard is.
fn routine_desktop(reminders: &Arc<Reminders>, proxy: EventLoopProxy<Event>) -> Desktop {
    let hands: Hands = Box::new(move |chore| match chore {
        Chore::Where { reply } => {
            let _ = reply.send(None);
            true
        }
        Chore::Write { reply, .. } => {
            let _ = reply.send(Err(
                "A routine has no app the user was working in to type into; \
                 look at the app by name and type into its field."
                    .into(),
            ));
            true
        }
        keys @ Chore::Keys { .. } => proxy.send_event(Event::Chore(keys)).is_ok(),
    });
    Desktop::new(Some(Arc::clone(reminders)), Some(hands))
        .with_screen(Arc::new(Screen::new(Place::Background, Lasts::Step)))
}

fn millis(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

/// Now, in milliseconds since the Unix epoch.
pub(crate) fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(millis)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_below_the_verbs_is_refused_in_the_background() {
        use trice_verbs::Desktop as _;
        let desktop = Desktop::new(None, None)
            .with_screen(Arc::new(Screen::new(Place::Background, Lasts::Job)));
        let stroke =
            trice_core::Stroke::new((1, 1), &[(5, 5)], trice_core::Button::Left, None).unwrap();
        let refused = [
            desktop.step(Step::Press("enter")).unwrap_err(),
            desktop.press("enter").unwrap_err(),
            desktop.bring_forward().unwrap_err(),
            desktop.write("hello").unwrap_err(),
            desktop.click_at(1, 2).unwrap_err(),
            desktop.drag(&stroke).unwrap_err(),
        ];
        for said in refused {
            assert!(trice_core::says_needs_screen(&said), "{said}");
        }
    }

    #[test]
    fn the_model_is_told_when_nothing_waits() {
        use trice_verbs::Desktop as _;
        assert!(Desktop::new(None, None).waiting().is_empty());
        let path =
            std::env::temp_dir().join(format!("trice-nothing-waits-{}.json", std::process::id()));
        let reminders = Arc::new(Reminders::open(path));
        assert_eq!(
            Desktop::new(Some(reminders), None).waiting(),
            vec!["Reminders waiting: none".to_owned()]
        );
    }

    #[test]
    fn keys_read_as_people_write_them() {
        assert_eq!(key_name("ctrl+shift+space"), "Ctrl+Shift+Space");
        assert_eq!(key_name("alt + F9"), "Alt+F9");
    }

    #[test]
    fn an_answer_credits_each_source_it_used_once() {
        let verbs = Verbs::builtin(Arc::new(Desktop::new(None, None))).unwrap();
        let action = |verb: &str, done| Action {
            verb: verb.into(),
            input: "{}".into(),
            report: String::new(),
            done,
            changed: false,
        };
        let used = [
            action("weather", true),
            action("open-link", true),
            action("weather", true),
        ];
        let credit = |actions: &[Action]| credit(Some(&verbs), actions);
        assert_eq!(
            credit(&used).as_deref(),
            Some("Weather data by Open-Meteo.com, places from GeoNames (CC BY 4.0)")
        );
        assert_eq!(credit(&[action("weather", false)]), None);
        assert_eq!(credit(&[action("open-app", true)]), None);
    }

    #[test]
    fn long_outcomes_are_cut_with_an_ellipsis() {
        assert_eq!(shorten("Opened Spotify.", 60), "Opened Spotify.");
        assert_eq!(shorten("Opened a b c", 8), "Opened\u{2026}");
        assert_eq!(shorten(&"ä".repeat(10), 5).chars().count(), 5);
    }
}

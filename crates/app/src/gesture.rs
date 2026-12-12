//! The gesture loop: the hotkey goes down, the microphone opens; it comes
//! up, the microphone closes, speech becomes text, and the text is typed
//! where the user is working. Every gesture ends up in the log.

use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use enigo::{Direction, Enigo, Key, Keyboard, Settings};
use global_hotkey::hotkey::{HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use trice_core::{Episode, Log, Outcome};
use trice_voice::{Audio, Microphone, default_microphone};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::window::WindowId;

use crate::{Paths, Result, download_model, load_model};

/// The gesture key unless `TRICE_HOTKEY` names another, such as "ctrl+alt+space".
const DEFAULT_HOTKEY: &str = "ctrl+shift+space";

/// A press shorter than this is a slip, not a gesture.
const MIN_HOLD: Duration = Duration::from_millis(250);

/// Names a WAV file that stands in for the microphone, so the whole gesture
/// can be driven end to end without anyone speaking.
const REPLAY_VAR: &str = "TRICE_REPLAY_WAV";

pub fn run(paths: &Paths) -> Result {
    download_model(paths)?;
    let log = Log::open(&paths.log)?;
    let spec = std::env::var("TRICE_HOTKEY").unwrap_or_else(|_| DEFAULT_HOTKEY.into());
    let hotkey: HotKey = spec
        .parse()
        .map_err(|e| format!("TRICE_HOTKEY {spec:?} is not a hotkey: {e}"))?;

    let microphone = default_microphone().ok_or("no microphone is set as the default input")?;
    let event_loop = EventLoop::<Event>::with_user_event().build()?;
    let hotkeys = GlobalHotKeyManager::new()?;
    hotkeys.register(hotkey)?;
    let proxy = event_loop.create_proxy();
    let forward = proxy.clone();
    GlobalHotKeyEvent::set_event_handler(Some(move |event| {
        let _ = forward.send_event(Event::Hotkey(event));
    }));

    let mut gesture = Gesture {
        hotkey,
        _hotkeys: hotkeys,
        microphone: Microphone::new(),
        keyboard: Enigo::new(&Settings::default())
            .map_err(|e| format!("cannot simulate the keyboard: {e}"))?,
        transcriber: spawn_transcriber(paths, proxy),
        log,
        press: None,
        replay: std::env::var_os(REPLAY_VAR).map(PathBuf::from),
    };
    if let Some(file) = &gesture.replay {
        println!("Replaying {} instead of the microphone.", file.display());
    }
    println!("Microphone: {microphone}");
    println!("Ready. Hold {spec}, speak, release. Ctrl+C quits.");
    event_loop.run_app(&mut gesture)?;
    Ok(())
}

enum Event {
    Hotkey(GlobalHotKeyEvent),
    Transcribed(Job, std::result::Result<String, String>),
    /// The speech model could not be loaded, so no gesture can work.
    ModelFailed(String),
}

/// The moment the key went down.
struct Press {
    at: Instant,
    unix_ms: u64,
}

/// When a gesture happened, as the episode records it.
struct Timing {
    started_unix_ms: u64,
    held: Duration,
    released: Instant,
}

/// Speech waiting for the transcriber.
struct Job {
    audio: Audio,
    timing: Timing,
}

struct Gesture {
    hotkey: HotKey,
    _hotkeys: GlobalHotKeyManager,
    microphone: Microphone,
    keyboard: Enigo,
    transcriber: mpsc::Sender<Job>,
    log: Log,
    press: Option<Press>,
    replay: Option<PathBuf>,
}

impl ApplicationHandler<Event> for Gesture {
    fn resumed(&mut self, _: &ActiveEventLoop) {}

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Event) {
        match event {
            Event::Hotkey(event) if event.id == self.hotkey.id() => match event.state {
                HotKeyState::Pressed => self.down(),
                HotKeyState::Released => self.up(),
            },
            Event::Hotkey(_) => {}
            Event::Transcribed(job, text) => self.finish(job, text),
            Event::ModelFailed(why) => {
                eprintln!("trice: the speech model could not be loaded: {why}");
                event_loop.exit();
            }
        }
    }
}

impl Gesture {
    fn down(&mut self) {
        if self.press.is_some() {
            return; // the key repeats while held
        }
        self.microphone.start();
        self.press = Some(Press {
            at: Instant::now(),
            unix_ms: unix_ms(),
        });
    }

    fn up(&mut self) {
        let Some(press) = self.press.take() else {
            return;
        };
        let timing = Timing {
            started_unix_ms: press.unix_ms,
            held: press.at.elapsed(),
            released: Instant::now(),
        };
        let mut audio = self.microphone.stop();
        if let Some(file) = &self.replay {
            audio = Audio::from_wav(file);
        }
        let failed = |why: &str| Outcome::Failed(why.into());
        let outcome = match audio {
            _ if timing.held < MIN_HOLD => Outcome::Aborted,
            Ok(audio) if audio.is_silent() => {
                failed("the microphone picked up only silence; check that it is not muted")
            }
            Ok(audio) => match self.transcriber.send(Job { audio, timing }) {
                Ok(()) => return,
                Err(mpsc::SendError(job)) => {
                    return self.record(
                        &job.timing,
                        String::new(),
                        failed("the transcriber stopped"),
                    );
                }
            },
            Err(e) => failed(&e.to_string()),
        };
        self.record(&timing, String::new(), outcome);
    }

    fn finish(&mut self, job: Job, text: std::result::Result<String, String>) {
        let (text, outcome) = match text {
            Ok(text) if text.is_empty() => (text, Outcome::Empty),
            Ok(text) => match self.type_text(&text) {
                Ok(()) => (text, Outcome::Inserted),
                Err(e) => (text, Outcome::Failed(e)),
            },
            Err(e) => (String::new(), Outcome::Failed(e)),
        };
        self.record(&job.timing, text, outcome);
    }

    /// Types `text` into the focused app.
    fn type_text(&mut self, text: &str) -> std::result::Result<(), String> {
        // The user may still hold the gesture's modifiers, and typing under
        // them would fire shortcuts. Let go of exactly those.
        let mods = self.hotkey.mods;
        let held = [
            (Modifiers::CONTROL, Key::Control),
            (Modifiers::SHIFT, Key::Shift),
            (Modifiers::ALT, Key::Alt),
            (Modifiers::META, Key::Meta),
        ];
        for (modifier, key) in held {
            if mods.contains(modifier) {
                self.keyboard
                    .key(key, Direction::Release)
                    .map_err(|e| e.to_string())?;
            }
        }
        self.keyboard.text(text).map_err(|e| e.to_string())
    }

    fn record(&mut self, timing: &Timing, text: String, outcome: Outcome) {
        let episode = Episode {
            started_at_ms: timing.started_unix_ms,
            held_ms: millis(timing.held),
            latency_ms: millis(timing.released.elapsed()),
            text,
            outcome,
            reaction: None,
        };
        println!("{}", describe(&episode));
        if let Err(e) = self.log.append(&episode) {
            eprintln!("trice: the log could not be written: {e}");
        }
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
        Outcome::Inserted => format!("{timing}: {}", episode.text),
        Outcome::Empty => format!("{timing}: nothing recognised"),
        Outcome::Aborted => "too short, ignored".into(),
        Outcome::Failed(why) => format!("{timing}: failed, {why}"),
    }
}

fn millis(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(millis)
        .unwrap_or(0)
}

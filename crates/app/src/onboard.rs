//! `trice onboard`: sets Trice up in one pass. It downloads the speech
//! model, listens once and shows what it heard, checks the key and the
//! answer service, starts Trice at login and now, and ends with the user's
//! first real gesture.

use std::io::{self, Write as _};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use trice_core::{Log, Outcome};
use trice_voice::{Microphone, Transcriber, default_microphone};

use crate::answer::Provider;
use crate::background::{self, State};
use crate::doctor::{self, Finding, Status, decibels};
use crate::{Paths, Result, gesture, settings};

/// How long the microphone test listens.
const LISTEN: Duration = Duration::from_secs(4);

/// How long onboarding waits for the first gesture.
const FIRST_GESTURE: Duration = Duration::from_secs(180);

pub fn run(paths: &Paths) -> Result {
    println!("Setting up Trice\n");
    // A running Trice holds the key, and would answer the test gesture.
    if let State::Running(_) = background::state(paths) {
        background::stop(paths)?;
    }

    let model = doctor::speech_model(paths, true);
    let model_complete = model.status == Status::Ok;
    show("Speech model", &model);
    if !model_complete {
        return Err("Trice needs the speech model; run trice onboard again".into());
    }

    let mut transcriber = Transcriber::load(&paths.model)?;
    show("Microphone", &listen(&mut transcriber));
    drop(transcriber);

    let hotkey = doctor::hotkey(paths);
    let hotkey_free = hotkey.status == Status::Ok;
    show("Hotkey", &hotkey);
    if !hotkey_free {
        return Err("Trice needs its key: choose a free one with \
                    trice config set TRICE_HOTKEY, then run trice onboard again"
            .into());
    }
    show("Answers", &answers(paths));

    show(
        "At login",
        &match background::enable_at_login() {
            Ok(()) => Finding::ok(format!("starts Trice ({})", background::login_entry())),
            Err(why) => Finding::note(
                format!("cannot start Trice at login: {why}"),
                "Start it yourself with trice start after logging in.",
            ),
        },
    );
    let pid = background::start(paths)?;
    show(
        "Background",
        &Finding::ok(format!("running (process {pid})")),
    );
    if cfg!(target_os = "macos") {
        println!("\nmacOS asks whether Trice may control the computer. Allow it under");
        println!("Accessibility so Trice can type, and allow the microphone when asked.");
    }

    first_gesture(paths)
}

fn show(name: &str, finding: &Finding) {
    print!("{}", doctor::line(name, finding));
}

/// Records a sentence and shows what Trice understood. Offers another try
/// while the microphone hears nothing.
fn listen(transcriber: &mut Transcriber) -> Finding {
    loop {
        let finding = listen_once(transcriber);
        if finding.status == Status::Ok {
            return finding;
        }
        show("Microphone", &finding);
        if !ask("Press Enter to try again, or type skip and press Enter to go on.") {
            return finding;
        }
    }
}

fn listen_once(transcriber: &mut Transcriber) -> Finding {
    let Some(name) = default_microphone() else {
        return Finding::broken(
            "no microphone is set as the default input",
            "Connect one, or choose an input in the system's sound settings.",
        );
    };
    println!("  Say a sentence now.");
    let microphone = Microphone::new();
    microphone.start();
    let started = Instant::now();
    while started.elapsed() < LISTEN {
        print!("\r  {}", meter(microphone.level()));
        let _ = io::stdout().flush();
        thread::sleep(Duration::from_millis(50));
    }
    print!("\r{}\r", " ".repeat(48));
    let audio = match microphone.stop() {
        Ok(audio) => audio,
        Err(e) => {
            return Finding::broken(
                format!("{name} cannot be opened: {e}"),
                "Close apps that hold it exclusively, or allow Trice to use the microphone.",
            );
        }
    };
    if audio.is_silent() {
        return Finding::broken(
            format!("{name} hears nothing at all"),
            "Unmute it, or allow apps to use it in the privacy settings.",
        );
    }
    match transcriber.transcribe(&audio) {
        Ok(text) if !text.trim().is_empty() => {
            Finding::ok(format!("{name} heard \u{201c}{}\u{201d}", text.trim()))
        }
        Ok(_) => Finding::broken(
            format!("no speech recognised, loudest at {}", decibels(audio.rms())),
            "Speak closer to the microphone, or choose another input.",
        ),
        Err(e) => Finding::broken(format!("recognition failed: {e}"), "Run trice doctor."),
    }
}

/// A loudness bar: -55 dBFS is empty, -15 dBFS is full.
fn meter(rms: f32) -> String {
    const WIDTH: usize = 32;
    let level = match rms > 0.0 {
        true => ((20.0 * rms.log10() + 55.0) / 40.0).clamp(0.0, 1.0),
        false => 0.0,
    };
    let filled = (level * WIDTH as f32).round() as usize;
    format!("{}{}", "█".repeat(filled), "·".repeat(WIDTH - filled))
}

/// Checks the answer service, and offers to add a Claude key when none is
/// set. Answers are optional: dictation works without them.
fn answers(paths: &Paths) -> Finding {
    if Provider::configured(paths).is_ok() {
        return doctor::answers(paths);
    }
    println!("  Answers need a model. Paste a Claude API key to use Claude; it is kept in the");
    println!("  system keychain. Press Enter to skip. Keys are at console.anthropic.com.");
    let key = rpassword::prompt_password("  Key: ").unwrap_or_default();
    if key.trim().is_empty() {
        return doctor::answers(paths);
    }
    match settings::set(paths, "ANTHROPIC_API_KEY", &key) {
        Ok(()) => doctor::answers(paths),
        Err(why) => Finding::broken(
            format!("the key could not be saved: {why}"),
            "Run trice config set ANTHROPIC_API_KEY.",
        ),
    }
}

/// Asks a yes-or-skip question on the terminal. Enter means yes.
fn ask(question: &str) -> bool {
    println!("  {question}");
    let mut answer = String::new();
    io::stdin().read_line(&mut answer).is_ok() && !answer.trim().eq_ignore_ascii_case("skip")
}

/// Waits for the user's first gesture and says how it went.
fn first_gesture(paths: &Paths) -> Result {
    let (spec, _) = gesture::hotkey(paths)?;
    let seen = Log::read(&paths.log).map(|e| e.len()).unwrap_or(0);
    println!("\nTry it: click into any text field, hold {spec}, say a sentence and let go.");
    println!("Tap {spec} instead to ask a question. Press Enter here when you're done.");

    let (enter, entered) = mpsc::channel();
    thread::spawn(move || {
        let _ = io::stdin().read_line(&mut String::new());
        let _ = enter.send(());
    });
    let deadline = Instant::now() + FIRST_GESTURE;
    let mut reported = seen;
    while Instant::now() < deadline {
        if entered.recv_timeout(Duration::from_millis(250)).is_ok() {
            break;
        }
        let Ok(episodes) = Log::read(&paths.log) else {
            continue;
        };
        for episode in episodes.iter().skip(reported) {
            println!("  {}", first_words(&episode.outcome));
        }
        reported = reported.max(episodes.len());
    }
    println!("\nTrice is set up and starts when you log in.");
    println!("trice doctor checks it, and trice stop and trice start control it.");
    Ok(())
}

/// How a gesture during onboarding went, in a line.
fn first_words(outcome: &Outcome) -> String {
    match outcome {
        Outcome::Inserted(landed) => format!("✓ Typed \u{201c}{landed}\u{201d}"),
        Outcome::Acted => "✓ Done".into(),
        Outcome::Answered(_) => "✓ Answered".into(),
        Outcome::Empty => "· Nothing recognised. Hold the key a moment longer and speak.".into(),
        Outcome::Aborted => "· That was a tap. Hold the key while you speak.".into(),
        Outcome::Failed(why) => format!("✗ That didn't work: {why}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_meter_fills_with_loudness() {
        assert_eq!(meter(0.0), "·".repeat(32));
        assert_eq!(meter(1.0), "█".repeat(32));
        let half = meter(10f32.powf(-35.0 / 20.0));
        assert_eq!(half.matches('█').count(), 16);
    }

    #[test]
    fn gestures_read_as_one_line() {
        assert_eq!(
            first_words(&Outcome::Inserted("Hello".into())),
            "✓ Typed \u{201c}Hello\u{201d}"
        );
        assert!(first_words(&Outcome::Aborted).contains("Hold the key"));
    }
}

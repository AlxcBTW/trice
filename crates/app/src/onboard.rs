//! `trice onboard`: sets Trice up in one pass. It downloads the speech
//! model, listens once and shows what it heard, checks the key and the
//! answer service, starts Trice at login and now, and ends with the user's
//! first real gesture. It counts its steps, so the user knows where they are.

use std::io::{self, Write as _};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use trice_core::{Log, Outcome};
use trice_voice::{Microphone, Transcriber, default_microphone};

use crate::answer::Provider;
use crate::background::{self, State};
use crate::doctor::{self, Finding, Status, decibels};
use crate::term::{self, Tone};
use crate::{Paths, Result, gesture, settings};

/// How many steps onboarding has.
const STEPS: usize = 5;

/// Where Ollama listens by default.
const OLLAMA: &str = "http://localhost:11434";

/// How long the microphone test listens.
const LISTEN: Duration = Duration::from_secs(4);

/// How long onboarding waits for the first gesture.
const FIRST_GESTURE: Duration = Duration::from_secs(180);

pub fn run(paths: &Paths) -> Result {
    println!("Setting up Trice. {STEPS} steps, about 3 minutes.");
    // A running Trice holds the key, and would answer the test gesture.
    if let State::Running(_) = background::state(paths) {
        background::stop(paths)?;
    }

    step(1, "Speech model");
    let model = doctor::speech_model(paths, true);
    let model_complete = model.status == Status::Ok;
    show(&model);
    if !model_complete {
        return Err("Trice needs the speech model; run trice onboard again".into());
    }

    step(2, "Microphone");
    if cfg!(target_os = "macos") {
        println!("  macOS will ask for the microphone now; allow it. It asks for Accessibility");
        println!("  next, so Trice can type; allow that too.");
    }
    let mut transcriber = Transcriber::load(&paths.model)?;
    show(&listen(&mut transcriber));
    drop(transcriber);

    step(3, "Hotkey");
    let hotkey = doctor::hotkey(paths);
    let hotkey_free = hotkey.status == Status::Ok;
    show(&hotkey);
    if !hotkey_free {
        return Err("Trice needs its key: choose a free one with \
                    trice config set TRICE_HOTKEY, then run trice onboard again"
            .into());
    }

    step(4, "Answers");
    show(&answers(paths));

    step(5, "Start");
    show(&match background::enable_at_login() {
        Ok(()) => Finding::ok("Starts when you log in"),
        Err(why) => Finding::note(
            format!("Cannot start at login: {why}"),
            "Start it yourself with trice start after logging in.",
        ),
    });
    background::start(paths)?;
    show(&Finding::ok("Running in the background"));

    first_gesture(paths)
}

/// The heading of a step: "2/5 Microphone", after a blank line.
fn step_header(number: usize, name: &str) -> String {
    format!("\n{number}/{STEPS} {name}\n")
}

fn step(number: usize, name: &str) {
    print!("{}", step_header(number, name));
}

/// The result of a step, indented under its heading: a mark and the detail,
/// then how to fix it.
fn result_line(finding: &Finding, color: bool) -> String {
    let (mark, tone) = match finding.status {
        Status::Ok => ("✓", Tone::Good),
        Status::Note => ("·", Tone::Quiet),
        Status::Broken => ("✗", Tone::Problem),
    };
    let mut text = format!(
        "  {} {}\n",
        term::paint(mark, tone, color),
        finding.detail()
    );
    if let Some(fix) = finding.fix() {
        text.push_str(&format!("    {fix}\n"));
    }
    text
}

fn show(finding: &Finding) {
    print!("{}", result_line(finding, term::stdout_color()));
}

/// Records a sentence and shows what Trice understood. Offers another try
/// while the microphone hears nothing.
fn listen(transcriber: &mut Transcriber) -> Finding {
    loop {
        let finding = listen_once(transcriber);
        if finding.status == Status::Ok {
            return finding;
        }
        show(&finding);
        if !ask("Press Enter to try again, or type skip.") {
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
    println!("  Say something, for example: \u{201c}Remind me to call Anna at three.\u{201d}");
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

/// What the user picks for answers.
#[derive(Debug, PartialEq, Eq)]
enum Choice {
    Claude,
    Local,
    Skip,
}

/// The three ways to get a model, one per line. Enter picks the first.
fn menu() -> String {
    "  Trice needs a model to answer and to operate your apps. Dictation works without one.\n\
     \n\
     \x20 1  Claude   paste an API key; it stays in your system keychain\n\
     \x20 2  Local    a model on this PC, through Ollama\n\
     \x20 3  Skip     dictation only, for now\n"
        .into()
}

/// What an answer to "Choose 1, 2 or 3" means; Enter is Claude.
fn parse_choice(answer: &str) -> Option<Choice> {
    match answer.trim().to_lowercase().as_str() {
        "" | "1" | "claude" => Some(Choice::Claude),
        "2" | "local" | "ollama" => Some(Choice::Local),
        "3" | "skip" => Some(Choice::Skip),
        _ => None,
    }
}

/// Checks the answer service, and helps to connect a model when none is
/// set: Claude with a key, a local model, or none. Answers are optional:
/// dictation works without them. The key goes where `trice config set`
/// puts it.
fn answers(paths: &Paths) -> Finding {
    if Provider::configured(paths).is_ok() {
        return doctor::answers(paths);
    }
    print!("{}", menu());
    loop {
        let Some(answer) = read("  Choose 1, 2 or 3 [1]: ") else {
            return skipped();
        };
        match parse_choice(&answer) {
            Some(Choice::Claude) => {
                if let Some(found) = claude(paths) {
                    return found;
                }
            }
            Some(Choice::Local) => {
                if let Some(found) = local(paths) {
                    return found;
                }
            }
            Some(Choice::Skip) => return skipped(),
            None => println!("  Type 1, 2 or 3."),
        }
    }
}

fn skipped() -> Finding {
    Finding::note(
        "Skipped. Dictation works without a model.",
        "Add one later with trice config set ANTHROPIC_API_KEY.",
    )
}

/// Asks for a Claude key and checks it. `None` goes back to the choice.
fn claude(paths: &Paths) -> Option<Finding> {
    println!("  Get a key at console.anthropic.com. What you paste stays hidden.");
    let key = rpassword::prompt_password("  Key (Enter to go back): ").unwrap_or_default();
    if key.trim().is_empty() {
        return None;
    }
    if let Err(why) = settings::set(paths, "ANTHROPIC_API_KEY", &key) {
        return Some(Finding::broken(
            format!("The key could not be saved: {why}"),
            "Run trice config set ANTHROPIC_API_KEY.",
        ));
    }
    println!("  Checking the key…");
    Some(doctor::answers(paths))
}

/// Connects a model that Ollama serves on this PC. `None` goes back to the
/// choice.
fn local(paths: &Paths) -> Option<Finding> {
    let models = match ollama_models() {
        Some(models) if !models.is_empty() => models,
        Some(_) => {
            println!(
                "  Ollama runs but has no model yet. Run ollama pull with a model name, then choose again."
            );
            return None;
        }
        None => {
            println!(
                "  Ollama was not found at localhost:11434. Install it from ollama.com and start it,"
            );
            println!("  then choose again, or pick another option.");
            return None;
        }
    };
    let first = &models[0];
    let mut prompt = format!(
        "  Found {}. Press Enter to use {first}, or type another name: ",
        term::count(models.len(), "model", "models")
    );
    let model = loop {
        let Some(said) = read(&prompt) else {
            // Closed input: take the first, as Enter would.
            break first.clone();
        };
        match said.trim() {
            "" => break first.clone(),
            other => match installed(&models, other) {
                Some(name) => break name.to_owned(),
                None => {
                    println!(
                        "  Ollama has no model called {other}. Installed: {}.",
                        models.join(", ")
                    );
                    prompt = "  Type one of those names, or press Enter for the first: ".into();
                }
            },
        }
    };
    let model = model.as_str();
    let saved = settings::set(paths, "OPENAI_BASE_URL", &format!("{OLLAMA}/v1"))
        .and_then(|()| settings::set(paths, "TRICE_MODEL", model));
    if let Err(why) = saved {
        return Some(Finding::broken(
            format!("The model could not be saved: {why}"),
            "Run trice config set OPENAI_BASE_URL and trice config set TRICE_MODEL.",
        ));
    }
    println!("  Checking {model}…");
    Some(doctor::answers(paths))
}

/// The installed model a typed name means: Ollama calls `llama3` the same
/// as `llama3:latest`.
fn installed<'a>(models: &'a [String], typed: &str) -> Option<&'a str> {
    models
        .iter()
        .find(|name| name.as_str() == typed || name.as_str() == format!("{typed}:latest"))
        .map(String::as_str)
}

/// The names of the models Ollama has, or `None` when it does not answer.
fn ollama_models() -> Option<Vec<String>> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(2)))
        .build()
        .into();
    let mut response = agent.get(format!("{OLLAMA}/api/tags")).call().ok()?;
    models_in(&response.body_mut().read_to_string().ok()?)
}

/// The model names in Ollama's `/api/tags` reply.
fn models_in(json: &str) -> Option<Vec<String>> {
    let tags: serde_json::Value = serde_json::from_str(json).ok()?;
    let models = tags.get("models")?.as_array()?;
    Some(
        models
            .iter()
            .filter_map(|model| model.get("name")?.as_str().map(str::to_owned))
            .collect(),
    )
}

/// Asks for a line of text; `None` when the input is closed.
fn read(prompt: &str) -> Option<String> {
    print!("{prompt}");
    let _ = io::stdout().flush();
    let mut answer = String::new();
    match io::stdin().read_line(&mut answer) {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(answer),
    }
}

/// Asks a yes-or-skip question on the terminal. Enter means yes; a closed
/// input means no, as in [`read`], or a loop that asks again never ends.
fn ask(question: &str) -> bool {
    println!("  {question}");
    let mut answer = String::new();
    goes_on(io::stdin().read_line(&mut answer), &answer)
}

/// Whether what `read_line` gave means "go on": not at the end of the input,
/// not on an error, and not when the user typed skip.
fn goes_on(read: io::Result<usize>, answer: &str) -> bool {
    match read {
        Ok(0) | Err(_) => false,
        Ok(_) => !answer.trim().eq_ignore_ascii_case("skip"),
    }
}

/// Waits for the user's first gesture and says how it went.
fn first_gesture(paths: &Paths) -> Result {
    let (spec, _) = gesture::hotkey(paths)?;
    let seen = Log::read(&paths.log).map(|e| e.len()).unwrap_or(0);
    println!("\nTry it. Click into any text field, hold {spec}, say a sentence and let go.");
    println!("To see it act, hold {spec} and say \u{201c}open Notepad and type hello\u{201d}.");
    println!("Press Enter here to skip this.");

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
        let mut worked = false;
        for episode in episodes.iter().skip(reported) {
            println!("  {}", first_words(&episode.outcome));
            worked |= worked_out(&episode.outcome);
        }
        reported = reported.max(episodes.len());
        if worked {
            println!("\nThat's it. The more you use Trice, the less you say.");
            break;
        }
    }
    print!("{}", farewell(&spec));
    Ok(())
}

/// What ends onboarding: the gesture did what was said.
fn worked_out(outcome: &Outcome) -> bool {
    matches!(
        outcome,
        Outcome::Inserted(_) | Outcome::Acted | Outcome::Answered(_)
    )
}

/// The last words: what to do next, then the three commands.
fn farewell(spec: &str) -> String {
    format!(
        "\nHold {spec} and speak. Tap it to type.\n\
         Trice starts when you log in. trice doctor checks it; trice stop and trice start control it.\n"
    )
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
    fn steps_count_up_and_results_sit_under_them() {
        assert_eq!(step_header(2, "Microphone"), "\n2/5 Microphone\n");
        assert_eq!(
            result_line(&Finding::ok("Running in the background"), false),
            "  ✓ Running in the background\n"
        );
        assert_eq!(
            result_line(&Finding::broken("hears nothing", "Unmute it."), true),
            "  \x1b[33m✗\x1b[0m hears nothing\n    Unmute it.\n"
        );
    }

    #[test]
    fn the_model_choice_has_three_ways_and_enter_picks_claude() {
        let menu = menu();
        assert_eq!(
            menu.lines()
                .filter(|l| l.contains(" 1  ") || l.contains(" 2  ") || l.contains(" 3  "))
                .count(),
            3
        );
        assert_eq!(parse_choice("\n"), Some(Choice::Claude));
        assert_eq!(parse_choice(" 2 "), Some(Choice::Local));
        assert_eq!(parse_choice("Skip"), Some(Choice::Skip));
        assert_eq!(parse_choice("4"), None);
    }

    #[test]
    fn ollama_models_are_read_from_its_tags() {
        let tags = r#"{"models":[{"name":"llama3.1:8b","size":1},{"name":"qwen3:4b"}]}"#;
        assert_eq!(
            models_in(tags),
            Some(vec!["llama3.1:8b".to_owned(), "qwen3:4b".to_owned()])
        );
        assert_eq!(models_in(r#"{"models":[]}"#), Some(vec![]));
        assert_eq!(models_in("not json"), None);
    }

    #[test]
    fn the_end_of_input_is_no_and_enter_is_yes() {
        assert!(!goes_on(Ok(0), ""));
        assert!(!goes_on(Err(io::Error::other("closed")), ""));
        assert!(!goes_on(
            Ok(5),
            "Skip
"
        ));
        assert!(goes_on(
            Ok(1),
            "
"
        ));
    }

    #[test]
    fn a_typed_model_must_be_an_installed_one() {
        let models = vec!["llama3:latest".to_owned(), "qwen3:4b".to_owned()];
        assert_eq!(installed(&models, "qwen3:4b"), Some("qwen3:4b"));
        assert_eq!(installed(&models, "llama3"), Some("llama3:latest"));
        assert_eq!(installed(&models, "llama3:latest"), Some("llama3:latest"));
        assert_eq!(installed(&models, "qwen3"), None);
        assert_eq!(installed(&models, "gpt-9"), None);
    }

    #[test]
    fn onboarding_ends_when_a_gesture_worked() {
        assert!(worked_out(&Outcome::Acted));
        assert!(worked_out(&Outcome::Inserted("Hi".into())));
        assert!(!worked_out(&Outcome::Empty));
        assert!(!worked_out(&Outcome::Failed("no".into())));
        assert!(farewell("Ctrl+Shift+Space").starts_with("\nHold Ctrl+Shift+Space and speak."));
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

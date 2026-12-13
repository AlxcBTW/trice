//! `trice doctor`: checks everything a gesture depends on, one line each,
//! and says how to fix what is broken. `--fix` repairs what Trice can
//! repair by itself.

use std::fmt::Write as _;
use std::io::IsTerminal;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use global_hotkey::GlobalHotKeyManager;
use trice_core::Log;
use trice_verbs::Verbs;
use trice_voice::{
    Audio, MODEL_NAME, Microphone, Transcriber, default_microphone, missing_model_files,
};

use crate::answer::Provider;
use crate::background::{self, State};
use crate::gesture::Desktop;
use crate::term::{self, Tone};
use crate::{Paths, Result, download_model, gesture};

/// How long the microphone listens to the room.
const LISTEN: Duration = Duration::from_millis(1500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Status {
    Ok,
    /// Works, but something is missing that the user may want.
    Note,
    Broken,
}

/// The result of one check.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Finding {
    pub(crate) status: Status,
    detail: String,
    fix: Option<String>,
    /// `trice doctor --fix` can repair it, so a terminal may offer to.
    repairable: bool,
}

impl Finding {
    pub(crate) fn ok(detail: impl Into<String>) -> Self {
        Self {
            status: Status::Ok,
            detail: detail.into(),
            fix: None,
            repairable: false,
        }
    }

    pub(crate) fn note(detail: impl Into<String>, fix: impl Into<String>) -> Self {
        Self {
            status: Status::Note,
            detail: detail.into(),
            fix: Some(fix.into()),
            repairable: false,
        }
    }

    pub(crate) fn broken(detail: impl Into<String>, fix: impl Into<String>) -> Self {
        Self {
            status: Status::Broken,
            detail: detail.into(),
            fix: Some(fix.into()),
            repairable: false,
        }
    }

    pub(crate) fn detail(&self) -> &str {
        &self.detail
    }

    pub(crate) fn fix(&self) -> Option<&str> {
        self.fix.as_deref()
    }

    /// Marks a finding that `trice doctor --fix` repairs.
    fn repairable(mut self) -> Self {
        self.repairable = true;
        self
    }
}

pub fn run(paths: &Paths, fix: bool) -> Result {
    println!("Trice doctor\n");
    let color = term::stdout_color();
    // Someone is here to answer: offer to repair what Trice can repair.
    let asking = !fix && std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    let mut broken = 0;
    let mut show = |name: &str, finding: Finding, repair: Option<&dyn Fn() -> Finding>| {
        let finding = match repair {
            Some(repair) if asking && finding.status != Status::Ok && finding.repairable => {
                print!("{}", head(name, &finding, color));
                match term::ask_yes("Fix it now? [Y/n]") {
                    true => {
                        let repaired = repair();
                        print!("{}", line(name, &repaired, color));
                        repaired
                    }
                    false => {
                        print!("{}", fix_line(&finding));
                        finding
                    }
                }
            }
            _ => {
                print!("{}", line(name, &finding, color));
                finding
            }
        };
        broken += usize::from(finding.status == Status::Broken);
        finding.status
    };

    let model = speech_model(paths, fix);
    let model_complete =
        show("Speech model", model, Some(&|| speech_model(paths, true))) == Status::Ok;
    if model_complete {
        show("Recognition", recognition(paths), None);
    }
    show("Microphone", microphone(), None);
    show("Hotkey", hotkey(paths), None);
    show("Answers", answers(paths), None);
    show("Verbs", verbs(), None);
    show("Log", log(paths), None);
    let mut background = running(paths, fix && model_complete);
    // It starts only on a complete model.
    background.repairable &= model_complete;
    show("Background", background, Some(&|| running(paths, true)));

    println!();
    match broken {
        0 => {
            println!("Everything Trice needs works.");
            if let Ok((spec, _)) = gesture::hotkey(paths) {
                println!("Hold {spec} and say something.");
            }
            Ok(())
        }
        1 => Err("1 problem found; fix it and run trice doctor again".into()),
        n => Err(format!("{n} problems found; fix them and run trice doctor again").into()),
    }
}

/// One check as printed: a mark, the name in a column, the detail, and the
/// fix indented below.
pub(crate) fn line(name: &str, finding: &Finding, color: bool) -> String {
    head(name, finding, color) + &fix_line(finding)
}

/// The mark, the name and the detail of a check.
fn head(name: &str, finding: &Finding, color: bool) -> String {
    let (mark, tone) = match finding.status {
        Status::Ok => ("✓", Tone::Good),
        Status::Note => ("·", Tone::Quiet),
        Status::Broken => ("✗", Tone::Problem),
    };
    format!(
        "{} {name:<13}{}\n",
        term::paint(mark, tone, color),
        finding.detail
    )
}

/// How to fix a check, indented under its detail; nothing when it needs none.
fn fix_line(finding: &Finding) -> String {
    let mut text = String::new();
    if let Some(fix) = &finding.fix {
        let _ = writeln!(text, "  {:<13}{fix}", "");
    }
    text
}

pub(crate) fn speech_model(paths: &Paths, fix: bool) -> Finding {
    let missing = missing_model_files(&paths.model);
    if missing.is_empty() {
        return Finding::ok(MODEL_NAME);
    }
    if fix {
        println!("Trice needs a one-time 670 MB speech model that stays on this PC.");
        println!("You can stop with Ctrl+C and start again; finished files are kept.");
        return match download_model(paths) {
            Ok(()) => Finding::ok(format!("{MODEL_NAME}, downloaded")),
            Err(e) => Finding::broken(
                format!("download failed: {e}"),
                "Check the internet connection and run trice doctor --fix again.",
            ),
        };
    }
    Finding::broken(
        format!("{} of 4 files missing or incomplete", missing.len()),
        "Run trice doctor --fix to download them (670 MB).",
    )
    .repairable()
}

fn recognition(paths: &Paths) -> Finding {
    let started = Instant::now();
    let mut transcriber = match Transcriber::load(&paths.model) {
        Ok(transcriber) => transcriber,
        Err(e) => {
            return Finding::broken(
                format!("the model does not load: {e}"),
                "Delete the model folder and run trice doctor --fix.",
            );
        }
    };
    let loaded = started.elapsed();
    let second = Audio::new(&vec![0.0; 16_000], 1, 16_000);
    let started = Instant::now();
    match transcriber.transcribe(&second) {
        Ok(_) => Finding::ok(format!(
            "loads in {:.1} s, 1 s of audio takes {} ms",
            loaded.as_secs_f64(),
            started.elapsed().as_millis()
        )),
        Err(e) => Finding::broken(
            format!("the model loads but fails: {e}"),
            "Delete the model folder and run trice doctor --fix.",
        ),
    }
}

fn microphone() -> Finding {
    let Some(name) = default_microphone() else {
        return Finding::broken(
            "no microphone is set as the default input",
            "Connect one, or choose an input in the system's sound settings.",
        );
    };
    let microphone = Microphone::new();
    microphone.start();
    thread::sleep(LISTEN);
    match microphone.stop() {
        Ok(audio) if audio.is_silent() => Finding::broken(
            format!("{name} hears nothing at all"),
            "Unmute it, or allow apps to use it in the privacy settings.",
        ),
        Ok(audio) => Finding::ok(format!("{name}, room at {}", decibels(audio.rms()))),
        Err(e) => Finding::broken(
            format!("{name} cannot be opened: {e}"),
            "Close apps that hold it exclusively, or check that Trice may use the microphone.",
        ),
    }
}

pub(crate) fn decibels(rms: f32) -> String {
    match rms > 0.0 {
        true => format!("{:.0} dBFS", 20.0 * rms.log10()),
        false => "silence".into(),
    }
}

pub(crate) fn hotkey(paths: &Paths) -> Finding {
    let (spec, hotkey) = match gesture::hotkey(paths) {
        Ok(parsed) => parsed,
        Err(e) => {
            return Finding::broken(
                e.to_string(),
                "Run trice config set TRICE_HOTKEY with a combination such as ctrl+alt+space.",
            );
        }
    };
    if let State::Running(_) = background::state(paths) {
        return Finding::ok(format!("{spec}, held by the running Trice"));
    }
    let free = GlobalHotKeyManager::new().and_then(|manager| {
        manager.register(hotkey)?;
        manager.unregister(hotkey)
    });
    match free {
        Ok(()) => Finding::ok(format!("{spec} is free")),
        Err(_) => Finding::broken(
            format!("{spec} is taken"),
            "Quit the app that uses it, or choose another with trice config set TRICE_HOTKEY.",
        ),
    }
}

pub(crate) fn answers(paths: &Paths) -> Finding {
    let provider = match Provider::configured(paths) {
        Ok(provider) => provider,
        Err(unset) => {
            return Finding::note(
                "No model connected. Dictation works without one.",
                plain(unset.fix),
            );
        }
    };
    match provider.check() {
        Ok(()) => Finding::ok(format!("{} answers", provider.model())),
        Err(why) => Finding::broken(
            format!("{}: {why}", provider.model()),
            "Check the key, the address and the model with trice config.",
        ),
    }
}

/// Loads the verbs as Trice does at start, which opens nothing.
fn verbs() -> Finding {
    match Verbs::builtin(Arc::new(Desktop::new(None, None))) {
        Ok(verbs) => Finding::ok(format!("{} loaded", verbs.contracts().count())),
        Err(why) => Finding::broken(
            format!("did not load: {why}"),
            "This copy of Trice is damaged; install it again.",
        ),
    }
}

fn log(paths: &Paths) -> Finding {
    if let Err(e) = Log::open(&paths.log) {
        return Finding::broken(
            format!("cannot be written: {e}"),
            format!("Check that {} is writable.", paths.log.display()),
        );
    }
    match Log::read(&paths.log) {
        Ok(episodes) => Finding::ok(term::count(episodes.len(), "gesture", "gestures")),
        Err(e) => Finding::broken(
            format!("cannot be read: {e}"),
            format!(
                "Move {} aside; Trice starts a new one.",
                paths.log.display()
            ),
        ),
    }
}

/// Whether Trice runs and starts at login. With `start`, starts it.
fn running(paths: &Paths, start: bool) -> Finding {
    let at_login = background::starts_at_login();
    let state = match (background::state(paths), start) {
        (State::Stopped, true) => match background::start(paths) {
            Ok(pid) => State::Running(pid),
            Err(why) => {
                return Finding::broken(
                    format!("does not start: {why}"),
                    "Fix the problem above, then run trice start.",
                );
            }
        },
        (state, _) => state,
    };
    match (state, at_login) {
        (State::Running(pid), true) => {
            Finding::ok(format!("running (process {pid}), starts at login"))
        }
        (State::Running(pid), false) => Finding::note(
            format!("running (process {pid}), but not started at login"),
            "Run trice onboard to start it at login.",
        ),
        (State::Stopped, true) => {
            Finding::broken("not running", "Run trice start, or trice doctor --fix.").repairable()
        }
        (State::Stopped, false) => Finding::note(
            "not running",
            "Run trice onboard to set it up and start it.",
        ),
    }
}

/// Island markup as terminal text: the code tags go, the words stay.
pub(crate) fn plain(markup: &str) -> String {
    markup
        .replace("<code>", "")
        .replace("</code>", "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finding_prints_on_one_line_and_its_fix_below() {
        let ok = line("Hotkey", &Finding::ok("Ctrl+Shift+Space is free"), false);
        assert_eq!(ok, "✓ Hotkey       Ctrl+Shift+Space is free\n");
        let broken = line(
            "Microphone",
            &Finding::broken("hears nothing", "Unmute it."),
            false,
        );
        assert_eq!(
            broken,
            "✗ Microphone   hears nothing\n               Unmute it.\n"
        );
    }

    #[test]
    fn marks_are_colored_on_request_and_the_words_never_are() {
        let finding = Finding::broken("hears nothing", "Unmute it.");
        assert_eq!(
            line("Microphone", &finding, true),
            "\x1b[33m✗\x1b[0m Microphone   hears nothing\n               Unmute it.\n"
        );
        assert_eq!(
            line("Log", &Finding::note("empty", "Say something."), true),
            "\x1b[2m·\x1b[0m Log          empty\n               Say something.\n"
        );
    }

    #[test]
    fn a_prompt_follows_the_finding_without_its_fix_line() {
        let finding =
            Finding::broken("2 of 4 files missing", "Run trice doctor --fix.").repairable();
        assert_eq!(
            head("Speech model", &finding, false),
            "✗ Speech model 2 of 4 files missing\n"
        );
        assert_eq!(
            fix_line(&finding),
            "               Run trice doctor --fix.\n"
        );
        assert_eq!(fix_line(&Finding::ok("fine")), "");
    }

    #[test]
    fn markup_becomes_plain_text() {
        assert_eq!(
            plain("Set <code>A</code>, or\n          <code>B</code>."),
            "Set A, or B."
        );
    }

    #[test]
    fn loudness_reads_in_decibels() {
        assert_eq!(decibels(0.0), "silence");
        assert_eq!(decibels(0.01), "-40 dBFS");
    }
}

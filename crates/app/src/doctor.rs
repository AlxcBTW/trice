//! `trice doctor`: checks everything a gesture depends on, one line each,
//! and says how to fix what is broken. `--fix` repairs what Trice can
//! repair by itself.

use std::fmt::Write as _;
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
}

impl Finding {
    pub(crate) fn ok(detail: impl Into<String>) -> Self {
        Self {
            status: Status::Ok,
            detail: detail.into(),
            fix: None,
        }
    }

    pub(crate) fn note(detail: impl Into<String>, fix: impl Into<String>) -> Self {
        Self {
            status: Status::Note,
            detail: detail.into(),
            fix: Some(fix.into()),
        }
    }

    pub(crate) fn broken(detail: impl Into<String>, fix: impl Into<String>) -> Self {
        Self {
            status: Status::Broken,
            detail: detail.into(),
            fix: Some(fix.into()),
        }
    }
}

pub fn run(paths: &Paths, fix: bool) -> Result {
    println!("Trice doctor\n");
    let mut broken = 0;
    let mut show = |name: &str, finding: Finding| {
        print!("{}", line(name, &finding));
        broken += usize::from(finding.status == Status::Broken);
    };

    let model = speech_model(paths, fix);
    let model_complete = model.status == Status::Ok;
    show("Speech model", model);
    if model_complete {
        show("Recognition", recognition(paths));
    }
    show("Microphone", microphone());
    show("Hotkey", hotkey(paths));
    show("Answers", answers(paths));
    show("Verbs", verbs());
    show("Log", log(paths));
    show("Background", running(paths, fix && model_complete));

    println!();
    match broken {
        0 => {
            println!("Everything Trice needs works.");
            Ok(())
        }
        1 => Err("1 problem found; fix it and run trice doctor again".into()),
        n => Err(format!("{n} problems found; fix them and run trice doctor again").into()),
    }
}

/// One check as printed: a mark, the name in a column, the detail, and the
/// fix indented below.
pub(crate) fn line(name: &str, finding: &Finding) -> String {
    let mark = match finding.status {
        Status::Ok => "✓",
        Status::Note => "·",
        Status::Broken => "✗",
    };
    let mut text = format!("{mark} {name:<13}{}\n", finding.detail);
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
                "no model connected; dictation works without one",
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
        Ok(verbs) => {
            let names: Vec<&str> = verbs.contracts().map(|c| c.name.as_str()).collect();
            Finding::ok(names.join(", "))
        }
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
        Ok(episodes) => Finding::ok(format!(
            "{} gestures in {}",
            episodes.len(),
            paths.log.display()
        )),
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
            Finding::broken("not running", "Run trice start, or trice doctor --fix.")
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
        let ok = line("Hotkey", &Finding::ok("ctrl+shift+space is free"));
        assert_eq!(ok, "✓ Hotkey       ctrl+shift+space is free\n");
        let broken = line(
            "Microphone",
            &Finding::broken("hears nothing", "Unmute it."),
        );
        assert_eq!(
            broken,
            "✗ Microphone   hears nothing\n               Unmute it.\n"
        );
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

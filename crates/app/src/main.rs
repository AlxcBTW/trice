//! The Trice desktop app.
//!
//! `trice` runs the gesture: hold the key and speak, and the text lands where
//! you are working; tap it to ask. `trice doctor` checks that everything
//! works, `trice report` summarises the local log, and
//! `trice transcribe <file.wav>` benchmarks speech recognition on a file.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use trice_core::{Log, Summary};
use trice_voice::{Audio, MODEL_NAME, Transcriber, ensure_model};

mod answer;
mod doctor;
mod gesture;
mod insert;
mod island;

type Result<T = ()> = std::result::Result<T, Box<dyn Error>>;

const USAGE: &str = "usage: trice [doctor [--fix] | report | transcribe <file.wav>]";

/// Where Trice keeps its files.
pub struct Paths {
    model: PathBuf,
    log: PathBuf,
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let paths = paths();
    let result = match args.as_slice() {
        [] => gesture::run(&paths),
        [command] if command == "doctor" => doctor::run(&paths, false),
        [command, flag] if command == "doctor" && flag == "--fix" => doctor::run(&paths, true),
        [command] if command == "report" => report(&paths),
        [command, file] if command == "transcribe" => transcribe(&paths, Path::new(file)),
        _ => Err(USAGE.into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("trice: {e}");
            ExitCode::FAILURE
        }
    }
}

fn paths() -> Paths {
    let root = dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Trice");
    Paths {
        model: root.join("models").join(MODEL_NAME),
        log: root.join("log.jsonl"),
    }
}

/// Downloads whatever part of the speech model is missing, saying so.
fn download_model(paths: &Paths) -> Result {
    ensure_model(&paths.model, |name, size| {
        println!("Downloading {name} ({} MB)…", size / 1_000_000);
    })?;
    Ok(())
}

/// Loads the speech model and says how long that took.
fn load_model(folder: &Path) -> std::result::Result<Transcriber, String> {
    let started = Instant::now();
    let transcriber = Transcriber::load(folder).map_err(|e| e.to_string())?;
    println!("Speech model loaded in {}.", seconds(started.elapsed()));
    Ok(transcriber)
}

fn report(paths: &Paths) -> Result {
    let episodes = Log::read(&paths.log)?;
    println!("{}", Summary::of(&episodes));
    println!("Log: {}", paths.log.display());
    Ok(())
}

/// Transcribes a file once cold and five times warm, and reports the speed.
fn transcribe(paths: &Paths, file: &Path) -> Result {
    let audio = Audio::from_wav(file)?;
    download_model(paths)?;
    let mut transcriber = load_model(&paths.model)?;

    let started = Instant::now();
    let text = transcriber.transcribe(&audio)?;
    let cold = started.elapsed();

    let mut warm: Vec<Duration> = (0..5)
        .map(|_| {
            let started = Instant::now();
            transcriber.transcribe(&audio).map(|_| started.elapsed())
        })
        .collect::<std::result::Result<_, _>>()?;
    warm.sort_unstable();
    let median = warm[warm.len() / 2];

    println!("{text}");
    println!(
        "Audio {} · first run {} · warm median {} · {:.0}x real time",
        seconds(audio.duration()),
        millis(cold),
        millis(median),
        audio.duration().as_secs_f64() / median.as_secs_f64().max(1e-9),
    );
    Ok(())
}

fn seconds(d: Duration) -> String {
    format!("{:.1} s", d.as_secs_f64())
}

fn millis(d: Duration) -> String {
    format!("{} ms", d.as_millis())
}

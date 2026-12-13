//! The Trice desktop app and its command line.
//!
//! Trice runs in the background: hold the key and speak, and the text lands
//! where you are working; tap it to ask. Plain `trice` sets it up the first
//! time and starts it afterwards. The other commands are listed in [`USAGE`].

use std::error::Error;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use trice_core::{Conventions, Curve, Ledger, Log, Summary};
use trice_voice::{Audio, MODEL_NAME, Transcriber, ensure_model, missing_model_files};

mod answer;
mod background;
mod catalog;
mod doctor;
mod gesture;
mod insert;
mod island;
mod learned;
mod onboard;
mod parts;
mod plan;
mod reaction;
mod reminders;
mod request;
mod routines;
mod servers;
mod settings;
mod term;
mod watch;

type Result<T = ()> = std::result::Result<T, Box<dyn Error>>;

const USAGE: &str = "\
usage: trice [command]

  (none)       set Trice up the first time, start it afterwards
  do [--verbose] [--background|--in-view] REQUEST
               do what REQUEST asks, here in the terminal; --verbose adds the
               tokens it used; --background keeps it off the mouse and
               keyboard, --in-view lets it take them (else TRICE_PLACE says)
  onboard      set Trice up: model, microphone, key, start at login
  start        start Trice in the background
  stop         stop it
  status       say whether it runs
  doctor       check everything Trice needs; --fix repairs what it can
  config       show the settings; config set NAME [VALUE], config unset NAME
  add ADDRESS|NAME [NAME]  add a remote MCP server (signs in through the browser,
                  or asks for a token); NAME may be linear, github, stripe, ...;
                  --header H asks for a key the server takes in header H
  add --command \"PROGRAM ARGS\" NAME  add a program on this computer as a server;
                  --env K=V and --secret K give it variables
  add --from claude|cursor|FILE [NAME ...]  add the servers another app has,
                  or those named; their keys go to the system keychain
  remove NAME     remove a server
  uninstall    stop Trice and no longer start it at login
  routines     list the routines Trice keeps and when each runs next
  report       summarise the local log
  learned      list what Trice learned; learned forget NUMBER forgets one
  transcribe   time speech recognition on a .wav file
  run          run Trice in this terminal instead of the background";

/// Where Trice keeps its files.
#[derive(Debug, Clone)]
pub struct Paths {
    root: PathBuf,
    model: PathBuf,
    log: PathBuf,
    /// The running instance's process id.
    pid: PathBuf,
    /// Why the background instance last stopped, if it failed.
    failure: PathBuf,
    /// Settings other than secrets.
    settings: PathBuf,
    /// Reminders that wait.
    reminders: PathBuf,
    /// The remote MCP servers added, with the tools they listed.
    servers: PathBuf,
    /// Routines that are kept.
    routines: PathBuf,
    /// What Trice learned, used and forgot.
    ledger: PathBuf,
}

impl Paths {
    fn in_folder(root: &Path) -> Self {
        Self {
            root: root.to_owned(),
            model: root.join("models").join(MODEL_NAME),
            log: root.join("log.jsonl"),
            pid: root.join("trice.pid"),
            failure: root.join("failure.txt"),
            settings: root.join("settings.json"),
            reminders: root.join("reminders.json"),
            servers: root.join("servers.json"),
            routines: root.join("routines.json"),
            ledger: root.join("learned.jsonl"),
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let paths = paths();
    // Only the background instance runs without a terminal.
    let own_terminal = args != [background::RUN] && trice_desktop::open_terminal();
    let result = match args.as_slice() {
        [] if is_set_up(&paths) => start(&paths),
        [] | ["onboard"] => onboard::run(&paths),
        ["start"] => start(&paths),
        ["stop"] => stop(&paths),
        ["status"] => status(&paths),
        ["doctor"] => doctor::run(&paths, false),
        ["doctor", "--fix"] => doctor::run(&paths, true),
        ["uninstall"] => uninstall(&paths),
        ["config"] => config(&paths),
        ["config", "set", name] => config_set(&paths, name, None),
        ["config", "set", name, value] => config_set(&paths, name, Some(value)),
        ["config", "unset", name] => config_set(&paths, name, Some("")),
        ["do", rest @ ..] if !rest.is_empty() => {
            let (options, words) = request::options(rest);
            match words.is_empty() {
                true => Err(USAGE.into()),
                false => request::run(&paths, &words.join(" "), options).map_err(Into::into),
            }
        }
        ["add", rest @ ..] if !rest.is_empty() => {
            servers::add_command(&paths, rest).map_err(Into::into)
        }
        ["remove", name] => servers::remove_command(&paths, name).map_err(Into::into),
        ["routines"] => routines(&paths),
        ["report"] => report(&paths),
        ["learned"] => learned::list(&paths).map_err(Into::into),
        ["learned", "forget", n] => learned::forget(&paths, n).map_err(Into::into),
        ["transcribe", file] => transcribe(&paths, Path::new(file)),
        [command] if *command == background::RUN => run(&paths),
        ["help" | "--help" | "-h"] => {
            println!("{USAGE}");
            Ok(())
        }
        _ => Err(USAGE.into()),
    };
    let code = match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            // A request that ends on a terminal says so in the words of its
            // verdict; a script keeps reading "trice: …".
            match args.first() == Some(&"do") && std::io::stderr().is_terminal() {
                true => eprintln!(
                    "{}",
                    request::not_done_line(&e.to_string(), term::stderr_color())
                ),
                false => eprintln!("trice: {e}"),
            }
            ExitCode::FAILURE
        }
    };
    if own_terminal {
        pause("Press Enter to close this window.");
    }
    code
}

fn paths() -> Paths {
    let root = dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Trice");
    Paths::in_folder(&root)
}

/// Set up means the model is complete and Trice starts at login.
fn is_set_up(paths: &Paths) -> bool {
    missing_model_files(&paths.model).is_empty() && background::starts_at_login()
}

/// Runs the gesture loop in this process. A failure is kept for
/// `trice start`, which cannot see this process's output.
fn run(paths: &Paths) -> Result {
    gesture::run(paths).inspect_err(|e| background::record_failure(paths, &e.to_string()))
}

fn start(paths: &Paths) -> Result {
    let replacing = background::runs_another_build(paths);
    let pid = background::start(paths)?;
    let (spec, _) = gesture::hotkey(paths)?;
    match replacing {
        true => println!("Trice is running (process {pid}), in place of an older build."),
        false => println!("Trice is running (process {pid})."),
    }
    println!("Hold {spec} and say what to do; tap it to type.");
    Ok(())
}

fn stop(paths: &Paths) -> Result {
    match background::stop(paths)? {
        true => println!("Trice stopped."),
        false => println!("Trice was not running."),
    }
    Ok(())
}

fn status(paths: &Paths) -> Result {
    match background::state(paths) {
        background::State::Running(pid) => println!("Trice is running (process {pid})."),
        background::State::Stopped => println!("Trice is not running. Start it with trice start."),
    }
    match background::starts_at_login() {
        true => println!("It starts when you log in ({}).", background::login_entry()),
        false => println!("It does not start when you log in. trice onboard sets that up."),
    }
    Ok(())
}

fn uninstall(paths: &Paths) -> Result {
    background::stop(paths)?;
    background::disable_at_login()?;
    println!("Trice is stopped and no longer starts when you log in.");
    println!(
        "Your log and the speech model are in {}. Delete that folder to remove them too.",
        paths.root.display()
    );
    Ok(())
}

fn config(paths: &Paths) -> Result {
    for (name, what) in settings::ALL {
        let value = match settings::lookup(paths, name) {
            Some((value, settings::Source::Saved)) => settings::masked(name, &value),
            Some((value, settings::Source::Environment)) => {
                format!("{} (from the environment)", settings::masked(name, &value))
            }
            None => "not set".into(),
        };
        println!("{name:<18} {value}");
        println!("{:<18} {what}", "");
    }
    println!("\nChange one with trice config set NAME VALUE; leave out VALUE to type it unseen.");
    let added = servers::lines(paths, &servers::System);
    if !added.is_empty() {
        println!("\nServers (trice add URL, trice remove NAME):");
        for line in added {
            println!("  {line}");
        }
    }
    Ok(())
}

/// Saves a setting, asking for it when no value is given, and restarts a
/// running Trice so it takes effect.
fn config_set(paths: &Paths, name: &str, value: Option<&str>) -> Result {
    let value = match value {
        Some(value) => value.to_owned(),
        None => rpassword::prompt_password(format!("{name}: "))?,
    };
    settings::set(paths, name, &value)?;
    match value.trim().is_empty() {
        true => println!("{name} removed."),
        false => println!("{name} saved."),
    }
    if let background::State::Running(_) = background::state(paths) {
        background::stop(paths)?;
        let pid = background::start(paths)?;
        println!("Trice restarted (process {pid}) to use it.");
    }
    Ok(())
}

/// Waits for Enter, when there is someone to press it.
fn pause(prompt: &str) {
    if std::io::stdin().is_terminal() {
        println!("\n{prompt}");
        let _ = std::io::stdin().read_line(&mut String::new());
    }
}

/// Downloads whatever part of the speech model is missing, saying so.
///
/// On a terminal one line per file counts up; anywhere else each file is
/// named once.
fn download_model(paths: &Paths) -> Result {
    let live = std::io::stdout().is_terminal();
    let mut began = Instant::now();
    ensure_model(&paths.model, |name, done, size| {
        if !live {
            if done == 0 {
                println!("Downloading {name} ({} MB)…", size / 1_000_000);
            }
            return;
        }
        if done == 0 {
            began = Instant::now();
        }
        print!("\r{}", download_line(name, done, size, began.elapsed()));
        if done == size {
            println!();
        }
        let _ = std::io::Write::flush(&mut std::io::stdout());
    })?;
    Ok(())
}

/// One file of the download as a line that is overwritten as it grows.
fn download_line(name: &str, done: u64, size: u64, elapsed: Duration) -> String {
    let per_second = done as f64 / elapsed.as_secs_f64().max(0.001);
    format!(
        "  {name:<30}{:<28}",
        term::download_progress(done, size, per_second)
    )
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
    let entries = Ledger::read(&paths.ledger)?;
    let curve = Curve::of(&episodes, &entries);
    if !curve.is_empty() {
        println!("\n{curve}\n");
    }
    let conventions = Conventions::learn(&episodes, gesture::unix_ms());
    if conventions.is_empty() {
        println!(
            "Conventions: none yet. Trice learns one when you correct the same words the same \
             way in two dictations, or when the model does the same for the same ask in two apps."
        );
    } else {
        println!("Conventions:");
        for c in conventions.iter() {
            let scope = c
                .app
                .as_ref()
                .map(|app| format!(" in {app}"))
                .unwrap_or_default();
            println!(
                "  \u{201c}{}\u{201d} \u{2192} \u{201c}{}\u{201d}{scope}, saved {} corrections",
                c.said, c.writes, c.saves
            );
        }
        for c in conventions.actions() {
            let runs: Vec<String> = c
                .runs
                .iter()
                .map(|(verb, input)| format!("{verb} {input}"))
                .collect();
            println!(
                "  \u{201c}{}\u{201d} runs {} without the model, saved {} model turns",
                c.said,
                runs.join(", then "),
                c.saves
            );
        }
    }
    routines(paths)?;
    println!("Learned paths: trice learned");
    println!("Log: {}", paths.log.display());
    Ok(())
}

/// Lists the routines, each with when it runs next.
fn routines(paths: &Paths) -> Result {
    let kept = routines::load(&paths.routines)?;
    if kept.is_empty() {
        println!(
            "Routines: none. Say what should repeat, such as \"every weekday at 8, tell me \
             what is in my calendar\"."
        );
        return Ok(());
    }
    let zone = jiff::tz::TimeZone::system();
    println!("Routines:");
    for routine in &kept {
        let next = match routine.next(&zone) {
            Some(next) => next
                .to_zoned_datetime(zone.clone())
                .strftime("%a %Y-%m-%d %H:%M")
                .to_string(),
            None => "never".into(),
        };
        println!(
            "  \u{201c}{}\u{201d}, {}; next {next}",
            routine.request,
            routine.schedule.words()
        );
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_download_line_has_the_file_the_bytes_and_the_speed() {
        let line = download_line(
            "model.onnx",
            312_000_000,
            652_000_000,
            Duration::from_secs(39),
        );
        assert_eq!(
            line.trim_end(),
            "  model.onnx                    312 / 652 MB  8 MB/s"
        );
        assert_eq!(
            line.len(),
            2 + 30 + 28,
            "the same width, so a shorter line overwrites a longer"
        );
    }
}

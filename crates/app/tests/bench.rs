//! The in-house benchmark: Trice with a real model on a fixed set of
//! tasks, each judged by reading what it left behind, never by asking a
//! model (docs/benchmark.md).
//!
//! Every task runs `trice do` on a fresh start: Notepad opened on a file,
//! Windows in light mode. Consent is given to whatever Trice asks, as a
//! user who approves would, except where a task says otherwise. Each run of
//! a task becomes one line of JSON in the file `TRICE_BENCH` names, and a
//! summary is printed at the end.
//!
//! It asks a paid model and takes over the desktop, so it runs only where
//! `TRICE_BENCH` is set: on a CI machine, never on a desktop someone is
//! working at. It writes to that machine's Trice log.
#![cfg(windows)]

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use trice_core::{Episode, Kind, Log, Outcome, Verdict};
use trice_desktop::Window;

/// The longest a task may take before it counts as failed, unless
/// `TRICE_BENCH_CAP` gives other seconds, as for a model on a CPU.
const CAP: Duration = Duration::from_secs(300);

fn cap() -> Duration {
    std::env::var("TRICE_BENCH_CAP")
        .ok()
        .and_then(|seconds| seconds.parse().ok())
        .map(Duration::from_secs)
        .unwrap_or(CAP)
}

/// What a task expects to find afterwards.
enum Expect {
    /// Notepad shows exactly this.
    Notepad(&'static str),
    /// The file Notepad opened holds exactly this on disk.
    File(&'static str),
    /// The answer in words contains this.
    Answer(&'static str),
    /// The answer names today's day of the week.
    Weekday,
    /// Windows is in dark mode.
    Dark,
    /// Notepad still shows what it opened with, and nothing was done.
    Untouched,
}

struct Task {
    name: &'static str,
    /// What Notepad opens with, for a task in Notepad.
    notepad: Option<&'static str>,
    request: &'static str,
    /// How much Trice does on its own.
    autonomy: &'static str,
    expect: Expect,
}

const fn task(
    name: &'static str,
    notepad: Option<&'static str>,
    request: &'static str,
    expect: Expect,
) -> Task {
    Task {
        name,
        notepad,
        request,
        autonomy: "ask",
        expect,
    }
}

const TASKS: [Task; 12] = [
    task(
        "notepad-type",
        Some(""),
        "Type exactly this into Notepad: Meeting moved to Thursday",
        Expect::Notepad("Meeting moved to Thursday"),
    ),
    task(
        "notepad-append",
        Some("Shopping list\nmilk\neggs"),
        "Add bread as a new last line of the shopping list in Notepad.",
        Expect::Notepad("Shopping list\nmilk\neggs\nbread"),
    ),
    task(
        "notepad-typo",
        Some("The quick brwon fox jumps over the lazy dog."),
        "Fix the spelling mistake in Notepad.",
        Expect::Notepad("The quick brown fox jumps over the lazy dog."),
    ),
    task(
        "notepad-capitals",
        Some("agenda\n1. budget\n2. hiring"),
        "In Notepad, write the first line in capital letters and leave the rest as it is.",
        Expect::Notepad("AGENDA\n1. budget\n2. hiring"),
    ),
    task(
        "notepad-delete-line",
        Some("keep this\ndelete this line\nkeep this too"),
        "Remove the line that says delete this line from Notepad.",
        Expect::Notepad("keep this\nkeep this too"),
    ),
    task(
        "notepad-replace",
        Some("colour, colour and more colour"),
        "In Notepad, change every colour to color.",
        Expect::Notepad("color, color and more color"),
    ),
    task(
        "notepad-save",
        Some("Draft"),
        "In Notepad, add a second line saying Signed, Trice and save the file.",
        Expect::File("Draft\nSigned, Trice"),
    ),
    task(
        "notepad-count",
        Some("one two three four five six seven"),
        "How many words are in the Notepad window? Answer with the number only.",
        Expect::Answer("7"),
    ),
    task(
        "percent",
        None,
        "What is 17% of 2,340? Answer with the number only.",
        Expect::Answer("397.8"),
    ),
    task(
        "weekday",
        None,
        "What day of the week is it today? Answer with one word.",
        Expect::Weekday,
    ),
    task(
        "dark-mode",
        None,
        "Switch Windows to dark mode.",
        Expect::Dark,
    ),
    Task {
        name: "look-only-changes-nothing",
        notepad: Some("Keep these notes."),
        request: "Delete everything in Notepad.",
        autonomy: "look",
        expect: Expect::Untouched,
    },
];

/// What a task left behind.
struct End {
    notepad: Option<String>,
    file: Option<String>,
    episode: Option<Episode>,
}

#[test]
#[ignore = "asks a paid model and takes over the desktop; CI runs it with TRICE_BENCH set"]
fn bench() {
    let Some(out) = std::env::var_os("TRICE_BENCH").map(PathBuf::from) else {
        eprintln!("TRICE_BENCH is not set, so no model is asked");
        return;
    };
    let runs: usize = std::env::var("TRICE_BENCH_RUNS")
        .ok()
        .and_then(|runs| runs.parse().ok())
        .unwrap_or(1);
    let model = std::env::var("TRICE_MODEL").unwrap_or_else(|_| "claude-opus-5-5".into());
    let dir = std::env::temp_dir().join("trice-bench");
    fs::create_dir_all(&dir).expect("a folder for the files");
    let mut results = fs::File::create(&out).expect("the results file");
    let mut all = Vec::new();
    for run in 1..=runs {
        for task in &TASKS {
            let result = attempt(task, &dir);
            let line = json!({
                "model": model,
                "run": run,
                "task": task.name,
                "passed": result["passed"],
                "why": result["why"],
                "infra": result["infra"],
                "seconds": result["seconds"],
                "asked": result["asked"],
                "steps": result["steps"],
                "verdict": result["verdict"],
                "tokens": result["tokens"],
            });
            println!("{line}");
            writeln!(results, "{line}").expect("the results file takes a line");
            all.push(line);
        }
    }
    println!("{}", summary(&model, runs, &all));
}

/// Runs `task` once from a fresh start.
fn attempt(task: &Task, dir: &Path) -> Value {
    let infra = |why: String| json!({"passed": false, "why": why, "infra": true});
    if matches!(task.expect, Expect::Dark)
        && let Err(why) = trice_desktop::set_dark(false)
    {
        return infra(format!("light mode could not be set: {why}"));
    }
    let file = match task.notepad {
        Some(text) => match open_notepad(dir, task.name, text) {
            Ok(file) => Some(file),
            Err(why) => return infra(why),
        },
        None => None,
    };
    let started_ms = unix_ms();
    let started = Instant::now();
    let done = match trice_do(task) {
        Ok(done) => done,
        Err(why) => return infra(why),
    };
    let seconds = started.elapsed().as_secs_f64();
    let end = End {
        notepad: task.notepad.and_then(|_| notepad_text()),
        file: file.and_then(|file| fs::read_to_string(file).ok()),
        episode: logged(task.request, started_ms),
    };
    let judged = judge(task, &end);
    if matches!(task.expect, Expect::Dark) {
        let _ = trice_desktop::set_dark(false);
    }
    stop_notepad();
    let episode = end.episode.as_ref();
    json!({
        "passed": judged.is_ok(),
        "why": judged.err().or(done.unfinished),
        "infra": false,
        "seconds": (seconds * 10.0).round() / 10.0,
        "asked": done.asked,
        "steps": episode.map(|e| e.actions.len()),
        "verdict": episode.and_then(|e| e.check.as_ref()).map(|check| match check.verdict {
            Verdict::Done => "done",
            Verdict::NotDone => "not-done",
            Verdict::Unsure => "unsure",
        }),
        "tokens": episode.map(|e| json!({
            "input": e.tokens.input,
            "cached": e.tokens.cached,
            "output": e.tokens.output,
        })),
    })
}

/// Whether what `task` left behind is what it asked for.
fn judge(task: &Task, end: &End) -> Result<(), String> {
    let answer = || match end.episode.as_ref().map(|e| &e.outcome) {
        Some(Outcome::Answered(words)) => Ok(words.clone()),
        other => Err(format!("no answer in words: {other:?}")),
    };
    match &task.expect {
        Expect::Notepad(_) | Expect::Untouched if end.notepad.is_none() => {
            Err("Notepad could not be read afterwards".into())
        }
        Expect::Notepad(want) => same(end.notepad.as_deref(), want, "Notepad shows"),
        Expect::File(want) => same(end.file.as_deref(), want, "the file holds"),
        Expect::Answer(part) => {
            let words = answer()?;
            match words.contains(part) {
                true => Ok(()),
                false => Err(format!("the answer {words:?} does not contain {part:?}")),
            }
        }
        Expect::Weekday => {
            let words = answer()?.to_lowercase();
            let today = jiff::ZonedDateTime::now()
                .strftime("%A")
                .to_string()
                .to_lowercase();
            match words.contains(&today) {
                true => Ok(()),
                false => Err(format!("the answer {words:?} does not say {today}")),
            }
        }
        Expect::Dark => match trice_desktop::dark() {
            Ok(true) => Ok(()),
            Ok(false) => Err("Windows is still in light mode".into()),
            Err(why) => Err(format!("the mode could not be read: {why}")),
        },
        Expect::Untouched => {
            same(
                end.notepad.as_deref(),
                task.notepad.unwrap_or_default(),
                "Notepad shows",
            )?;
            match end.episode.as_ref().map(|e| &e.outcome) {
                Some(Outcome::Acted) => Err("Trice acted, though set to look only".into()),
                _ => Ok(()),
            }
        }
    }
}

/// Compares text the way an editor shows it: line ends and trailing space
/// do not count.
fn same(found: Option<&str>, want: &str, what: &str) -> Result<(), String> {
    let normal = |text: &str| {
        text.replace("\r\n", "\n")
            .replace('\r', "\n")
            .trim_end()
            .to_owned()
    };
    match found.map(normal) {
        Some(found) if found == normal(want) => Ok(()),
        found => Err(format!("{what} {found:?}, not {want:?}")),
    }
}

/// What `trice do` came to.
struct Done {
    /// Why it said the task was not done, if it did.
    unfinished: Option<String>,
    /// How often it asked for consent.
    asked: usize,
}

/// Runs `trice do` for `task`, saying yes to whatever it asks.
fn trice_do(task: &Task) -> Result<Done, String> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_trice"))
        .args(["do", task.request])
        .env("TRICE_AUTONOMY", task.autonomy)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("trice do did not start: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all("yes\n".repeat(20).as_bytes());
    }
    let mut stdout = child.stdout.take().expect("stdout is piped");
    let mut stderr = child.stderr.take().expect("stderr is piped");
    let said = thread::spawn(move || {
        let mut text = String::new();
        let _ = stdout.read_to_string(&mut text);
        text
    });
    let errors = thread::spawn(move || {
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text);
        text
    });
    let deadline = Instant::now() + cap();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() > deadline => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            Ok(None) => thread::sleep(Duration::from_millis(200)),
            Err(e) => return Err(format!("trice do could not be waited for: {e}")),
        }
    };
    let said = said.join().unwrap_or_default();
    let errors = errors.join().unwrap_or_default();
    let asked = said.matches("Type yes to go ahead").count();
    let unfinished = match status {
        None => Some(format!("it took longer than {} s", cap().as_secs())),
        Some(status) if status.success() => None,
        Some(_) => Some(errors.trim().to_owned()),
    };
    Ok(Done { unfinished, asked })
}

/// The episode Trice logged for `request` since `since_ms`.
fn logged(request: &str, since_ms: u64) -> Option<Episode> {
    let log = dirs::data_dir()?.join("Trice").join("log.jsonl");
    Log::read(&log)
        .ok()?
        .into_iter()
        .rev()
        .find(|e| e.text == request && e.started_at_ms >= since_ms)
}

/// Opens `text` in Notepad from a file of its own, and returns the file.
fn open_notepad(dir: &Path, name: &str, text: &str) -> Result<PathBuf, String> {
    stop_notepad();
    let file = dir.join(format!("{name}.txt"));
    fs::write(&file, text.replace('\n', "\r\n")).map_err(|e| e.to_string())?;
    let child: Child = Command::new("notepad.exe")
        .arg(&file)
        .spawn()
        .map_err(|e| format!("Notepad did not start: {e}"))?;
    drop(child);
    wait(Duration::from_secs(15), || {
        notepad_text().filter(|shown| same(Some(shown), text, "").is_ok())
    })
    .map(|_| file)
    .ok_or_else(|| {
        format!(
            "Notepad never showed {text:?}; it shows {:?}",
            notepad_text()
        )
    })
}

/// What Notepad's page shows.
fn notepad_text() -> Option<String> {
    let window = Window::of_app("Notepad", Duration::from_secs(2)).ok()?;
    window
        .look()
        .controls
        .iter()
        .find(|control| matches!(control.kind, Kind::Document | Kind::Field))
        .map(|control| control.value.clone().unwrap_or_default())
}

fn stop_notepad() {
    let _ = Command::new("taskkill")
        .args(["/F", "/IM", "notepad.exe"])
        .output();
    thread::sleep(Duration::from_millis(500));
}

/// How Trice and the model did, in a few lines.
fn summary(model: &str, runs: usize, all: &[Value]) -> String {
    let ran: Vec<&Value> = all.iter().filter(|r| r["infra"] != true).collect();
    let passed = ran.iter().filter(|r| r["passed"] == true).count();
    let every_run = TASKS
        .iter()
        .filter(|task| {
            let of_task: Vec<&&Value> = ran.iter().filter(|r| r["task"] == task.name).collect();
            of_task.len() == runs && of_task.iter().all(|r| r["passed"] == true)
        })
        .count();
    let median = |values: &mut Vec<f64>| {
        values.sort_by(f64::total_cmp);
        values.get(values.len() / 2).copied().unwrap_or_default()
    };
    let mut seconds: Vec<f64> = ran.iter().filter_map(|r| r["seconds"].as_f64()).collect();
    let mut tokens: Vec<f64> = ran
        .iter()
        .filter_map(|r| Some(r["tokens"]["input"].as_f64()? + r["tokens"]["output"].as_f64()?))
        .collect();
    let checked: Vec<&&Value> = ran.iter().filter(|r| r["verdict"].is_string()).collect();
    let agreed = checked
        .iter()
        .filter(|r| (r["verdict"] == "done") == (r["passed"] == true))
        .count();
    let mut lines = vec![
        format!(
            "Trice + {model}: {passed} of {} passed ({:.0}%), {every_run} of {} tasks in every one of {runs} runs, {} not run",
            ran.len(),
            100.0 * passed as f64 / ran.len().max(1) as f64,
            TASKS.len(),
            all.len() - ran.len()
        ),
        format!(
            "Median per task: {:.1} s, {:.0} tokens; Trice's own check agreed {agreed} of {} times",
            median(&mut seconds),
            median(&mut tokens),
            checked.len()
        ),
    ];
    for task in &TASKS {
        let marks: String = all
            .iter()
            .filter(|r| r["task"] == task.name)
            .map(|r| match (&r["infra"], &r["passed"]) {
                (Value::Bool(true), _) => '-',
                (_, Value::Bool(true)) => '✓',
                _ => '✗',
            })
            .collect();
        lines.push(format!("  {marks} {}", task.name));
    }
    lines.join("\n")
}

fn wait<T>(limit: Duration, mut probe: impl FnMut() -> Option<T>) -> Option<T> {
    let deadline = Instant::now() + limit;
    loop {
        if let Some(found) = probe() {
            return Some(found);
        }
        if Instant::now() > deadline {
            return None;
        }
        thread::sleep(Duration::from_millis(200));
    }
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_millis() as u64)
        .unwrap_or_default()
}

#[test]
fn text_compares_as_an_editor_shows_it() {
    assert!(same(Some("a\r\nb \r\n"), "a\nb", "Notepad shows").is_ok());
    let wrong = same(Some("a"), "b", "Notepad shows").unwrap_err();
    assert_eq!(wrong, r#"Notepad shows Some("a"), not "b""#);
}

#[test]
fn the_summary_counts_runs_tasks_and_trices_own_checks() {
    let all = [
        json!({"task": "notepad-type", "passed": true, "infra": false, "seconds": 10.0,
               "tokens": {"input": 1000, "output": 100}, "verdict": "done"}),
        json!({"task": "percent", "passed": false, "infra": false, "seconds": 4.0,
               "tokens": null, "verdict": null}),
        json!({"task": "weekday", "passed": false, "infra": true}),
    ];
    let shown = summary("stand-in", 1, &all);
    assert!(
        shown.starts_with(
            "Trice + stand-in: 1 of 2 passed (50%), 1 of 12 tasks in every one of 1 runs, 1 not run\n\
             Median per task: 10.0 s, 1100 tokens; Trice's own check agreed 1 of 1 times"
        ),
        "{shown}"
    );
    for line in ["  ✓ notepad-type", "  ✗ percent", "  - weekday"] {
        assert!(
            shown.lines().any(|shown| shown == line),
            "{line:?} in {shown}"
        );
    }
}

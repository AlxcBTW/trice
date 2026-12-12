//! The whole gesture on a real desktop. Hold the key, and a sentence played
//! from a WAV file lands in Notepad; edit it, press the key again, and the
//! edit comes back as a reaction in the log.
//!
//! It presses keys and takes the foreground, so it runs only where
//! `TRICE_E2E_WAV` names the sentence: on a CI machine, never on a desktop
//! someone is working at.
#![cfg(windows)]

use std::io::{BufRead, BufReader};

use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use enigo::{Direction, Enigo, Key, Keyboard, Settings};
use trice_core::{Log, Outcome, Reaction};
use trice_desktop::{Field, Focus};

/// Words the sentence in the WAV file contains.
const HEARD: &str = "weekly report";

#[test]
#[ignore = "presses keys on the desktop; CI runs it with TRICE_E2E_WAV set"]
fn speech_lands_in_notepad_and_an_edit_comes_back() {
    let Some(wav) = std::env::var_os("TRICE_E2E_WAV") else {
        eprintln!("TRICE_E2E_WAV is not set, so the desktop is left alone");
        return;
    };
    let notepad = Running(Command::new("notepad.exe").spawn().expect("Notepad starts"));
    // Only Notepad's own field: another app may hold the keyboard until
    // Notepad's window comes up.
    let field = wait(Duration::from_secs(20), || {
        Focus::current()
            .filter(|focus| focus.app() == "Notepad")
            .and_then(|_| Field::focused())
    })
    .expect("Notepad's text field never had the keyboard");
    eprintln!("before Trice: {}", holder());

    let mut trice = Command::new(env!("CARGO_BIN_EXE_trice"))
        .arg("run")
        .env("TRICE_REPLAY_WAV", &wav)
        .stdout(Stdio::piped())
        .spawn()
        .expect("Trice starts");
    let lines = lines_of(&mut trice);
    let trice = Running(trice);
    // The key works once Trice is ready; the model may load after that,
    // and a gesture made meanwhile would wait for it and time the load.
    said(
        &lines,
        &["Ready.", "Speech model loaded"],
        Duration::from_secs(180),
    );
    let kept = wait(Duration::from_secs(5), || {
        Field::focused().filter(|now| *now == field)
    });
    assert!(
        kept.is_some(),
        "Notepad lost the keyboard after Trice started; now: {}",
        holder()
    );

    let mut keys = Enigo::new(&Settings::default()).expect("keys can be pressed");
    press_hotkey(&mut keys, Duration::from_millis(900));
    said(&lines, &["after release:"], Duration::from_secs(60));
    let landed = wait(Duration::from_secs(10), || {
        field
            .text()
            .filter(|text| text.to_lowercase().contains(HEARD))
    })
    .expect("the sentence never showed up in Notepad");
    eprintln!("Notepad reads: {landed:?}");

    // The user changes a word, then presses the key in the same field.
    let edited = landed
        .trim()
        .split(' ')
        .map(|word| match word.eq_ignore_ascii_case("weekly") {
            true => "monthly",
            false => word,
        })
        .collect::<Vec<_>>()
        .join(" ");
    keys.key(Key::Control, Direction::Press).unwrap();
    keys.key(Key::A, Direction::Click).unwrap();
    keys.key(Key::Control, Direction::Release).unwrap();
    keys.text(&edited).unwrap();
    wait(Duration::from_secs(10), || {
        field.text().filter(|text| text.trim() == edited)
    })
    .expect("the edit never showed up in Notepad");
    press_hotkey(&mut keys, Duration::from_millis(60));
    said(
        &lines,
        &["the earlier text became"],
        Duration::from_secs(20),
    );
    keys.key(Key::Escape, Direction::Click).unwrap();

    let log = dirs::data_dir().unwrap().join("Trice").join("log.jsonl");
    let episodes = Log::read(&log).expect("the log reads");
    let episode = episodes
        .iter()
        .rev()
        .find(|e| matches!(e.outcome, Outcome::Inserted(_)))
        .expect("the gesture was logged");
    assert_eq!(episode.app.as_deref(), Some("Notepad"));
    match &episode.reaction {
        Some(Reaction::Edited { to }) => assert_eq!(to.trim(), edited),
        other => panic!("expected the edit as the reaction, got {other:?}"),
    }
    eprintln!(
        "held {} ms; release to text {} ms",
        episode.held_ms, episode.latency_ms
    );
    drop((trice, notepad));
}

/// Which app and field have the keyboard, for failure messages.
fn holder() -> String {
    let app = Focus::current().map(|f| format!("{} ({:?})", f.app(), f.title()));
    let field = if Field::focused().is_some() {
        "a text field"
    } else {
        "no text field"
    };
    format!("{}, {field}", app.unwrap_or_else(|| "no app".into()))
}

/// A child process that ends with the test, however the test ends.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Holds Ctrl+Shift+Space for `held`, then lets go.
fn press_hotkey(keys: &mut Enigo, held: Duration) {
    for key in [Key::Control, Key::Shift, Key::Space] {
        keys.key(key, Direction::Press).unwrap();
    }
    thread::sleep(held);
    for key in [Key::Space, Key::Shift, Key::Control] {
        keys.key(key, Direction::Release).unwrap();
    }
}

/// Asks `probe` until it answers or `limit` passes.
fn wait<T>(limit: Duration, mut probe: impl FnMut() -> Option<T>) -> Option<T> {
    let deadline = Instant::now() + limit;
    loop {
        if let Some(found) = probe() {
            return Some(found);
        }
        if Instant::now() > deadline {
            return None;
        }
        thread::sleep(Duration::from_millis(100));
    }
}

/// Trice's output, line by line, echoed for the test log.
fn lines_of(trice: &mut Child) -> mpsc::Receiver<String> {
    let out = BufReader::new(trice.stdout.take().unwrap());
    let (send, lines) = mpsc::channel();
    thread::spawn(move || {
        for line in out.lines().map_while(Result::ok) {
            eprintln!("trice: {line}");
            if send.send(line).is_err() {
                break;
            }
        }
    });
    lines
}

/// Waits until Trice has printed a line containing each of `all`, in any
/// order.
fn said(lines: &mpsc::Receiver<String>, all: &[&str], limit: Duration) {
    let mut unsaid = all.to_vec();
    let deadline = Instant::now() + limit;
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        match lines.recv_timeout(left) {
            Ok(line) => unsaid.retain(|words| !line.contains(words)),
            Err(_) => break,
        }
        if unsaid.is_empty() {
            return;
        }
    }
    panic!("Trice never said {unsaid:?}");
}

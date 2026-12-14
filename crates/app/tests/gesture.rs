//! Whole gestures on a real desktop, with Notepad as the app the user
//! works in.
//!
//! Speech becomes action: hold the key, and a sentence played from a WAV
//! file reaches a stand-in model service, which says what it will do and
//! has Trice type text into Notepad, where the user was; edit it, press
//! the key again, and the edit comes back as a reaction in the log. Asking:
//! tap the key, type a question into the
//! panel, and the answer, streamed by a stand-in model service, goes into
//! Notepad on Enter. Acting: ask for a page, and the stand-in model calls
//! the verb that opens it, so the browser comes to fetch it; ask to be
//! reminded, and the reminder comes back seconds later. Consent: ask to
//! empty the Recycle Bin, say no, then yes, and only the yes empties it.
//! Undo: ask for the other mode, then tap the key and press Ctrl+Z, and
//! the mode is back. Apps: the stand-in model reads Notepad's window,
//! types into its text field by the number the look gives it, and presses
//! keys there. The command line: `trice do` has the same done in Notepad,
//! checks it, and ends in success. Pictures: the stand-in model asks for a
//! picture of Notepad, and it reaches the model as an image.
//!
//! They press keys and take the foreground, and the last one ends the
//! browsers, so they run only where `TRICE_E2E_WAV` names the sentence: on
//! a CI machine, never on a desktop someone is working at. They write to
//! the user's Trice log.
#![cfg(windows)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use enigo::{Direction, Enigo, Key, Keyboard, Settings};
use serde_json::{Value, json};
use trice_core::{Action, Episode, Log, Outcome, Reaction, Verdict};
use trice_desktop::{Field, Focus, Selected};

/// Words the sentence in the WAV file contains.
const HEARD: &str = "weekly report";

/// What the stand-in model has Trice write for the spoken sentence.
const WRITTEN: &str = "The weekly report is done.";

/// One test at a time has the desktop.
static DESKTOP: Mutex<()> = Mutex::new(());

/// The question typed into the panel, and the stand-in model's answer.
const QUESTION: &str = "Reply that I send the report on Friday";
const ANSWER: [&str; 3] = ["I'll send ", "the weekly report ", "on Friday."];

/// What the user asks Trice to do in Notepad.
const IN_APP: &str = "Type a line into Notepad and drop its last character";

/// What the stand-in model types into Notepad.
const TYPED: &str = "Typed by Trice!";

/// What the user asks on the command line, and what gets typed for it.
const ON_COMMAND_LINE: &str = "Write a note in Notepad";
const NOTE: &str = "Noted from the command line.";

/// What is asked on the command line when the model should see Notepad.
const SEE_NOTEPAD: &str = "Look at Notepad and tell me what you see";

/// What the user asks Trice to do, and the page the stand-in model opens.
const ACT: &str = "Open my test page";
const PAGE: &str = "/opened";

#[test]
#[ignore = "presses keys on the desktop; CI runs it with TRICE_E2E_WAV set"]
fn speech_becomes_action_and_an_edit_of_what_was_written_comes_back() {
    let Some(wav) = wav() else { return };
    let _desktop = DESKTOP.lock().unwrap_or_else(|e| e.into_inner());
    // The model says what it will do, has Trice write, and says it is done.
    let (address, requests) = model_service(|_, turn, _| match turn {
        0 => {
            let input = json!({ "text": WRITTEN }).to_string();
            vec![
                said_piece("Okay, I'll write that down."),
                json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "id": "call_1", "type": "function", "function": {"name": "write", "arguments": ""}}]}}]}),
                json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "function": {"arguments": input}}]}}]}),
                json!({"choices": [{"delta": {}, "finish_reason": "tool_calls"}]}),
            ]
        }
        _ => vec![said_piece("Done.")],
    });
    let (notepad, field) = notepad();
    let model = [
        ("OPENAI_BASE_URL", address.as_str()),
        ("TRICE_MODEL", "stand-in"),
    ];
    let (trice, lines) = trice(&wav, &model, &field);

    let mut keys = Enigo::new(&Settings::default()).expect("keys can be pressed");
    press_hotkey(&mut keys, Duration::from_millis(900));
    let heard = requests
        .recv_timeout(Duration::from_secs(60))
        .expect("the speech never reached the model");
    assert!(
        heard.to_lowercase().contains(HEARD),
        "the speech was lost: {heard}"
    );
    assert!(heard.contains("App: Notepad"), "no context: {heard}");
    let written = wait(Duration::from_secs(20), || {
        field.text().filter(|text| text.trim() == WRITTEN)
    })
    .unwrap_or_else(|| panic!("the text never showed up in Notepad: {:?}", field.text()));
    eprintln!("Notepad reads: {written:?}");
    let told = requests
        .recv_timeout(Duration::from_secs(20))
        .expect("the model never heard what came of writing");
    assert!(told.contains("Wrote it in Notepad."), "{told}");
    said(&lines, &["Wrote it in Notepad."], Duration::from_secs(10));

    // The user changes a word, then presses the key in the same field.
    let edited = WRITTEN.replace("weekly", "monthly");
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

    let episode =
        last(|e| e.outcome == Outcome::Acted && e.actions.iter().any(|a| a.verb == "write"))
            .expect("the gesture was logged");
    assert_eq!(episode.app.as_deref(), Some("Notepad"));
    assert!(episode.text.to_lowercase().contains(HEARD));
    assert_eq!(episode.actions[0].report, "Wrote it in Notepad.");
    match &episode.reaction {
        Some(Reaction::Edited { to }) => assert_eq!(to.trim(), edited),
        other => panic!("expected the edit as the reaction, got {other:?}"),
    }
    eprintln!("release to done {} ms", episode.latency_ms);
    drop((trice, notepad));
}

#[test]
#[ignore = "presses keys on the desktop; CI runs it with TRICE_E2E_WAV set"]
fn a_question_is_answered_in_the_island_and_the_app_is_left_as_it_was() {
    let Some(wav) = wav() else { return };
    let _desktop = DESKTOP.lock().unwrap_or_else(|e| e.into_inner());
    let (address, requests) =
        model_service(|_, _, _| ANSWER.iter().map(|piece| said_piece(piece)).collect());
    let (notepad, field) = notepad();
    let model = [
        ("OPENAI_BASE_URL", address.as_str()),
        ("TRICE_MODEL", "stand-in"),
    ];
    let (trice, lines) = trice(&wav, &model, &field);

    // A tap opens the panel, which takes the keyboard to be typed into.
    let mut keys = Enigo::new(&Settings::default()).expect("keys can be pressed");
    press_hotkey(&mut keys, Duration::from_millis(60));
    wait(Duration::from_secs(5), || {
        Focus::current().filter(|focus| focus.app() != "Notepad")
    })
    .unwrap_or_else(|| panic!("the panel never took the keyboard; now: {}", holder()));
    thread::sleep(Duration::from_millis(300));
    keys.text(QUESTION).unwrap();
    keys.key(Key::Return, Direction::Click).unwrap();

    let request = requests
        .recv_timeout(Duration::from_secs(20))
        .expect("the question never reached the model");
    assert!(
        request.contains(QUESTION),
        "the question was lost: {request}"
    );
    assert!(request.contains("App: Notepad"), "no context: {request}");

    // The answer is read in the Island (ADR 0044). Escape closes it and gives
    // the keyboard back to Notepad, which is left as it was.
    thread::sleep(Duration::from_millis(1_000));
    keys.key(Key::Escape, Direction::Click).unwrap();
    said(&lines, &["answered:"], Duration::from_secs(10));
    wait(Duration::from_secs(5), || {
        Focus::current().filter(|focus| focus.app() == "Notepad")
    })
    .unwrap_or_else(|| panic!("Escape left the keyboard with {}", holder()));
    assert_eq!(
        field.text().unwrap_or_default().trim(),
        "",
        "the answer went into Notepad"
    );

    let answer = ANSWER.concat();
    let episode =
        last(|e| matches!(e.outcome, Outcome::Answered(_))).expect("the question was logged");
    assert!(episode.asked);
    assert_eq!(episode.text, QUESTION);
    assert_eq!(episode.app.as_deref(), Some("Notepad"));
    match &episode.outcome {
        Outcome::Answered(said) => assert_eq!(said.trim(), answer),
        other => panic!("expected the answer, got {other:?}"),
    }
    assert!(requests.try_recv().is_err(), "the question was asked twice");
    drop((trice, notepad));
}

#[test]
#[ignore = "presses keys on the desktop; CI runs it with TRICE_E2E_WAV set"]
fn the_selected_text_goes_along_with_the_question() {
    const SELECTED: &str = "Guten Morgen, Welt";
    const ASKED: &str = "Translate this";
    let Some(wav) = wav() else { return };
    let _desktop = DESKTOP.lock().unwrap_or_else(|e| e.into_inner());
    let (address, requests) = model_service(|_, _, _| vec![said_piece("Good morning, world.")]);
    let (notepad, field) = notepad();
    let mut keys = Enigo::new(&Settings::default()).expect("keys can be pressed");
    keys.text(SELECTED).unwrap();
    wait(Duration::from_secs(5), || {
        field.text().filter(|text| text.trim() == SELECTED)
    })
    .unwrap_or_else(|| panic!("the text never reached Notepad: {:?}", field.text()));
    keys.key(Key::Control, Direction::Press).unwrap();
    keys.key(Key::Unicode('a'), Direction::Click).unwrap();
    keys.key(Key::Control, Direction::Release).unwrap();
    let model = [
        ("OPENAI_BASE_URL", address.as_str()),
        ("TRICE_MODEL", "stand-in"),
    ];
    let (trice, _lines) = trice(&wav, &model, &field);
    // Notepad must offer the selection before the key, or a miss below
    // would say nothing about Trice.
    wait(Duration::from_secs(5), || {
        (trice_desktop::selected() == Some(Selected::Text(SELECTED.into()))).then_some(())
    })
    .unwrap_or_else(|| {
        panic!(
            "Notepad never offered the selection; it offers {:?}, holds {:?}, and {} has the keyboard",
            trice_desktop::selected(),
            field.text(),
            holder()
        )
    });

    // A tap opens the panel; the question is typed into it.
    press_hotkey(&mut keys, Duration::from_millis(60));
    wait(Duration::from_secs(5), || {
        Focus::current().filter(|focus| focus.app() != "Notepad")
    })
    .unwrap_or_else(|| panic!("the panel never took the keyboard; now: {}", holder()));
    thread::sleep(Duration::from_millis(300));
    keys.text(ASKED).unwrap();
    keys.key(Key::Return, Direction::Click).unwrap();

    let request = requests
        .recv_timeout(Duration::from_secs(20))
        .expect("the question never reached the model");
    assert!(
        request.contains(&format!(
            "<selected>\\n{SELECTED}\\n</selected>\\n\\n{ASKED}"
        )),
        "the selection did not go along; Notepad now holds {:?}; the question went as: {}",
        field.text(),
        request
            .rfind("\"content\":\"<context>")
            .map_or(request.as_str(), |at| &request[at..])
    );
    keys.key(Key::Escape, Direction::Click).unwrap();
    drop((trice, notepad));
}

#[test]
#[ignore = "presses keys on the desktop; CI runs it with TRICE_E2E_WAV set"]
fn a_request_to_open_a_page_is_carried_out_by_a_verb() {
    let Some(wav) = wav() else { return };
    let _desktop = DESKTOP.lock().unwrap_or_else(|e| e.into_inner());
    // First the model calls open-link on a page the stand-in serves, then,
    // with the result in hand, it says so.
    let (address, requests) = model_service(|root, turn, _| match turn {
        0 => {
            let input = json!({"url": format!("{root}{PAGE}")}).to_string();
            vec![
                json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "id": "call_1", "type": "function", "function": {"name": "open-link", "arguments": ""}}]}}]}),
                json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "function": {"arguments": input}}]}}]}),
                json!({"choices": [{"delta": {}, "finish_reason": "tool_calls"}]}),
            ]
        }
        _ => vec![said_piece("Opened your test page.")],
    });
    let root = address.trim_end_matches("/v1").to_owned();
    let (notepad, field) = notepad();
    let model = [
        ("OPENAI_BASE_URL", address.as_str()),
        ("TRICE_MODEL", "stand-in"),
    ];
    let (trice, lines) = trice(&wav, &model, &field);

    let mut keys = Enigo::new(&Settings::default()).expect("keys can be pressed");
    press_hotkey(&mut keys, Duration::from_millis(60));
    wait(Duration::from_secs(5), || {
        Focus::current().filter(|focus| focus.app() != "Notepad")
    })
    .unwrap_or_else(|| panic!("the panel never took the keyboard; now: {}", holder()));
    thread::sleep(Duration::from_millis(300));
    keys.text(ACT).unwrap();
    keys.key(Key::Return, Direction::Click).unwrap();

    // The browser fetches the page, and the model hears what came of it.
    let mut chats = Vec::new();
    let mut fetched = false;
    while chats.len() < 2 || !fetched {
        match requests.recv_timeout(Duration::from_secs(60)) {
            Ok(request) if request == format!("GET {PAGE}") => fetched = true,
            Ok(request) => chats.push(request),
            Err(_) => panic!("after {} model requests, fetched: {fetched}", chats.len()),
        }
    }
    let report = format!("Opened {}.", root.trim_start_matches("http://"));
    assert!(
        chats[0].contains(ACT) && chats[0].contains("\"open-link\""),
        "{}",
        chats[0]
    );
    assert!(
        chats[1].contains("\"tool_call_id\":\"call_1\""),
        "{}",
        chats[1]
    );
    assert!(chats[1].contains(&report), "{}", chats[1]);
    said(&lines, &[&report], Duration::from_secs(10));

    let episode = last(|e| e.outcome == Outcome::Acted).expect("the action was logged");
    assert!(episode.asked);
    assert_eq!(episode.text, ACT);
    assert_eq!(episode.app.as_deref(), Some("Notepad"));
    let input = json!({"url": format!("{root}{PAGE}")}).to_string();
    assert_eq!(
        episode.actions,
        [Action {
            verb: "open-link".into(),
            input,
            report,
            done: true,
            changed: false,
        }]
    );
    // The browser may fetch the page again; the model must not be asked again.
    let later: Vec<String> = requests.try_iter().collect();
    assert!(
        later.iter().all(|r| r.starts_with("GET ")),
        "the model was asked again: {later:?}"
    );
    drop((trice, notepad));
    close_browsers();
}

#[test]
#[ignore = "presses keys on the desktop; CI runs it with TRICE_E2E_WAV set"]
fn an_app_is_read_then_typed_into_and_given_keys() {
    let Some(wav) = wav() else { return };
    let _desktop = DESKTOP.lock().unwrap_or_else(|e| e.into_inner());
    // The model looks at the app the user was in, types into its text
    // field by the number the look gives it, then goes to the end of the
    // text and takes back the last character.
    let (address, requests) = model_service(|_, turn, request| {
        let call = |name: &str, input: Value| {
            let input = input.to_string();
            vec![
                json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "id": format!("call_{turn}"), "type": "function", "function": {"name": name, "arguments": ""}}]}}]}),
                json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "function": {"arguments": input}}]}}]}),
                json!({"choices": [{"delta": {}, "finish_reason": "tool_calls"}]}),
            ]
        };
        match turn {
            0 => call("look-at-app", json!({})),
            1 => {
                let field = numbered(request, "document")
                    .or_else(|| numbered(request, "field"))
                    .unwrap_or(0);
                call("type-into", json!({"control": field, "text": TYPED}))
            }
            2 => call("press-keys", json!({"keys": "ctrl+end"})),
            3 => call("press-keys", json!({"keys": "backspace"})),
            4 => vec![said_piece("Done.")],
            // Trice checks what only Notepad shows.
            _ => vec![said_piece("DONE: Notepad holds the line.")],
        }
    });
    let (notepad, field) = notepad();
    let model = [
        ("OPENAI_BASE_URL", address.as_str()),
        ("TRICE_MODEL", "stand-in"),
    ];
    let (trice, lines) = trice(&wav, &model, &field);

    let mut keys = Enigo::new(&Settings::default()).expect("keys can be pressed");
    press_hotkey(&mut keys, Duration::from_millis(60));
    wait(Duration::from_secs(5), || {
        Focus::current().filter(|focus| focus.app() != "Notepad")
    })
    .unwrap_or_else(|| panic!("the panel never took the keyboard; now: {}", holder()));
    thread::sleep(Duration::from_millis(300));
    keys.text(IN_APP).unwrap();
    keys.key(Key::Return, Direction::Click).unwrap();

    requests
        .recv_timeout(Duration::from_secs(20))
        .expect("the request never reached the model");
    let looked = requests
        .recv_timeout(Duration::from_secs(30))
        .expect("the model never saw the look");
    assert!(
        numbered(&looked, "document")
            .or_else(|| numbered(&looked, "field"))
            .is_some(),
        "the look shows no text field: {looked}"
    );
    let typed = TYPED.trim_end_matches('!');
    wait(Duration::from_secs(30), || {
        field.text().filter(|text| text.trim() == typed)
    })
    .unwrap_or_else(|| panic!("Notepad never came to {typed:?}: {:?}", field.text()));
    said(&lines, &[IN_APP], Duration::from_secs(20));

    let episode =
        last(|e| e.outcome == Outcome::Acted && e.text == IN_APP).expect("the request was logged");
    let verbs: Vec<&str> = episode.actions.iter().map(|a| a.verb.as_str()).collect();
    assert_eq!(
        verbs,
        ["look-at-app", "type-into", "press-keys", "press-keys"]
    );
    assert!(
        episode.actions.iter().all(|a| a.done),
        "{:?}",
        episode.actions
    );
    // Typing says what it changed in the window: Notepad marks its title
    // and its text, so the report is not the "nothing changed" one.
    let typing = &episode.actions[1].report;
    assert!(typing.starts_with("Typed into "), "{typing}");
    assert!(
        !typing.ends_with("Nothing in the window changed."),
        "typing changed nothing: {typing}"
    );
    assert!(
        episode.actions[3]
            .report
            .starts_with("Pressed backspace in Notepad.\n"),
        "{}",
        episode.actions[3].report
    );
    let check = episode.check.expect("Trice checked the result");
    assert_eq!(check.verdict, Verdict::Done);
    drop((trice, notepad));
}

#[test]
#[ignore = "presses keys on the desktop; CI runs it with TRICE_E2E_WAV set"]
fn a_request_on_the_command_line_is_done_checked_and_logged() {
    if wav().is_none() {
        return;
    }
    let _desktop = DESKTOP.lock().unwrap_or_else(|e| e.into_inner());
    // Asked on the command line, the model names the app to look at, looks
    // again without naming it, which reads the same app, then types into its
    // field; the check looks again and finds it done.
    let (address, requests) = model_service(|_, turn, request| {
        let call = |name: &str, input: Value| {
            vec![
                json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "id": format!("call_{turn}"), "type": "function", "function": {"name": name, "arguments": input.to_string()}}]}, "finish_reason": "tool_calls"}]}),
            ]
        };
        match turn {
            0 => call("look-at-app", json!({"app": "Notepad"})),
            1 => call("look-at-app", json!({})),
            2 => {
                let field = numbered(request, "document")
                    .or_else(|| numbered(request, "field"))
                    .unwrap_or(0);
                call("type-into", json!({"control": field, "text": NOTE}))
            }
            3 => vec![said_piece("I wrote the note.")],
            4 => call("look-at-app", json!({"app": "Notepad"})),
            _ => vec![said_piece("DONE: Notepad holds the note.")],
        }
    });
    let (notepad, field) = notepad();
    let done = Command::new(env!("CARGO_BIN_EXE_trice"))
        .args(["do", ON_COMMAND_LINE])
        .env("OPENAI_BASE_URL", &address)
        .env("TRICE_MODEL", "stand-in")
        .stdin(Stdio::null())
        .output()
        .expect("trice do runs");
    let out = String::from_utf8_lossy(&done.stdout);
    assert!(
        done.status.success(),
        "trice do failed: {out}{}",
        String::from_utf8_lossy(&done.stderr)
    );
    assert_eq!(requests.try_iter().count(), 6, "{out}");
    assert!(!out.contains("which app you were working in"), "{out}");
    assert_eq!(field.text().as_deref().map(str::trim), Some(NOTE));
    for line in ["I wrote the note.", "  ✓ Checked: Notepad holds the note."] {
        assert!(
            out.lines().any(|shown| shown == line),
            "{line:?} not in {out}"
        );
    }
    let episode = last(|e| e.text == ON_COMMAND_LINE).expect("the request was logged");
    assert_eq!(episode.outcome, Outcome::Acted);
    assert_eq!(
        episode.check.map(|check| check.verdict),
        Some(Verdict::Done)
    );
    drop(notepad);
}

#[test]
#[ignore = "takes a picture of Notepad's window; CI runs it with TRICE_E2E_WAV set"]
fn a_picture_of_an_apps_window_reaches_the_model() {
    if wav().is_none() {
        return;
    }
    let _desktop = DESKTOP.lock().unwrap_or_else(|e| e.into_inner());
    // The model asks for a picture of Notepad, then says what it got.
    let (address, requests) = model_service(|_, turn, _| match turn {
        0 => vec![
            json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "id": "call_0", "type": "function", "function": {"name": "see-app", "arguments": "{\"app\":\"Notepad\"}"}}]}, "finish_reason": "tool_calls"}]}),
        ],
        _ => vec![said_piece("I can see Notepad.")],
    });
    let (notepad, _field) = notepad();
    let done = Command::new(env!("CARGO_BIN_EXE_trice"))
        .args(["do", SEE_NOTEPAD])
        .env("OPENAI_BASE_URL", &address)
        .env("TRICE_MODEL", "stand-in")
        .stdin(Stdio::null())
        .output()
        .expect("trice do runs");
    let out = String::from_utf8_lossy(&done.stdout);
    assert!(
        done.status.success(),
        "trice do failed: {out}{}",
        String::from_utf8_lossy(&done.stderr)
    );
    let sent: Vec<String> = requests.try_iter().collect();
    assert_eq!(sent.len(), 2, "{out}");
    let second: Value = serde_json::from_str(&sent[1]).unwrap();
    let messages = second["messages"].as_array().unwrap();
    // After the tool message that says what the picture is, one user
    // message carries it, a PNG file (its base64 starts with iVBORw0KGgo).
    let tool = messages.iter().find(|m| m["role"] == "tool").unwrap();
    assert!(
        tool["content"]
            .as_str()
            .is_some_and(|said| said.starts_with("A picture of Notepad's window, ")),
        "{tool}"
    );
    let pictured = messages.last().unwrap();
    assert_eq!(pictured["role"], "user");
    let url = pictured["content"][1]["image_url"]["url"].as_str().unwrap();
    assert!(
        url.starts_with("data:image/png;base64,iVBORw0KGgo"),
        "{}",
        &url[..url.len().min(60)]
    );
    assert!(out.contains("I can see Notepad."), "{out}");
    drop(notepad);
}

#[test]
#[ignore = "drags the mouse on the desktop; CI runs it with TRICE_E2E_WAV set"]
fn a_drag_across_a_line_of_text_selects_it() {
    if wav().is_none() {
        return;
    }
    // Every line is the same and the window is filled with them, so a drag
    // along any of them, from beyond its end to beyond its start, selects
    // exactly this, wherever the window and its lines happen to lie.
    const LINE: &str = "the quick brown fox";
    const LINES: usize = 80;
    let _desktop = DESKTOP.lock().unwrap_or_else(|e| e.into_inner());
    // The model takes a picture of Notepad, then drags along the line at
    // the middle of it, from the right of where the line ends to the left
    // edge, as the picture's size says.
    let (address, requests) = model_service(|_, turn, request| {
        let call = |name: &str, input: Value| {
            vec![
                json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "id": format!("call_{turn}"), "type": "function", "function": {"name": name, "arguments": input.to_string()}}]}, "finish_reason": "tool_calls"}]}),
            ]
        };
        match turn {
            0 => call("see-app", json!({"app": "Notepad"})),
            1 => {
                let (width, height) = picture_size(request).unwrap_or((1000, 600));
                let y = height / 2;
                call(
                    "drag",
                    json!({
                        "from": {"x": width * 8 / 10, "y": y},
                        "to": [{"x": width / 2, "y": y}, {"x": 3, "y": y}],
                        "what": "the line of text at the middle of the window"
                    }),
                )
            }
            2 => vec![said_piece("Selected the line.")],
            // Trice checks what only Notepad shows.
            _ => vec![said_piece("DONE: a line is selected.")],
        }
    });
    let (notepad, field) = notepad();
    let mut keys = Enigo::new(&Settings::default()).expect("keys can be pressed");
    // Return keys, not "\n" in the text, which Notepad may take as two line
    // breaks and leave a blank line between the lines.
    for _ in 0..LINES {
        keys.text(LINE).unwrap();
        keys.key(Key::Return, Direction::Click).unwrap();
    }
    wait(Duration::from_secs(60), || {
        field
            .text()
            .filter(|text| text.matches(LINE).count() == LINES)
    })
    .unwrap_or_else(|| panic!("the lines never reached Notepad: {:?}", field.text()));
    assert_eq!(trice_desktop::selected(), None, "nothing is selected yet");

    let mut trice = Command::new(env!("CARGO_BIN_EXE_trice"))
        .args(["do", "Select the line in the middle of Notepad"])
        .env("OPENAI_BASE_URL", &address)
        .env("TRICE_MODEL", "stand-in")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("trice do starts");
    // The one yes that a drag asks for.
    trice.stdin.take().unwrap().write_all(b"yes\n").unwrap();
    let done = trice.wait_with_output().expect("trice do ends");
    let out = String::from_utf8_lossy(&done.stdout);
    assert!(
        done.status.success(),
        "trice do failed: {out}{}",
        String::from_utf8_lossy(&done.stderr)
    );
    assert!(
        out.lines().any(|shown| shown
            .contains("Drag “the line of text at the middle of the window” in Notepad?")),
        "the question was not asked: {out}"
    );
    assert_eq!(requests.try_iter().count(), 4, "{out}");

    // What the app itself reports as selected is the dragged-over line.
    let selected = wait(Duration::from_secs(5), || {
        (trice_desktop::selected() == Some(Selected::Text(LINE.into()))).then_some(())
    });
    assert!(
        selected.is_some(),
        "the drag selected {:?}, not {LINE:?}; Notepad holds {} lines, {} has the keyboard; {out}",
        trice_desktop::selected(),
        field.text().map_or(0, |text| text.lines().count()),
        holder()
    );
    let episode = last(|e| e.text == "Select the line in the middle of Notepad")
        .expect("the request was logged");
    let verbs: Vec<&str> = episode.actions.iter().map(|a| a.verb.as_str()).collect();
    assert_eq!(verbs, ["see-app", "drag"]);
    assert!(
        episode.actions.iter().all(|a| a.done),
        "{:?}",
        episode.actions
    );
    assert!(
        episode.actions[1]
            .report
            .starts_with("Dragged the line of text at the middle of the window from ("),
        "{}",
        episode.actions[1].report
    );
    drop(notepad);
}

#[test]
#[ignore = "writes to the user's log; CI runs it with TRICE_E2E_WAV set"]
fn a_command_runs_once_the_user_has_seen_it_and_said_yes() {
    if wav().is_none() {
        return;
    }
    const ASKED: &str = "What is six times seven?";
    const COMMAND: &str = "$n = 6 * 7\nWrite-Output \"Grüße: $n\"";
    // The model works it out in the shell and answers from what it printed;
    // the check, a conversation of its own, judges the command's output.
    let (address, requests) = model_service(|_, turn, request| {
        let request = request.to_string();
        match turn {
            0 => vec![
                json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "id": "call_0", "type": "function", "function": {"name": "run-command", "arguments": json!({"command": COMMAND}).to_string()}}]}, "finish_reason": "tool_calls"}]}),
            ],
            _ if request.contains("You check whether Trice") => {
                vec![said_piece("DONE: it printed Grüße: 42.")]
            }
            _ => match request.contains("Grüße: 42") {
                true => vec![said_piece("It is 42.")],
                false => vec![said_piece("The command printed something else.")],
            },
        }
    });
    let mut trice = Command::new(env!("CARGO_BIN_EXE_trice"))
        .args(["do", ASKED])
        .env("OPENAI_BASE_URL", &address)
        .env("TRICE_MODEL", "stand-in")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("trice do starts");
    trice.stdin.take().unwrap().write_all(b"yes\n").unwrap();
    let done = trice.wait_with_output().expect("trice do ends");
    let out = String::from_utf8_lossy(&done.stdout);
    assert!(
        done.status.success(),
        "trice do failed: {out}{}",
        String::from_utf8_lossy(&done.stderr)
    );
    // A command is checked like any step that changes something (ADR 0040):
    // after the yes it ran, the check judged it, and the model answers from
    // what it printed in its last words.
    assert_eq!(requests.try_iter().count(), 4, "{out}");
    for line in [
        "Run this in PowerShell?",
        "    $n = 6 * 7",
        "    Write-Output \"Grüße: $n\"",
        "Checked: it printed Grüße: 42.",
        "It is 42.",
    ] {
        assert!(
            out.lines().any(|shown| shown.ends_with(line)),
            "{line:?} not in {out}"
        );
    }
    let episode = last(|e| e.text == ASKED).expect("the request was logged");
    assert_eq!(episode.outcome, Outcome::Acted);
    assert_eq!(episode.actions[0].verb, "run-command");
    assert_eq!(
        episode.check.as_ref().map(|check| check.verdict),
        Some(Verdict::Done)
    );
}

#[test]
#[ignore = "presses keys on the desktop; CI runs it with TRICE_E2E_WAV set"]
fn an_ask_the_model_always_answered_alike_runs_without_it() {
    let Some(wav) = wav() else { return };
    let _desktop = DESKTOP.lock().unwrap_or_else(|e| e.into_inner());
    // The model is not needed; if it is asked, it says so.
    let (address, requests) = model_service(|_, _, _| vec![said_piece("The model was asked.")]);
    let root = address.trim_end_matches("/v1").to_owned();
    // It answered these words twice before, in two apps, by opening a page.
    // The words are new in every run, as the page's address is.
    let input = json!({"url": format!("{root}{PAGE}")}).to_string();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let again = format!("Open page {now}");
    let path = dirs::data_dir().unwrap().join("Trice").join("log.jsonl");
    let mut log = Log::open(&path).expect("the log opens");
    for (app, minutes_ago) in [("Code", 2), ("Chrome", 1)] {
        log.append(&Episode {
            started_at_ms: now - minutes_ago * 60_000,
            held_ms: 0,
            latency_ms: 900,
            app: Some(app.into()),
            asked: true,
            text: again.clone(),
            outcome: Outcome::Acted,
            actions: vec![Action {
                verb: "open-link".into(),
                input: input.clone(),
                report: "Opened the page.".into(),
                done: true,
                changed: false,
            }],
            by_convention: false,
            by_routine: false,
            reaction: None,
            check: None,
            tokens: trice_core::Tokens::default(),
            pace: Default::default(),
            answer: None,
            trail: trice_core::Trail::default(),
        })
        .expect("the log takes an episode");
    }
    drop(log);
    let (notepad, field) = notepad();
    let model = [
        ("OPENAI_BASE_URL", address.as_str()),
        ("TRICE_MODEL", "stand-in"),
    ];
    let (trice, lines) = trice(&wav, &model, &field);

    let mut keys = Enigo::new(&Settings::default()).expect("keys can be pressed");
    press_hotkey(&mut keys, Duration::from_millis(60));
    wait(Duration::from_secs(5), || {
        Focus::current().filter(|focus| focus.app() != "Notepad")
    })
    .unwrap_or_else(|| panic!("the panel never took the keyboard; now: {}", holder()));
    thread::sleep(Duration::from_millis(300));
    let asked = again.to_lowercase();
    keys.text(&asked).unwrap();
    keys.key(Key::Return, Direction::Click).unwrap();

    // The browser fetches the page, and the model is never asked.
    match requests.recv_timeout(Duration::from_secs(60)) {
        Ok(request) if request == format!("GET {PAGE}") => {}
        other => panic!("expected the page to be fetched, got {other:?}"),
    }
    let report = format!("Opened {}.", root.trim_start_matches("http://"));
    said(
        &lines,
        &[&format!("{report} (by convention)")],
        Duration::from_secs(10),
    );
    let episode = last(|e| e.by_convention).expect("the action was logged");
    assert!(episode.asked);
    assert_eq!(episode.text, asked);
    assert_eq!(episode.outcome, Outcome::Acted);
    assert_eq!(episode.actions[0].input, input);
    let later: Vec<String> = requests.try_iter().collect();
    assert!(
        later.iter().all(|r| r.starts_with("GET ")),
        "the model was asked: {later:?}"
    );
    drop((trice, notepad));
    close_browsers();
}

#[test]
#[ignore = "presses keys on the desktop and switches it to dark or light; CI runs it with TRICE_E2E_WAV set"]
fn an_action_is_undone_with_one_key() {
    let Some(wav) = wav() else { return };
    let _desktop = DESKTOP.lock().unwrap_or_else(|e| e.into_inner());
    let was = trice_desktop::dark().expect("light or dark mode can be read");
    fn switch(dark: bool) -> Vec<Value> {
        let input = json!({ "dark": dark }).to_string();
        vec![
            json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "id": "call_0", "function": {"name": "appearance", "arguments": input}}]}, "finish_reason": "tool_calls"}]}),
        ]
    }
    let script: Script = match was {
        true => |_, turn, _| match turn {
            0 => switch(false),
            _ => vec![said_piece("Switched.")],
        },
        false => |_, turn, _| match turn {
            0 => switch(true),
            _ => vec![said_piece("Switched.")],
        },
    };
    let (address, _requests) = model_service(script);
    let (notepad, field) = notepad();
    let model = [
        ("OPENAI_BASE_URL", address.as_str()),
        ("TRICE_MODEL", "stand-in"),
    ];
    let (trice, lines) = trice(&wav, &model, &field);
    let mut keys = Enigo::new(&Settings::default()).expect("keys can be pressed");
    let open_panel = |keys: &mut Enigo| {
        press_hotkey(keys, Duration::from_millis(60));
        wait(Duration::from_secs(5), || {
            Focus::current().filter(|focus| focus.app() != "Notepad")
        })
        .unwrap_or_else(|| panic!("the panel never took the keyboard; now: {}", holder()));
        thread::sleep(Duration::from_millis(300));
    };

    open_panel(&mut keys);
    keys.text("Switch to the other mode").unwrap();
    keys.key(Key::Return, Direction::Click).unwrap();
    let (now, back) = match was {
        true => ("Switched to light mode.", "Switched back to dark mode."),
        false => ("Switched to dark mode.", "Switched back to light mode."),
    };
    said(&lines, &[now], Duration::from_secs(30));
    assert_eq!(trice_desktop::dark(), Ok(!was));
    let acted = last(|e| e.outcome == Outcome::Acted).expect("the action was logged");

    // Right after, the panel offers to undo it, and Ctrl+Z does.
    wait(Duration::from_secs(5), || {
        Focus::current().filter(|focus| focus.app() == "Notepad")
    })
    .unwrap_or_else(|| panic!("acting left the keyboard with {}", holder()));
    open_panel(&mut keys);
    keys.key(Key::Control, Direction::Press).unwrap();
    keys.key(Key::Unicode('z'), Direction::Click).unwrap();
    keys.key(Key::Control, Direction::Release).unwrap();
    said(
        &lines,
        &[&format!("undone {}: {back}", acted.started_at_ms)],
        Duration::from_secs(10),
    );
    assert_eq!(trice_desktop::dark(), Ok(was));
    let undone =
        last(|e| e.started_at_ms == acted.started_at_ms).expect("the action is in the log");
    assert_eq!(undone.reaction, Some(Reaction::Undone));
    wait(Duration::from_secs(5), || {
        Focus::current().filter(|focus| focus.app() == "Notepad")
    })
    .unwrap_or_else(|| panic!("undoing left the keyboard with {}", holder()));
    drop((trice, notepad));
}

#[test]
#[ignore = "presses keys on the desktop and switches it to dark or light; CI runs it with TRICE_E2E_WAV set"]
fn a_job_of_two_steps_is_undone_with_one_key() {
    let Some(wav) = wav() else { return };
    let _desktop = DESKTOP.lock().unwrap_or_else(|e| e.into_inner());
    let was = trice_desktop::dark().expect("light or dark mode can be read");
    // One request, two actions: the other mode, and a reminder for tomorrow.
    let (address, _requests) = model_service(|_, turn, _| match turn {
        0 => {
            let at = jiff::ZonedDateTime::now()
                .checked_add(jiff::SignedDuration::from_hours(24))
                .unwrap()
                .strftime("%Y-%m-%dT%H:%M:%S")
                .to_string();
            let remind = json!({"at": at, "text": "Stretch your legs"}).to_string();
            let mode = json!({ "dark": !trice_desktop::dark().unwrap_or(false) }).to_string();
            vec![json!({"choices": [{"delta": {"tool_calls": [
                    {"index": 0, "id": "call_0", "function": {"name": "appearance", "arguments": mode}},
                    {"index": 1, "id": "call_1", "function": {"name": "remind", "arguments": remind}}
                ]}, "finish_reason": "tool_calls"}]})]
        }
        _ => vec![said_piece("Done.")],
    });
    let (notepad, field) = notepad();
    let model = [
        ("OPENAI_BASE_URL", address.as_str()),
        ("TRICE_MODEL", "stand-in"),
    ];
    let (trice, lines) = trice(&wav, &model, &field);
    let mut keys = Enigo::new(&Settings::default()).expect("keys can be pressed");
    let open_panel = |keys: &mut Enigo| {
        press_hotkey(keys, Duration::from_millis(60));
        wait(Duration::from_secs(5), || {
            Focus::current().filter(|focus| focus.app() != "Notepad")
        })
        .unwrap_or_else(|| panic!("the panel never took the keyboard; now: {}", holder()));
        thread::sleep(Duration::from_millis(300));
    };

    open_panel(&mut keys);
    keys.text("Switch the mode and remind me tomorrow to stretch")
        .unwrap();
    keys.key(Key::Return, Direction::Click).unwrap();
    said(&lines, &["Reminder set for"], Duration::from_secs(30));
    assert_eq!(trice_desktop::dark(), Ok(!was));
    let acted = last(|e| e.outcome == Outcome::Acted).expect("the job was logged");
    assert_eq!(acted.actions.len(), 2);

    // Nothing stays, so Ctrl+Z puts back both steps at once, no question.
    wait(Duration::from_secs(5), || {
        Focus::current().filter(|focus| focus.app() == "Notepad")
    })
    .unwrap_or_else(|| panic!("acting left the keyboard with {}", holder()));
    open_panel(&mut keys);
    keys.key(Key::Control, Direction::Press).unwrap();
    keys.key(Key::Unicode('z'), Direction::Click).unwrap();
    keys.key(Key::Control, Direction::Release).unwrap();
    said(
        &lines,
        &[&format!(
            "undone {}: Put back all 2 steps.",
            acted.started_at_ms
        )],
        Duration::from_secs(10),
    );
    assert_eq!(trice_desktop::dark(), Ok(was));
    let undone = last(|e| e.started_at_ms == acted.started_at_ms).expect("the job is in the log");
    assert_eq!(undone.reaction, Some(Reaction::Undone));
    drop((trice, notepad));
}

/// Ends the browsers a test opened, which would take the keyboard from the
/// next test.
fn close_browsers() {
    for browser in ["msedge.exe", "chrome.exe", "firefox.exe"] {
        let _ = Command::new("taskkill")
            .args(["/F", "/T", "/IM", browser])
            .output();
    }
}

#[test]
#[ignore = "presses keys on the desktop; CI runs it with TRICE_E2E_WAV set"]
fn a_reminder_comes_back_when_it_is_due() {
    let Some(wav) = wav() else { return };
    let _desktop = DESKTOP.lock().unwrap_or_else(|e| e.into_inner());
    // The model sets the reminder six seconds ahead on the local clock, as
    // it would count from the time in the context, then says so.
    let (address, requests) = model_service(|_, turn, _| match turn {
        0 => {
            let at = jiff::ZonedDateTime::now()
                .checked_add(jiff::SignedDuration::from_secs(6))
                .unwrap()
                .strftime("%Y-%m-%dT%H:%M:%S")
                .to_string();
            let input = json!({"at": at, "text": "Stretch your legs"}).to_string();
            vec![
                json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "id": "call_1", "function": {"name": "remind", "arguments": input}}]}, "finish_reason": "tool_calls"}]}),
            ]
        }
        _ => vec![said_piece("I'll remind you.")],
    });
    let (notepad, field) = notepad();
    let model = [
        ("OPENAI_BASE_URL", address.as_str()),
        ("TRICE_MODEL", "stand-in"),
    ];
    let (trice, lines) = trice(&wav, &model, &field);

    let mut keys = Enigo::new(&Settings::default()).expect("keys can be pressed");
    press_hotkey(&mut keys, Duration::from_millis(60));
    wait(Duration::from_secs(5), || {
        Focus::current().filter(|focus| focus.app() != "Notepad")
    })
    .unwrap_or_else(|| panic!("the panel never took the keyboard; now: {}", holder()));
    thread::sleep(Duration::from_millis(300));
    keys.text("Remind me in a few seconds to stretch").unwrap();
    keys.key(Key::Return, Direction::Click).unwrap();

    let first = requests
        .recv_timeout(Duration::from_secs(20))
        .expect("the model was asked");
    assert!(first.contains("Now: "), "no time in the context: {first}");
    let second = requests
        .recv_timeout(Duration::from_secs(20))
        .expect("the result came back");
    assert!(second.contains("Reminder set for"), "{second}");
    said(
        &lines,
        &["reminder: Stretch your legs"],
        Duration::from_secs(30),
    );

    let episode = last(|e| e.outcome == Outcome::Acted).expect("the action was logged");
    assert_eq!(episode.actions.len(), 1);
    assert_eq!(episode.actions[0].verb, "remind");
    assert!(episode.actions[0].done);
    drop((trice, notepad));
}

#[test]
#[ignore = "writes the user's routines and log; CI runs it with TRICE_E2E_WAV set"]
fn a_routine_that_came_due_while_trice_was_off_runs_once_at_start() {
    let Some(wav) = wav() else { return };
    let _desktop = DESKTOP.lock().unwrap_or_else(|e| e.into_inner());
    // A routine every 15 minutes, last run 16 minutes ago: it was due one
    // minute ago, within the hour, so it runs once as Trice starts. A
    // second, daily at a time 3 hours ago, is too late and is skipped. (One
    // every 15 minutes is never that late: its latest run is always within
    // 15 minutes.)
    let file = dirs::data_dir()
        .unwrap()
        .join("Trice")
        .join("routines.json");
    let now = jiff::Timestamp::now().as_millisecond();
    let three_hours_ago = jiff::ZonedDateTime::now()
        .checked_sub(jiff::SignedDuration::from_hours(3))
        .unwrap()
        .strftime("%H:%M")
        .to_string();
    let every_day = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
    let routines = json!([
        {"request": "Say hello to the routine", "schedule": {"kind": "every", "minutes": 15}, "since_ms": now - 16 * 60_000},
        {"request": "Say hello too late", "schedule": {"kind": "at", "time": three_hours_ago, "days": every_day}, "since_ms": now - 4 * 3_600_000}
    ]);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, routines.to_string()).unwrap();
    let (address, requests) = model_service(|_, _, _| vec![said_piece("Hello from the routine.")]);
    let (notepad, field) = notepad();
    let model = [
        ("OPENAI_BASE_URL", address.as_str()),
        ("TRICE_MODEL", "stand-in"),
    ];
    let (trice, _lines) = trice(&wav, &model, &field);

    let asked = requests
        .recv_timeout(Duration::from_secs(60))
        .expect("the routine never reached the model");
    assert!(asked.contains("Say hello to the routine"), "{asked}");
    assert!(asked.contains("App: a routine"), "{asked}");
    // The routine starts before the speech model has loaded, so its line on
    // the terminal went by while trice() waited for that; the log shows it.
    let episode = wait(Duration::from_secs(30), || last(|e| e.by_routine)).expect("it was logged");
    assert_eq!(episode.text, "Say hello to the routine");
    assert_eq!(
        episode.outcome,
        Outcome::Answered("Hello from the routine.".into())
    );
    // The late one never asked the model, and the first did not run again.
    assert!(requests.recv_timeout(Duration::from_secs(2)).is_err());
    drop((trice, notepad));
    let _ = std::fs::remove_file(&file);
}

#[test]
#[ignore = "presses keys on the desktop and empties its Recycle Bin; CI runs it with TRICE_E2E_WAV set"]
fn the_recycle_bin_is_emptied_only_once_the_user_says_yes() {
    let Some(wav) = wav() else { return };
    let _desktop = DESKTOP.lock().unwrap_or_else(|e| e.into_inner());
    let recycled = std::env::temp_dir().join("trice-recycled.txt");
    std::fs::write(&recycled, "recycled by the test").unwrap();
    powershell(&format!(
        "Add-Type -AssemblyName Microsoft.VisualBasic; \
         [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile('{}', 'OnlyErrorDialogs', 'SendToRecycleBin')",
        recycled.display()
    ));
    assert_ne!(recycle_bin(), 0, "the file never reached the Recycle Bin");

    // The model asks to empty it three times, once in each gesture, and
    // finishes its work first: Trice shows the plan at the end, and the
    // user closes the panel, says no, then yes. The model is not asked
    // again after the plan.
    fn empty(id: &str) -> Vec<Value> {
        vec![
            json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "id": id, "function": {"name": "empty-trash", "arguments": "{}"}}]}, "finish_reason": "tool_calls"}]}),
        ]
    }
    let (address, requests) = model_service(|_, turn, _| match turn {
        0 | 2 | 4 => empty(&format!("call_{turn}")),
        _ => vec![said_piece("It is ready once you say yes.")],
    });
    let (notepad, field) = notepad();
    let model = [
        ("OPENAI_BASE_URL", address.as_str()),
        ("TRICE_MODEL", "stand-in"),
    ];
    let (trice, lines) = trice(&wav, &model, &field);

    let mut keys = Enigo::new(&Settings::default()).expect("keys can be pressed");
    press_hotkey(&mut keys, Duration::from_millis(60));
    wait(Duration::from_secs(5), || {
        Focus::current().filter(|focus| focus.app() != "Notepad")
    })
    .unwrap_or_else(|| panic!("the panel never took the keyboard; now: {}", holder()));
    thread::sleep(Duration::from_millis(300));
    keys.text("Empty my recycle bin").unwrap();
    keys.key(Key::Return, Direction::Click).unwrap();

    // Escape closes the panel, which says no, and gives the keyboard back.
    said(
        &lines,
        &["asks: Empty the Recycle Bin?"],
        Duration::from_secs(30),
    );
    thread::sleep(Duration::from_millis(300));
    keys.key(Key::Escape, Direction::Click).unwrap();
    let _first = requests
        .recv_timeout(Duration::from_secs(20))
        .expect("the model was asked");
    let waiting = requests
        .recv_timeout(Duration::from_secs(20))
        .expect("the model heard that the step waits for the plan");
    assert!(waiting.contains("approval of the plan"), "{waiting}");
    assert!(waiting.contains("Empty the Recycle Bin?"), "{waiting}");
    assert_ne!(
        recycle_bin(),
        0,
        "the step ran before the plan was approved"
    );
    assert_ne!(
        recycle_bin(),
        0,
        "closing the panel emptied the Recycle Bin"
    );
    wait(Duration::from_secs(5), || {
        Focus::current().filter(|focus| focus.app() == "Notepad")
    })
    .unwrap_or_else(|| panic!("Escape left the keyboard with {}", holder()));

    // In a new gesture, Cancel has the keyboard, so Enter says no.
    press_hotkey(&mut keys, Duration::from_millis(60));
    wait(Duration::from_secs(5), || {
        Focus::current().filter(|focus| focus.app() != "Notepad")
    })
    .unwrap_or_else(|| panic!("the panel never took the keyboard again; now: {}", holder()));
    thread::sleep(Duration::from_millis(300));
    keys.text("Empty my recycle bin").unwrap();
    keys.key(Key::Return, Direction::Click).unwrap();
    said(
        &lines,
        &["asks: Empty the Recycle Bin?"],
        Duration::from_secs(30),
    );
    thread::sleep(Duration::from_millis(300));
    keys.key(Key::Return, Direction::Click).unwrap();
    said(&lines, &["consent refused"], Duration::from_secs(10));
    let _second = requests
        .recv_timeout(Duration::from_secs(20))
        .expect("the model was asked again");
    let _planned = requests
        .recv_timeout(Duration::from_secs(20))
        .expect("the model heard that the step waits");
    assert_ne!(recycle_bin(), 0, "a no emptied the Recycle Bin");

    // Asked again, the user moves to the button that empties it.
    thread::sleep(Duration::from_millis(500));
    keys.key(Key::Control, Direction::Press).unwrap();
    keys.key(Key::Unicode('a'), Direction::Click).unwrap();
    keys.key(Key::Control, Direction::Release).unwrap();
    keys.text("Empty it after all").unwrap();
    keys.key(Key::Return, Direction::Click).unwrap();
    said(
        &lines,
        &["asks: Empty the Recycle Bin?"],
        Duration::from_secs(30),
    );
    thread::sleep(Duration::from_millis(300));
    keys.key(Key::Tab, Direction::Click).unwrap();
    keys.key(Key::Return, Direction::Click).unwrap();
    said(&lines, &["consent given"], Duration::from_secs(10));
    let _third = requests
        .recv_timeout(Duration::from_secs(20))
        .expect("the model was asked a third time");
    wait(Duration::from_secs(20), || {
        (recycle_bin() == 0).then_some(())
    })
    .expect("the yes to the plan did not empty the Recycle Bin");
    assert!(
        requests.recv_timeout(Duration::from_secs(2)).is_ok(),
        "the model finishes its words before the plan"
    );

    let episode = last(|e| e.outcome == Outcome::Acted).expect("the action was logged");
    assert_eq!(episode.text, "Empty it after all");
    assert_eq!(episode.actions.len(), 1);
    assert_eq!(episode.actions[0].verb, "empty-trash");
    assert!(episode.actions[0].done);
    drop((trice, notepad));
}

/// Runs `script` in PowerShell and returns what it printed.
fn powershell(script: &str) -> String {
    let out = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output()
        .expect("PowerShell runs");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// How many items the Recycle Bin holds, as Explorer counts them.
fn recycle_bin() -> usize {
    let count = powershell("(New-Object -ComObject Shell.Application).NameSpace(10).Items().Count");
    count.trim().parse().expect("a count")
}

/// The sentence to replay, or `None` on a desktop someone works at.
fn wav() -> Option<PathBuf> {
    let wav = std::env::var_os("TRICE_E2E_WAV").map(PathBuf::from);
    if wav.is_none() {
        eprintln!("TRICE_E2E_WAV is not set, so the desktop is left alone");
    }
    wav
}

/// Starts Notepad and returns its text field once it has the keyboard.
fn notepad() -> (Running, Field) {
    let notepad = Running(Command::new("notepad.exe").spawn().expect("Notepad starts"));
    // Only Notepad's own field: another app may hold the keyboard until
    // Notepad's window comes up.
    let typing = || {
        Focus::current()
            .filter(|focus| focus.app() == "Notepad")
            .and_then(|_| Field::focused())
    };
    let field = wait(Duration::from_secs(10), typing)
        .or_else(|| {
            // Windows may keep a new window behind the one that has the
            // keyboard; the shell can still bring Notepad forward.
            let _ = Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    "(New-Object -ComObject WScript.Shell).AppActivate('Notepad')",
                ])
                .output();
            wait(Duration::from_secs(10), typing)
        })
        .unwrap_or_else(|| {
            panic!(
                "Notepad's text field never had the keyboard; now: {}",
                holder()
            )
        });
    // Notepad on Windows 11 opens the last session's tabs, with the user's
    // own text: nothing is typed unless the field is empty. The text is
    // the user's, so it is not shown.
    if field.text().is_some_and(|text| !text.is_empty()) {
        panic!(
            "Notepad opened with text in it, so the test types nothing; it needs an empty Notepad"
        );
    }
    (notepad, field)
}

/// Starts Trice with the microphone replaced by `wav` and settings from
/// `vars`, and waits until a gesture works at once, with `field` still
/// holding the keyboard.
fn trice(wav: &PathBuf, vars: &[(&str, &str)], field: &Field) -> (Running, mpsc::Receiver<String>) {
    let mut trice = Command::new(env!("CARGO_BIN_EXE_trice"));
    trice.arg("run").env("TRICE_REPLAY_WAV", wav);
    for (name, value) in vars {
        trice.env(name, value);
    }
    let mut trice = trice.stdout(Stdio::piped()).spawn().expect("Trice starts");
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
        Field::focused().filter(|now| now == field)
    });
    assert!(
        kept.is_some(),
        "Notepad lost the keyboard after Trice started; now: {}",
        holder()
    );
    (trice, lines)
}

/// The latest episode in the log that `wanted` picks.
fn last(wanted: impl Fn(&Episode) -> bool) -> Option<Episode> {
    let log = dirs::data_dir()?.join("Trice").join("log.jsonl");
    Log::read(&log)
        .expect("the log reads")
        .into_iter()
        .rev()
        .find(|e| wanted(e))
}

/// One piece of streamed answer text, as an OpenAI-style chunk.
fn said_piece(text: &str) -> Value {
    json!({"choices": [{"delta": {"content": text}}]})
}

/// What the stand-in model streams for a chat request: given the
/// service's own address, which request this is, counted from 0, and the
/// request's body.
type Script = fn(&str, usize, &str) -> Vec<Value>;

/// A stand-in for an OpenAI-style model service on this machine: it offers
/// one model and streams what `script` says, and serves a page at
/// `PAGE`. Returns its address and, as they finish, the body of every chat
/// request and `GET /opened` for every fetch of the page.
fn model_service(script: Script) -> (String, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a local port");
    let root = format!("http://{}", listener.local_addr().unwrap());
    let address = format!("{root}/v1");
    let (send, requests) = mpsc::channel();
    let chats = Arc::new(AtomicUsize::new(0));
    thread::spawn(move || {
        for stream in listener.incoming().map_while(Result::ok) {
            let (send, chats, root) = (send.clone(), Arc::clone(&chats), root.clone());
            thread::spawn(move || serve(stream, &root, script, &chats, &send));
        }
    });
    (address, requests)
}

fn serve(
    mut stream: TcpStream,
    root: &str,
    script: Script,
    chats: &AtomicUsize,
    requests: &mpsc::Sender<String>,
) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut start = String::new();
    reader.read_line(&mut start).unwrap();
    let mut length = 0;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).unwrap() == 0 || header == "\r\n" {
            break;
        }
        if let Some((name, value)) = header.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().unwrap();
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();

    let head = |kind: &str| {
        format!("HTTP/1.1 200 OK\r\ncontent-type: {kind}\r\nconnection: close\r\n\r\n")
    };
    if start.starts_with("GET /v1/models") {
        let list = r#"{"data":[{"id":"stand-in"}]}"#;
        let _ = write!(stream, "{}{list}", head("application/json"));
    } else if start.starts_with("POST /v1/chat/completions") {
        let _ = write!(stream, "{}", head("text/event-stream"));
        let body = String::from_utf8_lossy(&body);
        for chunk in script(root, chats.fetch_add(1, Ordering::SeqCst), &body) {
            let _ = write!(stream, "data: {chunk}\n\n");
            let _ = stream.flush();
            thread::sleep(Duration::from_millis(100));
        }
        let _ = write!(stream, "data: [DONE]\n\n");
        let _ = stream.flush();
        let _ = requests.send(body.into_owned());
    } else if start.starts_with(&format!("GET {PAGE} ")) {
        let page = "<!doctype html><title>Opened</title><p>Opened by Trice.";
        let _ = write!(stream, "{}{page}", head("text/html"));
        let _ = requests.send(format!("GET {PAGE}"));
    } else {
        let _ = write!(
            stream,
            "HTTP/1.1 404 Not Found\r\nconnection: close\r\n\r\n"
        );
    }
}

/// The size in pixels of the picture `see-app` reported in `request`.
fn picture_size(request: &str) -> Option<(u32, u32)> {
    // The last one: the verbs' own descriptions say "window, " earlier.
    let said = &request[request.rfind("'s window, ")? + "'s window, ".len()..];
    let (width, rest) = said.split_once('×')?;
    let height = rest.split_whitespace().next()?;
    Some((width.parse().ok()?, height.parse().ok()?))
}

/// The number a look quoted in `request` gives the first control of
/// `kind`, such as "document".
fn numbered(request: &str, kind: &str) -> Option<u32> {
    let at = request.find(&format!("] {kind}"))?;
    let open = request[..at].rfind('[')?;
    request[open + 1..at].parse().ok()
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

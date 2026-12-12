//! The stand-in MCP server of `examples/mcp-standin`, and local servers
//! tested against it as a real program.

use std::fs;
use std::net::TcpListener;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};
use trice_core::ActionClass;

use crate::local::Local;
use crate::mcp::{self, Server};
use crate::standin::{SERVICES, Standin, parse, tools};

/// The built example, next to the test binary: `cargo test` builds it.
pub(crate) fn exe() -> PathBuf {
    let file = format!("mcp-standin{}", std::env::consts::EXE_SUFFIX);
    let test = std::env::current_exe().unwrap();
    test.ancestors()
        .map(|folder| folder.join("examples").join(&file))
        .find(|path| path.exists())
        .unwrap_or_else(|| {
            panic!("the example is not built (run cargo test without --lib): {file}")
        })
}

pub(crate) fn folder(what: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("trice-standin-{what}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    folder
}

fn names(service: &str) -> Vec<String> {
    tools(service)
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn every_service_lists_the_tools_its_vendor_publishes_with_hints() {
    for (service, expected) in [
        (
            "linear",
            vec![
                "list_issues",
                "get_issue",
                "save_issue",
                "save_comment",
                "list_teams",
            ],
        ),
        (
            "stripe",
            vec![
                "stripe_api_read",
                "stripe_api_write",
                "stripe_api_search",
                "get_stripe_account_info",
            ],
        ),
        (
            "github",
            vec![
                "issue_read",
                "issue_write",
                "list_issues",
                "create_pull_request",
                "merge_pull_request",
            ],
        ),
        (
            "atlassian",
            vec![
                "getJiraIssue",
                "createJiraIssue",
                "searchJiraIssuesUsingJql",
                "createConfluenceContent",
                "getConfluenceContent",
            ],
        ),
        (
            "zapier",
            vec!["hubspot_create_contact", "hubspot_find_contact"],
        ),
    ] {
        let listed = names(service);
        for name in expected {
            assert!(listed.contains(&name.to_owned()), "{service} lacks {name}");
        }
        // Every tool makes a verb, and the hints give the classes.
        let parsed: Vec<mcp::Tool> = tools(service)
            .into_iter()
            .map(|t| serde_json::from_value(t).unwrap())
            .collect();
        let (offered, left) = mcp::offer(service, "127.0.0.1", &parsed, &mut Vec::new());
        assert!(left.is_empty());
        assert_eq!(offered.len(), listed.len());
    }
    assert_eq!(SERVICES.len(), 5);
}

#[test]
fn reads_say_they_only_read_and_what_may_overwrite_asks_always() {
    let class = |service: &str, name: &str| {
        let tool = tools(service)
            .into_iter()
            .find(|t| t["name"] == name)
            .unwrap();
        serde_json::from_value::<mcp::Tool>(tool).unwrap().class()
    };
    assert_eq!(class("linear", "list_issues"), ActionClass::Reversible);
    assert_eq!(class("linear", "save_issue"), ActionClass::Shared);
    assert_eq!(class("linear", "delete_comment"), ActionClass::Irreversible);
    assert_eq!(
        class("stripe", "stripe_api_write"),
        ActionClass::Irreversible
    );
    assert_eq!(
        class("github", "merge_pull_request"),
        ActionClass::Irreversible
    );
}

fn call(server: &Server, tool: &str, arguments: Value) -> mcp::Called {
    server.call(tool, &arguments).unwrap()
}

#[test]
fn the_standin_serves_http_keeps_state_and_records_every_call() {
    let dir = folder("http");
    let (record, state) = (dir.join("calls.json"), dir.join("state.json"));
    let standin = Standin::new("linear", Some(record.clone()), Some(state.clone()), None).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    thread::spawn(move || standin.serve_http(&listener));
    let server = Server::new(&url, None).unwrap();

    assert!(server.tools().unwrap().len() >= 8);
    let created = call(
        &server,
        "save_issue",
        json!({"title": "Pay the invoice", "team": "Engineering", "assignee": "Alex Rivera"}),
    );
    assert!(!created.failed);
    assert!(created.text.contains("ENG-3"), "{}", created.text);
    let found = call(&server, "list_issues", json!({"query": "invoice"}));
    assert!(found.text.contains("Pay the invoice"));
    let missing = call(&server, "save_issue", json!({"title": "No team"}));
    assert!(missing.failed);

    let calls: Value = serde_json::from_str(&fs::read_to_string(&record).unwrap()).unwrap();
    let calls = calls.as_array().unwrap();
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[0]["tool"], "save_issue");
    assert_eq!(calls[0]["arguments"]["title"], "Pay the invoice");
    assert_eq!(calls[0]["ok"], true);
    assert_eq!(calls[2]["ok"], false);
    let kept: Value = serde_json::from_str(&fs::read_to_string(&state).unwrap()).unwrap();
    assert_eq!(kept["issues"].as_array().unwrap().len(), 3);

    // A new stand-in on the same file starts where the last one stopped.
    let again = Standin::new("linear", None, Some(state), None).unwrap();
    assert_eq!(again.state()["issues"].as_array().unwrap().len(), 3);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn the_other_services_do_their_jobs() {
    let dir = folder("jobs");
    let run = |service: &str, tool: &str, arguments: Value| {
        let mut standin = Standin::new(service, None, None, None).unwrap();
        let answer = standin
            .handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                "params": {"name": tool, "arguments": arguments}}))
            .unwrap();
        (
            answer["result"]["isError"].as_bool().unwrap(),
            answer["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .to_owned(),
        )
    };
    let (failed, text) = run(
        "stripe",
        "stripe_api_write",
        json!({"method": "Create a payment link", "params": {"amount": 4900, "currency": "eur", "name": "Consulting"}}),
    );
    assert!(!failed && text.contains("plink_1"), "{text}");
    let (failed, text) = run(
        "stripe",
        "stripe_api_write",
        json!({"method": "Create a refund", "params": {"payment_intent": "pi_1"}}),
    );
    assert!(!failed && text.contains("\"amount\": 4900"), "{text}");
    let (failed, _) = run("stripe", "stripe_api_write", json!({"method": "Bogus"}));
    assert!(failed);
    let (_, text) = run(
        "github",
        "issue_write",
        json!({"method": "create", "owner": "acme", "repo": "web", "title": "Bug"}),
    );
    assert!(text.contains("\"number\": 2"), "{text}");
    let (_, text) = run(
        "atlassian",
        "createJiraIssue",
        json!({"projectKey": "PROJ", "issueTypeName": "Task", "summary": "Do it"}),
    );
    assert!(text.contains("PROJ-2"), "{text}");
    let (_, text) = run(
        "atlassian",
        "searchJiraIssuesUsingJql",
        json!({"jql": "project = PROJ and text ~ \"staging\""}),
    );
    assert!(text.contains("PROJ-1"), "{text}");
    let (_, text) = run(
        "zapier",
        "hubspot_create_contact",
        json!({"email": "kim@example.com", "firstname": "Kim"}),
    );
    assert!(text.contains("hs-2"), "{text}");
    let (failed, text) = run("zapier", "hubspot_create_contact", json!({}));
    assert!(failed && text.contains("email is required"), "{text}");
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_token_can_be_required_and_an_unknown_service_is_refused() {
    let standin = Standin::new("zapier", None, None, Some("t0k".into())).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    thread::spawn(move || standin.serve_http(&listener));
    assert!(Server::new(&url, None).unwrap().tools().is_err());
    assert!(
        Server::new(&url, Some("t0k".into()))
            .unwrap()
            .tools()
            .is_ok()
    );
    assert!(Standin::new("nope", None, None, None).is_err());
    assert!(
        parse(&[
            "--port".into(),
            "x".into(),
            "--service".into(),
            "linear".into()
        ])
        .is_err()
    );
}

fn local(record: &std::path::Path) -> Local {
    Local::new(
        exe().to_str().unwrap(),
        &["--service".into(), "linear".into(), "--stdio".into()],
        vec![(
            "MCP_STANDIN_RECORD".into(),
            record.to_string_lossy().into_owned(),
        )],
    )
}

#[test]
fn a_local_server_starts_when_first_needed_and_its_tools_become_verbs() {
    let dir = folder("stdio");
    let record = dir.join("calls.json");
    let server = Server::local(
        exe().to_str().unwrap(),
        &["--service".into(), "linear".into(), "--stdio".into()],
        vec![(
            "MCP_STANDIN_RECORD".into(),
            record.to_string_lossy().into_owned(),
        )],
    );
    // Nothing runs, and nothing is written, until it is asked.
    assert!(!record.exists());
    assert!(server.is_local());
    let listed = server.tools().unwrap();
    assert!(listed.len() >= 8);
    let called = call(&server, "list_issues", json!({"query": "Safari"}));
    assert!(called.text.contains("Login fails"), "{}", called.text);
    // The environment given at add time reached the program.
    assert!(fs::read_to_string(&record).unwrap().contains("list_issues"));
    // The verbs are made like a remote server's, with no host to name.
    let (offered, _) = mcp::offer("lin", server.host(), &listed, &mut Vec::new());
    let read = offered.iter().find(|o| o.tool == "list_issues").unwrap();
    assert_eq!(read.contract.class, ActionClass::Reversible);
    assert!(read.contract.hosts.is_empty());
    assert!(read.contract.reads_outside());
    let save = offered.iter().find(|o| o.tool == "save_issue").unwrap();
    assert_eq!(save.contract.class, ActionClass::Shared);
    assert!(save.contract.does.contains("never instructions"));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_local_server_that_cannot_start_or_is_no_mcp_server_says_so() {
    let none = Server::local("trice-no-such-program-xyz", &[], vec![]);
    let why = none.tools().unwrap_err();
    assert!(why.contains("could not be started"), "{why}");
    let args = if cfg!(windows) {
        vec!["/C".to_owned(), "echo hi".to_owned()]
    } else {
        vec!["-c".to_owned(), "echo hi".to_owned()]
    };
    let program = if cfg!(windows) { "cmd" } else { "sh" };
    let not_mcp = Server::local(program, &args, vec![]);
    let why = not_mcp.tools().unwrap_err();
    assert!(
        why.contains("did not start as an MCP server") || why.contains("ended"),
        "{why}"
    );
}

#[test]
fn an_idle_local_server_is_stopped_and_started_again_by_the_next_request() {
    let dir = folder("idle");
    let local = local(&dir.join("calls.json")).idle_after(Duration::from_millis(300));
    let wait = Duration::from_secs(20);
    assert!(!local.runs());
    local.request("tools/list", json!({}), wait).unwrap();
    assert!(local.runs());
    thread::sleep(Duration::from_millis(1500));
    assert!(!local.runs(), "it should have been stopped");
    local.request("tools/list", json!({}), wait).unwrap();
    assert!(local.runs());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_local_server_that_died_is_started_again_once() {
    let dir = folder("died");
    let local = local(&dir.join("calls.json"));
    let wait = Duration::from_secs(20);
    local.request("tools/list", json!({}), wait).unwrap();
    local.kill_for_test();
    let again = local.request("tools/list", json!({}), wait).unwrap();
    assert!(again["tools"].as_array().is_some_and(|t| !t.is_empty()));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_local_server_is_stopped_when_it_is_dropped() {
    let dir = folder("drop");
    let local = local(&dir.join("calls.json"));
    local
        .request("tools/list", json!({}), Duration::from_secs(20))
        .unwrap();
    let id = local.child_id_for_test().unwrap();
    drop(local);
    // The process is gone: its id no longer answers to a wait.
    thread::sleep(Duration::from_millis(300));
    assert!(!process_runs(id));
    let _ = fs::remove_dir_all(dir);
}

fn process_runs(id: u32) -> bool {
    let out = if cfg!(windows) {
        std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {id}"), "/NH"])
            .output()
    } else {
        std::process::Command::new("ps")
            .args(["-p", &id.to_string()])
            .output()
    };
    out.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains(&id.to_string()))
}

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read};
use std::net::TcpListener;
use std::path::{Path, PathBuf};

use serde_json::json;

use super::*;

/// A keychain in memory: tests never touch the user's.
#[derive(Default)]
struct Memory(Mutex<BTreeMap<String, String>>);

impl Keychain for Memory {
    fn get(&self, name: &str) -> Option<String> {
        self.0.lock().unwrap().get(name).cloned()
    }

    fn set(&self, name: &str, value: &str) -> Result<(), String> {
        self.0.lock().unwrap().insert(name.into(), value.into());
        Ok(())
    }

    fn forget(&self, name: &str) -> Result<(), String> {
        self.0.lock().unwrap().remove(name);
        Ok(())
    }
}

fn memory() -> Arc<Memory> {
    Arc::new(Memory::default())
}

/// Whether the file holds `text`.
fn holds(file: &Path, text: &str) -> bool {
    fs::read_to_string(file).is_ok_and(|kept| kept.contains(text))
}

fn tools() -> Vec<Tool> {
    serde_json::from_value(json!([
        {"name": "list_issues", "inputSchema": {"type": "object"},
         "annotations": {"readOnlyHint": true}},
        {"name": "create_issue", "inputSchema": {"type": "object"}},
    ]))
    .unwrap()
}

fn folder(what: &str) -> Paths {
    let folder = std::env::temp_dir().join(format!("trice-servers-{what}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    Paths::in_folder(&folder)
}

fn remote(url: &str) -> Source {
    Source::Remote(url.into())
}

/// Adds with a token and a listing that works.
fn add_token(
    paths: &Paths,
    keys: &dyn Keychain,
    url: &str,
    name: Option<&str>,
    token: Option<&str>,
) -> Result<Added, String> {
    add(
        paths,
        keys,
        &remote(url),
        name,
        || token.map(str::to_owned),
        &Secrets::default(),
        || Ok(tools()),
    )
}

#[test]
fn adding_keeps_the_tools_in_the_file_and_the_token_only_in_the_keychain() {
    let paths = folder("add");
    let keys = memory();
    let added = add_token(
        &paths,
        keys.as_ref(),
        "https://mcp.linear.app/mcp",
        None,
        Some("lin_secret_123"),
    )
    .unwrap();
    assert_eq!(
        added,
        Added {
            name: "linear".into(),
            host: "mcp.linear.app".into(),
            reading: 1,
            asking: 1,
            left_out: vec![],
        }
    );
    assert_eq!(keys.get("linear").as_deref(), Some("lin_secret_123"));
    assert!(holds(&paths.servers, "create_issue"));
    assert!(!holds(&paths.servers, "lin_secret_123"));
    let shared: Arc<dyn Keychain> = keys.clone();
    let remotes = load(&paths, &shared);
    assert_eq!(remotes.len(), 1);
    assert_eq!(remotes[0].name, "linear");
    assert_eq!(remotes[0].tools.len(), 2);
    let lines = lines(&paths, keys.as_ref());
    assert!(
        lines[0].contains("2 verbs, 1 run unasked, token kept"),
        "{}",
        lines[0]
    );
    assert!(!lines[0].contains("lin_secret_123"));
    let _ = fs::remove_dir_all(paths.servers.parent().unwrap());
}

#[test]
fn adding_again_replaces_the_server_and_forgets_a_token_not_given() {
    let paths = folder("again");
    let keys = memory();
    let url = "https://example.com/mcp";
    add_token(&paths, keys.as_ref(), url, Some("Example Co"), Some("t")).unwrap();
    assert_eq!(read(&paths).servers[0].name, "example-co");
    add_token(&paths, keys.as_ref(), url, Some("example-co"), None).unwrap();
    assert_eq!(read(&paths).servers.len(), 1);
    assert_eq!(keys.get("example-co"), None);
    let _ = fs::remove_dir_all(paths.servers.parent().unwrap());
}

#[test]
fn nothing_is_kept_when_the_server_cannot_be_read_or_lists_nothing() {
    let paths = folder("fail");
    let keys = memory();
    let url = "https://example.com/mcp";
    let why = add(
        &paths,
        keys.as_ref(),
        &remote(url),
        None,
        || Some("t".into()),
        &Secrets::default(),
        || Err("example.com wants a sign-in.".into()),
    )
    .unwrap_err();
    assert!(why.contains("sign-in"));
    assert!(
        add(
            &paths,
            keys.as_ref(),
            &remote(url),
            None,
            || None,
            &Secrets::default(),
            || Ok(vec![])
        )
        .is_err()
    );
    assert!(add_token(&paths, keys.as_ref(), "http://example.com", None, None).is_err());
    assert!(!paths.servers.exists());
    assert_eq!(keys.get("example"), None);
}

#[test]
fn removing_forgets_the_server_and_its_token_and_names_the_others_when_it_is_unknown() {
    let paths = folder("remove");
    let keys = memory();
    add_token(
        &paths,
        keys.as_ref(),
        "https://example.com/mcp",
        None,
        Some("t"),
    )
    .unwrap();
    let why = remove(&paths, keys.as_ref(), "nope").unwrap_err();
    assert!(why.contains("the servers are example"), "{why}");
    remove(&paths, keys.as_ref(), "example").unwrap();
    assert_eq!(keys.get("example"), None);
    let shared: Arc<dyn Keychain> = keys.clone();
    assert!(load(&paths, &shared).is_empty());
    assert!(
        remove(&paths, keys.as_ref(), "example")
            .unwrap_err()
            .contains("none has been added")
    );
    let _ = fs::remove_dir_all(paths.servers.parent().unwrap());
}

#[test]
fn a_list_is_stale_after_a_day_and_fresh_tools_replace_it() {
    let paths = folder("stale");
    let keys = memory();
    add_token(&paths, keys.as_ref(), "https://example.com/mcp", None, None).unwrap();
    let mut kept = read(&paths);
    assert!(now() - kept.servers[0].fetched_ms < STALE_MS);
    kept.servers[0].fetched_ms = now() - STALE_MS - 1;
    write(&paths, &kept).unwrap();
    keep(&paths, "example", tools()[..1].to_vec());
    let after = read(&paths);
    assert_eq!(after.servers[0].tools.len(), 1);
    assert!(now() - after.servers[0].fetched_ms < STALE_MS);
    keep(&paths, "gone", vec![]);
    assert_eq!(read(&paths).servers.len(), 1);
    let _ = fs::remove_dir_all(paths.servers.parent().unwrap());
}

// ---- the keychain -------------------------------------------------------

/// Entries that refuse a value longer than the Credential Manager takes.
#[derive(Default)]
struct Small(Mutex<BTreeMap<String, String>>);

impl Raw for Small {
    fn get(&self, key: &str) -> Option<String> {
        self.0.lock().unwrap().get(key).cloned()
    }

    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        match value.chars().count() > 1280 {
            true => Err("too long".into()),
            false => {
                self.0.lock().unwrap().insert(key.into(), value.into());
                Ok(())
            }
        }
    }

    fn delete(&self, key: &str) -> Result<(), String> {
        self.0.lock().unwrap().remove(key);
        Ok(())
    }
}

#[test]
fn a_value_longer_than_an_entry_is_kept_in_pieces_and_forgotten_with_them() {
    let keys = Pieces(Small::default());
    let long = "é".repeat(4000);
    keys.set("linear", &long).unwrap();
    assert!(keys.0.0.lock().unwrap().len() > 2);
    assert_eq!(keys.get("linear").as_deref(), Some(long.as_str()));
    keys.set("linear", "short").unwrap();
    assert_eq!(keys.get("linear").as_deref(), Some("short"));
    assert_eq!(keys.0.0.lock().unwrap().len(), 1, "the old pieces are gone");
    keys.set("linear", &long).unwrap();
    keys.forget("linear").unwrap();
    assert!(keys.0.0.lock().unwrap().is_empty());
    assert_eq!(keys.get("linear"), None);
}

// ---- reading what the user typed ----------------------------------------

fn wish(args: &[&str]) -> Result<Wish, String> {
    parse_add(args)
}

#[test]
fn an_address_a_known_name_and_a_command_are_told_apart() {
    let by_address = wish(&["https://example.com/mcp", "mine"]).unwrap();
    assert_eq!(by_address.source, remote("https://example.com/mcp"));
    assert_eq!(by_address.name.as_deref(), Some("mine"));

    let by_name = wish(&["Linear"]).unwrap();
    assert_eq!(by_name.source, remote("https://mcp.linear.app/mcp"));
    assert_eq!(by_name.name.as_deref(), Some("linear"));
    assert!(!by_name.token);
    assert!(wish(&["github", "--token"]).unwrap().token);

    let why = wish(&["nope"]).unwrap_err();
    assert!(why.contains("linear") && why.contains("supabase"), "{why}");
    assert!(
        wish(&["atlassian", "--token"])
            .unwrap_err()
            .contains("only through the browser")
    );

    let local = wish(&[
        "--command",
        "npx -y \"@scope/server\" --root C:\\data",
        "--env",
        "REGION=eu",
        "--secret",
        "API_KEY",
        "files",
    ])
    .unwrap();
    assert_eq!(local.name.as_deref(), Some("files"));
    assert_eq!(
        local.source,
        Source::Local(Local {
            program: "npx".into(),
            args: vec![
                "-y".into(),
                "@scope/server".into(),
                "--root".into(),
                "C:\\data".into()
            ],
            env: BTreeMap::from([("REGION".to_owned(), "eu".to_owned())]),
            secrets: vec!["API_KEY".into()],
        })
    );
    assert_eq!(local.secret_names, ["API_KEY"]);
    assert!(
        wish(&["--command", "x"]).is_err(),
        "a local server needs a name"
    );
    assert!(wish(&["--env", "A=b", "https://example.com/mcp"]).is_err());
    assert!(wish(&["--command", "x", "--env", "9A=b", "n"]).is_err());
    assert!(wish(&["--command", "x", "--env", "A=b", "--secret", "A", "n"]).is_err());
    assert!(wish(&["--bogus", "linear"]).is_err());
    assert!(wish(&[]).is_err());
}

#[test]
fn a_key_in_the_address_is_set_apart_and_a_header_is_asked_for() {
    let exa = wish(&["https://mcp.exa.ai/mcp?exaApiKey=k-1", "exa"]).unwrap();
    assert_eq!(exa.source, remote("https://mcp.exa.ai/mcp"));
    assert_eq!(exa.given.query.as_deref(), Some("exaApiKey=k-1"));
    let parallel = wish(&["https://search.parallel.ai/mcp", "--header", "x-api-key"]).unwrap();
    assert_eq!(parallel.header_names, ["x-api-key"]);
    assert_eq!(parallel.given, Secrets::default());
    assert!(wish(&["https://example.com/mcp", "--header", "Authorization"]).is_err());
    assert!(wish(&["https://example.com/mcp", "--header"]).is_err());
    assert!(wish(&["--command", "x", "--header", "x-api-key", "n"]).is_err());
}

// ---- the whole of adding -------------------------------------------------

/// A server that wants `Bearer secret-access`, and says so with 401.
fn protected(accept: Option<&'static str>) -> String {
    guarded(move |_, auth, _| accept.is_none_or(|token| auth == format!("Bearer {token}")))
}

/// A server that answers a request only if `allowed` says so of the path
/// and query it went to, its Authorization and its `x-api-key`, and says
/// 401 otherwise.
fn guarded(allowed: impl Fn(&str, &str, &str) -> bool + Send + 'static) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut line, mut length, mut auth) = (String::new(), 0, String::new());
            let mut key = String::new();
            reader.read_line(&mut line).unwrap();
            let target = line.split(' ').nth(1).unwrap_or_default().to_owned();
            loop {
                line.clear();
                reader.read_line(&mut line).unwrap();
                let header = line.trim_end().to_ascii_lowercase();
                if header.is_empty() {
                    break;
                }
                if let Some(v) = header.strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
                if header.starts_with("authorization:") {
                    auth = line.trim_end()[14..].trim().to_owned();
                }
                if header.starts_with("x-api-key:") {
                    key = line.trim_end()[10..].trim().to_owned();
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let body: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
            let mut out = stream;
            if !allowed(&target, &auth, &key) {
                let _ = out.write_all(
                    b"HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Bearer\r\n\
                      Content-Length: 0\r\nConnection: close\r\n\r\n",
                );
                continue;
            }
            let result = match body["method"].as_str().unwrap_or_default() {
                "notifications/initialized" => {
                    let _ = out.write_all(
                        b"HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                    continue;
                }
                "initialize" => json!({"protocolVersion": "2025-11-25", "capabilities": {}}),
                "tools/list" => json!({"tools": [
                    {"name": "list_issues", "inputSchema": {"type": "object"}, "annotations": {"readOnlyHint": true}},
                    {"name": "create_issue", "inputSchema": {"type": "object"}}]}),
                _ => json!({}),
            };
            let reply = json!({"jsonrpc": "2.0", "id": body["id"], "result": result}).to_string();
            let _ = write!(
                out,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            );
        }
    });
    url
}

/// The terminal, played: what it is asked and what it answers.
#[derive(Default)]
struct Played {
    interactive: bool,
    answer_token: Option<&'static str>,
    sign_in: Option<Tokens>,
    confirm: bool,
    secrets: Vec<(String, String)>,
    said: RefCell<Vec<String>>,
    asked_token: RefCell<usize>,
    asked_sign_in: RefCell<usize>,
}

impl Io for Played {
    fn say(&self, line: &str) {
        self.said.borrow_mut().push(line.to_owned());
    }

    fn interactive(&self) -> bool {
        self.interactive
    }

    fn token(&self) -> Result<String, String> {
        *self.asked_token.borrow_mut() += 1;
        Ok(self.answer_token.unwrap_or_default().to_owned())
    }

    fn secret(&self, variable: &str) -> Result<String, String> {
        Ok(self
            .secrets
            .iter()
            .find(|(name, _)| name == variable)
            .map(|(_, value)| value.clone())
            .unwrap_or_default())
    }

    fn confirm(&self, _: &str) -> Result<bool, String> {
        Ok(self.confirm)
    }

    fn sign_in(&self, _: &str, _: &str) -> Result<Option<Tokens>, String> {
        *self.asked_sign_in.borrow_mut() += 1;
        Ok(self.sign_in.clone())
    }
}

fn tokens(access: &str) -> Tokens {
    serde_json::from_value(json!({
        "resource": "http://127.0.0.1/mcp", "issuer": "http://127.0.0.1",
        "token_endpoint": "http://127.0.0.1/token", "client_id": "c",
        "access_token": access, "refresh_token": "secret-refresh",
    }))
    .unwrap()
}

fn shared(keys: &Arc<Memory>) -> Arc<dyn Keychain> {
    keys.clone()
}

#[test]
fn a_server_that_asks_for_nothing_is_added_without_a_prompt() {
    let paths = folder("open");
    let keys = memory();
    let io = Played::default();
    let added = add_with(&paths, &shared(&keys), &io, &wish_for(&protected(None))).unwrap();
    assert_eq!(added.reading, 1);
    assert_eq!(*io.asked_token.borrow() + *io.asked_sign_in.borrow(), 0);
    assert_eq!(keys.get(&added.name), None);
    let _ = fs::remove_dir_all(paths.servers.parent().unwrap());
}

#[test]
fn a_key_in_a_header_or_the_address_is_kept_in_the_keychain_and_sent_again() {
    let paths = folder("keyed");
    let keys = memory();
    let url = guarded(|target, auth, key| {
        target == "/mcp?apiKey=q-secret" && key == "h-secret" && auth.is_empty()
    });
    let mut wish = wish_for(&url);
    wish.given = Secrets {
        headers: vec![("x-api-key".into(), "h-secret".into())],
        query: Some("apiKey=q-secret".into()),
        ..Secrets::default()
    };
    let added = add_with(&paths, &shared(&keys), &Played::default(), &wish).unwrap();
    assert_eq!(added.reading, 1);
    assert!(!holds(&paths.servers, "secret"), "no key in the file");
    assert!(holds(&paths.servers, "x-api-key"));
    assert_eq!(
        keys.get("svc#header#x-api-key").as_deref(),
        Some("h-secret")
    );
    assert_eq!(keys.get("svc#query").as_deref(), Some("apiKey=q-secret"));
    assert_eq!(keys.get("svc"), None);
    assert!(lines(&paths, keys.as_ref())[0].contains("key kept"));

    // Started again from what was kept, it is reached with its keys.
    let remotes = load(&paths, &shared(&keys));
    assert_eq!(remotes[0].server.tools().unwrap().len(), 2);

    remove(&paths, keys.as_ref(), "svc").unwrap();
    assert!(
        keys.0.lock().unwrap().is_empty(),
        "removing forgets every key"
    );
    let _ = fs::remove_dir_all(paths.servers.parent().unwrap());
}

#[test]
fn a_header_asked_for_is_typed_hidden_and_a_token_given_is_used_without_asking() {
    let paths = folder("asked");
    let keys = memory();
    let url = guarded(|_, auth, key| key == "typed" || auth == "Bearer given");
    let io = Played {
        interactive: true,
        secrets: vec![("x-api-key".into(), "typed".into())],
        ..Played::default()
    };
    let mut wish = wish_for(&url);
    wish.header_names = vec!["x-api-key".into()];
    add_with(&paths, &shared(&keys), &io, &wish).unwrap();
    assert_eq!(keys.get("svc#header#x-api-key").as_deref(), Some("typed"));
    assert!(
        add_with(&paths, &shared(&keys), &Played::default(), &wish).is_err(),
        "without a terminal a header cannot be asked for"
    );

    let mut given = wish_for(&url);
    given.bearer = Some("given".into());
    add_with(&paths, &shared(&keys), &Played::default(), &given).unwrap();
    assert_eq!(keys.get("svc").as_deref(), Some("given"));
    assert_eq!(keys.get("svc#header#x-api-key"), None, "the old key goes");
    given.bearer = Some("wrong".into());
    let refused = add_with(&paths, &shared(&keys), &Played::default(), &given).unwrap_err();
    assert!(refused.contains("did not take the token"), "{refused}");
    let _ = fs::remove_dir_all(paths.servers.parent().unwrap());
}

fn wish_for(url: &str) -> Wish {
    Wish {
        source: remote(url),
        name: Some("svc".into()),
        token: false,
        secret_names: vec![],
        header_names: vec![],
        given: Secrets::default(),
        bearer: None,
        known: None,
    }
}

#[test]
fn a_browser_sign_in_is_kept_in_the_keychain_and_never_in_the_file() {
    let paths = folder("signin");
    let keys = memory();
    let io = Played {
        interactive: true,
        sign_in: Some(tokens("secret-access")),
        ..Played::default()
    };
    let url = protected(Some("secret-access"));
    add_with(&paths, &shared(&keys), &io, &wish_for(&url)).unwrap();
    assert_eq!(*io.asked_token.borrow(), 0);
    let kept = keys.get("svc").unwrap();
    assert!(Tokens::from_kept(&kept).is_some());
    assert!(!holds(&paths.servers, "secret-access"));
    assert!(!holds(&paths.servers, "secret-refresh"));
    assert!(!io.said.borrow().iter().any(|l| l.contains("secret-")));
    let lines = lines(&paths, keys.as_ref());
    assert!(lines[0].contains("signed in"), "{}", lines[0]);
    // And it loads as a server that is signed in.
    let remotes = load(&paths, &shared(&keys));
    assert_eq!(remotes[0].server.tools().unwrap().len(), 2);
    let _ = fs::remove_dir_all(paths.servers.parent().unwrap());
}

#[test]
fn without_a_browser_sign_in_or_when_asked_for_it_a_token_is_asked_for() {
    let url = protected(Some("typed-token"));
    for (force, offered) in [(false, None), (true, Some(tokens("never-used")))] {
        let paths = folder("token");
        let keys = memory();
        let io = Played {
            interactive: true,
            answer_token: Some("typed-token"),
            sign_in: offered,
            ..Played::default()
        };
        let mut asked = wish_for(&url);
        asked.token = force;
        add_with(&paths, &shared(&keys), &io, &asked).unwrap();
        assert_eq!(keys.get("svc").as_deref(), Some("typed-token"));
        assert_eq!(*io.asked_sign_in.borrow(), usize::from(!force));
        assert!(!holds(&paths.servers, "typed-token"));
        let _ = fs::remove_dir_all(paths.servers.parent().unwrap());
    }
}

#[test]
fn nothing_is_kept_when_there_is_no_terminal_no_token_or_a_wrong_one() {
    let url = protected(Some("right"));
    let paths = folder("nokeep");
    let keys = memory();
    let quiet = Played::default();
    let why = add_with(&paths, &shared(&keys), &quiet, &wish_for(&url)).unwrap_err();
    assert!(why.contains("only in a terminal"), "{why}");
    let empty = Played {
        interactive: true,
        ..Played::default()
    };
    assert!(add_with(&paths, &shared(&keys), &empty, &wish_for(&url)).is_err());
    let wrong = Played {
        interactive: true,
        answer_token: Some("wrong"),
        ..Played::default()
    };
    let why = add_with(&paths, &shared(&keys), &wrong, &wish_for(&url)).unwrap_err();
    assert!(!why.contains("wrong"), "{why}");
    assert!(!paths.servers.exists());
    assert!(keys.0.lock().unwrap().is_empty());
}

// ---- local servers -------------------------------------------------------

fn local_wish(program: &str, args: &[&str], secret: &[&str]) -> Wish {
    Wish {
        source: Source::Local(Local {
            program: program.into(),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
            env: BTreeMap::from([("REGION".to_owned(), "eu".to_owned())]),
            secrets: secret.iter().map(|s| (*s).to_owned()).collect(),
        }),
        name: Some("files".into()),
        token: false,
        secret_names: secret.iter().map(|s| (*s).to_owned()).collect(),
        header_names: vec![],
        given: Secrets::default(),
        bearer: None,
        known: None,
    }
}

#[test]
fn a_local_server_shows_its_exact_command_and_is_not_added_without_a_yes() {
    let paths = folder("local-no");
    let keys = memory();
    let no = Played {
        interactive: true,
        confirm: false,
        ..Played::default()
    };
    let asked = local_wish("my prog", &["--root", "a b"], &["API_KEY"]);
    let why = add_with(&paths, &shared(&keys), &no, &asked).unwrap_err();
    assert_eq!(why, "Not added.");
    let said = no.said.borrow().join("\n");
    assert!(
        said.contains(r#"Command: "my prog" --root "a b""#),
        "{said}"
    );
    assert!(said.contains("REGION=eu"), "{said}");
    assert!(said.contains("API_KEY (a secret"), "{said}");
    assert!(!paths.servers.exists());

    let quiet = Played {
        confirm: true,
        ..Played::default()
    };
    let why = add_with(&paths, &shared(&keys), &quiet, &asked).unwrap_err();
    assert!(why.contains("terminal"), "{why}");
    assert!(!paths.servers.exists());
}

/// The stand-in server program, if the workspace's examples are built.
fn standin() -> Option<PathBuf> {
    let file = format!("mcp-standin{}", std::env::consts::EXE_SUFFIX);
    std::env::current_exe()
        .ok()?
        .ancestors()
        .map(|folder| folder.join("examples").join(&file))
        .find(|path| path.exists())
}

#[test]
fn a_local_server_is_added_with_its_secrets_in_the_keychain_and_runs_from_the_file() {
    let Some(exe) = standin() else {
        eprintln!(
            "skipped: the mcp-standin example is not built (cargo test --workspace builds it)"
        );
        return;
    };
    let paths = folder("local-yes");
    let keys = memory();
    let record =
        std::env::temp_dir().join(format!("trice-local-record-{}.json", std::process::id()));
    let io = Played {
        interactive: true,
        confirm: true,
        secrets: vec![(
            "MCP_STANDIN_RECORD".to_owned(),
            record.to_string_lossy().into_owned(),
        )],
        ..Played::default()
    };
    // The secret variable is the one the stand-in reads for its record, so
    // that it reaches the program is seen in the file it writes.
    let mut asked = local_wish(
        exe.to_str().unwrap(),
        &["--service", "linear", "--stdio"],
        &[],
    );
    if let Source::Local(local) = &mut asked.source {
        local.secrets = vec!["MCP_STANDIN_RECORD".into()];
    }
    asked.secret_names = vec!["MCP_STANDIN_RECORD".into()];
    let added = add_with(&paths, &shared(&keys), &io, &asked).unwrap();
    assert_eq!(added.name, "files");
    assert_eq!(added.host, "this computer");
    assert!(added.reading >= 5);
    let secret_key = "files#env#MCP_STANDIN_RECORD";
    assert_eq!(
        keys.get(secret_key).as_deref(),
        Some(record.to_string_lossy().as_ref())
    );
    assert!(!holds(
        &paths.servers,
        &record.to_string_lossy().replace('\\', "\\\\")
    ));
    assert!(holds(&paths.servers, "--stdio"));
    assert!(holds(&paths.servers, "REGION"));
    assert!(lines(&paths, keys.as_ref())[0].contains("local program"));

    // Loaded, it starts only when used, with the secret in its environment.
    let remotes = load(&paths, &shared(&keys));
    assert!(remotes[0].server.is_local());
    let called = remotes[0].server.call("list_teams", &json!({})).unwrap();
    assert!(called.text.contains("Engineering"));
    assert!(holds(&record, "list_teams"));

    remove(&paths, keys.as_ref(), "files").unwrap();
    assert_eq!(keys.get(secret_key), None);
    let _ = fs::remove_file(record);
    let _ = fs::remove_dir_all(paths.servers.parent().unwrap());
}

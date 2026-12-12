//! The remote MCP servers the user added (ADR 0023): their addresses and
//! the tools they listed in a file, their access tokens in the system
//! keychain and nowhere else.

use std::fs;
use std::io::IsTerminal;
use std::sync::Arc;
use std::thread;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use trice_core::ActionClass;
use trice_verbs::Remote;
use trice_verbs::mcp::{self, Server, Tool};

use crate::Paths;

/// The keychain service Trice's secrets are stored under.
const KEYCHAIN: &str = "Trice";

/// How long a server's list of tools is trusted before it is read again,
/// in milliseconds: a day.
const STALE_MS: i64 = 24 * 60 * 60 * 1000;

/// Where access tokens are kept. Trice uses the system keychain; tests
/// replace it.
pub trait Keychain: Send + Sync {
    /// The token kept for server `name`, if any.
    fn get(&self, name: &str) -> Option<String>;
    /// Keeps `token` for server `name`.
    fn set(&self, name: &str, token: &str) -> Result<(), String>;
    /// Forgets the token of server `name`.
    fn forget(&self, name: &str) -> Result<(), String>;
}

/// The system keychain: Windows Credential Manager, macOS Keychain.
pub struct System;

impl System {
    fn entry(name: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(KEYCHAIN, &format!("mcp:{name}"))
            .map_err(|e| format!("the system keychain cannot be used: {e}"))
    }
}

impl Keychain for System {
    fn get(&self, name: &str) -> Option<String> {
        Self::entry(name).ok()?.get_password().ok()
    }

    fn set(&self, name: &str, token: &str) -> Result<(), String> {
        Self::entry(name)?
            .set_password(token)
            .map_err(|e| format!("the system keychain refused: {e}"))
    }

    fn forget(&self, name: &str) -> Result<(), String> {
        match Self::entry(name)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(format!("the system keychain refused: {e}")),
        }
    }
}

/// One server as kept in the file: no token.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Entry {
    name: String,
    url: String,
    /// When its tools were listed, in Unix milliseconds.
    fetched_ms: i64,
    tools: Vec<Tool>,
}

#[derive(Default, Serialize, Deserialize)]
struct Kept {
    servers: Vec<Entry>,
}

fn read(paths: &Paths) -> Kept {
    fs::read_to_string(&paths.servers)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn write(paths: &Paths, kept: &Kept) -> Result<(), String> {
    if let Some(folder) = paths.servers.parent() {
        fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(kept).map_err(|e| e.to_string())?;
    fs::write(&paths.servers, text + "\n")
        .map_err(|e| format!("cannot write {}: {e}", paths.servers.display()))
}

fn now() -> i64 {
    Timestamp::now().as_millisecond()
}

/// What adding a server came to.
#[derive(Debug, PartialEq, Eq)]
pub struct Added {
    /// What the user calls it.
    pub name: String,
    /// The host it is reached at.
    pub host: String,
    /// Verbs that find something out and run unasked.
    pub reading: usize,
    /// Verbs that ask first.
    pub asking: usize,
    /// Tools that could not become verbs, with why.
    pub left_out: Vec<String>,
}

/// Adds the server at `url`, or replaces the one of the same name: reads
/// its tools with `list`, keeps them, and keeps `token` in `keys`. The
/// name is `name`, or comes from the host.
pub fn add(
    paths: &Paths,
    keys: &dyn Keychain,
    url: &str,
    name: Option<&str>,
    token: Option<&str>,
    list: impl FnOnce(&Server) -> Result<Vec<Tool>, String>,
) -> Result<Added, String> {
    let host = mcp::host_of(url)?;
    let name = match name {
        Some(name) => {
            mcp::server_name(name).ok_or("A name needs letters or digits; it may hold hyphens.")?
        }
        None => mcp::name_from(&host),
    };
    let token = token.map(str::trim).filter(|token| !token.is_empty());
    let server = Server::new(url, token.map(str::to_owned))?;
    let tools = list(&server)?;
    if tools.is_empty() {
        return Err(format!(
            "{host} lists no tools, so there is nothing to add."
        ));
    }
    let (offered, left_out) = mcp::offer(&name, &host, &tools, &mut Vec::new());
    let reading = offered
        .iter()
        .filter(|o| o.contract.class == ActionClass::Reversible)
        .count();
    match token {
        Some(token) => keys.set(&name, token)?,
        None => keys.forget(&name)?,
    }
    let mut kept = read(paths);
    kept.servers.retain(|entry| entry.name != name);
    kept.servers.push(Entry {
        name: name.clone(),
        url: url.to_owned(),
        fetched_ms: now(),
        tools,
    });
    write(paths, &kept)?;
    Ok(Added {
        name,
        host,
        reading,
        asking: offered.len() - reading,
        left_out,
    })
}

/// Removes the server called `name` and its token.
pub fn remove(paths: &Paths, keys: &dyn Keychain, name: &str) -> Result<(), String> {
    let mut kept = read(paths);
    let before = kept.servers.len();
    kept.servers.retain(|entry| entry.name != name);
    if kept.servers.len() == before {
        let known: Vec<&str> = kept.servers.iter().map(|e| e.name.as_str()).collect();
        return Err(match known.is_empty() {
            true => format!("There is no server called {name}; none has been added."),
            false => format!(
                "There is no server called {name}; the servers are {}.",
                known.join(", ")
            ),
        });
    }
    keys.forget(name)?;
    write(paths, &kept)
}

/// The servers as Trice starts with them: from what was kept, without
/// reaching any, so a server that is slow or down delays nothing.
pub fn load(paths: &Paths, keys: &dyn Keychain) -> Vec<Remote> {
    read(paths)
        .servers
        .into_iter()
        .filter_map(|entry| {
            let server = Server::new(&entry.url, keys.get(&entry.name)).ok()?;
            Some(Remote {
                name: entry.name,
                server: Arc::new(server),
                tools: entry.tools,
            })
        })
        .collect()
}

/// Reads again, in the background, the tools of the servers whose list
/// is stale, for the next start.
pub fn refresh_later(paths: &Paths, keys: Arc<dyn Keychain>) {
    let stale: Vec<Entry> = read(paths)
        .servers
        .into_iter()
        .filter(|entry| now() - entry.fetched_ms > STALE_MS)
        .collect();
    if stale.is_empty() {
        return;
    }
    let paths = paths.clone();
    let _ = thread::Builder::new()
        .name("trice-servers".into())
        .spawn(move || {
            for entry in stale {
                let listed = Server::new(&entry.url, keys.get(&entry.name))
                    .and_then(|server| server.tools())
                    .ok()
                    .filter(|tools| !tools.is_empty());
                if let Some(tools) = listed {
                    keep(&paths, &entry.name, tools);
                }
            }
        });
}

/// Keeps freshly read `tools` for the server `name`, if it is still there.
fn keep(paths: &Paths, name: &str, tools: Vec<Tool>) {
    let mut kept = read(paths);
    if let Some(entry) = kept.servers.iter_mut().find(|entry| entry.name == name) {
        entry.tools = tools;
        entry.fetched_ms = now();
        let _ = write(paths, &kept);
    }
}

/// One line per server, for `trice config`.
pub fn lines(paths: &Paths, keys: &dyn Keychain) -> Vec<String> {
    read(paths)
        .servers
        .iter()
        .map(|entry| {
            let host = mcp::host_of(&entry.url).unwrap_or_default();
            let (offered, _) = mcp::offer(&entry.name, &host, &entry.tools, &mut Vec::new());
            let reading = offered
                .iter()
                .filter(|o| o.contract.class == ActionClass::Reversible)
                .count();
            let token = match keys.get(&entry.name) {
                Some(_) => "token kept",
                None => "no token",
            };
            format!(
                "{:<18} {} ({} verbs, {} run unasked, {token})",
                entry.name,
                entry.url,
                offered.len(),
                reading
            )
        })
        .collect()
}

/// `trice add URL [NAME]`: asks for a token without echo, reads the
/// server's tools and keeps the server.
pub fn add_command(paths: &Paths, url: &str, name: Option<&str>) -> Result<(), String> {
    mcp::host_of(url)?;
    let token = match std::io::stdin().is_terminal() {
        true => {
            rpassword::prompt_password("Access token, if the server wants one (Enter for none): ")
                .map_err(|e| e.to_string())?
        }
        false => String::new(),
    };
    let added = add(paths, &System, url, name, Some(&token), |server| {
        server.tools()
    })?;
    println!("Added {} ({}).", added.name, added.host);
    println!(
        "{} verbs run unasked because the server says they only read; {} ask first.",
        added.reading, added.asking
    );
    for tool in &added.left_out {
        println!("Left out: {tool}.");
    }
    println!(
        "Every verb starts with the server's name, such as {}-...; remove it with trice remove {}.",
        added.name, added.name
    );
    Ok(())
}

/// `trice remove NAME`.
pub fn remove_command(paths: &Paths, name: &str) -> Result<(), String> {
    remove(paths, &System, name)?;
    println!("Removed {name} and its token.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::Path;
    use std::sync::Mutex;

    use serde_json::json;

    use super::*;

    /// A keychain in memory: tests never touch the user's.
    #[derive(Default)]
    struct Memory(Mutex<BTreeMap<String, String>>);

    impl Keychain for Memory {
        fn get(&self, name: &str) -> Option<String> {
            self.0.lock().unwrap().get(name).cloned()
        }

        fn set(&self, name: &str, token: &str) -> Result<(), String> {
            self.0.lock().unwrap().insert(name.into(), token.into());
            Ok(())
        }

        fn forget(&self, name: &str) -> Result<(), String> {
            self.0.lock().unwrap().remove(name);
            Ok(())
        }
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
        let folder =
            std::env::temp_dir().join(format!("trice-servers-{what}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        Paths::in_folder(&folder)
    }

    #[test]
    fn adding_keeps_the_tools_in_the_file_and_the_token_only_in_the_keychain() {
        let paths = folder("add");
        let keys = Memory::default();
        let added = add(
            &paths,
            &keys,
            "https://mcp.linear.app/mcp",
            None,
            Some(" lin_secret_123 "),
            |_| Ok(tools()),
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
        let remotes = load(&paths, &keys);
        assert_eq!(remotes.len(), 1);
        assert_eq!(remotes[0].name, "linear");
        assert_eq!(remotes[0].tools.len(), 2);
        let lines = lines(&paths, &keys);
        assert_eq!(lines.len(), 1);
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
        let keys = Memory::default();
        let url = "https://example.com/mcp";
        add(&paths, &keys, url, Some("Example Co"), Some("t"), |_| {
            Ok(tools())
        })
        .unwrap();
        assert_eq!(read(&paths).servers[0].name, "example-co");
        add(
            &paths,
            &keys,
            url,
            Some("example-co"),
            None,
            |_| Ok(tools()),
        )
        .unwrap();
        assert_eq!(read(&paths).servers.len(), 1);
        assert_eq!(keys.get("example-co"), None);
        let _ = fs::remove_dir_all(paths.servers.parent().unwrap());
    }

    #[test]
    fn nothing_is_kept_when_the_server_cannot_be_read_or_lists_nothing() {
        let paths = folder("fail");
        let keys = Memory::default();
        let url = "https://example.com/mcp";
        let why = add(&paths, &keys, url, None, Some("t"), |_| {
            Err("example.com needs a sign-in that Trice cannot do yet.".into())
        })
        .unwrap_err();
        assert!(why.contains("sign-in"));
        assert!(add(&paths, &keys, url, None, None, |_| Ok(vec![])).is_err());
        assert!(
            add(&paths, &keys, "http://example.com", None, None, |_| Ok(
                tools()
            ))
            .is_err()
        );
        assert!(!paths.servers.exists());
        assert_eq!(keys.get("example"), None);
    }

    #[test]
    fn removing_forgets_the_server_and_its_token_and_names_the_others_when_it_is_unknown() {
        let paths = folder("remove");
        let keys = Memory::default();
        add(
            &paths,
            &keys,
            "https://example.com/mcp",
            None,
            Some("t"),
            |_| Ok(tools()),
        )
        .unwrap();
        let why = remove(&paths, &keys, "nope").unwrap_err();
        assert!(why.contains("the servers are example"), "{why}");
        remove(&paths, &keys, "example").unwrap();
        assert_eq!(keys.get("example"), None);
        assert!(load(&paths, &keys).is_empty());
        assert!(
            remove(&paths, &keys, "example")
                .unwrap_err()
                .contains("none has been added")
        );
        let _ = fs::remove_dir_all(paths.servers.parent().unwrap());
    }

    #[test]
    fn a_list_is_stale_after_a_day_and_fresh_tools_replace_it() {
        let paths = folder("stale");
        let keys = Memory::default();
        add(&paths, &keys, "https://example.com/mcp", None, None, |_| {
            Ok(tools())
        })
        .unwrap();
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
}

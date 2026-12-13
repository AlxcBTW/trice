//! The MCP servers the user added (ADR 0023, ADR 0028): their addresses
//! or commands and the tools they listed in a file; their access tokens,
//! sign-ins and secret environment variables in the system keychain and
//! nowhere else.

use std::collections::BTreeMap;
use std::fs;
use std::io::{IsTerminal, Write};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use trice_core::ActionClass;
use trice_verbs::Remote;
use trice_verbs::mcp::{self, Server, Tool};
use trice_verbs::oauth::{self, Signed, Store, Tokens};

use crate::Paths;
use crate::catalog::{self, Known, Way};

/// The keychain service Trice's secrets are stored under.
const KEYCHAIN: &str = "Trice";

/// How long a server's list of tools is trusted before it is read again,
/// in milliseconds: a day.
const STALE_MS: i64 = 24 * 60 * 60 * 1000;

/// How long the browser sign-in is waited for.
const SIGN_IN: Duration = Duration::from_secs(5 * 60);

/// How long a local server may idle before it is stopped.
const IDLE: Duration = Duration::from_secs(10 * 60);

/// Where secrets are kept. Trice uses the system keychain; tests replace
/// it. Values may be long (a sign-in holds several tokens).
pub trait Keychain: Send + Sync {
    /// What is kept under `name`, if anything.
    fn get(&self, name: &str) -> Option<String>;
    /// Keeps `value` under `name`.
    fn set(&self, name: &str, value: &str) -> Result<(), String>;
    /// Forgets what is kept under `name`.
    fn forget(&self, name: &str) -> Result<(), String>;
}

/// One keychain entry, without any splitting.
trait Raw: Send + Sync {
    fn get(&self, key: &str) -> Option<String>;
    fn set(&self, key: &str, value: &str) -> Result<(), String>;
    fn delete(&self, key: &str) -> Result<(), String>;
}

/// The system keychain: Windows Credential Manager, macOS Keychain.
struct Credentials;

impl Credentials {
    fn entry(key: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(KEYCHAIN, &format!("mcp:{key}"))
            .map_err(|e| format!("the system keychain cannot be used: {e}"))
    }
}

impl Raw for Credentials {
    fn get(&self, key: &str) -> Option<String> {
        Self::entry(key).ok()?.get_password().ok()
    }

    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        Self::entry(key)?
            .set_password(value)
            .map_err(|e| format!("the system keychain refused: {e}"))
    }

    fn delete(&self, key: &str) -> Result<(), String> {
        match Self::entry(key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(format!("the system keychain refused: {e}")),
        }
    }
}

/// What starts the first entry of a value that is split in pieces.
const SPLIT: &str = "\u{1}pieces:";

/// Characters in one entry: the Windows Credential Manager takes 2560
/// bytes, which is 1280 characters, and a sign-in can be longer.
const PIECE: usize = 600;

/// Keeps values of any length in entries of a limited size.
struct Pieces<R: Raw>(R);

impl<R: Raw> Keychain for Pieces<R> {
    fn get(&self, name: &str) -> Option<String> {
        let first = self.0.get(name)?;
        let Some(count) = first.strip_prefix(SPLIT) else {
            return Some(first);
        };
        let count: usize = count.parse().ok()?;
        (0..count)
            .map(|n| self.0.get(&format!("{name}~{n}")))
            .collect()
    }

    fn set(&self, name: &str, value: &str) -> Result<(), String> {
        self.forget(name)?;
        let chars: Vec<char> = value.chars().collect();
        if chars.len() <= PIECE {
            return self.0.set(name, value);
        }
        let pieces: Vec<String> = chars
            .chunks(PIECE)
            .map(|piece| piece.iter().collect())
            .collect();
        for (n, piece) in pieces.iter().enumerate() {
            self.0.set(&format!("{name}~{n}"), piece)?;
        }
        self.0.set(name, &format!("{SPLIT}{}", pieces.len()))
    }

    fn forget(&self, name: &str) -> Result<(), String> {
        if let Some(count) = self
            .0
            .get(name)
            .and_then(|first| first.strip_prefix(SPLIT)?.parse::<usize>().ok())
        {
            for n in 0..count {
                self.0.delete(&format!("{name}~{n}"))?;
            }
        }
        self.0.delete(name)
    }
}

/// The system keychain.
pub struct System;

impl Keychain for System {
    fn get(&self, name: &str) -> Option<String> {
        Pieces(Credentials).get(name)
    }

    fn set(&self, name: &str, value: &str) -> Result<(), String> {
        Pieces(Credentials).set(name, value)
    }

    fn forget(&self, name: &str) -> Result<(), String> {
        Pieces(Credentials).forget(name)
    }
}

/// What starts a local server, as kept in the file. Secret environment
/// variables are named here and held in the keychain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Local {
    /// The program.
    pub program: String,
    /// Its arguments.
    #[serde(default)]
    pub args: Vec<String>,
    /// Environment variables that are no secret.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Names of environment variables whose values are in the keychain.
    #[serde(default)]
    pub secrets: Vec<String>,
}

/// Where a server is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// A remote server at this address.
    Remote(String),
    /// A program on this computer.
    Local(Local),
}

/// One server as kept in the file: no token.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Entry {
    name: String,
    /// Empty for a local server.
    #[serde(default)]
    url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    local: Option<Local>,
    /// Names of the headers a remote server takes a key in; their values
    /// are in the keychain.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    headers: Vec<String>,
    /// Whether its address takes a query, which is in the keychain: some
    /// servers take their key there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    query: bool,
    /// When its tools were listed, in Unix milliseconds.
    fetched_ms: i64,
    tools: Vec<Tool>,
}

/// The secrets of a server besides its token or sign-in, as they are
/// given when it is added. The keychain keeps them; the file names them.
#[derive(Default, Clone, PartialEq, Eq)]
pub struct Secrets {
    /// Environment variables of a local server.
    pub env: Vec<(String, String)>,
    /// Headers a remote server takes a key in, such as `x-api-key`.
    pub headers: Vec<(String, String)>,
    /// What follows `?` in a remote server's address, where it takes its
    /// key in the address.
    pub query: Option<String>,
}

/// Names only: a value printed by mistake would show a key.
impl std::fmt::Debug for Secrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names = |pairs: &[(String, String)]| -> Vec<String> {
            pairs.iter().map(|(name, _)| name.clone()).collect()
        };
        f.debug_struct("Secrets")
            .field("env", &names(&self.env))
            .field("headers", &names(&self.headers))
            .field("query", &self.query.is_some())
            .finish()
    }
}

/// Where the value of the header `header` of server `name` is kept.
fn header_key(name: &str, header: &str) -> String {
    format!("{name}#header#{}", header.to_ascii_lowercase())
}

/// Where the query of server `name` is kept.
fn query_key(name: &str) -> String {
    format!("{name}#query")
}

/// Forgets what the keychain keeps for `entry` besides its token.
fn forget_secrets(keys: &dyn Keychain, entry: &Entry) -> Result<(), String> {
    for variable in entry.local.iter().flat_map(|l| &l.secrets) {
        keys.forget(&env_key(&entry.name, variable))?;
    }
    for header in &entry.headers {
        keys.forget(&header_key(&entry.name, header))?;
    }
    if entry.query {
        keys.forget(&query_key(&entry.name))?;
    }
    Ok(())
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

/// Where the value of a secret environment variable of server `name` is kept.
fn env_key(name: &str, variable: &str) -> String {
    format!("{name}#env#{variable}")
}

/// What adding a server came to.
#[derive(Debug, PartialEq, Eq)]
pub struct Added {
    /// What the user calls it.
    pub name: String,
    /// The host it is reached at, or `this computer`.
    pub host: String,
    /// Verbs that find something out and run unasked.
    pub reading: usize,
    /// Verbs that ask first.
    pub asking: usize,
    /// Tools that could not become verbs, with why.
    pub left_out: Vec<String>,
}

/// Adds the server at `source`, or replaces the one of the same name:
/// reads its tools with `list`, keeps them, and keeps what `kept` gives
/// (an access token or a sign-in) and its other `secrets` in `keys`. The
/// name is `name`, or comes from the host.
pub fn add(
    paths: &Paths,
    keys: &dyn Keychain,
    source: &Source,
    name: Option<&str>,
    kept: impl FnOnce() -> Option<String>,
    secrets: &Secrets,
    list: impl FnOnce() -> Result<Vec<Tool>, String>,
) -> Result<Added, String> {
    let (host, url, local) = match source {
        Source::Remote(url) => (mcp::host_of(url)?, url.clone(), None),
        Source::Local(local) => (String::new(), String::new(), Some(local.clone())),
    };
    let name = match (name, source) {
        (Some(name), _) => {
            mcp::server_name(name).ok_or("A name needs letters or digits; it may hold hyphens.")?
        }
        (None, Source::Remote(_)) => mcp::name_from(&host),
        (None, Source::Local(_)) => return Err("A local server needs a name.".into()),
    };
    let tools = list()?;
    let shown = match &local {
        Some(_) => "this computer".to_owned(),
        None => host.clone(),
    };
    if tools.is_empty() {
        return Err(format!(
            "{shown} lists no tools, so there is nothing to add."
        ));
    }
    let (offered, left_out) = mcp::offer(&name, &host, &tools, &mut Vec::new());
    let reading = offered
        .iter()
        .filter(|o| o.contract.class == ActionClass::Reversible)
        .count();
    let mut file = read(paths);
    // What the server of this name had in the keychain goes, as the new
    // one brings its own.
    if let Some(old) = file.servers.iter().find(|entry| entry.name == name) {
        forget_secrets(keys, old)?;
    }
    match kept() {
        Some(value) => keys.set(&name, &value)?,
        None => keys.forget(&name)?,
    }
    for (variable, value) in &secrets.env {
        keys.set(&env_key(&name, variable), value)?;
    }
    for (header, value) in &secrets.headers {
        keys.set(&header_key(&name, header), value)?;
    }
    if let Some(query) = &secrets.query {
        keys.set(&query_key(&name), query)?;
    }
    file.servers.retain(|entry| entry.name != name);
    file.servers.push(Entry {
        name: name.clone(),
        url,
        local,
        headers: secrets
            .headers
            .iter()
            .map(|(header, _)| header.clone())
            .collect(),
        query: secrets.query.is_some(),
        fetched_ms: now(),
        tools,
    });
    write(paths, &file)?;
    Ok(Added {
        name,
        host: shown,
        reading,
        asking: offered.len() - reading,
        left_out,
    })
}

/// Removes the server called `name`, its token and its secrets.
pub fn remove(paths: &Paths, keys: &dyn Keychain, name: &str) -> Result<(), String> {
    let mut kept = read(paths);
    let Some(entry) = kept
        .servers
        .iter()
        .find(|entry| entry.name == name)
        .cloned()
    else {
        let known: Vec<&str> = kept.servers.iter().map(|e| e.name.as_str()).collect();
        return Err(match known.is_empty() {
            true => format!("There is no server called {name}; none has been added."),
            false => format!(
                "There is no server called {name}; the servers are {}.",
                known.join(", ")
            ),
        });
    };
    forget_secrets(keys, &entry)?;
    keys.forget(name)?;
    kept.servers.retain(|entry| entry.name != name);
    write(paths, &kept)
}

/// Keeps a sign-in in the keychain, where refreshing it writes the new
/// tokens.
struct KeyStore {
    keys: Arc<dyn Keychain>,
    name: String,
}

impl Store for KeyStore {
    fn load(&self) -> Option<String> {
        self.keys.get(&self.name)
    }

    fn save(&self, value: &str) -> Result<(), String> {
        self.keys.set(&self.name, value)
    }
}

/// A sign-in held in memory until the server it was made for is added.
struct Staged(Mutex<String>);

impl Store for Staged {
    fn load(&self) -> Option<String> {
        Some(self.0.lock().unwrap_or_else(|e| e.into_inner()).clone())
    }

    fn save(&self, value: &str) -> Result<(), String> {
        value.clone_into(&mut self.0.lock().unwrap_or_else(|e| e.into_inner()));
        Ok(())
    }
}

/// The server of a kept entry, as it is reached now.
fn server_of(entry: &Entry, keys: &Arc<dyn Keychain>) -> Option<Server> {
    if let Some(local) = &entry.local {
        let mut env: Vec<(String, String)> = local.env.clone().into_iter().collect();
        for variable in &local.secrets {
            if let Some(value) = keys.get(&env_key(&entry.name, variable)) {
                env.push((variable.clone(), value));
            }
        }
        return Some(Server::local(&local.program, &local.args, env).idle_after(IDLE));
    }
    let headers: Vec<(String, String)> = entry
        .headers
        .iter()
        .filter_map(|header| {
            let value = keys.get(&header_key(&entry.name, header))?;
            Some((header.clone(), value))
        })
        .collect();
    let query = match entry.query {
        true => keys.get(&query_key(&entry.name)),
        false => None,
    };
    let kept = keys.get(&entry.name);
    let server = match &kept {
        Some(signed) if Tokens::from_kept(signed).is_some() => {
            let store = Arc::new(KeyStore {
                keys: Arc::clone(keys),
                name: entry.name.clone(),
            });
            let signed = Signed::open(&entry.name, store)?;
            Server::with_auth(&entry.url, Arc::new(signed))
        }
        _ => Server::new(&entry.url, kept),
    };
    server
        .and_then(|server| server.with_secrets(headers, query))
        .ok()
}

/// The servers as Trice starts with them: from what was kept, without
/// reaching any, so a server that is slow or down delays nothing. A local
/// server is not started until a verb of it runs.
pub fn load(paths: &Paths, keys: &Arc<dyn Keychain>) -> Vec<Remote> {
    read(paths)
        .servers
        .into_iter()
        .filter_map(|entry| {
            let server = server_of(&entry, keys)?;
            Some(Remote {
                name: entry.name,
                server: Arc::new(server),
                tools: entry.tools,
            })
        })
        .collect()
}

/// Reads again, in the background, the tools of the remote servers whose
/// list is stale, for the next start. Local servers are not started for it.
pub fn refresh_later(paths: &Paths, keys: Arc<dyn Keychain>) {
    let stale: Vec<Entry> = read(paths)
        .servers
        .into_iter()
        .filter(|entry| entry.local.is_none() && now() - entry.fetched_ms > STALE_MS)
        .collect();
    if stale.is_empty() {
        return;
    }
    let paths = paths.clone();
    let _ = thread::Builder::new()
        .name("trice-servers".into())
        .spawn(move || {
            for entry in stale {
                let listed = server_of(&entry, &keys)
                    .ok_or_else(String::new)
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
            let host = match &entry.local {
                Some(_) => String::new(),
                None => mcp::host_of(&entry.url).unwrap_or_default(),
            };
            let (offered, _) = mcp::offer(&entry.name, &host, &entry.tools, &mut Vec::new());
            let reading = offered
                .iter()
                .filter(|o| o.contract.class == ActionClass::Reversible)
                .count();
            let (place, how) = match &entry.local {
                Some(local) => (
                    format!("runs {}", mcp::command_line(&local.program, &local.args)),
                    match local.secrets.len() {
                        0 => "local program".to_owned(),
                        n => format!("local program, {n} secrets kept"),
                    },
                ),
                None => (
                    entry.url.clone(),
                    match (
                        keys.get(&entry.name),
                        !entry.headers.is_empty() || entry.query,
                    ) {
                        (Some(kept), _) if Tokens::from_kept(&kept).is_some() => "signed in",
                        (Some(_), _) => "token kept",
                        (None, true) => "key kept",
                        (None, false) => "no token",
                    }
                    .to_owned(),
                ),
            };
            format!(
                "{:<18} {place} ({} verbs, {reading} run unasked, {how})",
                entry.name,
                offered.len(),
            )
        })
        .collect()
}

// ---- adding --------------------------------------------------------------

/// What `trice add` was asked to do.
pub struct Wish {
    /// Where the server is.
    pub source: Source,
    /// What the user calls it.
    pub name: Option<String>,
    /// Ask for an access token even if the server offers a browser sign-in.
    pub token: bool,
    /// Secret environment variables of a local server, to ask for.
    pub secret_names: Vec<String>,
    /// Headers a remote server takes a key in, to ask for.
    pub header_names: Vec<String>,
    /// Secrets already given: the query of the address, or what another
    /// app's settings held.
    pub given: Secrets,
    /// An access token already given, from another app's settings.
    pub bearer: Option<String>,
    /// The well-known server it was asked for by name, if so.
    pub known: Option<&'static Known>,
}

/// Without the token: a value printed by mistake would show it.
impl std::fmt::Debug for Wish {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Wish")
            .field("source", &self.source)
            .field("name", &self.name)
            .field("token", &self.token)
            .field("secret_names", &self.secret_names)
            .field("header_names", &self.header_names)
            .field("given", &self.given)
            .field("bearer", &self.bearer.is_some())
            .field("known", &self.known)
            .finish()
    }
}

/// Reads the arguments of `trice add`.
pub fn parse_add(args: &[&str]) -> Result<Wish, String> {
    let mut command: Option<&str> = None;
    let mut env = BTreeMap::new();
    let mut secret_names: Vec<String> = Vec::new();
    let mut header_names: Vec<String> = Vec::new();
    let mut token = false;
    let mut words = Vec::new();
    let mut it = args.iter().copied();
    while let Some(arg) = it.next() {
        match arg {
            "--header" => {
                let header = it.next().ok_or("--header needs a header name.")?;
                mcp::header_ok(header)?;
                header_names.push(header.to_owned());
            }
            "--command" => {
                command = Some(
                    it.next()
                        .ok_or("--command needs the program and its arguments.")?,
                )
            }
            "--env" => {
                let pair = it.next().ok_or("--env needs NAME=VALUE.")?;
                let (key, value) = pair.split_once('=').ok_or("--env needs NAME=VALUE.")?;
                valid_variable(key)?;
                env.insert(key.to_owned(), value.to_owned());
            }
            "--secret" => {
                let key = it.next().ok_or("--secret needs a variable name.")?;
                valid_variable(key)?;
                secret_names.push(key.to_owned());
            }
            "--token" => token = true,
            flag if flag.starts_with("--") => {
                return Err(format!("{flag} is not an option of add."));
            }
            word => words.push(word),
        }
    }
    if let Some(command) = command {
        if token || !header_names.is_empty() {
            return Err("--token and --header are for remote servers.".into());
        }
        let [name] = words.as_slice() else {
            return Err("trice add --command \"PROGRAM ARGS\" NAME needs exactly one name.".into());
        };
        let mut parts = mcp::split_command(command)?.into_iter();
        let program = parts.next().unwrap_or_default();
        if env.keys().any(|key| secret_names.contains(key)) {
            return Err("A variable is either given with --env or asked for with --secret.".into());
        }
        return Ok(Wish {
            source: Source::Local(Local {
                program,
                args: parts.collect(),
                env,
                secrets: secret_names.clone(),
            }),
            name: Some((*name).to_owned()),
            token: false,
            secret_names,
            header_names,
            given: Secrets::default(),
            bearer: None,
            known: None,
        });
    }
    if !env.is_empty() || !secret_names.is_empty() {
        return Err("--env and --secret are for a local server (--command).".into());
    }
    let (target, name) = match words.as_slice() {
        [target] => (*target, None),
        [target, name] => (*target, Some((*name).to_owned())),
        _ => return Err(
            "usage: trice add ADDRESS-OR-NAME [NAME], or trice add --command \"PROGRAM ARGS\" NAME"
                .into(),
        ),
    };
    if target.contains("://") {
        // A key in the address goes to the keychain; the address is kept
        // without it.
        let (address, query) = match target.split_once('?') {
            Some((address, query)) => (address, Some(query.to_owned())),
            None => (target, None),
        };
        return Ok(Wish {
            source: Source::Remote(address.to_owned()),
            name,
            token,
            secret_names,
            header_names,
            given: Secrets {
                query: query.filter(|query| !query.is_empty()),
                ..Secrets::default()
            },
            bearer: None,
            known: None,
        });
    }
    let known = catalog::find(target).ok_or_else(|| catalog::unknown(target))?;
    if token && known.way == Way::Browser {
        return Err(format!(
            "{} signs in only through the browser, so --token does not apply.",
            known.title
        ));
    }
    Ok(Wish {
        source: Source::Remote(known.url.to_owned()),
        name: Some(name.unwrap_or_else(|| known.key.to_owned())),
        token,
        secret_names,
        header_names,
        given: Secrets::default(),
        bearer: None,
        known: Some(known),
    })
}

fn valid_variable(key: &str) -> Result<(), String> {
    match !key.is_empty()
        && !key.starts_with(|c: char| c.is_ascii_digit())
        && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        true => Ok(()),
        false => Err(format!("{key:?} is not an environment variable name.")),
    }
}

/// What adding needs from the terminal.
pub trait Io {
    /// Says a line.
    fn say(&self, line: &str);
    /// Whether the user can answer.
    fn interactive(&self) -> bool;
    /// Asks for an access token, without echo.
    fn token(&self) -> Result<String, String>;
    /// Asks for the value of a secret environment variable, without echo.
    fn secret(&self, variable: &str) -> Result<String, String>;
    /// Asks a yes or no question.
    fn confirm(&self, question: &str) -> Result<bool, String>;
    /// Signs in through the browser: `None` if the server offers no such
    /// sign-in, an error if it was tried and did not work.
    fn sign_in(&self, url: &str, challenge: &str) -> Result<Option<Tokens>, String>;
}

/// Adds what `wish` asks for.
pub fn add_with(
    paths: &Paths,
    keys: &Arc<dyn Keychain>,
    io: &dyn Io,
    wish: &Wish,
) -> Result<Added, String> {
    match &wish.source {
        Source::Remote(url) => add_remote(paths, keys, io, wish, url),
        Source::Local(local) => add_local(paths, keys, io, wish, local),
    }
}

fn add_remote(
    paths: &Paths,
    keys: &Arc<dyn Keychain>,
    io: &dyn Io,
    wish: &Wish,
    url: &str,
) -> Result<Added, String> {
    let host = mcp::host_of(url)?;
    let name = match &wish.name {
        Some(name) => {
            mcp::server_name(name).ok_or("A name needs letters or digits; it may hold hyphens.")?
        }
        None => mcp::name_from(&host),
    };
    let mut given = wish.given.clone();
    if !wish.header_names.is_empty() && !io.interactive() {
        return Err("Trice can ask for the value of a header only in a terminal.".into());
    }
    for header in &wish.header_names {
        let value = io.secret(header)?;
        if value.trim().is_empty() {
            return Err(format!(
                "No value was given for {header}, so nothing was added."
            ));
        }
        given
            .headers
            .push((header.clone(), value.trim().to_owned()));
    }
    let secret = |server: Server| server.with_secrets(given.headers.clone(), given.query.clone());
    let probe = secret(Server::new(url, wish.bearer.clone())?)?;
    let challenge = probe.challenge()?;
    let mut staged: Option<Arc<Staged>> = None;
    let mut typed: Option<String> = wish.bearer.clone();
    let server = match challenge {
        None => probe,
        Some(_) if wish.bearer.is_some() => {
            return Err(format!(
                "{host} did not take the token it was given, so nothing was added."
            ));
        }
        Some(header) => {
            let signed = match wish.token {
                true => None,
                false => io.sign_in(url, &header)?,
            };
            match signed {
                Some(tokens) => {
                    let store = Arc::new(Staged(Mutex::new(tokens.to_kept())));
                    let auth = Signed::open(&name, Arc::clone(&store) as Arc<dyn Store>)
                        .ok_or("The sign-in could not be kept.")?;
                    staged = Some(store);
                    secret(Server::with_auth(url, Arc::new(auth))?)?
                }
                None => {
                    if !io.interactive() {
                        return Err(format!(
                            "{host} wants a sign-in, and Trice can ask for an access token \
                             only in a terminal."
                        ));
                    }
                    io.say(&format!("{host} takes an access token."));
                    let token = io.token()?;
                    let token = token.trim().to_owned();
                    if token.is_empty() {
                        return Err("No token was given, so nothing was added.".into());
                    }
                    typed = Some(token.clone());
                    secret(Server::new(url, Some(token))?)?
                }
            }
        }
    };
    add(
        paths,
        keys.as_ref(),
        &wish.source,
        Some(&name),
        || match &staged {
            Some(store) => store.load(),
            None => typed.clone(),
        },
        &Secrets {
            env: Vec::new(),
            ..given.clone()
        },
        || server.tools(),
    )
}

fn add_local(
    paths: &Paths,
    keys: &Arc<dyn Keychain>,
    io: &dyn Io,
    wish: &Wish,
    local: &Local,
) -> Result<Added, String> {
    if !io.interactive() {
        return Err(
            "Adding a program that Trice will run needs your answer, so run this in a terminal."
                .into(),
        );
    }
    io.say("This is a program that runs on this computer with your rights, whenever Trice needs");
    io.say("the server: it can read and change what you can. Only add one you trust.");
    io.say(&format!(
        "  Command: {}",
        mcp::command_line(&local.program, &local.args)
    ));
    for (key, value) in &local.env {
        io.say(&format!("  Environment: {key}={value}"));
    }
    let given = |variable: &str| wish.given.env.iter().any(|(name, _)| name == variable);
    for variable in &local.secrets {
        io.say(&match given(variable) {
            true => format!("  Environment: {variable} (from your settings, kept in the keychain)"),
            false => {
                format!("  Environment: {variable} (a secret, asked next, kept in the keychain)")
            }
        });
    }
    if !io.confirm("Run this program for Trice?")? {
        return Err("Not added.".into());
    }
    let mut secrets = wish.given.env.clone();
    for variable in wish.secret_names.iter().filter(|variable| !given(variable)) {
        let value = io.secret(variable)?;
        if value.is_empty() {
            return Err(format!(
                "No value was given for {variable}, so nothing was added."
            ));
        }
        secrets.push((variable.clone(), value));
    }
    let mut env: Vec<(String, String)> = local.env.clone().into_iter().collect();
    env.extend(secrets.iter().cloned());
    let server = Server::local(&local.program, &local.args, env);
    add(
        paths,
        keys.as_ref(),
        &wish.source,
        wish.name.as_deref(),
        || None,
        &Secrets {
            env: secrets,
            ..Secrets::default()
        },
        || server.tools(),
    )
}

/// The user's terminal.
struct Terminal;

impl Io for Terminal {
    fn say(&self, line: &str) {
        println!("{line}");
    }

    fn interactive(&self) -> bool {
        std::io::stdin().is_terminal()
    }

    fn token(&self) -> Result<String, String> {
        rpassword::prompt_password("Access token (typing is hidden): ").map_err(|e| e.to_string())
    }

    fn secret(&self, variable: &str) -> Result<String, String> {
        rpassword::prompt_password(format!("{variable} (typing is hidden): "))
            .map_err(|e| e.to_string())
    }

    fn confirm(&self, question: &str) -> Result<bool, String> {
        print!("{question} [y/N] ");
        let _ = std::io::stdout().flush();
        let mut answer = String::new();
        std::io::stdin()
            .read_line(&mut answer)
            .map_err(|e| e.to_string())?;
        Ok(matches!(
            answer.trim().to_ascii_lowercase().as_str(),
            "y" | "yes"
        ))
    }

    fn sign_in(&self, url: &str, challenge: &str) -> Result<Option<Tokens>, String> {
        let host = mcp::host_of(url)?;
        if let Err(why) = oauth::discover(url, challenge) {
            println!("{host} does not offer a browser sign-in Trice can use ({why}).");
            return Ok(None);
        }
        println!("Opening your browser to sign in to {host}. Trice waits up to 5 minutes.");
        let open = |address: &str| {
            println!("If the browser does not open, go to:\n{address}");
            trice_desktop::open_link(address)
        };
        let settings = oauth::Settings {
            client_name: "Trice",
            metadata_url: None,
            open: &open,
            wait: SIGN_IN,
        };
        oauth::sign_in(url, challenge, &settings).map(Some)
    }
}

/// `trice add`: adds a remote server by address or by the name of a
/// well-known one, or a program on this computer, or the servers another
/// app has (`--from`).
pub fn add_command(paths: &Paths, args: &[&str]) -> Result<(), String> {
    if let ["--from", from, names @ ..] = args {
        return import_command(paths, from, names);
    }
    let wish = parse_add(args)?;
    if let Some(known) = wish.known {
        println!("{}: {}", known.title, known.note);
    }
    let keys: Arc<dyn Keychain> = Arc::new(System);
    let added = add_with(paths, &keys, &Terminal, &wish)?;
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

/// `trice add --from claude|cursor|FILE [NAME ...]`: adds the servers
/// another app's settings hold, or only those named.
fn import_command(paths: &Paths, from: &str, names: &[&str]) -> Result<(), String> {
    let files = import::files(from);
    let settings = import::read(&files, &|variable| std::env::var(variable).ok())?;
    let wanted: Vec<String> = names
        .iter()
        .map(|name| mcp::server_name(name).unwrap_or_default())
        .collect();
    let chosen = |name: &str| wanted.is_empty() || wanted.iter().any(|w| w == name);
    for name in &wanted {
        let there = settings.found.iter().any(|found| &found.name == name)
            || settings.left_out.iter().any(|(left, _)| left == name);
        if !there {
            let all: Vec<&str> = settings
                .found
                .iter()
                .map(|found| found.name.as_str())
                .chain(settings.left_out.iter().map(|(name, _)| name.as_str()))
                .collect();
            return Err(format!(
                "There is no server called {name} there; there are {}.",
                all.join(", ")
            ));
        }
    }
    let keys: Arc<dyn Keychain> = Arc::new(System);
    let mut added = 0;
    for found in settings.found.iter().filter(|found| chosen(&found.name)) {
        match add_with(paths, &keys, &Terminal, &found.wish) {
            Ok(done) => {
                added += 1;
                println!(
                    "Added {} ({}): {} verbs run unasked because the server says they only \
                     read; {} ask first.",
                    done.name, done.host, done.reading, done.asking
                );
                for tool in &done.left_out {
                    println!("  Left out: {tool}.");
                }
            }
            Err(why) => println!("Not added {}: {why}", found.name),
        }
    }
    for (name, why) in settings.left_out.iter().filter(|(name, _)| chosen(name)) {
        println!("Not added {name}: it {why}");
    }
    match added {
        0 => Err("Nothing was added.".into()),
        _ => {
            println!(
                "Every verb starts with its server's name; remove one with trice remove NAME."
            );
            Ok(())
        }
    }
}

/// `trice remove NAME`.
pub fn remove_command(paths: &Paths, name: &str) -> Result<(), String> {
    remove(paths, &System, name)?;
    println!("Removed {name} and what was kept for it.");
    Ok(())
}

mod import;

#[cfg(test)]
mod tests;

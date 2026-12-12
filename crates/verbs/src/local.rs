//! A local MCP server (ADR 0028): a program Trice starts when a verb of
//! it is first needed and speaks JSON-RPC to over its standard input and
//! output, one message per line, as the stdio transport says. It is
//! stopped when Trice drops it or after a while without a request, and
//! started again once if it died under a request.

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, Weak};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::cut;
use crate::mcp::{initialize_params, speaks};

/// How long a program may take to answer `initialize`.
const STARTING: Duration = Duration::from_secs(30);

/// How long it may idle before it is stopped.
const IDLE: Duration = Duration::from_secs(10 * 60);

/// The longest message line read from a program.
const LINE: u64 = 4 << 20;

/// How long a program gets to end by itself once its input is closed.
const LEAVING: Duration = Duration::from_secs(2);

/// The most characters of what a program says about itself that reach an error.
const COMPLAINT: usize = 300;

/// A program on this computer that speaks MCP over stdio.
pub(crate) struct Local {
    shared: Arc<Shared>,
    idle: Duration,
}

struct Shared {
    program: String,
    args: Vec<String>,
    env: Vec<(String, String)>,
    next: AtomicU64,
    generation: AtomicU64,
    running: Mutex<Option<Running>>,
}

struct Running {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<String>,
    last_used: Instant,
    generation: u64,
}

/// Why one request to the running program came to nothing.
enum Trouble {
    /// The program is gone: its output ended or its input broke.
    Died,
    /// It did not answer in time.
    Slow,
    /// It answered with an error, in these words.
    Error(String),
}

impl Local {
    pub(crate) fn new(program: &str, args: &[String], env: Vec<(String, String)>) -> Self {
        Self {
            shared: Arc::new(Shared {
                program: program.to_owned(),
                args: args.to_vec(),
                env,
                next: AtomicU64::new(1),
                generation: AtomicU64::new(0),
                running: Mutex::new(None),
            }),
            idle: IDLE,
        }
    }

    pub(crate) fn idle_after(mut self, idle: Duration) -> Self {
        self.idle = idle;
        self
    }

    /// The command as the user reads it.
    pub(crate) fn command_line(&self) -> String {
        command_line(&self.shared.program, &self.shared.args)
    }

    /// Whether the program runs now.
    #[cfg(test)]
    pub(crate) fn runs(&self) -> bool {
        self.shared
            .running
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    }

    /// Ends the running program as a crash does.
    #[cfg(test)]
    pub(crate) fn kill_for_test(&self) {
        if let Some(running) = self
            .shared
            .running
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_mut()
        {
            let _ = running.child.kill();
            let _ = running.child.wait();
        }
    }

    /// The process id of the running program.
    #[cfg(test)]
    pub(crate) fn child_id_for_test(&self) -> Option<u32> {
        self.shared
            .running
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|running| running.child.id())
    }

    /// One request, starting the program if it does not run, and once
    /// more after starting it again if it died under the request.
    pub(crate) fn request(
        &self,
        method: &str,
        params: Value,
        wait: Duration,
    ) -> Result<Value, String> {
        let said = self.command_line();
        for attempt in 0..2 {
            let mut slot = self
                .shared
                .running
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if slot.is_none() {
                *slot = Some(self.shared.start(self.idle, &self.shared)?);
            }
            let Some(running) = slot.as_mut() else {
                continue;
            };
            match running.exchange(&self.shared.next, method, params.clone(), wait) {
                Ok(result) => {
                    running.last_used = Instant::now();
                    return Ok(result);
                }
                Err(Trouble::Error(words)) => {
                    running.last_used = Instant::now();
                    return Err(format!("{said} refused {method}: {words}"));
                }
                Err(Trouble::Slow) => {
                    if let Some(running) = slot.take() {
                        running.stop();
                    }
                    return Err(format!("{said} did not answer in time and was stopped."));
                }
                Err(Trouble::Died) => {
                    if let Some(running) = slot.take() {
                        running.stop();
                    }
                    if attempt == 1 {
                        return Err(format!("{said} stopped again right after it was started."));
                    }
                }
            }
        }
        Err(format!("{said} could not be reached."))
    }
}

impl Shared {
    /// Starts the program and does the handshake.
    fn start(&self, idle: Duration, me: &Arc<Shared>) -> Result<Running, String> {
        let said = command_line(&self.program, &self.args);
        let mut command = Command::new(resolve(&self.program));
        command
            .args(&self.args)
            .envs(self.env.iter().map(|(key, value)| (key, value)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // No console window for a program that has no use for one.
            command.creation_flags(0x0800_0000);
        }
        let mut child = command
            .spawn()
            .map_err(|e| format!("{said} could not be started: {e}"))?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            return Err(format!("{said} could not be started."));
        };
        let (send, lines) = mpsc::channel();
        let reading = thread::Builder::new()
            .name("trice-local-server".into())
            .spawn(move || {
                let mut reader = BufReader::new(stdout);
                loop {
                    let mut line = String::new();
                    match reader.by_ref().take(LINE).read_line(&mut line) {
                        Ok(0) | Err(_) => return,
                        Ok(_) => {
                            if send.send(line).is_err() {
                                return;
                            }
                        }
                    }
                }
            });
        let generation = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        let mut running = Running {
            child,
            stdin,
            lines,
            last_used: Instant::now(),
            generation,
        };
        if reading.is_err() {
            running.stop();
            return Err(format!("{said} could not be started."));
        }
        let hello = running.exchange(&self.next, "initialize", initialize_params(), STARTING);
        let version = hello
            .as_ref()
            .ok()
            .and_then(|result| result.get("protocolVersion").and_then(Value::as_str))
            .unwrap_or_default()
            .to_owned();
        match hello {
            Ok(_) if speaks(&version) => {}
            Ok(_) => {
                running.stop();
                return Err(format!(
                    "{said} speaks protocol {version:?}, which Trice does not."
                ));
            }
            Err(trouble) => {
                running.stop();
                return Err(format!(
                    "{said} did not start as an MCP server: {}",
                    match trouble {
                        Trouble::Died => "it ended".to_owned(),
                        Trouble::Slow => "it did not answer in time".to_owned(),
                        Trouble::Error(words) => words,
                    }
                ));
            }
        }
        let told = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        if running.write(&told).is_err() {
            running.stop();
            return Err(format!("{said} ended during the handshake."));
        }
        watch(Arc::downgrade(me), generation, idle);
        Ok(running)
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        if let Some(running) = self
            .running
            .get_mut()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            running.stop();
        }
    }
}

/// Stops the program of `generation` once it has idled for `idle`.
fn watch(shared: Weak<Shared>, generation: u64, idle: Duration) {
    let tick = (idle / 4).clamp(Duration::from_millis(20), Duration::from_secs(1));
    let _ = thread::Builder::new()
        .name("trice-local-idle".into())
        .spawn(move || {
            loop {
                thread::sleep(tick);
                let Some(shared) = shared.upgrade() else {
                    return;
                };
                let mut slot = shared.running.lock().unwrap_or_else(|e| e.into_inner());
                match slot.as_ref() {
                    Some(running) if running.generation == generation => {
                        if running.last_used.elapsed() >= idle
                            && let Some(running) = slot.take()
                        {
                            running.stop();
                            return;
                        }
                    }
                    _ => return,
                }
            }
        });
}

impl Running {
    fn write(&mut self, message: &Value) -> std::io::Result<()> {
        let mut line = message.to_string();
        line.push('\n');
        self.stdin.write_all(line.as_bytes())?;
        self.stdin.flush()
    }

    /// One request and its answer; what the program asks of Trice in
    /// between is answered as a client without those abilities does.
    fn exchange(
        &mut self,
        next: &AtomicU64,
        method: &str,
        params: Value,
        wait: Duration,
    ) -> Result<Value, Trouble> {
        let id = next.fetch_add(1, Ordering::Relaxed);
        let request = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        self.write(&request).map_err(|_| Trouble::Died)?;
        let deadline = Instant::now() + wait;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let line = match self.lines.recv_timeout(left) {
                Ok(line) => line,
                Err(RecvTimeoutError::Timeout) => return Err(Trouble::Slow),
                Err(RecvTimeoutError::Disconnected) => return Err(Trouble::Died),
            };
            let Ok(message) = serde_json::from_str::<Value>(line.trim()) else {
                continue;
            };
            let asked = message.get("method").and_then(Value::as_str);
            if let Some(asked) = asked {
                // A request of the program's own has an id; a notification has none.
                if let Some(theirs) = message.get("id") {
                    let reply = match asked {
                        "ping" => json!({"jsonrpc": "2.0", "id": theirs, "result": {}}),
                        _ => json!({"jsonrpc": "2.0", "id": theirs,
                            "error": {"code": -32601, "message": "Trice does not support this."}}),
                    };
                    self.write(&reply).map_err(|_| Trouble::Died)?;
                }
                continue;
            }
            if message.get("id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            if let Some(error) = message.get("error") {
                let said = error.get("message").and_then(Value::as_str).unwrap_or("");
                let code = error.get("code").and_then(Value::as_i64).unwrap_or(0);
                return Err(Trouble::Error(format!("({code}) {}", cut(said, COMPLAINT))));
            }
            return Ok(message.get("result").cloned().unwrap_or(Value::Null));
        }
    }

    /// Closes its input, as the transport asks, and ends it if it does
    /// not leave by itself.
    fn stop(self) {
        let Self {
            mut child, stdin, ..
        } = self;
        drop(stdin);
        let until = Instant::now() + LEAVING;
        while Instant::now() < until {
            if matches!(child.try_wait(), Ok(Some(_))) {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// The command as one line, as the user reads it: an argument with a
/// space or a quote is in quotes.
pub fn command_line(program: &str, args: &[String]) -> String {
    let mut line = String::new();
    for (n, part) in std::iter::once(program)
        .chain(args.iter().map(String::as_str))
        .enumerate()
    {
        if n > 0 {
            line.push(' ');
        }
        match part.is_empty() || part.contains([' ', '\t', '"']) {
            true => {
                line.push('"');
                line.push_str(&part.replace('"', "\\\""));
                line.push('"');
            }
            false => line.push_str(part),
        }
    }
    line
}

/// The program as a command can name it: on Windows a bare name such as
/// `npx` is a `.cmd` file the system would not find on its own.
fn resolve(program: &str) -> String {
    #[cfg(windows)]
    {
        let bare = !program.contains(['/', '\\']) && !program.contains('.');
        if bare && let Some(path) = std::env::var_os("PATH") {
            for folder in std::env::split_paths(&path) {
                for extension in ["exe", "cmd", "bat"] {
                    let candidate = folder.join(format!("{program}.{extension}"));
                    if candidate.is_file() {
                        return candidate.to_string_lossy().into_owned();
                    }
                }
            }
        }
    }
    program.to_owned()
}

/// Splits what the user typed after `--command` into a program and its
/// arguments. Double and single quotes group words; a backslash escapes
/// a quote inside double quotes only, so Windows paths stay as typed.
pub fn split_command(text: &str) -> Result<Vec<String>, String> {
    let mut parts = Vec::new();
    let mut part = String::new();
    let mut started = false;
    let mut quote: Option<char> = None;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') if chars.peek() == Some(&'"') => {
                part.push('"');
                chars.next();
            }
            (Some(_), c) => part.push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                started = true;
            }
            (None, c) if c.is_whitespace() => {
                if started {
                    parts.push(std::mem::take(&mut part));
                    started = false;
                }
            }
            (None, c) => {
                part.push(c);
                started = true;
            }
        }
    }
    if quote.is_some() {
        return Err("The command has a quote that is never closed.".into());
    }
    if started {
        parts.push(part);
    }
    if parts.is_empty() {
        return Err("The command is empty.".into());
    }
    Ok(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_splits_into_words_and_quotes_group() {
        assert_eq!(
            split_command(r#"npx -y "@scope/some server" --flag='a b'"#).unwrap(),
            ["npx", "-y", "@scope/some server", "--flag=a b"]
        );
        assert_eq!(
            split_command(r"C:\tools\server.exe --dir C:\a").unwrap(),
            [r"C:\tools\server.exe", "--dir", r"C:\a"]
        );
        assert_eq!(split_command(r#"x "" y"#).unwrap(), ["x", "", "y"]);
        assert!(split_command("x \"open").is_err());
        assert!(split_command("   ").is_err());
    }

    #[test]
    fn the_command_line_quotes_what_needs_it() {
        let line = command_line("node", &["a b".into(), "c".into(), String::new()]);
        assert_eq!(line, r#"node "a b" c """#);
    }
}

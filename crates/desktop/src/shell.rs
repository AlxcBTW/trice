//! The computer's own shell: Windows PowerShell on Windows, zsh on macOS.
//! A command runs in the user's home folder with nothing to read from, and
//! is stopped when it takes too long (ADR 0020).

use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// The shell commands run in, as the user knows it.
#[cfg(windows)]
pub const SHELL: &str = "PowerShell";
/// The shell commands run in, as the user knows it.
#[cfg(target_os = "macos")]
pub const SHELL: &str = "zsh";
/// The shell commands run in, as the user knows it.
#[cfg(not(any(windows, target_os = "macos")))]
pub const SHELL: &str = "sh";

/// The most of each stream that is kept, in bytes; the rest is read and
/// dropped, so the command never waits on a full pipe.
const KEPT: usize = 1 << 20;

/// How long what a finished command printed may take to arrive: a program
/// it started may hold its output open long after.
const GRACE: Duration = Duration::from_millis(500);

/// What a command printed, and how it ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Printed {
    /// Its exit code; none when it was stopped for taking too long.
    pub code: Option<i32>,
    /// What it printed.
    pub out: String,
    /// What it printed as errors.
    pub err: String,
}

/// Runs `command` in [`SHELL`] and stops it once it has taken `limit`.
pub fn run_command(command: &str, limit: Duration) -> Result<Printed, String> {
    let (mut shell, _script) =
        shell(command).map_err(|e| format!("{SHELL} could not be given the command: {e}"))?;
    if let Some(home) = std::env::home_dir() {
        shell.current_dir(home);
    }
    let mut child = shell
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{SHELL} did not start: {e}"))?;
    let out = drain(child.stdout.take());
    let err = drain(child.stderr.take());
    let deadline = Instant::now() + limit;
    let code = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.code(),
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            Ok(None) => thread::sleep(Duration::from_millis(20)),
            Err(e) => return Err(format!("{SHELL} could not be waited for: {e}")),
        }
    };
    let until = Instant::now() + GRACE;
    while !(out.done() && err.done()) && Instant::now() < until {
        thread::sleep(Duration::from_millis(10));
    }
    Ok(Printed {
        code,
        out: out.text(),
        err: err.text(),
    })
}

/// A stream being read to its end on a thread of its own.
struct Drained {
    bytes: Arc<Mutex<Vec<u8>>>,
    reader: Option<thread::JoinHandle<()>>,
}

impl Drained {
    fn done(&self) -> bool {
        self.reader
            .as_ref()
            .is_none_or(thread::JoinHandle::is_finished)
    }

    fn text(&self) -> String {
        let bytes = self.bytes.lock().unwrap_or_else(|e| e.into_inner());
        String::from_utf8_lossy(&bytes).trim_end().to_owned()
    }
}

fn drain(pipe: Option<impl Read + Send + 'static>) -> Drained {
    let bytes = Arc::new(Mutex::new(Vec::new()));
    let reader = pipe.map(|mut pipe| {
        let bytes = Arc::clone(&bytes);
        thread::spawn(move || {
            let mut chunk = [0; 8192];
            while let Ok(read) = pipe.read(&mut chunk) {
                if read == 0 {
                    break;
                }
                let mut kept = bytes.lock().unwrap_or_else(|e| e.into_inner());
                let room = KEPT.saturating_sub(kept.len());
                kept.extend_from_slice(&chunk[..read.min(room)]);
            }
        })
    });
    Drained { bytes, reader }
}

/// A script file of Trice's own, removed once the command ran.
struct Script(PathBuf);

impl Drop for Script {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// PowerShell, running the command from a script file, so no quote in it
/// is read twice and errors come back as text; printing UTF-8, without a
/// window and without progress bars.
#[cfg(windows)]
fn shell(command: &str) -> std::io::Result<(Command, Option<Script>)> {
    use std::os::windows::process::CommandExt;
    use std::sync::atomic::{AtomicUsize, Ordering};
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    static SCRIPTS: AtomicUsize = AtomicUsize::new(0);
    let script = Script(std::env::temp_dir().join(format!(
        "trice-command-{}-{}.ps1",
        std::process::id(),
        SCRIPTS.fetch_add(1, Ordering::Relaxed)
    )));
    // Windows PowerShell reads a script without a byte order mark in the
    // old code page.
    let text = format!(
        "\u{FEFF}$ProgressPreference = 'SilentlyContinue'; \
         [Console]::OutputEncoding = [System.Text.Encoding]::UTF8\r\n{command}"
    );
    std::fs::write(&script.0, text)?;
    let mut shell = Command::new("powershell.exe");
    shell
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(&script.0)
        .creation_flags(CREATE_NO_WINDOW);
    Ok((shell, Some(script)))
}

/// zsh as a login shell, so the user's PATH holds what they installed.
#[cfg(target_os = "macos")]
fn shell(command: &str) -> std::io::Result<(Command, Option<Script>)> {
    let mut shell = Command::new("/bin/zsh");
    shell.arg("-lc").arg(command);
    Ok((shell, None))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn shell(command: &str) -> std::io::Result<(Command, Option<Script>)> {
    let mut shell = Command::new("/bin/sh");
    shell.arg("-c").arg(command);
    Ok((shell, None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn a_command_prints_in_utf8_and_ends_with_its_code() {
        let printed = run_command(
            "Write-Output 'Grüße, \"quoted\"'; Write-Error 'nope'; exit 3",
            Duration::from_secs(30),
        )
        .unwrap();
        assert_eq!(printed.code, Some(3));
        assert_eq!(printed.out, "Grüße, \"quoted\"");
        assert!(printed.err.contains("nope"), "{}", printed.err);
        assert!(!printed.err.contains("CLIXML"), "{}", printed.err);
        assert!(!printed.err.contains("OutputEncoding"), "{}", printed.err);
    }

    #[cfg(not(windows))]
    #[test]
    fn a_command_prints_and_ends_with_its_code() {
        let printed = run_command(
            "echo 'Grüße'; echo nope >&2; exit 3",
            Duration::from_secs(30),
        )
        .unwrap();
        assert_eq!(printed.code, Some(3));
        assert_eq!(printed.out, "Grüße");
        assert_eq!(printed.err, "nope");
    }

    #[test]
    fn a_command_that_takes_too_long_is_stopped() {
        let wait = match cfg!(windows) {
            true => "Start-Sleep -Seconds 20",
            false => "sleep 20",
        };
        let started = Instant::now();
        let printed = run_command(wait, Duration::from_secs(1)).unwrap();
        assert_eq!(printed.code, None);
        assert!(started.elapsed() < Duration::from_secs(10));
    }
}

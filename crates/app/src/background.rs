//! Trice in the background: one running instance per user, started at
//! login and controlled from the command line.
//!
//! The running instance writes its process id to a file, with the build
//! it runs. That answers whether Trice runs, keeps a second instance from
//! starting, lets `trice stop` end it, and lets `trice start` replace an
//! instance still running an older build. Starting at login uses what each system offers a
//! user without administrator rights: a LaunchAgent on macOS, the `Run`
//! registry key on Windows.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::Paths;

/// How long a starting instance gets to claim its place or fail.
const START_TIMEOUT: Duration = Duration::from_secs(5);

/// The command that runs the gesture loop in the background.
pub const RUN: &str = "run";

/// Whether Trice runs, and as which process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Running(u32),
    Stopped,
}

pub fn state(paths: &Paths) -> State {
    match read_pid(&paths.pid) {
        Some(pid) if is_trice(pid) => State::Running(pid),
        _ => State::Stopped,
    }
}

/// Whether the running instance runs another build than this program,
/// such as one built before Trice was updated.
pub fn runs_another_build(paths: &Paths) -> bool {
    matches!(state(paths), State::Running(pid) if pid != std::process::id())
        && read_build(&paths.pid) != build()
}

/// Makes this process the running instance. Fails while another runs.
pub fn claim(paths: &Paths) -> Result<(), String> {
    if let State::Running(pid) = state(paths)
        && pid != std::process::id()
    {
        return Err(format!(
            "Trice is already running (process {pid}); stop it with trice stop"
        ));
    }
    let _ = fs::remove_file(&paths.failure);
    let mut claimed = std::process::id().to_string();
    if let Some(build) = build() {
        claimed.push('\n');
        claimed.push_str(&build);
    }
    write_file(&paths.pid, &claimed)
}

/// Remembers why the running instance stopped, for `trice start`.
pub fn record_failure(paths: &Paths, why: &str) {
    let _ = write_file(&paths.failure, why);
}

/// Starts Trice in the background unless this build already runs, and
/// waits until it has claimed its place. An instance of another build is
/// stopped first. Returns the process id.
pub fn start(paths: &Paths) -> Result<u32, String> {
    if runs_another_build(paths) {
        stop(paths)?;
    }
    if let State::Running(pid) = state(paths) {
        return Ok(pid);
    }
    let _ = fs::remove_file(&paths.failure);
    let mut child = platform::launch(&current_exe()?, paths)?;
    let deadline = Instant::now() + START_TIMEOUT;
    while Instant::now() < deadline {
        thread::sleep(Duration::from_millis(100));
        if let State::Running(pid) = state(paths) {
            return Ok(pid);
        }
        let exited = child.as_mut().and_then(|c| c.try_wait().ok().flatten());
        if exited.is_some() || paths.failure.exists() {
            break;
        }
    }
    Err(fs::read_to_string(&paths.failure)
        .map(|why| why.trim().to_owned())
        .unwrap_or_else(|_| "Trice did not start in time".into()))
}

/// Stops the running instance. Returns whether one was running.
pub fn stop(paths: &Paths) -> Result<bool, String> {
    let State::Running(pid) = state(paths) else {
        return Ok(false);
    };
    platform::end(pid)?;
    let _ = fs::remove_file(&paths.pid);
    Ok(true)
}

/// Makes Trice start when the user logs in.
pub fn enable_at_login() -> Result<(), String> {
    platform::enable(&current_exe()?)
}

pub fn disable_at_login() -> Result<(), String> {
    platform::disable()
}

pub fn starts_at_login() -> bool {
    platform::enabled()
}

/// Where starting at login is recorded, for the user.
pub fn login_entry() -> String {
    platform::entry()
}

fn current_exe() -> Result<PathBuf, String> {
    std::env::current_exe().map_err(|e| format!("cannot find Trice's own program: {e}"))
}

fn read_pid(file: &Path) -> Option<u32> {
    fs::read_to_string(file)
        .ok()?
        .lines()
        .next()?
        .trim()
        .parse()
        .ok()
}

/// The build the running instance claimed with; none from builds that
/// did not say.
fn read_build(file: &Path) -> Option<String> {
    let text = fs::read_to_string(file).ok()?;
    Some(text.lines().nth(1)?.trim().to_owned()).filter(|build| !build.is_empty())
}

/// This program's build, told apart by when its file was written and how
/// long it is.
fn build() -> Option<String> {
    let file = fs::metadata(std::env::current_exe().ok()?).ok()?;
    let written = file
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    Some(format!("{}-{}", written.as_secs(), file.len()))
}

fn write_file(path: &Path, text: &str) -> Result<(), String> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    }
    fs::write(path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// Whether process `pid` exists and runs a program named Trice.
fn is_trice(pid: u32) -> bool {
    platform::program_name(pid)
        .is_some_and(|name| matches!(name.to_lowercase().as_str(), "trice" | "trice.exe"))
}

/// Runs a system tool and returns what it printed, or why it failed.
fn tool(program: &str, args: &[&str]) -> Result<String, String> {
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("{program} could not run: {e}"))?;
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    if output.status.success() {
        Ok(text)
    } else {
        let error = String::from_utf8_lossy(&output.stderr);
        Err(format!("{program} failed: {}", error.trim()))
    }
}

#[cfg(windows)]
mod platform {
    use std::os::windows::process::CommandExt;
    use std::path::Path;
    use std::process::{Child, Command, Stdio};

    use super::{RUN, tool};
    use crate::Paths;

    const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    const VALUE: &str = "Trice";
    /// No console, and not ended with the terminal that started it.
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

    pub fn launch(exe: &Path, _: &Paths) -> Result<Option<Child>, String> {
        Command::new(exe)
            .arg(RUN)
            .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(Some)
            .map_err(|e| format!("Trice could not start: {e}"))
    }

    pub fn end(pid: u32) -> Result<(), String> {
        tool("taskkill", &["/PID", &pid.to_string(), "/F"]).map(drop)
    }

    pub fn program_name(pid: u32) -> Option<String> {
        let filter = format!("PID eq {pid}");
        let listing = tool("tasklist", &["/FI", &filter, "/FO", "CSV", "/NH"]).ok()?;
        image_name(&listing)
    }

    /// The image name from `tasklist /FO CSV /NH`: `"trice.exe","1234",…`.
    pub(super) fn image_name(listing: &str) -> Option<String> {
        let first = listing.lines().next()?.strip_prefix('"')?;
        Some(first.split('"').next()?.to_owned())
    }

    pub fn enable(exe: &Path) -> Result<(), String> {
        let command = command_line(exe);
        tool(
            "reg",
            &[
                "add", RUN_KEY, "/v", VALUE, "/t", "REG_SZ", "/d", &command, "/f",
            ],
        )
        .map(drop)
    }

    pub(super) fn command_line(exe: &Path) -> String {
        format!("\"{}\" {RUN}", exe.display())
    }

    pub fn disable() -> Result<(), String> {
        if !enabled() {
            return Ok(());
        }
        tool("reg", &["delete", RUN_KEY, "/v", VALUE, "/f"]).map(drop)
    }

    pub fn enabled() -> bool {
        tool("reg", &["query", RUN_KEY, "/v", VALUE]).is_ok()
    }

    pub fn entry() -> String {
        format!(r"{RUN_KEY}\{VALUE}")
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::Child;

    use super::{RUN, tool};
    use crate::Paths;

    const LABEL: &str = "io.github.alxcbtw.trice";

    /// launchd starts the agent, so no child of ours is kept. Without
    /// starting at login, the agent is loaded from Trice's own folder,
    /// which launchd does not read at login.
    pub fn launch(exe: &Path, paths: &Paths) -> Result<Option<Child>, String> {
        let domain = domain()?;
        let service = format!("{domain}/{LABEL}");
        if tool("launchctl", &["kickstart", &service]).is_ok() {
            return Ok(None);
        }
        let plist = match enabled() {
            true => plist_path()?,
            false => {
                let plist = paths.root.join("agent.plist");
                fs::create_dir_all(&paths.root).map_err(|e| e.to_string())?;
                fs::write(&plist, agent(exe)).map_err(|e| e.to_string())?;
                plist
            }
        };
        tool(
            "launchctl",
            &["bootstrap", &domain, &plist.to_string_lossy()],
        )?;
        Ok(None)
    }

    /// Unloads the agent, which ends it: launchd would restart a process
    /// that is only killed.
    pub fn end(pid: u32) -> Result<(), String> {
        let service = format!("{}/{LABEL}", domain()?);
        if tool("launchctl", &["bootout", &service]).is_ok() {
            return Ok(());
        }
        tool("kill", &[&pid.to_string()]).map(drop)
    }

    pub fn program_name(pid: u32) -> Option<String> {
        let path = tool("ps", &["-p", &pid.to_string(), "-o", "comm="]).ok()?;
        let path = path.trim();
        Path::new(path)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
    }

    pub fn enable(exe: &Path) -> Result<(), String> {
        write_plist(exe)
    }

    pub fn disable() -> Result<(), String> {
        let plist = plist_path()?;
        if plist.exists() {
            fs::remove_file(&plist).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn enabled() -> bool {
        plist_path().is_ok_and(|p| p.exists())
    }

    pub fn entry() -> String {
        plist_path()
            .map(|p| p.display().to_string())
            .unwrap_or_default()
    }

    fn write_plist(exe: &Path) -> Result<(), String> {
        let plist = plist_path()?;
        if let Some(folder) = plist.parent() {
            fs::create_dir_all(folder).map_err(|e| e.to_string())?;
        }
        fs::write(&plist, agent(exe)).map_err(|e| format!("cannot write {}: {e}", plist.display()))
    }

    fn plist_path() -> Result<PathBuf, String> {
        let home = dirs::home_dir().ok_or("cannot find the home folder")?;
        Ok(home
            .join("Library/LaunchAgents")
            .join(format!("{LABEL}.plist")))
    }

    fn domain() -> Result<String, String> {
        Ok(format!("gui/{}", tool("id", &["-u"])?.trim()))
    }

    /// Starts at login in the user's graphical session, and again after a
    /// crash, but not after a clean exit.
    pub(super) fn agent(exe: &Path) -> String {
        let exe = escape(&exe.to_string_lossy());
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{LABEL}</string>
  <key>ProgramArguments</key><array><string>{exe}</string><string>{RUN}</string></array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
  <key>ProcessType</key><string>Interactive</string>
  <key>LimitLoadToSessionType</key><string>Aqua</string>
</dict>
</plist>
"#
        )
    }

    fn escape(text: &str) -> String {
        text.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod platform {
    use std::path::Path;
    use std::process::{Child, Command, Stdio};

    use super::{RUN, tool};
    use crate::Paths;

    pub fn launch(exe: &Path, _: &Paths) -> Result<Option<Child>, String> {
        use std::os::unix::process::CommandExt;
        Command::new(exe)
            .arg(RUN)
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(Some)
            .map_err(|e| format!("Trice could not start: {e}"))
    }

    pub fn end(pid: u32) -> Result<(), String> {
        tool("kill", &[&pid.to_string()]).map(drop)
    }

    pub fn program_name(pid: u32) -> Option<String> {
        let name = tool("ps", &["-p", &pid.to_string(), "-o", "comm="]).ok()?;
        Some(name.trim().to_owned())
    }

    pub fn enable(_exe: &Path) -> Result<(), String> {
        Err("starting at login is not supported on this system yet".into())
    }

    pub fn disable() -> Result<(), String> {
        Ok(())
    }

    pub fn enabled() -> bool {
        false
    }

    pub fn entry() -> String {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(folder: &Path) -> Paths {
        Paths::in_folder(folder)
    }

    #[test]
    fn a_missing_or_stale_pid_file_means_stopped() {
        let folder = std::env::temp_dir().join(format!("trice-bg-{}", std::process::id()));
        let paths = paths(&folder);
        let _ = fs::remove_dir_all(&folder);
        assert_eq!(state(&paths), State::Stopped);
        // Process 0 is never Trice.
        write_file(&paths.pid, "0").unwrap();
        assert_eq!(state(&paths), State::Stopped);
        write_file(&paths.pid, "not a number").unwrap();
        assert_eq!(state(&paths), State::Stopped);
        // A build before builds were written down says only its process.
        write_file(&paths.pid, "4242").unwrap();
        assert_eq!(read_pid(&paths.pid), Some(4242));
        assert_eq!(read_build(&paths.pid), None);
        write_file(&paths.pid, "4242\n1765530000-46283776\n").unwrap();
        assert_eq!(
            read_build(&paths.pid).as_deref(),
            Some("1765530000-46283776")
        );
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn claiming_writes_this_process_and_clears_the_last_failure() {
        let folder = std::env::temp_dir().join(format!("trice-claim-{}", std::process::id()));
        let paths = paths(&folder);
        let _ = fs::remove_dir_all(&folder);
        record_failure(&paths, "no microphone");
        claim(&paths).unwrap();
        assert_eq!(read_pid(&paths.pid), Some(std::process::id()));
        assert_eq!(read_build(&paths.pid), build());
        assert!(build().is_some());
        assert!(!paths.failure.exists());
        // This process is the one running, so no other build runs.
        assert!(!runs_another_build(&paths));
        let _ = fs::remove_dir_all(&folder);
    }

    #[cfg(windows)]
    #[test]
    fn tasklist_rows_name_the_image() {
        let row = "\"trice.exe\",\"4242\",\"Console\",\"1\",\"52,104 K\"\r\n";
        assert_eq!(platform::image_name(row).as_deref(), Some("trice.exe"));
        let none = "INFO: No tasks are running which match the specified criteria.\r\n";
        assert_eq!(platform::image_name(none), None);
        assert_eq!(
            platform::command_line(Path::new(r"C:\Users\a b\trice.exe")),
            r#""C:\Users\a b\trice.exe" run"#
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_agent_runs_trice_at_login_and_after_a_crash() {
        let plist = platform::agent(Path::new("/Users/a&b/bin/trice"));
        assert!(plist.contains("<string>/Users/a&amp;b/bin/trice</string><string>run</string>"));
        assert!(plist.contains("<key>RunAtLoad</key><true/>"));
        assert!(plist.contains("<key>SuccessfulExit</key><false/>"));
    }

    /// Writes and removes the real login entry. Run in CI with
    /// `cargo test -- --ignored`.
    #[test]
    #[ignore = "changes this user's login items"]
    fn starting_at_login_can_be_turned_on_and_off() {
        let before = starts_at_login();
        enable_at_login().unwrap();
        assert!(starts_at_login());
        disable_at_login().unwrap();
        assert!(!starts_at_login());
        if before {
            enable_at_login().unwrap();
        }
    }
}

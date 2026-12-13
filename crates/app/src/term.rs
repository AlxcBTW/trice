//! What the commands print on a terminal: color only where it works and
//! was not refused, times and sizes in plain words, a question with a
//! default. Every function renders from data, so the output is tested
//! without a terminal.

use std::io::{self, BufRead, IsTerminal, Write};
use std::time::Duration;

/// What a mark means, which decides its color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tone {
    /// Worked: green.
    Good,
    /// Needs the user: amber, the Island's color for a problem.
    Problem,
    /// Present but not asked for: dimmed.
    Quiet,
}

/// Whether to color: only on a terminal, only where escape codes are
/// understood, and never when `NO_COLOR` is set to anything (no-color.org).
pub(crate) fn color_allowed(tty: bool, no_color: Option<&str>, ansi: bool) -> bool {
    tty && ansi && no_color.is_none_or(str::is_empty)
}

/// Color for what is printed on standard output.
pub(crate) fn stdout_color() -> bool {
    color_allowed(
        io::stdout().is_terminal(),
        std::env::var("NO_COLOR").ok().as_deref(),
        ansi_supported(),
    )
}

/// Color for what is printed on standard error.
pub(crate) fn stderr_color() -> bool {
    color_allowed(
        io::stderr().is_terminal(),
        std::env::var("NO_COLOR").ok().as_deref(),
        ansi_supported(),
    )
}

/// Windows Terminal, VS Code and ConEmu switch escape codes on themselves;
/// the classic console does not, and would print them as text.
fn ansi_supported() -> bool {
    cfg!(not(windows))
        || ["WT_SESSION", "TERM_PROGRAM", "ANSICON"]
            .iter()
            .any(|name| std::env::var_os(name).is_some())
        || std::env::var("ConEmuANSI").is_ok_and(|on| on == "ON")
}

/// `text` in the color of `tone`, or as it is.
pub(crate) fn paint(text: &str, tone: Tone, color: bool) -> String {
    if !color {
        return text.to_owned();
    }
    let code = match tone {
        Tone::Good => "32",
        Tone::Problem => "33",
        Tone::Quiet => "2",
    };
    format!("\x1b[{code}m{text}\x1b[0m")
}

/// A time in words: "0.8 s", "12 s", "1 min 5 s".
pub(crate) fn duration(time: Duration) -> String {
    let secs = time.as_secs_f64();
    if secs < 10.0 {
        return format!("{secs:.1} s");
    }
    whole(secs.round() as u64)
}

/// Whole seconds: "12 s", "1 min 5 s".
pub(crate) fn whole(secs: u64) -> String {
    match secs {
        0..60 => format!("{secs} s"),
        _ => format!("{} min {} s", secs / 60, secs % 60),
    }
}

/// "1 step", "4 steps".
pub(crate) fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The progress of one download: "312 / 652 MB  8 MB/s". Both numbers use
/// the unit of the whole, so they read against each other.
pub(crate) fn download_progress(done: u64, total: u64, per_second: f64) -> String {
    let (unit, size) = match total {
        0..1_000_000 => ("KB", 1_000.0),
        _ => ("MB", 1_000_000.0),
    };
    let number = |bytes: f64| match bytes / size {
        n if n < 10.0 && unit == "MB" => {
            let text = format!("{n:.1}");
            text.strip_suffix(".0").map_or(text.clone(), str::to_owned)
        }
        n => format!("{n:.0}"),
    };
    let mut line = format!("{} / {} {unit}", number(done as f64), number(total as f64));
    if per_second >= 1.0 {
        line.push_str(&format!(
            "  {}/s",
            match per_second >= 1_000_000.0 {
                true => format!("{} MB", number(per_second)),
                false => format!("{:.0} KB", per_second / 1_000.0),
            }
        ));
    }
    line
}

/// Asks a question that Enter answers with yes, and says whether the user
/// went ahead. No answer at all, such as a closed input, is no.
pub(crate) fn ask_yes(prompt: &str) -> bool {
    print!("{prompt} ");
    let _ = io::stdout().flush();
    let mut answer = String::new();
    match io::stdin().lock().read_line(&mut answer) {
        Ok(0) | Err(_) => {
            println!();
            false
        }
        Ok(_) => yes_by_default(&answer),
    }
}

/// An empty answer and "y" or "yes" are yes.
fn yes_by_default(answer: &str) -> bool {
    matches!(answer.trim().to_lowercase().as_str(), "" | "y" | "yes")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_needs_a_terminal_support_and_no_refusal() {
        assert!(color_allowed(true, None, true));
        assert!(
            color_allowed(true, Some(""), true),
            "an empty NO_COLOR is unset"
        );
        assert!(!color_allowed(false, None, true), "a pipe never gets color");
        assert!(!color_allowed(true, Some("1"), true));
        assert!(!color_allowed(true, None, false));
    }

    #[test]
    fn a_mark_is_colored_only_when_asked() {
        assert_eq!(paint("✓", Tone::Good, false), "✓");
        assert_eq!(paint("✓", Tone::Good, true), "\x1b[32m✓\x1b[0m");
        assert_eq!(paint("✗", Tone::Problem, true), "\x1b[33m✗\x1b[0m");
    }

    #[test]
    fn a_time_reads_in_the_unit_that_fits() {
        assert_eq!(duration(Duration::from_millis(800)), "0.8 s");
        assert_eq!(duration(Duration::from_millis(12_400)), "12 s");
        assert_eq!(duration(Duration::from_secs(65)), "1 min 5 s");
        assert_eq!(count(1, "step", "steps"), "1 step");
        assert_eq!(count(4, "step", "steps"), "4 steps");
    }

    #[test]
    fn a_download_shows_both_numbers_in_one_unit_and_the_speed() {
        assert_eq!(
            download_progress(312_000_000, 652_183_999, 8_000_000.0),
            "312 / 652 MB  8 MB/s"
        );
        assert_eq!(
            download_progress(2_500_000, 18_202_004, 1_500_000.0),
            "2.5 / 18 MB  1.5 MB/s"
        );
        assert_eq!(download_progress(0, 139_764, 0.0), "0 / 140 KB");
        assert_eq!(
            download_progress(5_000_000, 18_000_000, 250_000.0),
            "5 / 18 MB  250 KB/s"
        );
    }

    #[test]
    fn enter_means_yes() {
        assert!(yes_by_default("\n"));
        assert!(yes_by_default("Y\n"));
        assert!(!yes_by_default("n\n"));
        assert!(!yes_by_default("later\n"));
    }
}

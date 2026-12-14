//! Waiting for a state of an app's window, bounded by a time, so the model
//! does not look again and again (ADR 0032).

use std::time::{Duration, Instant};

use trice_core::{Awaited, Look};

use super::{Awaiting, Permission, Run, cut, told};

/// The longest a wait may take, in seconds.
const MOST: u32 = 30;

/// How a wait ended.
enum Ended {
    /// The state came about; the window as it is then.
    Arrived(Look),
    /// It did not within the time; the window as it was last read.
    TimedOut(Look),
}

impl Run {
    /// Waits up to `seconds` for what `until` and `words` name, reading the
    /// window of the latest look again and again, and says what it changed
    /// when it comes about. Fails, saying so, when it does not.
    pub(super) fn wait(
        &mut self,
        until: Awaiting,
        words: Option<String>,
        seconds: u32,
    ) -> Result<String, String> {
        self.may(Permission::Look)?;
        let words = words.map(|words| words.trim().to_owned());
        let awaited = match (until, words) {
            (Awaiting::Appears, Some(words)) if !words.is_empty() => Awaited::Appears(words),
            (Awaiting::Gone, Some(words)) if !words.is_empty() => Awaited::Gone(words),
            (Awaiting::Title, words) => Awaited::Title(words.filter(|words| !words.is_empty())),
            _ => return Err("Say which words the control's name holds.".into()),
        };
        let start = self
            .desktop
            .latest()
            .ok_or("Look at the app first: waiting goes by the window of the latest look.")?;
        let patience = Duration::from_secs(u64::from(seconds.clamp(1, MOST)));
        let began = Instant::now();
        let ended = poll(&awaited, &start, patience, || self.desktop.settle())?;
        let waited = format!("{:.1} s", began.elapsed().as_secs_f32());
        Ok(match ended {
            Ended::Arrived(now) => format!(
                "Waited {waited} until {} in {}.{}",
                awaited.words(),
                start.app,
                told(&start, Some(now))
            ),
            Ended::TimedOut(now) => {
                return Err(format!(
                    "Gave up after {waited} of waiting until {} in {}.{}",
                    cut(&awaited.words(), 120),
                    start.app,
                    told(&start, Some(now))
                ));
            }
        })
    }
}

/// Reads the window with `read` until `awaited` holds of it, or `patience`
/// is over. It reads at least once.
fn poll(
    awaited: &Awaited,
    start: &Look,
    patience: Duration,
    mut read: impl FnMut() -> Result<Option<Look>, String>,
) -> Result<Ended, String> {
    let began = Instant::now();
    loop {
        let Some(now) = read()? else {
            return Err("The window could not be read any more; look at the app again.".into());
        };
        if awaited.holds(start, &now) {
            return Ok(Ended::Arrived(now));
        }
        if began.elapsed() >= patience {
            return Ok(Ended::TimedOut(now));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use trice_core::{Control, Kind, State};

    fn window(title: &str, names: &[&str]) -> Look {
        Look {
            app: "Mail".into(),
            title: title.into(),
            controls: names
                .iter()
                .map(|name| Control {
                    depth: 0,
                    kind: Kind::Button,
                    role: String::new(),
                    name: (*name).into(),
                    value: None,
                    state: State::default(),
                })
                .collect(),
            more: 0,
        }
    }

    #[test]
    fn a_wait_ends_when_the_state_comes_about() {
        let start = window("Mail", &["Sending…"]);
        let mut reads = vec![
            window("Mail", &["Sending…"]),
            window("Mail", &["Sending…"]),
            window("Mail", &["Sent"]),
        ]
        .into_iter();
        let awaited = Awaited::Gone("sending".into());
        let ended = poll(
            &awaited,
            &start,
            Duration::from_secs(5),
            || Ok(reads.next()),
        );
        assert!(matches!(ended, Ok(Ended::Arrived(now)) if now.controls[0].name == "Sent"));
        assert_eq!(reads.len(), 0);
    }

    #[test]
    fn a_wait_gives_up_with_the_window_as_it_last_was() {
        let start = window("Mail", &["Sending…"]);
        let awaited = Awaited::Title(None);
        let ended = poll(&awaited, &start, Duration::from_millis(30), || {
            Ok(Some(window("Mail", &["Sending…"])))
        });
        assert!(matches!(ended, Ok(Ended::TimedOut(now)) if now.title == "Mail"));
        // A window that cannot be read ends the wait with a reason.
        let gone = poll(&awaited, &start, Duration::from_secs(5), || Ok(None));
        assert!(matches!(gone, Err(why) if why.contains("could not be read")));
    }
}

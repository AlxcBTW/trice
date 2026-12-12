//! Reminders the user asked for. They wait on disk, so a restart keeps
//! them, and a thread of their own hands each one over when its time comes;
//! one that came due while Trice was not running is handed over at start.

use std::cmp::Reverse;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};

/// The longest the thread sleeps before it looks at the clock again, so a
/// computer that slept past a reminder still hands it over soon after.
const GLANCE: Duration = Duration::from_secs(30);

/// Something to remind the user of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reminder {
    /// When, in milliseconds since the Unix epoch.
    pub at_ms: i64,
    /// What of, in the user's words.
    pub text: String,
}

impl Reminder {
    /// The time it is due on the user's clock, such as "15:30".
    pub fn time(&self) -> String {
        Timestamp::from_millisecond(self.at_ms)
            .map(|at| {
                at.to_zoned_datetime(TimeZone::system())
                    .strftime("%H:%M")
                    .to_string()
            })
            .unwrap_or_default()
    }
}

/// The reminders that wait.
pub struct Reminders {
    shared: Arc<Shared>,
}

struct Shared {
    path: PathBuf,
    /// Sorted by when they are due.
    waiting: Mutex<Vec<Reminder>>,
    changed: Condvar,
}

impl Reminders {
    /// Takes up the reminders waiting in `path` and calls `due` with each
    /// one as its time comes.
    pub fn start(path: PathBuf, due: impl Fn(Reminder) + Send + 'static) -> Self {
        let waiting = read(&path);
        let shared = Arc::new(Shared {
            path,
            waiting: Mutex::new(waiting),
            changed: Condvar::new(),
        });
        let watched = Arc::clone(&shared);
        thread::Builder::new()
            .name("trice-reminders".into())
            .spawn(move || watch(&watched, &due))
            .expect("the reminders thread could not start");
        Self { shared }
    }

    /// Keeps `reminder` until it is due.
    pub fn add(&self, reminder: Reminder) -> Result<(), String> {
        let mut waiting = self.shared.lock();
        let at = waiting.partition_point(|r| r.at_ms <= reminder.at_ms);
        waiting.insert(at, reminder);
        if let Err(e) = write(&self.shared.path, &waiting) {
            waiting.remove(at);
            return Err(format!("The reminder could not be kept: {e}"));
        }
        self.shared.changed.notify_all();
        Ok(())
    }

    /// Forgets the waiting reminder whose text shares the most words with
    /// `about`, the sooner one of equals; the only one if none shares any.
    pub fn forget(&self, about: &str) -> Result<Reminder, String> {
        let mut waiting = self.shared.lock();
        let Some(at) = closest(&waiting, about) else {
            return Err(match waiting.as_slice() {
                [] => "No reminders are waiting.".into(),
                list => {
                    let list: Vec<String> = list
                        .iter()
                        .map(|r| format!("{} at {}", r.text, r.time()))
                        .collect();
                    format!(
                        "No waiting reminder is about {about}. Waiting: {}.",
                        list.join("; ")
                    )
                }
            });
        };
        let forgotten = waiting.remove(at);
        if let Err(e) = write(&self.shared.path, &waiting) {
            waiting.insert(at, forgotten);
            return Err(format!("The reminder could not be forgotten: {e}"));
        }
        self.shared.changed.notify_all();
        Ok(forgotten)
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Vec<Reminder>> {
        self.waiting.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Sleeps until the next reminder is due, or something changed, and hands
/// over every reminder whose time has come.
fn watch(shared: &Shared, due: &impl Fn(Reminder)) {
    let mut waiting = shared.lock();
    loop {
        let now = Timestamp::now().as_millisecond();
        let ready = waiting.partition_point(|r| r.at_ms <= now);
        if ready > 0 {
            let ready: Vec<Reminder> = waiting.drain(..ready).collect();
            if let Err(e) = write(&shared.path, &waiting) {
                eprintln!("trice: the reminders could not be written: {e}");
            }
            drop(waiting);
            ready.into_iter().for_each(due);
            waiting = shared.lock();
            continue;
        }
        let sleep = waiting.first().map_or(GLANCE, |next| {
            Duration::from_millis(u64::try_from(next.at_ms - now).unwrap_or(0)).min(GLANCE)
        });
        waiting = shared
            .changed
            .wait_timeout(waiting, sleep)
            .unwrap_or_else(|e| e.into_inner())
            .0;
    }
}

/// Which of `waiting` the user means by `about`.
fn closest(waiting: &[Reminder], about: &str) -> Option<usize> {
    let wanted = words(about);
    let best = waiting
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let shared = words(&r.text).iter().filter(|w| wanted.contains(w)).count();
            (shared, Reverse(i))
        })
        .max();
    match best {
        Some((shared, Reverse(i))) if shared > 0 => Some(i),
        _ if waiting.len() == 1 => Some(0),
        _ => None,
    }
}

/// The words of `text` that can name something: two letters or more, so
/// "Bo" counts and "a" does not.
fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.chars().count() >= 2)
        .map(str::to_owned)
        .collect()
}

fn read(path: &Path) -> Vec<Reminder> {
    let Ok(json) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    match serde_json::from_str::<Vec<Reminder>>(&json) {
        Ok(mut waiting) => {
            waiting.sort_by_key(|r| r.at_ms);
            waiting
        }
        Err(e) => {
            eprintln!("trice: {} could not be read: {e}", path.display());
            Vec::new()
        }
    }
}

/// Writes `waiting` to `path` through a file beside it, so a crash never
/// leaves half a list.
fn write(path: &Path, waiting: &[Reminder]) -> std::io::Result<()> {
    let json = serde_json::to_string_pretty(waiting).map_err(std::io::Error::other)?;
    let draft = path.with_extension("json.new");
    std::fs::write(&draft, json)?;
    std::fs::rename(&draft, path)
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    fn folder() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "trice-reminders-{}-{}",
            std::process::id(),
            Timestamp::now().as_nanosecond()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("reminders.json")
    }

    fn reminder(in_ms: i64, text: &str) -> Reminder {
        Reminder {
            at_ms: Timestamp::now().as_millisecond() + in_ms,
            text: text.into(),
        }
    }

    #[test]
    fn a_reminder_is_handed_over_when_due_and_survives_a_restart() {
        let path = folder();
        let (send, due) = mpsc::channel();
        let reminders = Reminders::start(path.clone(), move |r| send.send(r).unwrap());
        reminders.add(reminder(300, "Stretch")).unwrap();
        reminders.add(reminder(3_600_000, "Call Anna")).unwrap();
        let handed = due.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(handed.text, "Stretch");
        assert!(handed.at_ms <= Timestamp::now().as_millisecond());
        assert!(due.recv_timeout(Duration::from_millis(500)).is_err());

        // A second Trice finds what still waits, and hands over what came
        // due while it was not running.
        let kept = read(&path);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].text, "Call Anna");
        let mut overdue = kept;
        overdue.push(reminder(-60_000, "Missed"));
        write(&path, &overdue).unwrap();
        let (send, due) = mpsc::channel();
        let _again = Reminders::start(path.clone(), move |r| send.send(r).unwrap());
        assert_eq!(
            due.recv_timeout(Duration::from_secs(5)).unwrap().text,
            "Missed"
        );
        assert_eq!(read(&path).len(), 1);
    }

    #[test]
    fn the_reminder_meant_is_the_one_that_shares_its_words() {
        let path = folder();
        let reminders = Reminders::start(path.clone(), |_| {});
        assert_eq!(
            reminders.forget("Anna").unwrap_err(),
            "No reminders are waiting."
        );
        reminders
            .add(reminder(3_600_000, "Call Anna about lunch"))
            .unwrap();
        reminders
            .add(reminder(60_000, "Take the laundry out"))
            .unwrap();
        reminders.add(reminder(7_200_000, "Call Bo")).unwrap();

        // Two share "call": the sooner goes.
        assert_eq!(
            reminders.forget("call").unwrap().text,
            "Call Anna about lunch"
        );
        let none = reminders.forget("Zoe").unwrap_err();
        assert!(
            none.starts_with("No waiting reminder is about Zoe. Waiting: Take the laundry out at "),
            "{none}"
        );
        assert_eq!(reminders.forget("bo").unwrap().text, "Call Bo");
        // One left, so "my reminder" can only mean it.
        assert_eq!(
            reminders.forget("my reminder").unwrap().text,
            "Take the laundry out"
        );
        assert!(read(&path).is_empty());
    }
}

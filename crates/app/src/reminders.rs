//! Reminders the user asked for. They wait on disk, so a restart keeps
//! them, and a thread of their own hands each one over when its time comes;
//! one that came due while Trice was not running is handed over at start.
//! The file is what waits: `trice do` keeps and forgets reminders in it
//! while the running Trice hands them over, and each reads it again before
//! it changes anything.

use std::io::Write;
use std::ops::{Deref, DerefMut};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use jiff::tz::TimeZone;
use jiff::{Timestamp, ZonedDateTime};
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
    /// When it is due on the user's clock: "15:30" today, "Dec 11, 15:30"
    /// on another day, such as one missed while Trice was not running.
    pub fn time(&self) -> String {
        let Ok(at) = Timestamp::from_millisecond(self.at_ms) else {
            return String::new();
        };
        let at = at.to_zoned_datetime(TimeZone::system());
        let format = match at.date() == ZonedDateTime::now().date() {
            true => "%H:%M",
            false => "%b %-d, %H:%M",
        };
        at.strftime(format).to_string()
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

    /// The reminders waiting in `path`, to keep and forget from a process
    /// that hands none over, such as `trice do`: the running Trice reads
    /// the file again and hands them over.
    pub fn open(path: PathBuf) -> Self {
        let waiting = read(&path);
        Self {
            shared: Arc::new(Shared {
                path,
                waiting: Mutex::new(waiting),
                changed: Condvar::new(),
            }),
        }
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

    /// Forgets the waiting reminder whose text has every word of `about`.
    /// When none or several have, nothing is forgotten and the error lists
    /// what waits, so the right one can be named; reminders with the same
    /// text are one, and the sooner goes.
    pub fn forget(&self, about: &str) -> Result<Reminder, String> {
        let mut waiting = self.shared.lock();
        if waiting.is_empty() {
            return Err("No reminders are waiting.".into());
        }
        let wanted = words(about);
        let meant: Vec<usize> = (0..waiting.len())
            .filter(|&i| {
                let text = words(&waiting[i].text);
                !wanted.is_empty() && wanted.iter().all(|w| text.contains(w))
            })
            .collect();
        let at = match meant.as_slice() {
            [] => {
                let list = listed(waiting.iter());
                return Err(format!(
                    "No waiting reminder is about {about}. Waiting: {list}."
                ));
            }
            [first, rest @ ..]
                if rest
                    .iter()
                    .all(|&i| waiting[i].text == waiting[*first].text) =>
            {
                *first
            }
            several => {
                let list = listed(several.iter().map(|&i| &waiting[i]));
                return Err(format!(
                    "Several reminders are about {about}: {list}. Name one by its words."
                ));
            }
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

impl Reminders {
    /// What waits, the soonest first, as forgetting names it: at most
    /// `LISTED`, then how many more; none when nothing waits.
    pub fn listing(&self) -> Option<String> {
        let waiting = self.shared.lock();
        listing(waiting.len(), listed(waiting.iter().take(LISTED)))
    }

    /// Takes back exactly `reminder`, as when keeping it is undone; false
    /// if it no longer waits.
    pub fn take_back(&self, reminder: &Reminder) -> Result<bool, String> {
        let mut waiting = self.shared.lock();
        let Some(at) = waiting.iter().position(|r| r == reminder) else {
            return Ok(false);
        };
        let taken = waiting.remove(at);
        if let Err(e) = write(&self.shared.path, &waiting) {
            waiting.insert(at, taken);
            return Err(format!("The reminder could not be taken back: {e}"));
        }
        self.shared.changed.notify_all();
        Ok(true)
    }
}

#[cfg(test)]
impl Reminders {
    /// Has the thread look at the file and the clock now.
    fn glance(&self) {
        self.shared.changed.notify_all();
    }
}

impl Shared {
    /// What waits, as the file says now, held until it is written back.
    fn lock(&self) -> Held<'_, Reminder> {
        Held::new(&self.path, &self.waiting, reread)
    }
}

/// A list kept in a file, held for one read, change and write: by the lock
/// every process takes on the file beside it, so no process writes back a
/// list another one changed meanwhile, and by this process's own.
pub(crate) struct Held<'a, T> {
    list: MutexGuard<'a, Vec<T>>,
    file: Option<std::fs::File>,
}

impl<'a, T> Held<'a, T> {
    /// Holds `list`, kept in `path`, as the file says now. What is held
    /// stays when the file cannot be read.
    pub(crate) fn new(
        path: &Path,
        list: &'a Mutex<Vec<T>>,
        reread: impl FnOnce(&Path) -> Option<Vec<T>>,
    ) -> Self {
        let file = lock_beside(path);
        let mut list = list.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(now) = reread(path) {
            *list = now;
        }
        Self { list, file }
    }

    /// Lets other processes at the file while this one waits, still
    /// holding the list against its own threads.
    pub(crate) fn waiting(self) -> MutexGuard<'a, Vec<T>> {
        let Self { list, file } = self;
        drop(file);
        list
    }
}

impl<T> Deref for Held<'_, T> {
    type Target = Vec<T>;

    fn deref(&self) -> &Vec<T> {
        &self.list
    }
}

impl<T> DerefMut for Held<'_, T> {
    fn deref_mut(&mut self) -> &mut Vec<T> {
        &mut self.list
    }
}

/// The lock on the file beside `path`, which every process takes while it
/// reads `path`, changes it and writes it back; none where it cannot be
/// taken, as before the folder exists.
fn lock_beside(path: &Path) -> Option<std::fs::File> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension("json.lock"))
        .ok()?;
    file.lock().ok()?;
    Some(file)
}

/// What `path` holds, sorted by when each is due; none when it cannot be
/// read now, which leaves the file as it is.
fn reread(path: &Path) -> Option<Vec<Reminder>> {
    let json = std::fs::read_to_string(path).ok()?;
    let mut waiting: Vec<Reminder> = serde_json::from_str(&json).ok()?;
    waiting.sort_by_key(|r| r.at_ms);
    Some(waiting)
}

/// Sleeps until the next reminder is due, or something changed, and hands
/// over every reminder whose time has come.
fn watch(shared: &Shared, due: &impl Fn(Reminder)) {
    loop {
        let mut waiting = shared.lock();
        let now = Timestamp::now().as_millisecond();
        let ready = waiting.partition_point(|r| r.at_ms <= now);
        if ready > 0 {
            let ready: Vec<Reminder> = waiting.drain(..ready).collect();
            // The file says what still waits before anything is handed
            // over, so a reminder shown once is not shown again after a
            // restart.
            if let Err(e) = write(&shared.path, &waiting) {
                eprintln!("trice: the reminders could not be written: {e}");
            }
            drop(waiting);
            ready.into_iter().for_each(due);
            continue;
        }
        let sleep = waiting.first().map_or(GLANCE, |next| {
            Duration::from_millis(u64::try_from(next.at_ms - now).unwrap_or(0)).min(GLANCE)
        });
        // The file is read again at the top, after the wait.
        let _ = shared.changed.wait_timeout(waiting.waiting(), sleep);
    }
}

/// The words of `text`, in lower case, that can name something: two
/// letters or more, so "Bo" counts and "a" does not.
pub(crate) fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.chars().count() >= 2)
        .map(str::to_owned)
        .collect()
}

/// "Call Anna at 15:30; Call Bo at 17:00".
/// How many reminders, or routines, a listing names.
pub(crate) const LISTED: usize = 10;

/// `list`, the first `LISTED` of `count`, with how many more there are;
/// none when there are none.
pub(crate) fn listing(count: usize, list: String) -> Option<String> {
    match count.saturating_sub(LISTED) {
        _ if count == 0 => None,
        0 => Some(list),
        more => Some(format!("{list}; and {more} more")),
    }
}

fn listed<'a>(reminders: impl Iterator<Item = &'a Reminder>) -> String {
    reminders
        .map(|r| format!("{} at {}", r.text, r.time()))
        .collect::<Vec<_>>()
        .join("; ")
}

/// The reminders in `path`: none if there is no file yet. A file that
/// cannot be read is moved aside, not written over, so nothing in it is lost.
fn read(path: &Path) -> Vec<Reminder> {
    let read = match std::fs::read_to_string(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(e) => Err(e.to_string()),
        Ok(json) => serde_json::from_str::<Vec<Reminder>>(&json).map_err(|e| e.to_string()),
    };
    match read {
        Ok(mut waiting) => {
            waiting.sort_by_key(|r| r.at_ms);
            waiting
        }
        Err(e) => {
            let aside = path.with_extension("json.bad");
            let moved = std::fs::rename(path, &aside);
            eprintln!(
                "trice: {} could not be read ({e}); {}",
                path.display(),
                match moved {
                    Ok(()) => format!("it is kept as {}", aside.display()),
                    Err(e) => format!("it could not be moved aside either: {e}"),
                }
            );
            Vec::new()
        }
    }
}

/// Writes `waiting` to `path` through a file beside it, on the disk before
/// it takes the place of the old one, so a crash never leaves half a list.
pub(crate) fn write<T: Serialize>(path: &Path, waiting: &[T]) -> std::io::Result<()> {
    let json = serde_json::to_string_pretty(waiting).map_err(std::io::Error::other)?;
    let draft = path.with_extension("json.new");
    let mut file = std::fs::File::create(&draft)?;
    file.write_all(json.as_bytes())?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&draft, path)
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    /// A file of its own for each test: tests run at once, and the clock
    /// may show two of them the same time.
    fn folder() -> PathBuf {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "trice-reminders-{}-{}-{}",
            std::process::id(),
            Timestamp::now().as_nanosecond(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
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
    fn a_reminder_kept_or_forgotten_by_another_process_counts_for_the_one_that_hands_over() {
        let path = folder();
        let (send, due) = mpsc::channel();
        let running = Reminders::start(path.clone(), move |r| send.send(r).unwrap());
        running.add(reminder(3_600_000, "Call Anna")).unwrap();
        // `trice do` keeps one and forgets another in the same file.
        let asked = Reminders::open(path.clone());
        asked.add(reminder(300, "Stretch")).unwrap();
        asked.forget("Anna").unwrap();
        running.glance();
        assert_eq!(
            due.recv_timeout(Duration::from_secs(5)).unwrap().text,
            "Stretch"
        );
        // What the running one keeps next does not bring Anna back.
        running
            .add(reminder(3_600_000, "Water the plants"))
            .unwrap();
        let texts: Vec<String> = read(&path).into_iter().map(|r| r.text).collect();
        assert_eq!(texts, ["Water the plants"]);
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
        // The file is written once the reminder is handed over, which a
        // busy machine may take a while to get to.
        for _ in 0..250 {
            if read(&path).len() == 1 {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(read(&path).len(), 1);
    }

    #[test]
    fn only_the_reminder_kept_is_taken_back() {
        let path = folder();
        let reminders = Reminders::start(path.clone(), |_| {});
        let sooner = reminder(3_600_000, "Stretch");
        let later = reminder(7_200_000, "Stretch");
        reminders.add(sooner.clone()).unwrap();
        reminders.add(later.clone()).unwrap();
        assert_eq!(reminders.take_back(&later), Ok(true));
        assert_eq!(read(&path), vec![sooner]);
        assert_eq!(reminders.take_back(&later), Ok(false));
    }

    #[test]
    fn what_waits_is_listed_soonest_first_and_cut_at_ten() {
        let path = folder();
        let reminders = Reminders::start(path.clone(), |_| {});
        assert_eq!(reminders.listing(), None);
        reminders.add(reminder(7_200_000, "Call Bo")).unwrap();
        reminders.add(reminder(3_600_000, "Call Anna")).unwrap();
        let two = reminders.listing().unwrap();
        assert!(
            two.starts_with("Call Anna at ") && two.contains("; Call Bo at "),
            "{two}"
        );
        for i in 0..10 {
            let at = 10_800_000 + i * 60_000;
            reminders.add(reminder(at, &format!("Step {i}"))).unwrap();
        }
        let cut = reminders.listing().unwrap();
        assert!(
            cut.contains("; Step 7 at ") && !cut.contains("Step 8"),
            "{cut}"
        );
        assert!(cut.ends_with("; and 2 more"), "{cut}");
    }

    #[test]
    fn only_the_reminder_meant_is_forgotten() {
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

        // Words the reminders lack, or share, forget nothing and say what
        // waits.
        let none = reminders.forget("the dentist").unwrap_err();
        assert!(
            none.starts_with(
                "No waiting reminder is about the dentist. Waiting: Take the laundry out at "
            ),
            "{none}"
        );
        let several = reminders.forget("call").unwrap_err();
        assert!(
            several.starts_with("Several reminders are about call: Call Anna about lunch at "),
            "{several}"
        );
        assert!(several.contains("; Call Bo at "), "{several}");
        assert_eq!(read(&path).len(), 3);

        assert_eq!(
            reminders.forget("Anna").unwrap().text,
            "Call Anna about lunch"
        );
        assert_eq!(reminders.forget("bo").unwrap().text, "Call Bo");
        // Even the last one is forgotten only by its words.
        assert!(reminders.forget("my reminder").is_err());
        assert_eq!(
            reminders.forget("laundry").unwrap().text,
            "Take the laundry out"
        );
        assert!(read(&path).is_empty());

        // The same reminder twice is one: the sooner goes.
        reminders.add(reminder(120_000, "Stretch")).unwrap();
        reminders.add(reminder(60_000, "Stretch")).unwrap();
        let forgotten = reminders.forget("stretch").unwrap();
        assert!(forgotten.at_ms < read(&path)[0].at_ms);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_kept_aside() {
        let path = folder();
        std::fs::write(&path, "[{\"at_ms\": 17").unwrap();
        let reminders = Reminders::start(path.clone(), |_| {});
        let aside = path.with_extension("json.bad");
        assert_eq!(std::fs::read_to_string(&aside).unwrap(), "[{\"at_ms\": 17");
        reminders.add(reminder(60_000, "Stretch")).unwrap();
        assert_eq!(read(&path).len(), 1);
        assert!(aside.exists());
    }

    #[test]
    fn a_reminder_from_another_day_says_which() {
        let now = reminder(0, "Now");
        assert_eq!(now.time().len(), 5, "{}", now.time());
        let missed = reminder(-3 * 24 * 3_600_000, "Missed");
        assert!(missed.time().contains(", "), "{}", missed.time());
    }
}

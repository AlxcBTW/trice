//! Routines the user asked for: a request and when it repeats. They wait
//! on disk, so a restart keeps them, and a thread of their own hands each
//! one over when its time comes. What runs them is the gesture loop; here
//! is only what is kept, when each is due, and the line they wait in. The
//! file is what is kept: `trice do` keeps and stops routines in it while
//! the running Trice hands them over, and each reads it again before it
//! changes anything.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};
use trice_verbs::Schedule;

use crate::reminders::{Held, LISTED, listing, words, write};

/// The longest the thread sleeps before it looks at the clock again, so a
/// computer that slept past a routine still hands it over soon after.
const GLANCE: Duration = Duration::from_secs(30);

/// How late a routine may still run, in milliseconds: one that came due
/// longer ago, as while Trice was not running, waits for its next time.
pub const LATE_MS: i64 = 60 * 60 * 1000;

/// The most routines Trice keeps: each asks the model whenever it runs.
pub const MOST: usize = 20;

/// Something the user wants done again and again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Routine {
    /// What to do, in the user's words.
    pub request: String,
    /// When it repeats.
    pub schedule: Schedule,
    /// The latest run it has had or been spared, in milliseconds since the
    /// Unix epoch, or when it was kept: its next time is counted from here.
    pub since_ms: i64,
}

impl Routine {
    fn is(&self, request: &str, schedule: &Schedule) -> bool {
        self.request == request && self.schedule == *schedule
    }

    /// When it runs next, in `zone`.
    pub fn next(&self, zone: &TimeZone) -> Option<Timestamp> {
        let since = Timestamp::from_millisecond(self.since_ms).ok()?;
        self.schedule.next_after(since, zone)
    }
}

/// A routine whose time has come.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Due {
    /// What came due.
    pub routine: Routine,
    /// The time it was for, in milliseconds since the Unix epoch.
    pub at_ms: i64,
}

/// What time it is, for the thread that watches and for tests that choose.
pub struct Clock {
    now: Box<dyn Fn() -> Timestamp + Send + Sync>,
    zone: Box<dyn Fn() -> TimeZone + Send + Sync>,
}

impl Clock {
    /// The computer's clock, read in the zone it is set to now.
    pub fn system() -> Self {
        Self {
            now: Box::new(Timestamp::now),
            zone: Box::new(TimeZone::system),
        }
    }
}

/// The routines that are kept.
pub struct Routines {
    shared: Arc<Shared>,
}

struct Shared {
    path: PathBuf,
    clock: Clock,
    /// In the order they were kept.
    kept: Mutex<Vec<Routine>>,
    changed: Condvar,
}

impl Routines {
    /// Takes up the routines kept in `path` and calls `due` with each as
    /// its time comes. One that came due while Trice was not running is
    /// handed over now if that was within the hour, and skipped otherwise.
    pub fn start(path: PathBuf, clock: Clock, due: impl Fn(Due) + Send + 'static) -> Self {
        let kept = read(&path);
        let shared = Arc::new(Shared {
            path,
            clock,
            kept: Mutex::new(kept),
            changed: Condvar::new(),
        });
        let watched = Arc::clone(&shared);
        thread::Builder::new()
            .name("trice-routines".into())
            .spawn(move || watch(&watched, &due))
            .expect("the routines thread could not start");
        Self { shared }
    }

    /// The routines kept in `path`, to keep and stop from a process that
    /// hands none over, such as `trice do`: the running Trice reads the
    /// file again and hands them over.
    pub fn open(path: PathBuf, clock: Clock) -> Self {
        let kept = read(&path);
        Self {
            shared: Arc::new(Shared {
                path,
                clock,
                kept: Mutex::new(kept),
                changed: Condvar::new(),
            }),
        }
    }

    /// Keeps the routine and says when it runs first.
    pub fn add(&self, request: &str, schedule: &Schedule) -> Result<Timestamp, String> {
        schedule.check()?;
        let now = (self.shared.clock.now)();
        let zone = (self.shared.clock.zone)();
        let mut kept = self.shared.lock();
        if kept.iter().any(|routine| routine.is(request, schedule)) {
            return Err("That routine is already kept.".into());
        }
        if kept.len() >= MOST {
            return Err(format!(
                "Trice keeps up to {MOST} routines. Stop one first; they are: {}.",
                listed(kept.iter())
            ));
        }
        let first = schedule
            .next_after(now, &zone)
            .ok_or("That routine would never run.")?;
        kept.push(Routine {
            request: request.into(),
            schedule: schedule.clone(),
            since_ms: now.as_millisecond(),
        });
        if let Err(e) = write(&self.shared.path, &kept) {
            kept.pop();
            return Err(format!("The routine could not be kept: {e}"));
        }
        self.shared.changed.notify_all();
        Ok(first)
    }

    /// Stops the routine whose request has every word of `about`. When
    /// none or several have, nothing is stopped and the error lists what
    /// is kept, so the right one can be named.
    pub fn forget(&self, about: &str) -> Result<Routine, String> {
        let mut kept = self.shared.lock();
        if kept.is_empty() {
            return Err("No routines are kept.".into());
        }
        let wanted = words(about);
        let meant: Vec<usize> = (0..kept.len())
            .filter(|&i| {
                let text = words(&kept[i].request);
                !wanted.is_empty() && wanted.iter().all(|w| text.contains(w))
            })
            .collect();
        let at = match meant.as_slice() {
            [one] => *one,
            [] => {
                let list = listed(kept.iter());
                return Err(format!("No routine is about {about}. Kept: {list}."));
            }
            several => {
                let list = listed(several.iter().map(|&i| &kept[i]));
                return Err(format!(
                    "Several routines are about {about}: {list}. Name one by its words."
                ));
            }
        };
        let stopped = kept.remove(at);
        if let Err(e) = write(&self.shared.path, &kept) {
            kept.insert(at, stopped);
            return Err(format!("The routine could not be stopped: {e}"));
        }
        self.shared.changed.notify_all();
        Ok(stopped)
    }

    /// What is kept, in the order it was kept: at most `LISTED`, then how
    /// many more; none when no routine is kept.
    pub fn listing(&self) -> Option<String> {
        let kept = self.shared.lock();
        listing(kept.len(), listed(kept.iter().take(LISTED)))
    }

    /// Takes back exactly the routine of `request` and `schedule`, as when
    /// keeping it is undone; false if it is no longer kept.
    pub fn take_back(&self, request: &str, schedule: &Schedule) -> Result<bool, String> {
        let mut kept = self.shared.lock();
        let Some(at) = kept.iter().position(|r| r.is(request, schedule)) else {
            return Ok(false);
        };
        let taken = kept.remove(at);
        if let Err(e) = write(&self.shared.path, &kept) {
            kept.insert(at, taken);
            return Err(format!("The routine could not be taken back: {e}"));
        }
        self.shared.changed.notify_all();
        Ok(true)
    }

    /// Whether `routine`, as it was handed over, is still kept.
    pub fn keeps(&self, routine: &Routine) -> bool {
        let kept = self.shared.lock();
        kept.iter()
            .any(|r| r.is(&routine.request, &routine.schedule))
    }

    /// Has the thread look at the clock now rather than when it would.
    #[cfg(test)]
    fn glance(&self) {
        self.shared.changed.notify_all();
    }
}

impl Shared {
    /// What is kept, as the file says now, held until it is written back.
    fn lock(&self) -> Held<'_, Routine> {
        Held::new(&self.path, &self.kept, reread)
    }
}

/// What `path` holds; none when it cannot be read now, which leaves the
/// file as it is.
fn reread(path: &Path) -> Option<Vec<Routine>> {
    std::fs::metadata(path).ok()?;
    load(path).ok()
}

/// Counts every routine in `kept` forward to `now`: each whose time has
/// come is moved to its latest run, and handed over if that run is not
/// more than [`LATE_MS`] ago. Says whether anything moved.
fn advance(kept: &mut [Routine], now: Timestamp, zone: &TimeZone) -> (Vec<Due>, bool) {
    let mut due = Vec::new();
    let mut moved = false;
    for routine in kept.iter_mut() {
        // A clock set back must not strand a routine in the future.
        let since = routine.since_ms.min(now.as_millisecond());
        moved |= since != routine.since_ms;
        routine.since_ms = since;
        let Ok(from) = Timestamp::from_millisecond(since) else {
            continue;
        };
        let Some(latest) = routine.schedule.latest(from, now, zone) else {
            continue;
        };
        routine.since_ms = latest.as_millisecond();
        moved = true;
        if now.as_millisecond() - routine.since_ms <= LATE_MS {
            due.push(Due {
                routine: routine.clone(),
                at_ms: routine.since_ms,
            });
        }
    }
    due.sort_by_key(|due| due.at_ms);
    (due, moved)
}

/// Sleeps until the next routine is due, or something changed, and hands
/// over every routine whose time has come. It writes the list before it
/// hands them over, so the file, which another process reads, already
/// counts each run.
fn watch(shared: &Shared, due: &impl Fn(Due)) {
    loop {
        let mut kept = shared.lock();
        let now = (shared.clock.now)();
        let zone = (shared.clock.zone)();
        let (ready, moved) = advance(&mut kept, now, &zone);
        if moved {
            if let Err(e) = write(&shared.path, &kept) {
                eprintln!("trice: the routines could not be written: {e}");
            }
            drop(kept);
            ready.into_iter().for_each(due);
            continue;
        }
        let next = kept.iter().filter_map(|routine| routine.next(&zone)).min();
        let sleep = next.map_or(GLANCE, |next| {
            let ahead = next.as_millisecond() - now.as_millisecond();
            Duration::from_millis(u64::try_from(ahead).unwrap_or(0)).min(GLANCE)
        });
        // The file is read again at the top, after the wait.
        let _ = shared.changed.wait_timeout(kept.waiting(), sleep);
    }
}

/// Routines that came due and wait for the Island, and the one that runs.
/// Two runs of one routine are never at once, and none starts while
/// another runs.
#[derive(Default)]
pub struct Queue {
    waiting: Vec<Due>,
    running: Option<Routine>,
}

impl Queue {
    /// Lines `due` up. A routine that waits already, or runs, is not lined
    /// up twice: only its latest time is kept.
    pub fn push(&mut self, due: Due) {
        if self.running.as_ref() == Some(&due.routine) {
            return;
        }
        self.waiting
            .retain(|waiting| waiting.routine != due.routine);
        self.waiting.push(due);
    }

    /// The routine to run now, if `free` and none runs. Those that waited
    /// more than [`LATE_MS`], or that are no longer kept, are dropped.
    pub fn next(
        &mut self,
        now_ms: i64,
        free: bool,
        kept: impl Fn(&Routine) -> bool,
    ) -> Option<Due> {
        self.waiting
            .retain(|due| now_ms - due.at_ms <= LATE_MS && kept(&due.routine));
        if !free || self.running.is_some() || self.waiting.is_empty() {
            return None;
        }
        let due = self.waiting.remove(0);
        self.running = Some(due.routine.clone());
        Some(due)
    }

    /// The routine that ran is over.
    pub fn finished(&mut self) {
        self.running = None;
    }
}

/// "Tell me my calendar, every weekday at 08:00; Stretch, every hour".
fn listed<'a>(routines: impl Iterator<Item = &'a Routine>) -> String {
    routines
        .map(|r| format!("{}, {}", r.request, r.schedule.words()))
        .collect::<Vec<_>>()
        .join("; ")
}

/// The routines in `path`: none if there is no file yet.
pub fn load(path: &Path) -> Result<Vec<Routine>, String> {
    let json = match std::fs::read_to_string(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.to_string()),
        Ok(json) => json,
    };
    let kept: Vec<Routine> = serde_json::from_str(&json).map_err(|e| e.to_string())?;
    match kept
        .iter()
        .find_map(|routine| routine.schedule.check().err())
    {
        Some(why) => Err(why),
        None => Ok(kept),
    }
}

/// The routines in `path`. A file that cannot be read is moved aside, not
/// written over, so nothing in it is lost.
fn read(path: &Path) -> Vec<Routine> {
    match load(path) {
        Ok(kept) => kept,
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

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicI64, Ordering};
    use std::sync::mpsc;

    use jiff::civil::DateTime;
    use trice_verbs::Day;

    use super::*;

    /// A file of its own for each test: tests run at once, and the clock
    /// may show two of them the same time.
    fn folder() -> PathBuf {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "trice-routines-{}-{}-{}",
            std::process::id(),
            Timestamp::now().as_nanosecond(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("routines.json")
    }

    fn berlin() -> TimeZone {
        TimeZone::get("Europe/Berlin").unwrap()
    }

    /// A clock that shows what the test sets, in Berlin.
    fn clock(now: &Arc<AtomicI64>) -> Clock {
        let now = Arc::clone(now);
        Clock {
            now: Box::new(move || Timestamp::from_millisecond(now.load(Ordering::SeqCst)).unwrap()),
            zone: Box::new(berlin),
        }
    }

    /// The moment `civil` is on Berlin's clocks, in milliseconds.
    fn berlin_ms(civil: &str) -> i64 {
        let civil: DateTime = civil.parse().unwrap();
        berlin().to_timestamp(civil).unwrap().as_millisecond()
    }

    fn weekdays_at(time: &str) -> Schedule {
        let days = vec![Day::Mon, Day::Tue, Day::Wed, Day::Thu, Day::Fri];
        Schedule::at(time, days).unwrap()
    }

    fn routine(request: &str, schedule: Schedule, since: &str) -> Routine {
        Routine {
            request: request.into(),
            schedule,
            since_ms: berlin_ms(since),
        }
    }

    fn ts(civil: &str) -> Timestamp {
        Timestamp::from_millisecond(berlin_ms(civil)).unwrap()
    }

    #[test]
    fn a_routine_due_now_is_handed_over_and_counted_on() {
        let mut kept = vec![routine(
            "Calendar",
            weekdays_at("08:00"),
            "2024-03-07T08:00",
        )];
        // Thursday 07:59: nothing yet.
        let (due, moved) = advance(&mut kept, ts("2024-03-08T07:59"), &berlin());
        assert!(due.is_empty() && !moved);
        // Friday 08:00:20: due, for 08:00.
        let (due, moved) = advance(&mut kept, ts("2024-03-08T08:00:20"), &berlin());
        assert!(moved);
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].at_ms, berlin_ms("2024-03-08T08:00"));
        // It is not handed over twice; the next time is Monday.
        let (due, moved) = advance(&mut kept, ts("2024-03-08T08:00:50"), &berlin());
        assert!(due.is_empty() && !moved);
        assert_eq!(kept[0].next(&berlin()).unwrap(), ts("2024-03-11T08:00"));
    }

    #[test]
    fn a_run_missed_by_less_than_an_hour_runs_once_and_by_more_is_skipped() {
        let calendar = || routine("Calendar", weekdays_at("08:00"), "2024-03-07T08:00");
        // Trice starts at 08:59 after a night off: Friday's run is within
        // the hour, and runs once.
        let mut kept = vec![calendar()];
        let (due, _) = advance(&mut kept, ts("2024-03-08T08:59"), &berlin());
        assert_eq!(due.len(), 1);
        // At 09:01 it is more than an hour late: skipped, and not run
        // later either.
        let mut kept = vec![calendar()];
        let (due, moved) = advance(&mut kept, ts("2024-03-08T09:01"), &berlin());
        assert!(due.is_empty() && moved);
        let (due, _) = advance(&mut kept, ts("2024-03-08T12:00"), &berlin());
        assert!(due.is_empty());
        assert_eq!(kept[0].next(&berlin()).unwrap(), ts("2024-03-11T08:00"));
        // Three days off: one run, the latest, never one for each day.
        let mut kept = vec![routine(
            "Plan",
            Schedule::at("07:00", vec![]).unwrap(),
            "2024-03-01T07:00",
        )];
        let (due, _) = advance(&mut kept, ts("2024-03-04T07:10"), &berlin());
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].at_ms, berlin_ms("2024-03-04T07:00"));
        // An interval: the latest of the runs missed, if that was recent.
        let hourly = Schedule::every(60).unwrap();
        let mut kept = vec![routine("Stretch", hourly, "2024-03-08T08:00")];
        let (due, _) = advance(&mut kept, ts("2024-03-08T12:30"), &berlin());
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].at_ms, berlin_ms("2024-03-08T12:00"));
        assert_eq!(kept[0].next(&berlin()).unwrap(), ts("2024-03-08T13:00"));
        // A clock set back strands nothing.
        let mut kept = vec![routine(
            "Stretch",
            Schedule::every(60).unwrap(),
            "2024-03-08T20:00",
        )];
        let (due, moved) = advance(&mut kept, ts("2024-03-08T10:00"), &berlin());
        assert!(due.is_empty() && moved);
        assert_eq!(kept[0].since_ms, berlin_ms("2024-03-08T10:00"));
    }

    #[test]
    fn the_clocks_changing_hand_a_routine_over_once_at_its_time() {
        // Berlin's clocks go forward at 02:00 on 2024-03-31.
        let mut kept = vec![routine(
            "Plan",
            Schedule::at("02:30", vec![]).unwrap(),
            "2024-03-30T02:30",
        )];
        let (due, _) = advance(&mut kept, ts("2024-03-31T03:00"), &berlin());
        assert!(
            due.is_empty(),
            "02:30 does not exist yet that day, 03:30 is its time"
        );
        let (due, _) = advance(&mut kept, ts("2024-03-31T03:30"), &berlin());
        assert_eq!(due.len(), 1);
        let (due, _) = advance(&mut kept, ts("2024-03-31T05:00"), &berlin());
        assert!(due.is_empty());
        assert_eq!(kept[0].next(&berlin()).unwrap(), ts("2024-04-01T02:30"));
    }

    #[test]
    fn routines_are_kept_stopped_and_survive_a_restart() {
        let now = Arc::new(AtomicI64::new(berlin_ms("2024-03-08T10:00")));
        let path = folder();
        let routines = Routines::start(path.clone(), clock(&now), |_| {});
        let first = routines
            .add("Tell me what is in my calendar", &weekdays_at("08:00"))
            .unwrap();
        assert_eq!(first, ts("2024-03-11T08:00"));
        let hourly = Schedule::every(60).unwrap();
        assert_eq!(
            routines.add("Stretch", &hourly).unwrap(),
            ts("2024-03-08T11:00")
        );
        assert_eq!(
            routines.add("Stretch", &hourly).unwrap_err(),
            "That routine is already kept."
        );
        assert!(routines.add("x", &Schedule::Every { minutes: 5 }).is_err());

        // A second Trice finds them as they were.
        let kept = read(&path);
        assert_eq!(kept.len(), 2);
        assert_eq!(kept[1].request, "Stretch");
        assert_eq!(kept[1].schedule, hourly);
        assert_eq!(kept[1].since_ms, berlin_ms("2024-03-08T10:00"));
        let json = std::fs::read_to_string(&path).unwrap();
        assert!(
            json.contains(r#""kind": "every""#) && json.contains(r#""mon""#),
            "{json}"
        );

        // Words the routines lack, or share, stop nothing and say what is kept.
        let none = routines.forget("dentist").unwrap_err();
        assert!(
            none.starts_with("No routine is about dentist. Kept: Tell me what"),
            "{none}"
        );
        routines.add("Tell me the weather", &hourly).unwrap();
        let several = routines.forget("tell").unwrap_err();
        assert!(
            several.starts_with("Several routines are about tell: "),
            "{several}"
        );
        assert_eq!(read(&path).len(), 3);
        assert_eq!(
            routines.forget("calendar").unwrap().request,
            "Tell me what is in my calendar"
        );
        assert_eq!(
            routines.forget("weather").unwrap().request,
            "Tell me the weather"
        );
        assert!(routines.forget("my routine").is_err());

        // Only the routine kept is taken back, and only while it is kept.
        assert_eq!(routines.take_back("Stretch", &hourly), Ok(true));
        assert_eq!(routines.take_back("Stretch", &hourly), Ok(false));
        assert_eq!(
            routines.forget("stretch").unwrap_err(),
            "No routines are kept."
        );
        assert!(read(&path).is_empty());
    }

    #[test]
    fn only_so_many_routines_are_kept() {
        let now = Arc::new(AtomicI64::new(berlin_ms("2024-03-08T10:00")));
        let routines = Routines::start(folder(), clock(&now), |_| {});
        for n in 0..MOST {
            routines
                .add(&format!("Request {n}"), &Schedule::every(60).unwrap())
                .unwrap();
        }
        let refused = routines
            .add("One more", &Schedule::every(60).unwrap())
            .unwrap_err();
        assert!(
            refused.starts_with("Trice keeps up to 20 routines."),
            "{refused}"
        );
    }

    #[test]
    fn a_file_that_cannot_be_read_is_kept_aside() {
        let path = folder();
        std::fs::write(&path, "[{\"request\": 17").unwrap();
        let now = Arc::new(AtomicI64::new(0));
        let routines = Routines::start(path.clone(), clock(&now), |_| {});
        let aside = path.with_extension("json.bad");
        assert_eq!(
            std::fs::read_to_string(&aside).unwrap(),
            "[{\"request\": 17"
        );
        routines
            .add("Stretch", &Schedule::every(60).unwrap())
            .unwrap();
        assert_eq!(read(&path).len(), 1);
        // A time nobody can keep is as unreadable as broken JSON.
        std::fs::write(
            &path,
            r#"[{"request":"x","schedule":{"kind":"at","time":"99:00","days":["mon"]},"since_ms":0}]"#,
        )
        .unwrap();
        assert!(load(&path).unwrap_err().contains("is not a time of day"));
    }

    #[test]
    fn a_routine_kept_or_stopped_by_another_process_counts_for_the_one_that_hands_over() {
        let now = Arc::new(AtomicI64::new(berlin_ms("2024-03-08T10:00")));
        let (send, due) = mpsc::channel();
        let path = folder();
        let running = Routines::start(path.clone(), clock(&now), move |d| send.send(d).unwrap());
        running.add("Calendar", &weekdays_at("08:00")).unwrap();
        // `trice do` keeps one and stops another in the same file.
        let asked = Routines::open(path.clone(), clock(&now));
        asked.add("Stretch", &Schedule::every(60).unwrap()).unwrap();
        asked.forget("Calendar").unwrap();
        now.store(berlin_ms("2024-03-08T11:00:10"), Ordering::SeqCst);
        running.glance();
        let handed = due.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(handed.routine.request, "Stretch");
        assert!(due.recv_timeout(Duration::from_millis(300)).is_err());
        assert!(!running.keeps(&routine(
            "Calendar",
            weekdays_at("08:00"),
            "2024-03-08T10:00"
        )));
    }

    #[test]
    fn a_change_made_while_another_process_holds_the_list_is_not_lost() {
        let now = Arc::new(AtomicI64::new(berlin_ms("2024-03-08T10:00")));
        let path = folder();
        let running = Routines::open(path.clone(), clock(&now));
        running.add("Calendar", &weekdays_at("08:00")).unwrap();
        // The running Trice is between reading the list and writing it back
        // when `trice do` stops a routine.
        let mut held = running.shared.lock();
        let asked = Routines::open(path.clone(), clock(&now));
        let stopping = thread::spawn(move || asked.forget("Calendar").map(|r| r.request));
        thread::sleep(Duration::from_millis(200));
        assert!(!stopping.is_finished(), "the stop waits for the list");
        held.push(routine(
            "Stretch",
            Schedule::every(60).unwrap(),
            "2024-03-08T10:00",
        ));
        write(&path, &held).unwrap();
        drop(held);
        assert_eq!(stopping.join().unwrap().unwrap(), "Calendar");
        let requests: Vec<String> = read(&path).into_iter().map(|r| r.request).collect();
        assert_eq!(requests, ["Stretch"]);
    }

    #[test]
    fn the_thread_hands_a_routine_over_when_the_clock_reaches_it() {
        let now = Arc::new(AtomicI64::new(berlin_ms("2024-03-08T10:00")));
        let (send, due) = mpsc::channel();
        let path = folder();
        let routines = Routines::start(path.clone(), clock(&now), move |d| send.send(d).unwrap());
        routines
            .add("Stretch", &Schedule::every(60).unwrap())
            .unwrap();
        routines.glance();
        assert!(due.recv_timeout(Duration::from_millis(300)).is_err());

        now.store(berlin_ms("2024-03-08T11:00:10"), Ordering::SeqCst);
        routines.glance();
        let handed = due.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(handed.routine.request, "Stretch");
        assert_eq!(handed.at_ms, berlin_ms("2024-03-08T11:00"));
        assert!(due.recv_timeout(Duration::from_millis(300)).is_err());
        // The file moves on once it is handed over.
        for _ in 0..250 {
            if read(&path)[0].since_ms == handed.at_ms {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(read(&path)[0].since_ms, handed.at_ms);

        // Trice was off for two hours and a half: a second Trice runs the
        // latest run missed, once, as it was 30 minutes ago.
        let later = Arc::new(AtomicI64::new(berlin_ms("2024-03-08T13:30")));
        let (send, due) = mpsc::channel();
        let _again = Routines::start(path.clone(), clock(&later), move |d| send.send(d).unwrap());
        let missed = due.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(missed.at_ms, berlin_ms("2024-03-08T13:00"));
        assert!(due.recv_timeout(Duration::from_millis(500)).is_err());
    }

    #[test]
    fn routines_wait_their_turn_and_never_run_twice_at_once() {
        let calendar = routine("Calendar", weekdays_at("08:00"), "2024-03-07T08:00");
        let stretch = routine("Stretch", Schedule::every(60).unwrap(), "2024-03-08T08:00");
        let due = |routine: &Routine, at: &str| Due {
            routine: routine.clone(),
            at_ms: berlin_ms(at),
        };
        let now = berlin_ms("2024-03-08T09:00:30");
        let all = |_: &Routine| true;
        let mut queue = Queue::default();
        queue.push(due(&calendar, "2024-03-08T08:30"));
        queue.push(due(&stretch, "2024-03-08T09:00"));

        // A gesture runs: nothing starts. Then the sooner one starts, and
        // the other waits for it to end.
        assert_eq!(queue.next(now, false, all), None);
        let first = queue.next(now, true, all).unwrap();
        assert_eq!(first.routine, calendar);
        assert_eq!(queue.next(now, true, all), None);
        // The routine that runs is due again meanwhile: that is not a
        // second run of it.
        queue.push(due(&calendar, "2024-03-08T09:00"));
        queue.finished();
        assert_eq!(queue.next(now, true, all).unwrap().routine, stretch);
        queue.finished();
        assert_eq!(queue.next(now, true, all), None);

        // Due twice while waiting, it runs once, for the later time.
        queue.push(due(&stretch, "2024-03-08T08:00"));
        queue.push(due(&stretch, "2024-03-08T09:00"));
        let once = queue.next(now, true, all).unwrap();
        assert_eq!(once.at_ms, berlin_ms("2024-03-08T09:00"));
        queue.finished();
        assert_eq!(queue.next(now, true, all), None);

        // One that waited more than an hour is skipped, as is one stopped
        // while it waited.
        queue.push(due(&calendar, "2024-03-08T08:00"));
        queue.push(due(&stretch, "2024-03-08T09:00"));
        let later = berlin_ms("2024-03-08T09:30");
        assert_eq!(queue.next(later, true, all).unwrap().routine, stretch);
        queue.finished();
        queue.push(due(&stretch, "2024-03-08T09:00"));
        assert_eq!(queue.next(later, true, |r| *r != stretch), None);
        queue.push(due(&calendar, "2024-03-08T08:00"));
        assert_eq!(queue.next(berlin_ms("2024-03-08T09:01"), true, all), None);
    }
}

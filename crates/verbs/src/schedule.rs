//! When a routine repeats: at a time on chosen days of the week, or every
//! so many minutes. The arithmetic is here, apart from any clock, so it
//! can be tested at any moment and in any time zone.

use jiff::Timestamp;
use jiff::civil::Weekday;
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};

/// The shortest time between two runs of a routine, in minutes: a routine
/// asks the model every time, which costs.
pub const FEWEST_MINUTES: u32 = 15;

/// The longest, in minutes: a week. Longer is a time on one day.
pub const MOST_MINUTES: u32 = 7 * 24 * 60;

/// How far back the days to look for the latest run reach, so a routine
/// kept for a year does not count every day since.
const LOOKBACK_MS: i64 = 8 * 24 * 60 * 60 * 1000;

/// A day of the week.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[allow(missing_docs)]
pub enum Day {
    Mon,
    Tue,
    Wed,
    Thu,
    Fri,
    Sat,
    Sun,
}

impl Day {
    /// All seven, Monday first.
    pub const ALL: [Day; 7] = [
        Day::Mon,
        Day::Tue,
        Day::Wed,
        Day::Thu,
        Day::Fri,
        Day::Sat,
        Day::Sun,
    ];

    const WORKDAYS: [Day; 5] = [Day::Mon, Day::Tue, Day::Wed, Day::Thu, Day::Fri];

    fn of(weekday: Weekday) -> Self {
        match weekday {
            Weekday::Monday => Self::Mon,
            Weekday::Tuesday => Self::Tue,
            Weekday::Wednesday => Self::Wed,
            Weekday::Thursday => Self::Thu,
            Weekday::Friday => Self::Fri,
            Weekday::Saturday => Self::Sat,
            Weekday::Sunday => Self::Sun,
        }
    }

    /// "Monday".
    pub fn name(self) -> &'static str {
        match self {
            Self::Mon => "Monday",
            Self::Tue => "Tuesday",
            Self::Wed => "Wednesday",
            Self::Thu => "Thursday",
            Self::Fri => "Friday",
            Self::Sat => "Saturday",
            Self::Sun => "Sunday",
        }
    }
}

/// When a routine runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Schedule {
    /// At `time` on the user's clock, such as "08:00", on each of `days`.
    At {
        /// Hour and minute, as "08:00".
        time: String,
        /// The days it runs on, Monday first.
        days: Vec<Day>,
    },
    /// Every `minutes` minutes, counted from the last run.
    Every {
        /// How many.
        minutes: u32,
    },
}

impl Schedule {
    /// At `time`, such as "08:00", on `days`; every day when there are none.
    pub fn at(time: &str, mut days: Vec<Day>) -> Result<Self, String> {
        let (hour, minute) = parse_time(time)?;
        days.sort_unstable();
        days.dedup();
        if days.is_empty() {
            days = Day::ALL.to_vec();
        }
        Ok(Self::At {
            time: format!("{hour:02}:{minute:02}"),
            days,
        })
    }

    /// Every `minutes` minutes, from [`FEWEST_MINUTES`] to
    /// [`MOST_MINUTES`].
    pub fn every(minutes: u32) -> Result<Self, String> {
        let schedule = Self::Every { minutes };
        schedule.check().map(|()| schedule)
    }

    /// Whether it can be run as it is, as a file edited by hand might not.
    pub fn check(&self) -> Result<(), String> {
        match self {
            Self::At { time, days } => {
                parse_time(time)?;
                match days.is_empty() {
                    true => Err("A routine needs at least one day.".into()),
                    false => Ok(()),
                }
            }
            Self::Every { minutes } if (FEWEST_MINUTES..=MOST_MINUTES).contains(minutes) => Ok(()),
            Self::Every { .. } => Err(format!(
                "A routine can repeat every {FEWEST_MINUTES} minutes to every {MOST_MINUTES} \
                 minutes (a week), no more often and no less."
            )),
        }
    }

    /// The hour and minute of a routine at a time of day.
    fn clock(&self) -> Option<(i8, i8)> {
        match self {
            Self::At { time, .. } => parse_time(time).ok(),
            Self::Every { .. } => None,
        }
    }

    /// The first run after `after`, in `zone`. A time that does not exist
    /// on a day the clocks go forward runs when the clocks have passed it;
    /// one that happens twice runs the first time.
    pub fn next_after(&self, after: Timestamp, zone: &TimeZone) -> Option<Timestamp> {
        match self {
            Self::Every { minutes } => {
                let step = i64::from(*minutes) * 60_000;
                Timestamp::from_millisecond(after.as_millisecond().checked_add(step)?).ok()
            }
            Self::At { days, .. } => {
                let (hour, minute) = self.clock()?;
                let mut date = zone.to_datetime(after).date();
                // A week and a day: the same weekday comes round once.
                for _ in 0..=7 {
                    if days.contains(&Day::of(date.weekday())) {
                        let at = zone.to_timestamp(date.at(hour, minute, 0, 0)).ok()?;
                        if at > after {
                            return Some(at);
                        }
                    }
                    date = date.tomorrow().ok()?;
                }
                None
            }
        }
    }

    /// The latest run after `since` that is not after `now`, if any.
    pub fn latest(&self, since: Timestamp, now: Timestamp, zone: &TimeZone) -> Option<Timestamp> {
        match self {
            Self::Every { minutes } => {
                let step = i64::from(*minutes) * 60_000;
                let gone = now.as_millisecond().checked_sub(since.as_millisecond())?;
                if gone < step {
                    return None;
                }
                let at = since.as_millisecond().checked_add(gone / step * step)?;
                Timestamp::from_millisecond(at).ok()
            }
            Self::At { .. } => {
                let back = Timestamp::from_millisecond(now.as_millisecond() - LOOKBACK_MS).ok()?;
                let mut at = since.max(back);
                let mut latest = None;
                while let Some(next) = self.next_after(at, zone).filter(|next| *next <= now) {
                    latest = Some(next);
                    at = next;
                }
                latest
            }
        }
    }

    /// When it repeats, in words: "every weekday at 08:00", "every
    /// Monday and Thursday at 09:30", "every 2 hours".
    pub fn words(&self) -> String {
        match self {
            Self::Every { minutes: 60 } => "every hour".into(),
            Self::Every { minutes } if minutes % 60 == 0 => format!("every {} hours", minutes / 60),
            Self::Every { minutes } => format!("every {minutes} minutes"),
            Self::At { time, days } => {
                let on = match days.as_slice() {
                    all if all == Day::ALL => "day".to_owned(),
                    work if work == Day::WORKDAYS => "weekday".to_owned(),
                    [Day::Sat, Day::Sun] => "weekend".to_owned(),
                    some => {
                        let names: Vec<&str> = some.iter().map(|day| day.name()).collect();
                        match names.split_last() {
                            Some((last, first)) if !first.is_empty() => {
                                format!("{} and {last}", first.join(", "))
                            }
                            _ => names.join(""),
                        }
                    }
                };
                format!("every {on} at {time}")
            }
        }
    }
}

/// The hour and minute `time` names, such as "08:00" or "8:05".
fn parse_time(time: &str) -> Result<(i8, i8), String> {
    let wrong = || format!("{time:?} is not a time of day such as 08:00.");
    let (hour, minute) = time.trim().split_once(':').ok_or_else(wrong)?;
    let number = |part: &str| {
        let digits = (1..=2).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit());
        digits.then(|| part.parse::<i8>().ok()).flatten()
    };
    match (number(hour), number(minute)) {
        (Some(hour), Some(minute)) if hour < 24 && minute < 60 => Ok((hour, minute)),
        _ => Err(wrong()),
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::DateTime;

    use super::*;

    fn zone(name: &str) -> TimeZone {
        TimeZone::get(name).unwrap()
    }

    /// The moment `civil` is on the clocks of `zone`.
    fn at(zone: &TimeZone, civil: &str) -> Timestamp {
        zone.to_timestamp(civil.parse::<DateTime>().unwrap())
            .unwrap()
    }

    /// `moment` on the clocks of `zone`, such as "2024-03-11T08:00".
    fn clocks(zone: &TimeZone, moment: Option<Timestamp>) -> String {
        moment
            .unwrap()
            .to_zoned_datetime(zone.clone())
            .strftime("%Y-%m-%dT%H:%M")
            .to_string()
    }

    fn weekdays(time: &str) -> Schedule {
        Schedule::at(time, Day::WORKDAYS.to_vec()).unwrap()
    }

    #[test]
    fn a_time_on_chosen_days_comes_round_on_those_days() {
        let berlin = zone("Europe/Berlin");
        let weekdays = weekdays("08:00");
        let next = |from: &str| clocks(&berlin, weekdays.next_after(at(&berlin, from), &berlin));
        // Friday morning, before and after the time: Friday, then Monday.
        assert_eq!(next("2024-03-08T07:59"), "2024-03-08T08:00");
        assert_eq!(next("2024-03-08T08:00"), "2024-03-11T08:00");
        assert_eq!(next("2024-03-09T12:00"), "2024-03-11T08:00");
        let monday = Schedule::at("9:05", vec![Day::Mon]).unwrap();
        assert_eq!(
            clocks(
                &berlin,
                monday.next_after(at(&berlin, "2024-03-04T09:05"), &berlin)
            ),
            "2024-03-11T09:05"
        );
        let daily = Schedule::at("23:30", vec![]).unwrap();
        assert_eq!(
            clocks(
                &berlin,
                daily.next_after(at(&berlin, "2024-03-08T23:30"), &berlin)
            ),
            "2024-03-09T23:30"
        );
    }

    #[test]
    fn an_interval_counts_from_the_last_run() {
        let utc = TimeZone::UTC;
        let hourly = Schedule::every(60).unwrap();
        let since = at(&utc, "2024-03-08T10:20");
        assert_eq!(
            clocks(&utc, hourly.next_after(since, &utc)),
            "2024-03-08T11:20"
        );
        // Runs missed since are one: the latest of them.
        let now = at(&utc, "2024-03-08T13:45");
        assert_eq!(
            clocks(&utc, hourly.latest(since, now, &utc)),
            "2024-03-08T13:20"
        );
        assert_eq!(
            hourly.latest(since, at(&utc, "2024-03-08T11:19"), &utc),
            None
        );
        assert!(Schedule::every(14).is_err());
        assert!(Schedule::every(15).is_ok());
        assert!(Schedule::every(MOST_MINUTES).is_ok());
        assert!(Schedule::every(MOST_MINUTES + 1).is_err());
    }

    #[test]
    fn the_latest_run_is_the_one_missed_last() {
        let berlin = zone("Europe/Berlin");
        let weekdays = weekdays("08:00");
        let since = at(&berlin, "2024-03-04T08:00");
        // Monday 08:00 was handled; by Thursday noon Tuesday to Thursday
        // were missed, and Thursday's is the one that counts.
        let now = at(&berlin, "2024-03-07T12:00");
        assert_eq!(
            clocks(&berlin, weekdays.latest(since, now, &berlin)),
            "2024-03-07T08:00"
        );
        // Before the next time, nothing is due.
        assert_eq!(
            weekdays.latest(since, at(&berlin, "2024-03-05T07:59"), &berlin),
            None
        );
        // Over a weekend the Friday run is the latest on Sunday.
        let now = at(&berlin, "2024-03-10T20:00");
        assert_eq!(
            clocks(
                &berlin,
                weekdays.latest(at(&berlin, "2024-03-07T08:00"), now, &berlin)
            ),
            "2024-03-08T08:00"
        );
        // A routine kept for a year is not counted day by day.
        let long_ago = at(&berlin, "2023-03-07T08:00");
        assert_eq!(
            clocks(&berlin, weekdays.latest(long_ago, now, &berlin)),
            "2024-03-08T08:00"
        );
    }

    #[test]
    fn the_clocks_changing_neither_skip_nor_repeat_a_run() {
        // Clocks go forward at 02:00 in New York on 2024-03-10: 02:30 does
        // not exist that day, and the run comes when it has passed.
        let york = zone("America/New_York");
        let night = Schedule::at("02:30", vec![]).unwrap();
        let saturday = at(&york, "2024-03-09T02:30");
        let sunday = night.next_after(saturday, &york);
        assert_eq!(clocks(&york, sunday), "2024-03-10T03:30");
        assert_eq!(
            clocks(&york, night.next_after(sunday.unwrap(), &york)),
            "2024-03-11T02:30"
        );
        // Clocks go back at 02:00 on 2024-11-03: 01:30 happens twice and
        // runs once, the first time.
        let early = Schedule::at("01:30", vec![]).unwrap();
        let first = early
            .next_after(at(&york, "2024-11-03T00:00"), &york)
            .unwrap();
        assert_eq!(first, at(&york, "2024-11-03T01:30"));
        let after = early.next_after(first, &york).unwrap();
        assert_eq!(clocks(&york, Some(after)), "2024-11-04T01:30");

        // The same time of day is a different distance on either side of
        // the change, and the days stay put in Berlin, where clocks go
        // forward on 2024-03-31.
        let berlin = zone("Europe/Berlin");
        let morning = Schedule::at("08:00", vec![]).unwrap();
        let before = morning.next_after(at(&berlin, "2024-03-30T09:00"), &berlin);
        let on = morning.next_after(before.unwrap(), &berlin);
        assert_eq!(clocks(&berlin, before), "2024-03-31T08:00");
        assert_eq!(clocks(&berlin, on), "2024-04-01T08:00");
        assert_eq!(
            on.unwrap().as_millisecond() - before.unwrap().as_millisecond(),
            24 * 3_600_000
        );
        let across = at(&berlin, "2024-03-30T08:00");
        assert_eq!(
            before.unwrap().as_millisecond() - across.as_millisecond(),
            23 * 3_600_000
        );

        // An interval is a length of time, whatever the clocks say.
        let hourly = Schedule::every(60).unwrap();
        let before = at(&york, "2024-03-10T01:30");
        let next = hourly.next_after(before, &york).unwrap();
        assert_eq!(clocks(&york, Some(next)), "2024-03-10T03:30");
    }

    #[test]
    fn a_schedule_is_said_in_words() {
        let words = |schedule: Result<Schedule, String>| schedule.unwrap().words();
        assert_eq!(words(Schedule::at("08:00", vec![])), "every day at 08:00");
        assert_eq!(
            words(Schedule::at("8:00", Day::WORKDAYS.to_vec())),
            "every weekday at 08:00"
        );
        assert_eq!(
            words(Schedule::at("10:00", vec![Day::Sun, Day::Sat])),
            "every weekend at 10:00"
        );
        assert_eq!(
            words(Schedule::at("09:00", vec![Day::Mon])),
            "every Monday at 09:00"
        );
        assert_eq!(
            words(Schedule::at(
                "09:30",
                vec![Day::Fri, Day::Mon, Day::Wed, Day::Mon]
            )),
            "every Monday, Wednesday and Friday at 09:30"
        );
        assert_eq!(words(Schedule::every(60)), "every hour");
        assert_eq!(words(Schedule::every(120)), "every 2 hours");
        assert_eq!(words(Schedule::every(90)), "every 90 minutes");
        assert_eq!(words(Schedule::every(15)), "every 15 minutes");
    }

    #[test]
    fn a_time_of_day_is_checked() {
        for wrong in [
            "24:00", "8", "08:60", "8:5:1", "", "ab:cd", "-1:00", "123:00",
        ] {
            let refused = Schedule::at(wrong, vec![]).unwrap_err();
            assert!(
                refused.contains("is not a time of day"),
                "{wrong}: {refused}"
            );
        }
        let hand_edited = Schedule::At {
            time: "99:99".into(),
            days: vec![Day::Mon],
        };
        assert!(hand_edited.check().is_err());
        let no_days = Schedule::At {
            time: "08:00".into(),
            days: vec![],
        };
        assert!(no_days.check().is_err());
    }
}

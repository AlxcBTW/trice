//! Keeps a routine: a request Trice does again at times the user names.

wit_bindgen::generate!({ world: "verb", path: "../../../wit" });

use trice::verb::desktop;

#[derive(serde::Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Day {
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    request: String,
    at: Option<String>,
    days: Option<Vec<Day>>,
    every_minutes: Option<u32>,
}

struct Repeat;

impl Guest for Repeat {
    fn run(input: String) -> Result<String, String> {
        let Input {
            request,
            at,
            days,
            every_minutes,
        } = serde_json::from_str(&input).map_err(|e| {
            format!("Expected {{\"request\": ..., \"at\": ... or \"every_minutes\": ...}}: {e}")
        })?;
        let when = match (at, every_minutes) {
            (Some(time), None) => {
                let days = days.unwrap_or_default().into_iter().map(day).collect();
                desktop::Repeating::At(desktop::DailyAt { time, days })
            }
            (None, Some(minutes)) if days.is_none() => desktop::Repeating::Every(minutes),
            (None, Some(_)) => return Err("Days go with at, not with every_minutes.".into()),
            _ => return Err("Give either at or every_minutes, one of them.".into()),
        };
        let said = desktop::repeat(&request, &when)?;
        let request = request.split_whitespace().collect::<Vec<_>>().join(" ");
        Ok(format!("Routine kept: {request}, {said}."))
    }
}

fn day(day: Day) -> desktop::Day {
    match day {
        Day::Monday => desktop::Day::Monday,
        Day::Tuesday => desktop::Day::Tuesday,
        Day::Wednesday => desktop::Day::Wednesday,
        Day::Thursday => desktop::Day::Thursday,
        Day::Friday => desktop::Day::Friday,
        Day::Saturday => desktop::Day::Saturday,
        Day::Sunday => desktop::Day::Sunday,
    }
}

export!(Repeat);

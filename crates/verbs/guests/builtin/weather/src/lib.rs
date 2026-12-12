//! Looks up the weather at a place: where the place is from Open-Meteo's
//! geocoding, then the weather there from its forecast.

wit_bindgen::generate!({ world: "verb", path: "../../../wit" });

use serde::Deserialize;
use serde::de::DeserializeOwned;
use trice::verb::web;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    place: String,
    days: Option<u8>,
}

/// What the geocoding found; `results` is missing when nothing was.
#[derive(Deserialize)]
struct Found {
    #[serde(default)]
    results: Vec<Place>,
}

#[derive(Deserialize)]
struct Place {
    name: String,
    latitude: f64,
    longitude: f64,
    admin1: Option<String>,
    country: Option<String>,
}

#[derive(Deserialize)]
struct Forecast {
    current: Current,
    daily: Daily,
}

#[derive(Deserialize)]
struct Current {
    time: String,
    temperature_2m: f64,
    weather_code: f64,
    wind_speed_10m: f64,
}

#[derive(Deserialize)]
struct Daily {
    time: Vec<String>,
    weather_code: Vec<Option<f64>>,
    temperature_2m_min: Vec<Option<f64>>,
    temperature_2m_max: Vec<Option<f64>>,
    precipitation_probability_max: Vec<Option<f64>>,
    #[serde(default)]
    sunrise: Vec<Option<String>>,
    #[serde(default)]
    sunset: Vec<Option<String>>,
}

struct Weather;

impl Guest for Weather {
    fn run(input: String) -> Result<String, String> {
        let Input { place, days } = serde_json::from_str(&input)
            .map_err(|e| format!("Expected {{\"place\": ..., \"days\": ...}}: {e}"))?;
        let days = days.unwrap_or(3).clamp(1, 7);
        let found: Found = json(&web::fetch(&format!(
            "https://geocoding-api.open-meteo.com/v1/search?name={}&count=1&format=json",
            encode(place.trim())
        ))?)?;
        let Some(at) = found.results.into_iter().next() else {
            return Err(format!(
                "No place called {place} was found. Ask the user which place they mean."
            ));
        };
        let forecast: Forecast = json(&web::fetch(&format!(
            "https://api.open-meteo.com/v1/forecast?latitude={}&longitude={}\
             &current=temperature_2m,weather_code,wind_speed_10m\
             &daily=weather_code,temperature_2m_min,temperature_2m_max,precipitation_probability_max,\
             sunrise,sunset\
             &timezone=auto&forecast_days={days}",
            at.latitude, at.longitude
        ))?)?;
        Ok(report(&at, &forecast))
    }
}

/// The weather in plain sentences, dates as the model can count them:
/// "Berlin, Germany at 2026-12-12 15:00: 4 °C, overcast, wind 12 km/h.
/// 2026-12-12: 2 to 6 °C, slight rain, 60% chance of precipitation,
/// sunrise 08:12, sunset 15:53."
fn report(at: &Place, forecast: &Forecast) -> String {
    let mut place = at.name.clone();
    for part in [&at.admin1, &at.country].into_iter().flatten() {
        if !place.split(", ").any(|known| known == part) {
            place = format!("{place}, {part}");
        }
    }
    let now = &forecast.current;
    let mut said = format!(
        "{place} at {}: {}, {}, wind {:.0} km/h.",
        now.time.replace('T', " "),
        degrees(now.temperature_2m),
        sky(now.weather_code),
        now.wind_speed_10m
    );
    let daily = &forecast.daily;
    for (i, day) in daily.time.iter().enumerate() {
        let value = |values: &[Option<f64>]| values.get(i).copied().flatten();
        let mut line = format!(" {day}:");
        if let (Some(low), Some(high)) = (
            value(&daily.temperature_2m_min),
            value(&daily.temperature_2m_max),
        ) {
            line.push_str(&format!(" {} to {},", whole(low), degrees(high)));
        }
        if let Some(code) = value(&daily.weather_code) {
            line.push_str(&format!(" {},", sky(code)));
        }
        if let Some(chance) = value(&daily.precipitation_probability_max) {
            line.push_str(&format!(" {chance:.0}% chance of precipitation,"));
        }
        let clock = |times: &[Option<String>]| {
            let at = times.get(i)?.as_deref()?;
            Some(at.split_once('T').map_or(at, |(_, time)| time).to_owned())
        };
        if let (Some(rise), Some(set)) = (clock(&daily.sunrise), clock(&daily.sunset)) {
            line.push_str(&format!(" sunrise {rise}, sunset {set},"));
        }
        if line.ends_with(',') {
            line.pop();
            said.push_str(&line);
            said.push('.');
        }
    }
    said
}

/// A temperature rounded to whole degrees, without a minus before zero.
fn whole(celsius: f64) -> f64 {
    celsius.round() + 0.0
}

fn degrees(celsius: f64) -> String {
    format!("{} °C", whole(celsius))
}

/// The sky as WMO weather code `code` describes it.
fn sky(code: f64) -> &'static str {
    match code as u8 {
        0 => "clear sky",
        1 => "mainly clear",
        2 => "partly cloudy",
        3 => "overcast",
        45 => "fog",
        48 => "depositing rime fog",
        51 => "light drizzle",
        53 => "moderate drizzle",
        55 => "dense drizzle",
        56 => "light freezing drizzle",
        57 => "dense freezing drizzle",
        61 => "slight rain",
        63 => "moderate rain",
        65 => "heavy rain",
        66 => "light freezing rain",
        67 => "heavy freezing rain",
        71 => "slight snowfall",
        73 => "moderate snowfall",
        75 => "heavy snowfall",
        77 => "snow grains",
        80 => "slight rain showers",
        81 => "moderate rain showers",
        82 => "violent rain showers",
        85 => "slight snow showers",
        86 => "heavy snow showers",
        95 => "thunderstorm",
        96 => "thunderstorm with slight hail",
        97 => "heavy thunderstorm",
        99 => "thunderstorm with heavy hail",
        _ => "unknown weather",
    }
}

fn json<T: DeserializeOwned>(text: &str) -> Result<T, String> {
    serde_json::from_str(text).map_err(|e| format!("Open-Meteo answered unexpectedly: {e}"))
}

/// `text` as it may stand in a query: everything but letters, digits and
/// `-._~` percent-encoded, byte by byte.
fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(b).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

export!(Weather);

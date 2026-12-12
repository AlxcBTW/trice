//! Converts an amount between currencies at the day's reference rate, from
//! Frankfurter, which blends the rates central banks publish.

wit_bindgen::generate!({ world: "verb", path: "../../../wit" });

use serde::Deserialize;
use trice::verb::web;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    amount: Option<f64>,
    from: String,
    to: String,
}

#[derive(Deserialize)]
struct Rate {
    date: String,
    rate: f64,
}

struct Exchange;

impl Guest for Exchange {
    fn run(input: String) -> Result<String, String> {
        let Input { amount, from, to } = serde_json::from_str(&input).map_err(|e| {
            format!("Expected {{\"amount\": ..., \"from\": ..., \"to\": ...}}: {e}")
        })?;
        // Adding 0.0 turns -0 into 0, which nobody writes.
        let amount = amount.unwrap_or(1.0) + 0.0;
        if !amount.is_finite() {
            return Err("The amount has to be a number.".into());
        }
        let (from, to) = (code(&from)?, code(&to)?);
        let body = web::fetch(&format!(
            "https://api.frankfurter.dev/v2/rate/{}/{}",
            from.to_lowercase(),
            to.to_lowercase()
        ))
        .map_err(|e| match said(&e) {
            // Frankfurter says what was wrong, such as "invalid currency: XYZ".
            Some(said) => format!("Frankfurter: {said}."),
            None => e,
        })?;
        let Rate { date, rate } = serde_json::from_str(&body)
            .map_err(|e| format!("Frankfurter sent something unexpected: {e}"))?;
        if !(amount * rate).is_finite() {
            return Err("The amount is too large to convert.".into());
        }
        Ok(report(amount, &from, &to, rate, &date))
    }
}

/// The message in Frankfurter's answer to a request it refused, such as
/// `{"status":422,"message":"invalid currency: XYZ"}`, which `fetch`
/// passes on after the status.
fn said(error: &str) -> Option<String> {
    let body = &error[error.find('{')?..];
    let refused: serde_json::Value = serde_json::from_str(body).ok()?;
    refused["message"].as_str().map(str::to_owned)
}

export!(Exchange);

/// `text` as a currency code: three letters, in capitals.
fn code(text: &str) -> Result<String, String> {
    let code = text.trim().to_uppercase();
    match code.len() == 3 && code.chars().all(|c| c.is_ascii_uppercase()) {
        true => Ok(code),
        false => Err(format!(
            "{text} is not a currency code; use three letters, such as USD or EUR."
        )),
    }
}

/// "100 USD is 92.39 EUR at the reference rate of 2026-12-12 (1 USD = 0.92393 EUR)."
fn report(amount: f64, from: &str, to: &str, rate: f64, date: &str) -> String {
    let rate_text = significant(rate);
    if amount == 1.0 {
        return format!("1 {from} is {rate_text} {to} at the reference rate of {date}.");
    }
    format!(
        "{} {from} is {} {to} at the reference rate of {date} (1 {from} = {rate_text} {to}).",
        grouped(&amount.to_string()),
        money(amount * rate)
    )
}

/// An amount of money: two decimals, or more when it is less than a cent,
/// such as a dollar in bitcoin.
fn money(value: f64) -> String {
    match value.abs() >= 0.01 || value == 0.0 {
        true => grouped(&format!("{value:.2}")),
        false => significant(value),
    }
}

/// A rate: up to six significant digits, without trailing zeros.
fn significant(value: f64) -> String {
    if value == 0.0 {
        return "0".into();
    }
    let digits = 6 - (value.abs().log10().floor() as i32 + 1);
    let shown = format!("{value:.*}", digits.max(0) as usize);
    let shown = match shown.contains('.') {
        true => shown.trim_end_matches('0').trim_end_matches('.').to_owned(),
        false => shown,
    };
    grouped(&shown)
}

/// Thousands separated by commas: "1,234,567.89".
fn grouped(number: &str) -> String {
    let (sign, number) = match number.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", number),
    };
    let (whole, fraction) = number
        .split_once('.')
        .map_or((number, None), |(w, f)| (w, Some(f)));
    let mut out = String::new();
    for (i, digit) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    match fraction {
        Some(fraction) => format!("{sign}{out}.{fraction}"),
        None => format!("{sign}{out}"),
    }
}

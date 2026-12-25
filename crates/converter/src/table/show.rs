//! A cell as text, for CSV and JSON.

use super::model::{Cell, Value, civil_from_days};

/// Excel keeps 15 significant digits; a double keeps about 15 to 17.
pub const SAFE_DIGITS: usize = 15;

/// Digits that carry a value: no sign, point, exponent, or zeros at either end.
pub fn significant_digits(token: &str) -> usize {
    let mantissa = token.split(['e', 'E']).next().unwrap_or("");
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    digits.trim_matches('0').len()
}

/// A decimal or exponent number a double holds without changing its digits.
pub fn exact_float(token: &str) -> Option<f64> {
    let value: f64 = token.parse().ok()?;
    (value.is_finite() && significant_digits(token) <= SAFE_DIGITS).then_some(value)
}

pub fn float_text(f: f64) -> String {
    if f.fract() == 0.0 && f.abs() < 1e15 {
        format!("{}", f as i64)
    } else {
        format!("{f}")
    }
}

fn milliseconds(millis: u32) -> String {
    if millis == 0 {
        return String::new();
    }
    format!(".{millis:03}").trim_end_matches('0').to_string()
}

pub fn clock_text(millis: u32) -> String {
    let (h, m) = (millis / 3_600_000, millis / 60_000 % 60);
    let (s, ms) = (millis / 1000 % 60, millis % 1000);
    format!("{h:02}:{m:02}:{s:02}{}", milliseconds(ms))
}

/// Durations count hours past 24 (`36:05:07`).
pub fn duration_text(millis: i64) -> String {
    let sign = if millis < 0 { "-" } else { "" };
    let total = millis.unsigned_abs();
    let (h, m) = (total / 3_600_000, total / 60_000 % 60);
    let (s, ms) = (total / 1000 % 60, (total % 1000) as u32);
    format!("{sign}{h}:{m:02}:{s:02}{}", milliseconds(ms))
}

/// A date alone, or with the time of day, as ISO 8601.
pub fn date_text(days: i64, millis: u32) -> String {
    let (year, month, day) = civil_from_days(days);
    let date = format!("{year:04}-{month:02}-{day:02}");
    if millis == 0 {
        date
    } else {
        format!("{date}T{}", clock_text(millis))
    }
}

/// Integer digits and decimals of a format that only counts zeros: `00000`,
/// `0.00`.
pub fn zero_format(code: &str) -> Option<(usize, usize)> {
    let (whole, decimals) = code.split_once('.').unwrap_or((code, ""));
    let zeros = |s: &str| s.bytes().all(|b| b == b'0');
    (!whole.is_empty() && zeros(whole) && zeros(decimals)).then_some((whole.len(), decimals.len()))
}

/// The number the way its format writes it, when that keeps every digit.
fn padded(cell: &Cell) -> Option<String> {
    let (width, decimals) = zero_format(cell.format.as_deref()?)?;
    let text = match cell.value {
        Value::Int(n) if n >= 0 && decimals == 0 => format!("{n:0width$}"),
        Value::Int(n) if n >= 0 && n.unsigned_abs() < 1 << 53 => {
            format!("{:0width$}.{}", n, "0".repeat(decimals))
        }
        Value::Number(f) if f.is_finite() && f >= 0.0 => {
            let total = width + usize::from(decimals > 0) + decimals;
            let text = format!("{f:0total$.decimals$}");
            if text.parse::<f64>().ok()? != f {
                return None;
            }
            text
        }
        _ => return None,
    };
    Some(text)
}

pub fn plain(value: &Value) -> String {
    match value {
        Value::Empty => String::new(),
        Value::Text(s) | Value::Error(s) | Value::Unsaved(s) => s.clone(),
        Value::Int(n) => n.to_string(),
        Value::Number(f) => float_text(*f),
        Value::Bool(b) => b.to_string(),
        Value::Date { days, millis } => date_text(*days, *millis),
        Value::Clock(millis) => clock_text(*millis),
        Value::Time(millis) => duration_text(*millis),
    }
}

/// What the cell shows. A number written with zeros in front or behind keeps
/// them; nothing else about its format changes a digit.
pub fn shown(cell: &Cell) -> String {
    padded(cell).unwrap_or_else(|| plain(&cell.value))
}

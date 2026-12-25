//! A workbook, whichever format it came from.

use std::sync::Arc;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Workbook {
    pub sheets: Vec<Sheet>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sheet {
    pub name: String,
    pub hidden: bool,
    /// The first row names the columns: CSV and JSON come this way, a
    /// spreadsheet says for itself.
    pub header: bool,
    pub rows: Vec<Vec<Cell>>,
    /// In characters, where the source says.
    pub widths: Vec<Option<f32>>,
    /// First row, first column, last row, last column.
    pub merges: Vec<[u32; 4]>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cell {
    pub value: Value,
    /// How a number is shown, in Excel's notation.
    pub format: Option<Arc<str>>,
    /// Without the leading `=`. The value is its saved result.
    pub formula: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Value {
    #[default]
    Empty,
    Text(String),
    /// A whole number, which a double might not hold.
    Int(i64),
    Number(f64),
    Bool(bool),
    Date {
        /// Since 1 January 1970.
        days: i64,
        millis: u32,
    },
    /// A time of day, in milliseconds since midnight.
    Clock(u32),
    /// A length of time, in milliseconds.
    Time(i64),
    Error(String),
    /// A formula with no saved result, standing as its own text.
    Unsaved(String),
}

impl Cell {
    pub fn of(value: Value) -> Self {
        Self {
            value,
            ..Self::default()
        }
    }

    pub fn text(text: impl Into<String>) -> Self {
        Self::of(Value::Text(text.into()))
    }

    pub fn is_empty(&self) -> bool {
        self.value == Value::Empty && self.formula.is_none()
    }

    pub fn is_number(&self) -> bool {
        matches!(self.value, Value::Int(_) | Value::Number(_))
    }
}

pub const MILLIS_PER_DAY: i64 = 86_400_000;

/// Days since 1970-01-01 of a calendar date.
pub fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Year, month and day of a count of days since 1970-01-01.
pub fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// Excel counts days from 1900, and wrongly has a 29 February in 1900, so
/// that every day before March has a serial one lower than the count of
/// days since 1970 plus 25 569.
const SERIAL_OF_1970: i64 = 25_569;
const FIRST_MARCH_1900: i64 = -25_508;

pub fn serial_days(days: i64) -> i64 {
    if days < FIRST_MARCH_1900 {
        days + SERIAL_OF_1970 - 1
    } else {
        days + SERIAL_OF_1970
    }
}

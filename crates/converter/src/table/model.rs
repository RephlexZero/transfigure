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
    pub formula: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Value {
    #[default]
    Empty,
    Text(String),
    Number(f64),
    Bool(bool),
    Date {
        /// Since 1 January 1970.
        days: i64,
        millis: u32,
    },
    /// A length of time, in milliseconds.
    Time(i64),
    Error(String),
}

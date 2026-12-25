//! XLSX, XLS and XLSB through calamine, with the number formats, merges and
//! widths that it leaves for us to find.

use std::collections::HashMap;
use std::io::Cursor;
use std::sync::Arc;

use calamine::{
    Data, Dimensions, HorizontalAlignment, Range, Reader, SheetType, SheetVisible, Sheets, Style,
    StyleRange, TextRotation, VerticalAlignment,
};

use formats::{Code, Fault, Note};

use super::model::{Cell, MILLIS_PER_DAY, Sheet, Value, Workbook, days_from_civil};
use super::xls;
use super::xlsx::{self, Widths};

/// A workbook read, with what to say about it.
#[derive(Default)]
pub struct Read {
    pub book: Workbook,
    pub notes: Vec<Note>,
    /// What the source has that the model has no place for. Said only when
    /// the result is a spreadsheet.
    pub dropped: Vec<String>,
}

/// Where the number formats of a sheet come from.
enum Formats {
    Styles(StyleRange),
    Records(HashMap<(u32, u32), Arc<str>>),
    Unknown,
}

pub fn date_value(d: &calamine::ExcelDateTime) -> Value {
    if d.is_duration() {
        return Value::Time((d.as_f64() * MILLIS_PER_DAY as f64).round() as i64);
    }
    let (year, month, day, hour, minute, second, milli) = d.to_ymd_hms_milli();
    let millis = ((u32::from(hour) * 60 + u32::from(minute)) * 60 + u32::from(second)) * 1000
        + u32::from(milli);
    if d.as_f64() < 1.0 {
        Value::Clock(millis)
    } else {
        let days = days_from_civil(i64::from(year), i64::from(month), i64::from(day));
        Value::Date { days, millis }
    }
}

/// `2024-02-29` or `2024-02-29T10:00:00`, as an XLSX file may store a date.
fn iso_date(text: &str) -> Option<Value> {
    let (date, time) = text.split_once('T').unwrap_or((text, "00:00:00"));
    let mut parts = date.splitn(3, '-').map(|p| p.parse::<i64>().ok());
    let (year, month, day) = (parts.next()??, parts.next()??, parts.next()??);
    let mut clock = time.trim_end_matches('Z').splitn(3, ':');
    let hours: i64 = clock.next()?.parse().ok()?;
    let minutes: i64 = clock.next().unwrap_or("0").parse().ok()?;
    let seconds: f64 = clock.next().unwrap_or("0").parse().ok()?;
    let millis = ((hours * 60 + minutes) * 60) * 1000 + (seconds * 1000.0).round() as i64;
    if !(1..=12).contains(&month) {
        return None;
    }
    Some(Value::Date {
        days: days_from_civil(year, month, day),
        millis: u32::try_from(millis).ok()?,
    })
}

fn value_of(data: &Data) -> Value {
    match data {
        Data::Empty => Value::Empty,
        Data::String(s) => Value::Text(s.clone()),
        Data::Int(n) => Value::Int(*n),
        Data::Float(f) if f.fract() == 0.0 && f.abs() < 1e15 => Value::Int(*f as i64),
        Data::Float(f) => Value::Number(*f),
        Data::Bool(b) => Value::Bool(*b),
        Data::DateTime(d) => date_value(d),
        Data::DateTimeIso(s) => iso_date(s).unwrap_or_else(|| Value::Text(s.clone())),
        Data::DurationIso(s) => Value::Text(s.clone()),
        Data::Error(e) => Value::Error(e.to_string()),
    }
}

pub fn read(input: &[u8]) -> Result<Read, Fault> {
    let mut book = calamine::open_workbook_auto_from_rs(Cursor::new(input))
        .map_err(|_| "This spreadsheet couldn’t be opened. It may be damaged.".to_string())?;
    let listed: Vec<(String, bool)> = book
        .sheets_metadata()
        .iter()
        .filter(|s| s.typ == SheetType::WorkSheet)
        .map(|s| (s.name.clone(), s.visible == SheetVisible::Visible))
        .collect();
    let is_xlsx = matches!(book, Sheets::Xlsx(_));
    let records = matches!(book, Sheets::Xls(_))
        .then(|| xls::scan(input))
        .flatten();
    let widths = if is_xlsx {
        xlsx::widths(input)
    } else {
        HashMap::new()
    };
    let mut read = Read::default();
    let mut unsaved = 0;
    let mut styled = records
        .as_ref()
        .is_some_and(|r| r.values().any(|sheet| sheet.dressed));
    let mut interned: HashMap<String, Arc<str>> = HashMap::new();
    for (name, visible) in &listed {
        let range = book
            .worksheet_range(name)
            .map_err(|_| format!("The sheet “{name}” couldn’t be read."))?;
        let formulas = book.worksheet_formula(name).unwrap_or_default();
        let merges = merged(&mut book, name);
        let formats = match &mut book {
            Sheets::Xlsx(xlsx) => xlsx
                .worksheet_style(name)
                .map(|styles| {
                    styled |= styles.cells().any(|(_, _, s)| dressed(s));
                    Formats::Styles(styles)
                })
                .unwrap_or(Formats::Unknown),
            Sheets::Xls(_) => records
                .as_ref()
                .and_then(|r| r.get(name))
                .map_or(Formats::Unknown, |s| Formats::Records(s.formats.clone())),
            _ => Formats::Unknown,
        };
        let columns = match (&records, widths.get(name)) {
            (_, Some(w)) => w.clone(),
            (Some(r), _) => r.get(name).map(|s| s.widths.clone()).unwrap_or_default(),
            _ => Vec::new(),
        };
        let mut sheet = Sheet {
            name: name.clone(),
            hidden: !visible,
            ..Sheet::default()
        };
        let (count, origin) = lay_out(&mut sheet, &range, &formulas, &formats, &mut interned);
        unsaved += count;
        place(&mut sheet, origin, &merges, &columns);
        read.book.sheets.push(sheet);
    }
    if unsaved > 0 {
        read.notes.push(Note::new(Code::FormulasUnknown));
    }
    if styled {
        read.dropped.push("fonts, colours and borders".into());
    }
    if is_xlsx {
        read.dropped
            .extend(xlsx::left_behind(input).into_iter().map(String::from));
    }
    if matches!(book, Sheets::Xls(_)) && records.is_none() {
        read.dropped.push("number formats".into());
    }
    if matches!(book, Sheets::Xlsb(_)) {
        read.dropped.push("number formats".into());
    }
    Ok(read)
}

/// Whether a cell is dressed in more than its number format: bold, colour,
/// fill, borders or alignment. Black text and a plain alignment are how every
/// cell starts out, and some programs write them out in full.
fn dressed(style: &Style) -> bool {
    let font = style.font.as_ref().is_some_and(|f| {
        f.is_bold()
            || f.is_italic()
            || f.has_underline()
            || f.has_strikethrough()
            || f.color.is_some_and(|c| !c.is_black())
    });
    let aligned = style.alignment.as_ref().is_some_and(|a| {
        a.horizontal != HorizontalAlignment::General
            || a.vertical != VerticalAlignment::Bottom
            || !matches!(
                a.text_rotation,
                TextRotation::None | TextRotation::Degrees(0)
            )
            || a.wrap_text
            || a.indent.is_some_and(|i| i > 0)
            || a.shrink_to_fit
    });
    font || aligned
        || style.fill.as_ref().is_some_and(|f| f.is_visible())
        || style
            .borders
            .as_ref()
            .is_some_and(|b| b.has_visible_borders())
}

fn merged(book: &mut Sheets<Cursor<&[u8]>>, name: &str) -> Vec<Dimensions> {
    match book {
        Sheets::Xlsx(xlsx) => xlsx.merge_cells_by_sheet_name(name).unwrap_or_default(),
        Sheets::Xls(xls) => xls.merge_cells_by_sheet_name(name).unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn format_of(
    formats: &Formats,
    at: (u32, u32),
    interned: &mut HashMap<String, Arc<str>>,
) -> Option<Arc<str>> {
    let code: &str = match formats {
        Formats::Styles(styles) => styles
            .get(at)?
            .number_format
            .as_ref()
            .map(|f| f.format_code.as_str())?,
        Formats::Records(map) => return map.get(&at).cloned(),
        Formats::Unknown => return None,
    };
    if code.eq_ignore_ascii_case("general") {
        return None;
    }
    Some(
        interned
            .entry(code.to_string())
            .or_insert_with(|| code.into())
            .clone(),
    )
}

/// The cells of a sheet, laid out from its first cell, whether that holds a
/// value or only a formula. Returns how many formulas had no saved result,
/// which stand as their text, and where the first cell was.
fn lay_out(
    sheet: &mut Sheet,
    values: &Range<Data>,
    formulas: &Range<String>,
    formats: &Formats,
    interned: &mut HashMap<String, Arc<str>>,
) -> (usize, (u32, u32)) {
    let starts = [values.start(), formulas.start()].into_iter().flatten();
    let ends = [values.end(), formulas.end()].into_iter().flatten();
    let first = starts.reduce(|a, b| (a.0.min(b.0), a.1.min(b.1)));
    let last = ends.reduce(|a, b| (a.0.max(b.0), a.1.max(b.1)));
    let (Some((first_row, first_col)), Some((last_row, last_col))) = (first, last) else {
        return (0, (0, 0));
    };
    let (height, width) = (last_row - first_row + 1, last_col - first_col + 1);
    let mut rows = vec![vec![Cell::default(); width as usize]; height as usize];
    if let Some((row0, col0)) = values.start() {
        for (r, c, data) in values.cells() {
            let at = (row0 + r as u32, col0 + c as u32);
            let mut cell = Cell::of(value_of(data));
            if !matches!(
                cell.value,
                Value::Text(_) | Value::Empty | Value::Bool(_) | Value::Error(_)
            ) {
                cell.format = format_of(formats, at, interned);
            }
            rows[(at.0 - first_row) as usize][(at.1 - first_col) as usize] = cell;
        }
    }
    let mut unsaved = 0;
    if let Some((row0, col0)) = formulas.start() {
        for (r, c, formula) in formulas.cells().filter(|(_, _, f)| !f.is_empty()) {
            let slot = &mut rows[(row0 + r as u32 - first_row) as usize]
                [(col0 + c as u32 - first_col) as usize];
            let text = formula.trim_start_matches('=');
            if slot.value == Value::Empty {
                unsaved += 1;
                *slot = Cell::of(Value::Unsaved(format!("={text}")));
            } else {
                slot.formula = Some(text.to_string());
            }
        }
    }
    trim(&mut rows);
    sheet.rows = rows;
    (unsaved, (first_row, first_col))
}

/// Merges and widths, moved to the sheet's own corner.
fn place(sheet: &mut Sheet, origin: (u32, u32), merges: &[Dimensions], columns: &Widths) {
    let (row0, col0) = origin;
    let height = sheet.rows.len() as u32;
    let width = sheet.rows.iter().map(Vec::len).max().unwrap_or(0) as u32;
    sheet.merges = merges
        .iter()
        .filter(|m| m.start.0 >= row0 && m.start.1 >= col0)
        .map(|m| {
            [
                m.start.0 - row0,
                m.start.1 - col0,
                m.end.0 - row0,
                m.end.1 - col0,
            ]
        })
        .filter(|m| m[0] < height && m[1] < width)
        .collect();
    let mut widths = vec![None; width as usize];
    for (first, last, chars) in columns {
        for col in (*first).max(col0)..=(*last).min(col0 + width.saturating_sub(1)) {
            widths[(col - col0) as usize] = Some(*chars);
        }
    }
    if widths.iter().any(Option::is_some) {
        sheet.widths = widths;
    }
}

/// Drop trailing empty rows and columns.
fn trim(rows: &mut Vec<Vec<Cell>>) {
    while rows.last().is_some_and(|r| r.iter().all(Cell::is_empty)) {
        rows.pop();
    }
    let width = rows
        .iter()
        .map(|r| r.iter().rposition(|c| !c.is_empty()).map_or(0, |i| i + 1))
        .max()
        .unwrap_or(0);
    for r in rows.iter_mut() {
        r.truncate(width);
    }
}

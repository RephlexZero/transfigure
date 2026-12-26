//! A workbook as an XLSX file: dates are dates, formulas carry their saved
//! results, and numbers keep the way they are shown.

use std::collections::HashMap;

use rust_xlsxwriter::{
    DocProperties, ExcelDateTime, Format, Formula, Workbook, Worksheet, XlsxError,
};

use formats::{Code, Fault, Note};

use super::model::{Cell, MILLIS_PER_DAY, Sheet, Value, serial_days};
use super::show::{float_text, plain};

/// Larger whole numbers show wrong in Excel, so they go in as text.
const MAX_EXACT_INT: u64 = 999_999_999_999_999;

const EXCEL_NAME_LIMIT: usize = 31;

fn truncate_utf16(text: &str, limit: usize) -> String {
    let mut used = 0;
    text.chars()
        .take_while(|c| {
            used += c.len_utf16();
            used <= limit
        })
        .collect()
}

fn clean_sheet_name(name: &str, number: usize) -> String {
    let replaced: String = name
        .chars()
        .map(|c| {
            if matches!(c, '[' | ']' | ':' | '*' | '?' | '/' | '\\') || c.is_control() {
                '-'
            } else {
                c
            }
        })
        .collect();
    let cut = truncate_utf16(replaced.trim(), EXCEL_NAME_LIMIT);
    let trimmed = cut.trim_matches(|c: char| c == '\'' || c.is_whitespace());
    if trimmed.is_empty() {
        format!("Sheet{number}")
    } else {
        trimmed.to_string()
    }
}

/// Excel sheet names: at most 31 characters, none of `[]:*?/\`, no
/// apostrophe at either end, and different from each other whatever the case.
fn excel_sheet_names(sheets: &[&Sheet]) -> Vec<String> {
    let mut taken = vec!["history".to_string()];
    let mut names = Vec::new();
    for (i, sheet) in sheets.iter().enumerate() {
        let base = clean_sheet_name(&sheet.name, i + 1);
        let mut name = base.clone();
        let mut n = 2;
        while taken.contains(&name.to_lowercase()) {
            let suffix = format!(" ({n})");
            let room = EXCEL_NAME_LIMIT - suffix.len();
            name = format!("{}{suffix}", truncate_utf16(&base, room).trim_end());
            n += 1;
        }
        taken.push(name.to_lowercase());
        names.push(name);
    }
    names
}

/// A date or time as Excel counts it, in days.
fn serial(value: &Value) -> Option<f64> {
    let day = MILLIS_PER_DAY as f64;
    match value {
        Value::Date { days, millis } => {
            let whole = serial_days(*days);
            (whole >= 1).then(|| whole as f64 + f64::from(*millis) / day)
        }
        Value::Clock(millis) => Some(f64::from(*millis) / day),
        Value::Time(millis) => Some(*millis as f64 / day),
        _ => None,
    }
}

fn default_format(value: &Value) -> Option<&'static str> {
    let fraction = |millis: u32| !millis.is_multiple_of(1000);
    Some(match value {
        Value::Date { millis, .. } if *millis == 0 => "yyyy-mm-dd",
        Value::Date { millis, .. } if fraction(*millis) => "yyyy-mm-dd hh:mm:ss.000",
        Value::Date { .. } => "yyyy-mm-dd hh:mm:ss",
        Value::Clock(millis) if fraction(*millis) => "hh:mm:ss.000",
        Value::Clock(_) => "hh:mm:ss",
        Value::Time(millis) if millis % 1000 != 0 => "[h]:mm:ss.000",
        Value::Time(_) => "[h]:mm:ss",
        _ => return None,
    })
}

/// The saved result of a formula, as the XML wants it.
fn result_text(cell: &Cell) -> Option<String> {
    Some(match &cell.value {
        Value::Bool(b) => b.to_string().to_uppercase(),
        Value::Text(t) if t.parse::<f64>().is_ok() => return None,
        Value::Int(_) | Value::Number(_) | Value::Text(_) | Value::Error(_) | Value::Unsaved(_) => {
            plain(&cell.value)
        }
        other => float_text(serial(other)?).replace("e", "E"),
    })
}

struct Writer<'a> {
    formats: HashMap<(String, bool), Format>,
    big: Vec<String>,
    early: Vec<String>,
    lost: &'a mut Vec<String>,
}

impl Writer<'_> {
    fn format(&mut self, code: Option<&str>, bold: bool) -> Option<Format> {
        if code.is_none() && !bold {
            return None;
        }
        let key = (code.unwrap_or_default().to_string(), bold);
        let made = self.formats.entry(key).or_insert_with(|| {
            let mut format = Format::new();
            if let Some(code) = code {
                format = format.set_num_format(code);
            }
            if bold {
                format = format.set_bold();
            }
            format
        });
        Some(made.clone())
    }

    fn cell(
        &mut self,
        sheet: &mut Worksheet,
        at: (u32, u16),
        cell: &Cell,
        bold: bool,
    ) -> Result<(), XlsxError> {
        let (row, col) = at;
        let code = cell
            .format
            .as_deref()
            .or_else(|| default_format(&cell.value));
        let format = self.format(code, bold && matches!(cell.value, Value::Text(_)));
        let with = |format: &Option<Format>| format.clone().unwrap_or_default();
        if let Some(formula) = &cell.formula {
            if let Some(result) = result_text(cell) {
                let formula = Formula::new(formula).set_result(result);
                sheet.write_formula_with_format(row, col, formula, &with(&format))?;
                return Ok(());
            }
            self.lost.push(formula.clone());
        }
        match &cell.value {
            Value::Empty => {
                if let Some(format) = &format {
                    sheet.write_blank(row, col, format)?;
                }
            }
            Value::Text(s) | Value::Unsaved(s) => {
                sheet.write_string_with_format(row, col, s, &with(&format))?;
            }
            Value::Int(n) if n.unsigned_abs() > MAX_EXACT_INT => {
                self.big.push(n.to_string());
                sheet.write_string(row, col, n.to_string())?;
            }
            Value::Int(n) => {
                sheet.write_number_with_format(row, col, *n as f64, &with(&format))?;
            }
            Value::Number(f) if f.is_finite() => {
                sheet.write_number_with_format(row, col, *f, &with(&format))?;
            }
            Value::Number(f) => {
                sheet.write_string(row, col, f.to_string())?;
            }
            Value::Bool(b) => {
                sheet.write_boolean_with_format(row, col, *b, &with(&format))?;
            }
            Value::Error(e) => {
                let formula = Formula::new(e).set_result(e);
                sheet.write_formula_with_format(row, col, formula, &with(&format))?;
            }
            value => match serial(value) {
                Some(n) => {
                    sheet.write_number_with_format(row, col, n, &with(&format))?;
                }
                None => {
                    self.early.push(plain(value));
                    sheet.write_string(row, col, plain(value))?;
                }
            },
        }
        Ok(())
    }
}

fn failed(e: XlsxError) -> Fault {
    Fault::from(format!("XLSX error: {e}"))
}

pub fn write(sheets: &[&Sheet]) -> Result<(Vec<u8>, Vec<Note>), Fault> {
    let mut book = Workbook::new();
    // It would write down the time, and the same file would never come out
    // the same twice.
    let day = ExcelDateTime::from_ymd(1980, 1, 1).map_err(failed)?;
    book.set_properties(&DocProperties::new().set_creation_datetime(&day));
    let mut lost = Vec::new();
    let mut writer = Writer {
        formats: HashMap::new(),
        big: Vec::new(),
        early: Vec::new(),
        lost: &mut lost,
    };
    for (data, name) in sheets.iter().zip(excel_sheet_names(sheets)) {
        let sheet = book.add_worksheet();
        sheet.set_name(&name).map_err(failed)?;
        let inside = |r: u32, c: u32| {
            data.merges.iter().any(|m| {
                (m[0]..=m[2]).contains(&r) && (m[1]..=m[3]).contains(&c) && (r, c) != (m[0], m[1])
            })
        };
        for (r, row) in data.rows.iter().enumerate() {
            let r32 = u32::try_from(r).map_err(|_| Fault::from("Too many rows for XLSX"))?;
            for (c, cell) in row.iter().enumerate() {
                let c16 = u16::try_from(c).map_err(|_| Fault::from("Too many columns for XLSX"))?;
                if inside(r32, u32::from(c16)) {
                    continue;
                }
                writer
                    .cell(sheet, (r32, c16), cell, data.header && r == 0)
                    .map_err(failed)?;
            }
        }
        for m in &data.merges {
            let top_left = data
                .rows
                .get(m[0] as usize)
                .and_then(|row| row.get(m[1] as usize));
            let format = top_left
                .and_then(|c| c.format.as_deref())
                .map(|code| Format::new().set_num_format(code))
                .unwrap_or_default();
            // The cells are already written; this joins them. A merge that
            // overlaps another is not one Excel would accept.
            if sheet
                .merge_range(m[0], m[1] as u16, m[2], m[3] as u16, "", &format)
                .is_ok()
                && let Some(cell) = top_left
            {
                writer
                    .cell(sheet, (m[0], m[1] as u16), cell, data.header && m[0] == 0)
                    .map_err(failed)?;
            }
        }
        if data.header && data.rows.len() > 1 {
            sheet.set_freeze_panes(1, 0).map_err(failed)?;
        }
        sheet.autofit();
        for (c, width) in data.widths.iter().enumerate() {
            if let Some(chars) = width {
                let pixels = (chars * 7.0).round() as u32;
                sheet
                    .set_column_width_pixels(c as u16, pixels.max(1))
                    .map_err(failed)?;
            }
        }
    }
    let (big, early) = (writer.big, writer.early);
    let data = book.save_to_buffer().map_err(failed)?;
    let mut notes = Vec::new();
    if !big.is_empty() {
        notes.push(Note::of(Code::DigitsAsText, big.len(), big));
    }
    if !early.is_empty() {
        notes.push(Note::of(
            Code::FormatsDropped,
            early.len(),
            ["dates before 1900"],
        ));
    }
    if !lost.is_empty() {
        notes.push(Note::of(
            Code::FormulasAsValues,
            lost.len(),
            Vec::<String>::new(),
        ));
    }
    Ok((data, notes))
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Read};

    use super::*;

    #[test]
    fn a_workbook_does_not_say_when_it_was_made() {
        let (book, _) = write(&[&Sheet::default()]).unwrap();
        let mut zip = zip::ZipArchive::new(Cursor::new(book)).unwrap();
        let mut about = String::new();
        let mut file = zip.by_name("docProps/core.xml").unwrap();
        file.read_to_string(&mut about).unwrap();
        assert_eq!(about.matches("1980-01-01T00:00:00Z").count(), 2, "{about}");
        assert_eq!(about.matches("T00:00:00Z").count(), 2);
    }
}

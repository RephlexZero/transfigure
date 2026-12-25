//! Sheets of cells: CSV, TSV, JSON records and spreadsheets.

pub mod model;

#[cfg(feature = "data")]
mod csv;
#[cfg(feature = "data")]
mod json;
#[cfg(feature = "data")]
mod ods;
#[cfg(feature = "data")]
mod read;
#[cfg(feature = "data")]
mod show;
#[cfg(feature = "data")]
mod write_xlsx;
#[cfg(feature = "data")]
mod xls;
#[cfg(feature = "data")]
mod xlsx;

#[cfg(feature = "data")]
pub use convert::convert;
#[cfg(feature = "data")]
pub use json::parse as parse_json;
#[cfg(feature = "data")]
pub use show::exact_float;

#[cfg(feature = "data")]
mod convert {
    use formats::{Code, Fault, Note, Report, names};

    use super::model::{Sheet, Value, Workbook};
    use super::read::Read;
    use super::show::zero_format;
    use super::{csv, json, ods, read, write_xlsx};
    use crate::io::Sink;

    fn read_workbook(input: &[u8], from: &str) -> Result<Read, Fault> {
        let single = |(book, notes): (Workbook, Vec<Note>)| Read {
            book,
            notes,
            dropped: Vec::new(),
        };
        match from {
            "csv" => csv::read(input, None).map(single),
            "tsv" => csv::read(input, Some(b'\t')).map(single),
            "json" => json::read(input).map(single),
            "xlsx" | "xls" | "xlsm" | "xlsb" | "ods" if ods::is_ods(input) => ods::read(input),
            "xlsx" | "xls" | "xlsm" | "xlsb" | "ods" => read::read(input),
            _ => Err(format!("Unsupported table format: {from}").into()),
        }
    }

    /// Leaves out hidden sheets, and says which. A workbook with nothing but
    /// hidden sheets is converted whole.
    fn visible(book: Workbook, report: &mut Report) -> Result<Vec<Sheet>, Fault> {
        let hidden: Vec<&str> = book
            .sheets
            .iter()
            .filter(|s| s.hidden)
            .map(|s| s.name.as_str())
            .collect();
        let all_hidden = hidden.len() == book.sheets.len();
        if all_hidden && !book.sheets.is_empty() {
            report.note(Note::new(Code::AllSheetsHidden));
        } else if !hidden.is_empty() {
            report.note(Note::of(Code::HiddenSheets, hidden.len(), hidden));
        }
        let sheets: Vec<Sheet> = book
            .sheets
            .into_iter()
            .filter(|s| all_hidden || !s.hidden)
            .filter(|s| !s.rows.is_empty())
            .collect();
        if sheets.is_empty() {
            return Err("The spreadsheet is empty".into());
        }
        Ok(sheets)
    }

    /// A column of prices written `12.50` shows every price with its
    /// decimals, in the new workbook.
    fn align_decimals(sheet: &mut Sheet) {
        let width = sheet.rows.iter().map(Vec::len).max().unwrap_or(0);
        for c in 0..width {
            let places = sheet
                .rows
                .iter()
                .skip(1)
                .filter_map(|row| row.get(c))
                .filter(|cell| matches!(cell.value, Value::Number(_)))
                .filter_map(|cell| zero_format(cell.format.as_deref()?))
                .map(|(_, decimals)| decimals)
                .max();
            let Some(places) = places.filter(|p| *p > 0) else {
                continue;
            };
            let code: std::sync::Arc<str> = format!("0.{}", "0".repeat(places)).into();
            for row in sheet.rows.iter_mut().skip(1) {
                if let Some(cell) = row.get_mut(c)
                    && matches!(cell.value, Value::Number(_))
                    && cell.format.is_none()
                {
                    cell.format = Some(code.clone());
                }
            }
        }
    }

    pub fn convert(
        input: &[u8],
        name: &str,
        from: &str,
        to: &str,
        out: &mut dyn Sink,
    ) -> Result<Report, Fault> {
        let Read {
            book,
            notes,
            dropped,
        } = read_workbook(input, from)?;
        let mut report = Report::from(notes);
        let spreadsheet = !matches!(from, "csv" | "tsv" | "json");
        let mut sheets = if spreadsheet {
            visible(book, &mut report)?
        } else {
            book.sheets
        };
        let file = |label: &str| names::part(name, label, to);
        match to {
            "xlsx" => {
                if !spreadsheet {
                    sheets.iter_mut().for_each(align_decimals);
                }
                let (data, notes) = write_xlsx::write(&sheets.iter().collect::<Vec<_>>())?;
                notes.into_iter().for_each(|n| report.note(n));
                if !dropped.is_empty() {
                    report.note(Note::of(Code::FormatsDropped, dropped.len(), dropped));
                }
                out.file(&file(""), &data)?;
            }
            "json" => {
                let (data, notes) = json::write(&sheets.iter().collect::<Vec<_>>())?;
                notes.into_iter().for_each(|n| report.note(n));
                out.file(&file(""), &data)?;
            }
            "csv" | "tsv" => {
                let delimiter = if to == "csv" { b',' } else { b'\t' };
                let many = sheets.len() > 1;
                let mut risky = Vec::new();
                for sheet in &sheets {
                    let (data, found) = csv::write(sheet, delimiter)?;
                    risky.extend(found);
                    out.file(&file(if many { &sheet.name } else { "" }), &data)?;
                }
                if let Some(note) = csv::formula_note(risky) {
                    report.note(note);
                }
            }
            other => return Err(format!("Unsupported table output: {other}").into()),
        }
        Ok(report)
    }
}

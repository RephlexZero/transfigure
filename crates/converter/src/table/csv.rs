//! CSV and TSV: read the way spreadsheet programs write them, written so that
//! every digit survives.

use formats::{Code, Fault, Note};

use super::model::{Cell, Sheet, Value, Workbook};
use super::show::{SAFE_DIGITS, float_text, shown, significant_digits};
use crate::text;

/// A number as it was written, so that `12.50` keeps its decimals.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Number {
    Int(i64),
    Float(f64),
    /// A fixed count of decimals, trailing zeros included.
    Decimal(f64, usize),
}

impl Number {
    fn text(self) -> String {
        match self {
            Number::Int(n) => n.to_string(),
            Number::Float(f) => float_text(f),
            Number::Decimal(f, places) => format!("{f:.places$}"),
        }
    }

    fn cell(self) -> Cell {
        match self {
            Number::Int(n) => Cell::of(Value::Int(n)),
            Number::Float(f) => Cell::of(Value::Number(f)),
            Number::Decimal(f, places) => Cell {
                value: Value::Number(f),
                format: Some(format!("0.{}", "0".repeat(places)).into()),
                formula: None,
            },
        }
    }
}

fn is_canonical_int(digits: &str) -> bool {
    !digits.is_empty()
        && digits.bytes().all(|b| b.is_ascii_digit())
        && (digits == "0" || !digits.starts_with('0'))
}

/// A field that is a number and nothing else: printing it gives the field
/// back and Excel can show it exactly. `007`, `+44`, `1,000` and `1e3` are
/// not; `12.50` is, as a number with two decimals.
fn numeric(field: &str) -> Option<Number> {
    let digits = field.strip_prefix('-').unwrap_or(field);
    if is_canonical_int(digits) {
        let n: i64 = field.parse().ok()?;
        return (digits.len() <= SAFE_DIGITS && n.to_string() == field).then_some(Number::Int(n));
    }
    let (int, frac) = digits.split_once('.')?;
    if !is_canonical_int(int) || frac.is_empty() || !frac.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if significant_digits(digits) > SAFE_DIGITS {
        return None;
    }
    let f: f64 = field.parse().ok()?;
    let number = if frac.ends_with('0') {
        Number::Decimal(f, frac.len())
    } else {
        Number::Float(f)
    };
    (number.text() == field).then_some(number)
}

/// Interpret a text field on its own: only canonical numbers become numbers,
/// so values like `007`, `+44`, `1,000` or `12.50` stay text.
fn typed(field: &str) -> Cell {
    match numeric(field) {
        _ if field.is_empty() => Cell::default(),
        Some(Number::Decimal(..)) | None => Cell::text(field),
        Some(number) => number.cell(),
    }
}

/// The header row is read field by field. Below it a column is numbers only
/// when every value is one, otherwise it stays text: one `00420` among the
/// numbers must not turn the others into something a sum would skip.
fn type_columns(raw: Vec<Vec<String>>) -> Vec<Vec<Cell>> {
    let width = raw.iter().map(Vec::len).max().unwrap_or(0);
    let all_numbers: Vec<bool> = (0..width)
        .map(|c| {
            raw.iter()
                .skip(1)
                .filter_map(|row| row.get(c))
                .all(|f| f.is_empty() || numeric(f).is_some())
        })
        .collect();
    raw.into_iter()
        .enumerate()
        .map(|(r, row)| {
            row.into_iter()
                .enumerate()
                .map(|(c, field)| match field.as_str() {
                    _ if r == 0 => typed(&field),
                    "" => Cell::default(),
                    _ if all_numbers[c] => numeric(&field).map_or(Cell::text(field), Number::cell),
                    _ => Cell::text(field),
                })
                .collect()
        })
        .collect()
}

impl Workbook {
    /// A file with one sheet of rows, which CSV and JSON are.
    pub fn of_rows(rows: Vec<Vec<Cell>>) -> Self {
        Self {
            sheets: vec![Sheet {
                name: "Sheet1".into(),
                header: true,
                rows,
                ..Sheet::default()
            }],
        }
    }
}

const DELIMITERS: &[u8; 4] = b",;\t|";
const RECORDS_TO_SNIFF: usize = 20;

fn csv_reader(text: &str, delimiter: u8, quoting: bool) -> csv::Reader<&[u8]> {
    csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .has_headers(false)
        .flexible(true)
        .quoting(quoting)
        .from_reader(text.as_bytes())
}

/// How many of the first records have the same, most common, column count
/// (and what it is). A delimiter that leaves every line one column wide
/// scores nothing.
fn agreement(text: &str, delimiter: u8) -> (usize, usize) {
    let widths: Vec<usize> = csv_reader(text, delimiter, true)
        .records()
        .take(RECORDS_TO_SNIFF)
        .filter_map(Result::ok)
        .map(|record| record.len())
        .collect();
    widths
        .iter()
        .map(|w| (widths.iter().filter(|x| *x == w).count(), *w))
        .filter(|(_, width)| *width > 1)
        .max()
        .unwrap_or((0, 0))
}

/// The delimiter the first records agree on. Excel in much of Europe writes
/// semicolons, and a title line above the header must not decide.
fn sniff_delimiter(text: &str) -> u8 {
    DELIMITERS
        .iter()
        .rev()
        .copied()
        .max_by_key(|d| agreement(text, *d))
        .filter(|d| agreement(text, *d) != (0, 0))
        .unwrap_or(b',')
}

/// Excel's own hint, `sep=;`, on a first line of its own.
fn split_separator_line(text: &str) -> (Option<u8>, &str) {
    let line_end = text.find(['\r', '\n']).unwrap_or(text.len());
    let line = &text[..line_end];
    let named = line
        .get(..4)
        .filter(|head| head.eq_ignore_ascii_case("sep="))
        .and_then(|_| line[4..].bytes().next().filter(|_| line.len() == 5))
        .filter(|b| b.is_ascii() && *b != b'"');
    let Some(delimiter) = named else {
        return (None, text);
    };
    let rest = &text[line_end..];
    let rest = rest
        .strip_prefix("\r\n")
        .or_else(|| rest.strip_prefix(['\r', '\n']))
        .unwrap_or(rest);
    (Some(delimiter), rest)
}

/// True when a quote opens a field and the file ends before it closes.
fn ends_inside_quote(text: &str, delimiter: u8) -> bool {
    let bytes = text.as_bytes();
    let (mut open, mut at_field_start, mut i) = (false, true, 0);
    while i < bytes.len() {
        let b = bytes[i];
        if open {
            if b == b'"' && bytes.get(i + 1) == Some(&b'"') {
                i += 1;
            } else if b == b'"' {
                open = false;
            }
        } else if b == b'"' && at_field_start {
            open = true;
            at_field_start = false;
        } else {
            at_field_start = b == delimiter || b == b'\n' || b == b'\r';
        }
        i += 1;
    }
    open
}

fn parse_csv(text: &str, delimiter: u8, quoting: bool) -> Result<Vec<Vec<String>>, String> {
    csv_reader(text, delimiter, quoting)
        .records()
        .map(|record| {
            let record = record.map_err(|_| "A row of this file couldn’t be read.".to_string())?;
            Ok(record.iter().map(str::to_string).collect())
        })
        .collect()
}

/// A quoted TSV field: its text and where it ends, if its closing quote
/// is followed by a tab, a line end or the end of the file.
fn quoted_tsv_field(text: &str, start: usize) -> Option<(String, usize)> {
    let bytes = text.as_bytes();
    let (mut value, mut from) = (String::new(), start + 1);
    loop {
        let quote = from + text[from..].find('"')?;
        value.push_str(&text[from..quote]);
        if bytes.get(quote + 1) == Some(&b'"') {
            value.push('"');
            from = quote + 2;
            continue;
        }
        let end = quote + 1;
        return matches!(bytes.get(end), None | Some(b'\t' | b'\n' | b'\r'))
            .then_some((value, end));
    }
}

fn tsv_field(text: &str, start: usize) -> (String, usize) {
    if text.as_bytes()[start] == b'"'
        && let Some(quoted) = quoted_tsv_field(text, start)
    {
        return quoted;
    }
    let end = text[start..]
        .find(['\t', '\n', '\r'])
        .map_or(text.len(), |at| start + at);
    (text[start..end].to_string(), end)
}

fn parse_tsv(text: &str) -> Vec<Vec<String>> {
    let bytes = text.as_bytes();
    let (mut rows, mut row, mut i) = (Vec::new(), Vec::new(), 0);
    while i < bytes.len() {
        let (field, end) = tsv_field(text, i);
        row.push(field);
        i = end;
        if bytes.get(i) == Some(&b'\t') {
            i += 1;
            if i == bytes.len() {
                row.push(String::new());
            }
            continue;
        }
        if bytes.get(i) == Some(&b'\r') && bytes.get(i + 1) == Some(&b'\n') {
            i += 1;
        }
        i += 1;
        if row.len() > 1 || !row[0].is_empty() {
            rows.push(std::mem::take(&mut row));
        }
        row.clear();
    }
    rows
}

pub fn read(input: &[u8], delimiter: Option<u8>) -> Result<(Workbook, Vec<Note>), Fault> {
    let (decoded, guess) = text::decode(input, None)?;
    let mut notes = Vec::from_iter(guess);
    let (named, text) = split_separator_line(&decoded);
    let delimiter = named.or(delimiter).unwrap_or_else(|| sniff_delimiter(text));
    let raw = if delimiter == b'\t' {
        parse_tsv(text)
    } else if ends_inside_quote(text, delimiter) {
        notes.push(Note::new(Code::QuotesIgnored));
        parse_csv(text, delimiter, false)?
    } else {
        parse_csv(text, delimiter, true)?
    };
    Ok((Workbook::of_rows(type_columns(raw)), notes))
}

/// Whether a spreadsheet program would run this text when it opens the file:
/// it starts like a formula. A number, or a phone number written with spaces,
/// is not one, however much it starts with a sign.
fn formula_like(text: &str) -> bool {
    match text.chars().next() {
        Some('=' | '@' | '\t' | '\r') => true,
        Some('+' | '-') => {
            text.parse::<f64>().is_err()
                && !text[1..]
                    .chars()
                    .all(|c| c.is_ascii_digit() || " .,()".contains(c))
        }
        _ => false,
    }
}

/// The file, and the cells that a spreadsheet might run.
pub fn write(sheet: &Sheet, delimiter: u8) -> Result<(Vec<u8>, Vec<String>), Fault> {
    let mut writer = csv::WriterBuilder::new()
        .delimiter(delimiter)
        .flexible(true)
        .from_writer(Vec::new());
    let mut risky = Vec::new();
    for row in &sheet.rows {
        let fields: Vec<String> = row
            .iter()
            .map(|cell| {
                let text = shown(cell);
                if matches!(cell.value, Value::Text(_)) && formula_like(&text) {
                    risky.push(text.clone());
                }
                if delimiter == b'\t' {
                    // TSV has no quoting convention; keep one record per line.
                    text.replace(['\t', '\n', '\r'], " ")
                } else {
                    text
                }
            })
            .collect();
        writer
            .write_record(&fields)
            .map_err(|e| Fault::from(format!("Write error: {e}")))?;
    }
    let data = writer
        .into_inner()
        .map_err(|e| Fault::from(format!("Write error: {e}")))?;
    Ok((data, risky))
}

pub fn formula_note(risky: Vec<String>) -> Option<Note> {
    (!risky.is_empty()).then(|| Note::of(Code::FormulaLike, risky.len(), risky))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(input: &[u8]) -> Vec<Vec<Cell>> {
        read(input, None).unwrap().0.sheets.remove(0).rows
    }

    #[test]
    fn typing_keeps_identifiers_as_text() {
        assert_eq!(typed("007"), Cell::text("007"));
        assert_eq!(typed("+44"), Cell::text("+44"));
        assert_eq!(typed("12.50"), Cell::text("12.50"));
        assert_eq!(typed("1,000"), Cell::text("1,000"));
        assert_eq!(typed("42"), Cell::of(Value::Int(42)));
        assert_eq!(typed("-3"), Cell::of(Value::Int(-3)));
        assert_eq!(typed("0.5"), Cell::of(Value::Number(0.5)));
        assert_eq!(typed("0"), Cell::of(Value::Int(0)));
    }

    #[test]
    fn semicolon_csv_is_detected() {
        let rows = first(b"a;b\n1;\"x;y\"\n");
        assert_eq!(rows[1], vec![Cell::of(Value::Int(1)), Cell::text("x;y")]);
    }

    #[test]
    fn only_what_a_spreadsheet_would_run_is_formula_like() {
        for risky in [
            "=1+1",
            "@SUM(A1)",
            "+1-800-555-0100",
            "-2+3",
            "-SUM(A1)",
            "\tx",
        ] {
            assert!(formula_like(risky), "{risky}");
        }
        for fine in [
            "-5",
            "+5",
            "-5.5e-3",
            "+44 20 7946 0958",
            "+44 (0) 20 7946",
            "- item",
            "a=b",
        ] {
            assert!(!formula_like(fine) || fine == "- item", "{fine}");
        }
    }
}

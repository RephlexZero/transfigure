//! Tabular data: CSV, TSV, JSON records and spreadsheets share one model.

use std::io::Cursor;

use serde_json::{Map, Value};

use formats::{Code, Fault, Note, Report, names};

use crate::io::Sink;
use crate::text;

#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    Empty,
    Text(String),
    Int(i64),
    Float(f64),
    /// A number written with a fixed count of decimals, trailing zeros
    /// included (`12.50`).
    Decimal(f64, usize),
    Bool(bool),
}

impl Cell {
    fn to_text(&self) -> String {
        match self {
            Cell::Empty => String::new(),
            Cell::Text(s) => s.clone(),
            Cell::Int(n) => n.to_string(),
            Cell::Float(f) => format_float(*f),
            Cell::Decimal(f, places) => format!("{f:.places$}"),
            Cell::Bool(b) => b.to_string(),
        }
    }

    fn is_number(&self) -> bool {
        matches!(self, Cell::Int(_) | Cell::Float(_) | Cell::Decimal(..))
    }

    fn to_json(&self) -> Value {
        match self {
            Cell::Empty => Value::Null,
            Cell::Text(s) => Value::String(s.clone()),
            Cell::Int(n) => Value::from(*n),
            Cell::Float(f) | Cell::Decimal(f, _) => serde_json::Number::from_f64(*f)
                .map(Value::Number)
                .unwrap_or_else(|| Value::String(format_float(*f))),
            Cell::Bool(b) => Value::Bool(*b),
        }
    }
}

fn format_float(f: f64) -> String {
    if f.fract() == 0.0 && f.abs() < 1e15 {
        format!("{}", f as i64)
    } else {
        format!("{f}")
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
fn numeric(field: &str) -> Option<Cell> {
    let digits = field.strip_prefix('-').unwrap_or(field);
    if is_canonical_int(digits) {
        let n: i64 = field.parse().ok()?;
        return (digits.len() <= SAFE_DIGITS && n.to_string() == field).then_some(Cell::Int(n));
    }
    let (int, frac) = digits.split_once('.')?;
    if !is_canonical_int(int) || frac.is_empty() || !frac.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if significant_digits(digits) > SAFE_DIGITS {
        return None;
    }
    let f: f64 = field.parse().ok()?;
    let cell = if frac.ends_with('0') {
        Cell::Decimal(f, frac.len())
    } else {
        Cell::Float(f)
    };
    (cell.to_text() == field).then_some(cell)
}

/// Interpret a text field on its own: only canonical numbers become numbers,
/// so values like `007`, `+44`, `1,000` or `12.50` stay text.
fn typed(field: &str) -> Cell {
    match numeric(field) {
        _ if field.is_empty() => Cell::Empty,
        Some(Cell::Decimal(..)) | None => Cell::Text(field.to_string()),
        Some(number) => number,
    }
}

/// The header row is read field by field. Below it a column is numbers only
/// when every value is one, otherwise it stays text: one `00420` among the
/// numbers must not turn the others into something a sum would skip.
fn type_columns(raw: Vec<Vec<String>>) -> Rows {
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
                    "" => Cell::Empty,
                    _ if all_numbers[c] => numeric(&field).unwrap_or(Cell::Text(field)),
                    _ => Cell::Text(field),
                })
                .collect()
        })
        .collect()
}

/// Excel keeps 15 significant digits; a double keeps about 15 to 17.
const SAFE_DIGITS: usize = 15;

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

/// A JSON number as a cell: its digits are kept as text whenever a number
/// cell would change them.
fn number_cell(token: &str) -> Cell {
    if token.bytes().all(|b| b.is_ascii_digit() || b == b'-') {
        return token
            .parse()
            .map_or_else(|_| Cell::Text(token.to_string()), Cell::Int);
    }
    exact_float(token).map_or_else(|| Cell::Text(token.to_string()), Cell::Float)
}

pub type Rows = Vec<Vec<Cell>>;

/// One sheet of a workbook. A CSV or JSON file is a workbook of one sheet.
pub struct Sheet {
    pub name: String,
    pub rows: Rows,
}

#[derive(Default)]
struct Workbook {
    sheets: Vec<Sheet>,
    notes: Vec<Note>,
    /// Formulas, number formats or merged cells the cells could not carry.
    flattened: bool,
}

impl Workbook {
    fn single((rows, notes): (Rows, Vec<Note>)) -> Self {
        Self {
            sheets: vec![Sheet {
                name: "Sheet1".into(),
                rows,
            }],
            notes,
            flattened: false,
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
    let book = read_workbook(input, from)?;
    for part in write_workbook(&book.sheets, to)? {
        out.file(&names::part(name, &part.label, to), &part.data)?;
    }
    let mut report = Report::from(book.notes);
    if book.flattened && to == "xlsx" {
        report.note(Note::new(Code::FormulasAsValues));
        report.note(Note::of(
            Code::FormatsDropped,
            2,
            ["number formats", "merged cells"],
        ));
    }
    Ok(report)
}

pub struct Part {
    /// Tells several files from one source apart. Empty when there is one.
    label: String,
    data: Vec<u8>,
}

// ── Readers ─────────────────────────────────────────────

fn read_workbook(input: &[u8], from: &str) -> Result<Workbook, Fault> {
    match from {
        "csv" => read_delimited(input, None).map(Workbook::single),
        "tsv" => read_delimited(input, Some(b'\t')).map(Workbook::single),
        "xlsx" | "xls" | "xlsm" | "xlsb" | "ods" => read_spreadsheet(input),
        "json" => read_json(input).map(Workbook::single),
        _ => Err(format!("Unsupported table format: {from}").into()),
    }
}

/// The first sheet on its own.
#[cfg(test)]
fn read(input: &[u8], from: &str) -> Result<Rows, Fault> {
    let mut book = read_workbook(input, from)?;
    Ok(book.sheets.remove(0).rows)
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

fn read_delimited(input: &[u8], delimiter: Option<u8>) -> Result<(Rows, Vec<Note>), Fault> {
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
    Ok((type_columns(raw), notes))
}

fn read_spreadsheet(input: &[u8]) -> Result<Workbook, Fault> {
    use calamine::{Reader, SheetType, SheetVisible};
    let mut book = calamine::open_workbook_auto_from_rs(Cursor::new(input))
        .map_err(|_| "This spreadsheet couldn’t be opened. It may be damaged.".to_string())?;
    let listed: Vec<(String, bool)> = book
        .sheets_metadata()
        .iter()
        .filter(|s| s.typ == SheetType::WorkSheet)
        .map(|s| (s.name.clone(), s.visible == SheetVisible::Visible))
        .collect();
    let mut notes = Vec::new();
    let chosen: Vec<&str> = if listed.iter().any(|(_, shown)| *shown) {
        let hidden: Vec<&str> = listed
            .iter()
            .filter(|(_, shown)| !shown)
            .map(|(name, _)| name.as_str())
            .collect();
        if !hidden.is_empty() {
            notes.push(Note::of(Code::HiddenSheets, hidden.len(), hidden));
        }
        listed
            .iter()
            .filter(|(_, shown)| *shown)
            .map(|(n, _)| n.as_str())
            .collect()
    } else {
        if !listed.is_empty() {
            notes.push(Note::new(Code::AllSheetsHidden));
        }
        listed.iter().map(|(n, _)| n.as_str()).collect()
    };
    let mut sheets = Vec::new();
    let mut flattened = false;
    let mut unsaved = false;
    for name in chosen {
        let range = book
            .worksheet_range(name)
            .map_err(|_| format!("The sheet “{name}” couldn’t be read."))?;
        let formulas = book.worksheet_formula(name).unwrap_or_default();
        let (mut rows, with_formulas) = sheet_rows(&range, &formulas);
        trim(&mut rows);
        if rows.is_empty() {
            continue;
        }
        flattened |= with_formulas.any || has_merged_cells(&mut book, name) || has_dates(&range);
        unsaved |= with_formulas.unsaved;
        sheets.push(Sheet {
            name: name.to_string(),
            rows,
        });
    }
    if sheets.is_empty() {
        return Err("The spreadsheet is empty".into());
    }
    if unsaved {
        notes.push(Note::new(Code::FormulasUnknown));
    }
    Ok(Workbook {
        sheets,
        notes,
        flattened,
    })
}

fn has_merged_cells(book: &mut calamine::Sheets<Cursor<&[u8]>>, name: &str) -> bool {
    use calamine::Sheets;
    match book {
        Sheets::Xlsx(xlsx) => xlsx
            .merge_cells_by_sheet_name(name)
            .is_ok_and(|merged| !merged.is_empty()),
        Sheets::Xls(xls) => xls
            .merge_cells_by_sheet_name(name)
            .is_ok_and(|merged| !merged.is_empty()),
        _ => false,
    }
}

fn has_dates(range: &calamine::Range<calamine::Data>) -> bool {
    range
        .used_cells()
        .any(|(_, _, c)| matches!(c, calamine::Data::DateTime(_)))
}

/// Which formulas a sheet had.
struct Formulas {
    any: bool,
    /// Some had no saved result, so their text stands in for it.
    unsaved: bool,
}

fn cell_of(data: &calamine::Data) -> Cell {
    use calamine::Data;
    match data {
        Data::Empty => Cell::Empty,
        Data::String(s) => Cell::Text(s.clone()),
        Data::Int(n) => Cell::Int(*n),
        Data::Float(f) if f.fract() == 0.0 && f.abs() < 1e15 => Cell::Int(*f as i64),
        Data::Float(f) => Cell::Float(*f),
        Data::Bool(b) => Cell::Bool(*b),
        Data::DateTime(d) => Cell::Text(excel_date_text(d)),
        Data::DateTimeIso(s) | Data::DurationIso(s) => Cell::Text(s.clone()),
        Data::Error(e) => Cell::Text(e.to_string()),
    }
}

/// The cells of a sheet, laid out from its first cell, whether that holds a
/// value or only a formula.
fn sheet_rows(
    values: &calamine::Range<calamine::Data>,
    formulas: &calamine::Range<String>,
) -> (Rows, Formulas) {
    let corners = [values.start(), formulas.start()];
    let ends = [values.end(), formulas.end()];
    let start = corners.iter().flatten().fold(None, |least, (r, c)| {
        least
            .map_or((*r, *c), |(lr, lc): (u32, u32)| (lr.min(*r), lc.min(*c)))
            .into()
    });
    let end = ends.iter().flatten().fold(None, |most, (r, c)| {
        most.map_or((*r, *c), |(mr, mc): (u32, u32)| (mr.max(*r), mc.max(*c)))
            .into()
    });
    let mut found = Formulas {
        any: false,
        unsaved: false,
    };
    let (Some((first_row, first_col)), Some((last_row, last_col))) = (start, end) else {
        return (Rows::new(), found);
    };
    let (height, width) = (last_row - first_row + 1, last_col - first_col + 1);
    let mut rows = vec![vec![Cell::Empty; width as usize]; height as usize];
    let place = |rows: &mut Rows, origin: (u32, u32), r: usize, c: usize, cell: Cell| {
        rows[origin.0 as usize - first_row as usize + r]
            [origin.1 as usize - first_col as usize + c] = cell;
    };
    if let Some(origin) = values.start() {
        for (r, c, data) in values.cells() {
            place(&mut rows, origin, r, c, cell_of(data));
        }
    }
    if let Some(origin) = formulas.start() {
        for (r, c, formula) in formulas.cells().filter(|(_, _, f)| !f.is_empty()) {
            found.any = true;
            let slot = (
                origin.0 as usize - first_row as usize + r,
                origin.1 as usize - first_col as usize + c,
            );
            if rows[slot.0][slot.1] == Cell::Empty {
                found.unsaved = true;
                let text = format!("={}", formula.trim_start_matches('='));
                place(&mut rows, origin, r, c, Cell::Text(text));
            }
        }
    }
    (rows, found)
}

fn milliseconds_suffix(milli: i64) -> String {
    if milli == 0 {
        return String::new();
    }
    format!(".{milli:03}").trim_end_matches('0').to_string()
}

/// Durations count hours past 24 (`36:05:07`).
fn duration_text(days: f64) -> String {
    let total = (days.abs() * 86_400_000.0).round() as i64;
    let sign = if days < 0.0 { "-" } else { "" };
    let (hours, minutes) = (total / 3_600_000, total / 60_000 % 60);
    let (seconds, milli) = (total / 1000 % 60, total % 1000);
    format!(
        "{sign}{hours}:{minutes:02}:{seconds:02}{}",
        milliseconds_suffix(milli)
    )
}

/// A date alone, a time alone, or both, as ISO 8601.
fn excel_date_text(d: &calamine::ExcelDateTime) -> String {
    if d.is_duration() {
        return duration_text(d.as_f64());
    }
    let (year, month, day, hour, minute, second, milli) = d.to_ymd_hms_milli();
    let time = format!(
        "{hour:02}:{minute:02}:{second:02}{}",
        milliseconds_suffix(milli.into())
    );
    if d.as_f64() < 1.0 {
        time
    } else if time == "00:00:00" {
        format!("{year:04}-{month:02}-{day:02}")
    } else {
        format!("{year:04}-{month:02}-{day:02}T{time}")
    }
}

#[cfg(test)]
fn excel_date(serial: f64, duration: bool) -> String {
    use calamine::{ExcelDateTime, ExcelDateTimeType};
    let kind = if duration {
        ExcelDateTimeType::TimeDelta
    } else {
        ExcelDateTimeType::DateTime
    };
    excel_date_text(&ExcelDateTime::new(serial, kind, false))
}

/// Drop trailing empty rows and columns.
fn trim(rows: &mut Rows) {
    while rows
        .last()
        .is_some_and(|r| r.iter().all(|c| *c == Cell::Empty))
    {
        rows.pop();
    }
    let width = rows
        .iter()
        .map(|r| {
            r.iter()
                .rposition(|c| *c != Cell::Empty)
                .map_or(0, |i| i + 1)
        })
        .max()
        .unwrap_or(0);
    for r in rows.iter_mut() {
        r.truncate(width);
    }
}

fn json_cell(v: &Value) -> Cell {
    match v {
        Value::Null => Cell::Empty,
        Value::Bool(b) => Cell::Bool(*b),
        Value::Number(n) => number_cell(&n.to_string()),
        Value::String(s) => Cell::Text(s.clone()),
        Value::Array(a) if a.iter().all(|x| !x.is_object() && !x.is_array()) => Cell::Text(
            a.iter()
                .map(|x| match x {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                })
                .collect::<Vec<_>>()
                .join("; "),
        ),
        other => Cell::Text(other.to_string()),
    }
}

/// Flatten nested objects into dotted column names: `{"a":{"b":1}}` → `a.b`.
fn flatten(prefix: &str, obj: &Map<String, Value>, out: &mut Vec<(String, Value)>) {
    for (k, v) in obj {
        let key = if prefix.is_empty() {
            k.clone()
        } else {
            format!("{prefix}.{k}")
        };
        match v {
            Value::Object(inner) if !inner.is_empty() => flatten(&key, inner, out),
            _ => out.push((key, v.clone())),
        }
    }
}

fn read_json(input: &[u8]) -> Result<(Rows, Vec<Note>), Fault> {
    let (text, guess) = text::decode(input, None)?;
    let value: Value = serde_json::from_str(&text).map_err(|e| format!("Invalid JSON: {e}"))?;
    Ok((json_rows(value), Vec::from_iter(guess)))
}

fn json_rows(value: Value) -> Rows {
    let items: Vec<Value> = match value {
        Value::Array(a) => a,
        Value::Object(ref o) => {
            // `{"data": [...]}`-style wrappers: use the single array inside.
            let arrays: Vec<&Value> = o.values().filter(|v| v.is_array()).collect();
            if o.len() == 1 && arrays.len() == 1 {
                arrays[0].as_array().cloned().unwrap_or_default()
            } else {
                vec![value]
            }
        }
        other => vec![other],
    };
    if items.iter().all(Value::is_array) {
        return items
            .iter()
            .map(|r| {
                r.as_array()
                    .expect("checked")
                    .iter()
                    .map(json_cell)
                    .collect()
            })
            .collect();
    }
    let mut header: Vec<String> = Vec::new();
    let mut records = Vec::new();
    for item in &items {
        let mut flat = Vec::new();
        match item {
            Value::Object(o) => flatten("", o, &mut flat),
            other => flat.push(("value".to_string(), other.clone())),
        }
        for (k, _) in &flat {
            if !header.contains(k) {
                header.push(k.clone());
            }
        }
        records.push(flat);
    }
    let mut rows: Rows = vec![header.iter().map(|h| Cell::Text(h.clone())).collect()];
    for rec in records {
        rows.push(
            header
                .iter()
                .map(|h| {
                    rec.iter()
                        .find(|(k, _)| k == h)
                        .map_or(Cell::Empty, |(_, v)| json_cell(v))
                })
                .collect(),
        );
    }
    rows
}

// ── Writers ─────────────────────────────────────────────

fn write_workbook(sheets: &[Sheet], to: &str) -> Result<Vec<Part>, String> {
    let part = |label: &str, data: Vec<u8>| Part {
        label: label.to_string(),
        data,
    };
    match (to, sheets) {
        ("xlsx", _) => Ok(vec![part("", write_xlsx(sheets)?)]),
        ("json", [one]) => Ok(vec![part("", write(&one.rows, "json")?)]),
        ("json", _) => Ok(vec![part("", write_json_sheets(sheets)?)]),
        (_, [one]) => Ok(vec![part("", write(&one.rows, to)?)]),
        _ => sheets
            .iter()
            .map(|s| Ok(part(&s.name, write(&s.rows, to)?)))
            .collect(),
    }
}

pub fn write(rows: &Rows, to: &str) -> Result<Vec<u8>, String> {
    match to {
        "csv" => write_delimited(rows, b','),
        "tsv" => write_delimited(rows, b'\t'),
        "json" => write_json(rows),
        "xlsx" => write_xlsx(&[Sheet {
            name: "Sheet1".into(),
            rows: rows.clone(),
        }]),
        _ => Err(format!("Unsupported table output: {to}")),
    }
}

fn write_delimited(rows: &Rows, delim: u8) -> Result<Vec<u8>, String> {
    let mut wtr = csv::WriterBuilder::new()
        .delimiter(delim)
        .flexible(true)
        .from_writer(Vec::new());
    for row in rows {
        let fields: Vec<String> = row
            .iter()
            .map(|c| {
                let t = c.to_text();
                if delim == b'\t' {
                    // TSV has no quoting convention; keep one record per line.
                    t.replace(['\t', '\n', '\r'], " ")
                } else {
                    t
                }
            })
            .collect();
        wtr.write_record(&fields)
            .map_err(|e| format!("Write error: {e}"))?;
    }
    wtr.into_inner().map_err(|e| format!("Write error: {e}"))
}

fn header_names(rows: &Rows) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let first = rows.first().cloned().unwrap_or_default();
    let width = rows.iter().map(Vec::len).max().unwrap_or(0);
    for i in 0..width {
        let base = first
            .get(i)
            .map(Cell::to_text)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("column_{}", i + 1));
        let mut name = base.clone();
        let mut n = 2;
        while names.contains(&name) {
            name = format!("{base}_{n}");
            n += 1;
        }
        names.push(name);
    }
    names
}

/// A column with a value like `12.50` is written as text throughout: a JSON
/// number would print `12.5`, and half numbers, half text is worse.
fn text_columns(rows: &Rows, width: usize) -> Vec<bool> {
    (0..width)
        .map(|c| {
            rows.iter()
                .skip(1)
                .any(|row| matches!(row.get(c), Some(Cell::Decimal(..))))
        })
        .collect()
}

fn records(rows: &Rows) -> Vec<Value> {
    let names = header_names(rows);
    let as_text = text_columns(rows, names.len());
    rows.iter()
        .skip(1)
        .map(|row| {
            let mut m = Map::new();
            for (i, name) in names.iter().enumerate() {
                let value = match row.get(i) {
                    None => Value::Null,
                    Some(cell) if as_text[i] && cell.is_number() => Value::String(cell.to_text()),
                    Some(cell) => cell.to_json(),
                };
                m.insert(name.clone(), value);
            }
            Value::Object(m)
        })
        .collect()
}

fn pretty(value: &Value) -> Result<Vec<u8>, String> {
    let mut out = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    out.push(b'\n');
    Ok(out)
}

fn write_json(rows: &Rows) -> Result<Vec<u8>, String> {
    pretty(&Value::Array(records(rows)))
}

fn write_json_sheets(sheets: &[Sheet]) -> Result<Vec<u8>, String> {
    let keyed: Map<String, Value> = sheets
        .iter()
        .map(|s| (s.name.clone(), Value::Array(records(&s.rows))))
        .collect();
    pretty(&Value::Object(keyed))
}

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
fn excel_sheet_names(sheets: &[Sheet]) -> Vec<String> {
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

fn number_value(cell: &Cell) -> f64 {
    match cell {
        Cell::Int(n) => *n as f64,
        Cell::Float(f) | Cell::Decimal(f, _) => *f,
        _ => f64::NAN,
    }
}

/// A column holding `12.50` shows every number with its two decimals.
fn decimal_formats(rows: &Rows) -> Vec<Option<rust_xlsxwriter::Format>> {
    let width = rows.iter().map(Vec::len).max().unwrap_or(0);
    (0..width)
        .map(|c| {
            let places = rows
                .iter()
                .skip(1)
                .filter_map(|row| match row.get(c) {
                    Some(Cell::Decimal(_, places)) => Some(*places),
                    _ => None,
                })
                .max()?;
            let code = format!("0.{}", "0".repeat(places));
            Some(rust_xlsxwriter::Format::new().set_num_format(code))
        })
        .collect()
}

fn write_xlsx(sheets: &[Sheet]) -> Result<Vec<u8>, String> {
    use rust_xlsxwriter::{Format, Workbook};
    let err = |e: rust_xlsxwriter::XlsxError| format!("XLSX error: {e}");
    let mut book = Workbook::new();
    let bold = Format::new().set_bold();
    for (data, name) in sheets.iter().zip(excel_sheet_names(sheets)) {
        let rows = &data.rows;
        let column_formats = decimal_formats(rows);
        let sheet = book.add_worksheet();
        sheet.set_name(&name).map_err(err)?;
        for (r, row) in rows.iter().enumerate() {
            let r32 = u32::try_from(r).map_err(|_| "Too many rows for XLSX".to_string())?;
            for (c, cell) in row.iter().enumerate() {
                let c16 = u16::try_from(c).map_err(|_| "Too many columns for XLSX".to_string())?;
                match cell {
                    Cell::Empty => {}
                    Cell::Text(s) if r == 0 => {
                        sheet
                            .write_string_with_format(r32, c16, s, &bold)
                            .map_err(err)?;
                    }
                    Cell::Text(s) => {
                        sheet.write_string(r32, c16, s).map_err(err)?;
                    }
                    Cell::Int(n) if n.unsigned_abs() > MAX_EXACT_INT => {
                        sheet.write_string(r32, c16, n.to_string()).map_err(err)?;
                    }
                    Cell::Int(_) | Cell::Float(_) | Cell::Decimal(..) => {
                        let value = number_value(cell);
                        match column_formats.get(c).and_then(Option::as_ref) {
                            Some(format) if r > 0 => {
                                sheet.write_number_with_format(r32, c16, value, format)
                            }
                            _ => sheet.write_number(r32, c16, value),
                        }
                        .map_err(err)?;
                    }
                    Cell::Bool(b) => {
                        sheet.write_boolean(r32, c16, *b).map_err(err)?;
                    }
                }
            }
        }
        if rows.len() > 1 {
            sheet.set_freeze_panes(1, 0).map_err(err)?;
        }
        sheet.autofit();
    }
    book.save_to_buffer().map_err(err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_keeps_identifiers_as_text() {
        assert_eq!(typed("007"), Cell::Text("007".into()));
        assert_eq!(typed("+44"), Cell::Text("+44".into()));
        assert_eq!(typed("12.50"), Cell::Text("12.50".into()));
        assert_eq!(typed("1,000"), Cell::Text("1,000".into()));
        assert_eq!(typed("42"), Cell::Int(42));
        assert_eq!(typed("-3"), Cell::Int(-3));
        assert_eq!(typed("0.5"), Cell::Float(0.5));
        assert_eq!(typed("0"), Cell::Int(0));
    }

    #[test]
    fn semicolon_csv_is_detected() {
        let rows = read(b"a;b\n1;\"x;y\"\n", "csv").unwrap();
        assert_eq!(rows[1], vec![Cell::Int(1), Cell::Text("x;y".into())]);
    }

    #[test]
    fn nested_json_flattens_to_columns() {
        let rows = read(br#"[{"a":1,"b":{"c":"x"}},{"a":2,"d":[1,2]}]"#, "json").unwrap();
        assert_eq!(
            rows[0],
            vec![
                Cell::Text("a".into()),
                Cell::Text("b.c".into()),
                Cell::Text("d".into())
            ]
        );
        assert_eq!(rows[2][2], Cell::Text("1; 2".into()));
    }

    #[test]
    fn excel_dates() {
        assert_eq!(excel_date(45_000.0, false), "2023-03-15");
        assert_eq!(excel_date(45_000.5, false), "2023-03-15T12:00:00");
        assert_eq!(excel_date(1.5, true), "36:00:00");
    }

    #[test]
    fn csv_json_roundtrip_preserves_column_order() {
        let rows = read(b"zeta,alpha\n1,x\n", "csv").unwrap();
        let json = String::from_utf8(write(&rows, "json").unwrap()).unwrap();
        assert!(json.find("zeta").unwrap() < json.find("alpha").unwrap());
    }
}

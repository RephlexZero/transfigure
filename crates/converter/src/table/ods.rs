//! OpenDocument spreadsheets, read with our own XML tree so that the cell
//! styles, which say how a number is shown, are not lost.

use std::collections::HashMap;
use std::io::Cursor;
use std::sync::Arc;

use formats::{Code, Fault, Note};

use super::model::{Cell, MILLIS_PER_DAY, Sheet, Value, days_from_civil};
use super::read::Read;
use crate::xml::{self, Element};
use crate::zipped;

const MIME: &str = "application/vnd.oasis.opendocument.spreadsheet";
/// More cells than this are no spreadsheet a browser should unfold.
const MOST_CELLS: usize = 20_000_000;

pub fn is_ods(input: &[u8]) -> bool {
    input.starts_with(b"PK")
        && zipped::part(input, "mimetype")
            .ok()
            .flatten()
            .is_some_and(|m| m.trim() == MIME)
}

/// What a style says: how numbers are shown, how wide a column is, whether a
/// sheet is shown, and whether it is dressed up.
#[derive(Default)]
struct Styles {
    /// Style name to number format name.
    data_style: HashMap<String, String>,
    parent: HashMap<String, String>,
    /// Number format name to Excel's notation.
    codes: HashMap<String, String>,
    widths: HashMap<String, f32>,
    hidden_tables: Vec<String>,
    dressed: Vec<String>,
}

fn length_in_inches(text: &str) -> Option<f64> {
    let split = text.find(|c: char| c.is_ascii_alphabetic())?;
    let (number, unit) = text.split_at(split);
    let n: f64 = number.parse().ok()?;
    Some(match unit {
        "in" => n,
        "cm" => n / 2.54,
        "mm" => n / 25.4,
        "pt" => n / 72.0,
        "pc" => n / 6.0,
        _ => return None,
    })
}

fn dressed(style: &Element) -> bool {
    let set = |name: &str, plain: &[&str]| {
        style
            .elements()
            .any(|p| p.attr(name).is_some_and(|v| !plain.contains(&v)))
    };
    ["fo:font-weight", "fo:font-style", "fo:color"]
        .iter()
        .any(|a| set(a, &["normal", "#000000"]))
        || set("fo:background-color", &["transparent"])
        || [
            "fo:border",
            "fo:border-top",
            "fo:border-bottom",
            "fo:border-left",
            "fo:border-right",
        ]
        .iter()
        .any(|a| set(a, &["none", "0cm none #000000"]))
}

impl Styles {
    fn add(&mut self, root: &Element) {
        for holder in ["office:automatic-styles", "office:styles"] {
            let Some(holder) = root.child(holder) else {
                continue;
            };
            for style in holder.elements() {
                let Some(name) = style.attr("style:name") else {
                    continue;
                };
                match style.name.as_str() {
                    "style:style" => self.add_style(name, style),
                    n if n.starts_with("number:") && n.ends_with("-style") => {
                        self.codes.insert(name.to_string(), number_format(style));
                    }
                    _ => {}
                }
            }
        }
    }

    fn add_style(&mut self, name: &str, style: &Element) {
        if let Some(data) = style.attr("style:data-style-name") {
            self.data_style.insert(name.into(), data.into());
        }
        if let Some(parent) = style.attr("style:parent-style-name") {
            self.parent.insert(name.into(), parent.into());
        }
        if dressed(style) {
            self.dressed.push(name.into());
        }
        if let Some(w) = style
            .child("style:table-column-properties")
            .and_then(|p| p.attr("style:column-width"))
            .and_then(length_in_inches)
        {
            self.widths.insert(name.into(), (w * 2.54 / 0.2225) as f32);
        }
        if style
            .child("style:table-properties")
            .is_some_and(|p| p.attr("table:display") == Some("false"))
        {
            self.hidden_tables.push(name.into());
        }
    }

    /// The format of a cell style, looked for up its parents.
    fn code(&self, style: &str) -> Option<&str> {
        let mut name = style;
        for _ in 0..8 {
            if let Some(data) = self.data_style.get(name) {
                return self.codes.get(data).map(String::as_str);
            }
            name = self.parent.get(name)?;
        }
        None
    }

    fn is_dressed(&self, style: &str) -> bool {
        let mut name = style;
        for _ in 0..8 {
            if self.dressed.iter().any(|d| d == name) {
                return true;
            }
            match self.parent.get(name) {
                Some(parent) => name = parent,
                None => return false,
            }
        }
        false
    }
}

fn quoted(text: &str) -> String {
    if text.chars().all(|c| "-/.: ,".contains(c)) {
        text.to_string()
    } else {
        format!("\"{}\"", text.replace('"', ""))
    }
}

/// Excel's notation for an OpenDocument number, date or time format.
fn number_format(style: &Element) -> String {
    let long = |e: &Element| e.attr("number:style") == Some("long");
    let decimals = |e: &Element| {
        e.attr("number:decimal-places")
            .and_then(|d| d.parse::<usize>().ok())
            .unwrap_or(0)
    };
    let mut code = String::new();
    let duration = style.attr("number:truncate-on-overflow") == Some("false");
    for part in style.elements() {
        match part.name.as_str() {
            "number:number"
                if part.attr("number:decimal-places").is_none()
                    && style.elements().count() == 1
                    && part.attr("number:grouping") != Some("true")
                    && part
                        .attr("number:min-integer-digits")
                        .is_none_or(|d| d == "1") => {}
            "number:number" => {
                let digits = part
                    .attr("number:min-integer-digits")
                    .and_then(|d| d.parse::<usize>().ok())
                    .unwrap_or(1)
                    .max(1);
                if part.attr("number:grouping") == Some("true") {
                    code.push_str("#,");
                    code.push_str(
                        &"#".repeat(2usize.saturating_sub(digits.min(3).saturating_sub(1))),
                    );
                    code.push_str(&"0".repeat(digits.max(1)));
                } else {
                    code.push_str(&"0".repeat(digits));
                }
                if decimals(part) > 0 {
                    code.push('.');
                    code.push_str(&"0".repeat(decimals(part)));
                }
            }
            "number:scientific-number" => {
                code.push('0');
                if decimals(part) > 0 {
                    code.push('.');
                    code.push_str(&"0".repeat(decimals(part)));
                }
                code.push_str("E+00");
            }
            "number:currency-symbol" => code.push_str(&format!("\"{}\"", part.text())),
            "number:text" => {
                let text = part.text();
                if style.name == "number:percentage-style" && text.trim() == "%" {
                    code.push('%');
                } else {
                    code.push_str(&quoted(&text));
                }
            }
            "number:year" => code.push_str(if long(part) { "yyyy" } else { "yy" }),
            "number:month" => code.push_str(match (part.attr("number:textual"), long(part)) {
                (Some("true"), true) => "mmmm",
                (Some("true"), false) => "mmm",
                (_, true) => "mm",
                _ => "m",
            }),
            "number:day" => code.push_str(if long(part) { "dd" } else { "d" }),
            "number:day-of-week" => code.push_str(if long(part) { "dddd" } else { "ddd" }),
            "number:hours" => code.push_str(match (duration, long(part)) {
                (true, _) => "[h]",
                (_, true) => "hh",
                _ => "h",
            }),
            "number:minutes" => code.push_str(if long(part) { "mm" } else { "m" }),
            "number:seconds" => {
                code.push_str(if long(part) { "ss" } else { "s" });
                if decimals(part) > 0 {
                    code.push('.');
                    code.push_str(&"0".repeat(decimals(part)));
                }
            }
            "number:am-pm" => code.push_str("AM/PM"),
            _ => {}
        }
    }
    match style.name.as_str() {
        "number:text-style" => "@".into(),
        "number:boolean-style" => "General".into(),
        _ if code.is_empty() => "General".into(),
        _ => code,
    }
}

/// `PT01H02M03.456S`, in milliseconds.
fn duration(text: &str) -> Option<i64> {
    let (negative, rest) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let rest = rest.strip_prefix('P')?;
    let (days, rest) = match rest.split_once('D') {
        Some((d, t)) => (d.parse::<i64>().ok()?, t),
        None => (0, rest),
    };
    let mut total = days * MILLIS_PER_DAY;
    let mut number = String::new();
    for c in rest.strip_prefix('T').unwrap_or(rest).chars() {
        match c {
            '0'..='9' | '.' => number.push(c),
            'H' | 'M' | 'S' => {
                let n: f64 = number.parse().ok()?;
                let unit = match c {
                    'H' => 3_600_000.0,
                    'M' => 60_000.0,
                    _ => 1000.0,
                };
                total += (n * unit).round() as i64;
                number.clear();
            }
            _ => return None,
        }
    }
    Some(if negative { -total } else { total })
}

fn date(text: &str) -> Option<Value> {
    let (day, time) = text.split_once('T').unwrap_or((text, ""));
    let mut parts = day.splitn(3, '-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: i64 = parts.next()?.parse().ok()?;
    let d: i64 = parts.next()?.parse().ok()?;
    let millis = if time.is_empty() {
        0
    } else {
        u32::try_from(clock_millis(time)?).ok()?
    };
    Some(Value::Date {
        days: days_from_civil(year, month, d),
        millis,
    })
}

fn clock_millis(time: &str) -> Option<i64> {
    let mut parts = time.trim_end_matches('Z').splitn(3, ':');
    let h: i64 = parts.next()?.parse().ok()?;
    let m: i64 = parts.next()?.parse().ok()?;
    let s: f64 = parts.next().unwrap_or("0").parse().ok()?;
    Some((h * 60 + m) * 60_000 + (s * 1000.0).round() as i64)
}

fn number(text: &str) -> Option<Value> {
    if let Ok(n) = text.parse::<i64>() {
        return Some(Value::Int(n));
    }
    let f: f64 = text.parse().ok()?;
    Some(if f.fract() == 0.0 && f.abs() < 1e15 {
        Value::Int(f as i64)
    } else {
        Value::Number(f)
    })
}

/// The text of a cell: its paragraphs, one to a line.
fn paragraphs(cell: &Element) -> String {
    fn walk(e: &Element, out: &mut String) {
        for node in &e.children {
            match node {
                xml::Node::Text(t) => out.push_str(t),
                xml::Node::Elem(child) => match child.name.as_str() {
                    "text:s" => out.push_str(
                        &" ".repeat(
                            child
                                .attr("text:c")
                                .and_then(|c| c.parse().ok())
                                .unwrap_or(1),
                        ),
                    ),
                    "text:tab" => out.push('\t'),
                    "text:line-break" => out.push('\n'),
                    _ => walk(child, out),
                },
            }
        }
    }
    cell.elements()
        .filter(|p| p.name == "text:p" || p.name == "text:h")
        .map(|p| {
            let mut line = String::new();
            walk(p, &mut line);
            line
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// A reference as OpenDocument writes it, `$Sheet1.A1:.B2`, the Excel way:
/// `Sheet1!A1:B2`.
fn excel_reference(inner: &str) -> String {
    let mut parts = Vec::new();
    let (mut part, mut quoted) = (String::new(), false);
    for c in inner.chars() {
        match c {
            '\'' => {
                quoted = !quoted;
                part.push(c);
            }
            ':' if !quoted => parts.push(std::mem::take(&mut part)),
            c => part.push(c),
        }
    }
    parts.push(part);
    let fixed: Vec<String> = parts
        .iter()
        .map(|p| {
            let dot = p
                .char_indices()
                .filter(|(_, c)| *c == '.')
                .map(|(i, _)| i)
                .next_back();
            match dot {
                Some(at) => {
                    let sheet = p[..at].trim_start_matches('$');
                    match sheet {
                        "" => p[at + 1..].to_string(),
                        sheet => format!("{sheet}!{}", &p[at + 1..]),
                    }
                }
                None => p.clone(),
            }
        })
        .collect();
    fixed.join(":")
}

/// An OpenDocument formula in Excel's way of writing it.
fn excel_formula(formula: &str) -> String {
    let body = formula.split_once(':').map_or(formula, |(_, rest)| rest);
    let body = body.strip_prefix('=').unwrap_or(body);
    let mut out = String::new();
    let mut in_text = false;
    let mut chars = body.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                in_text = !in_text;
                out.push(c);
            }
            _ if in_text => out.push(c),
            '[' => {
                let inner: String = chars.by_ref().take_while(|x| *x != ']').collect();
                out.push_str(&excel_reference(&inner));
            }
            ';' => out.push(','),
            c => out.push(c),
        }
    }
    out
}

pub fn read(input: &[u8]) -> Result<Read, Fault> {
    let damaged = || Fault::from("This spreadsheet couldn’t be opened. It may be damaged.");
    let content = zipped::part(input, "content.xml")?.ok_or_else(damaged)?;
    let root = xml::parse(&content)?;
    let mut styles = Styles::default();
    if let Some(more) = zipped::part(input, "styles.xml")?.and_then(|t| xml::parse(&t).ok()) {
        styles.add(&more);
    }
    styles.add(&root);
    let spreadsheet = root.find("office:spreadsheet").ok_or_else(damaged)?;
    let mut read = Read::default();
    let mut cells = 0;
    let mut unsaved = 0;
    let mut dressed = false;
    let mut interned: HashMap<String, Arc<str>> = HashMap::new();
    for table in spreadsheet.elements().filter(|e| e.name == "table:table") {
        let hidden = table
            .attr("table:style-name")
            .is_some_and(|s| styles.hidden_tables.iter().any(|h| h == s));
        let mut sheet = Sheet {
            name: table.attr("table:name").unwrap_or("Sheet").to_string(),
            hidden,
            ..Sheet::default()
        };
        let (defaults, widths) = columns(table, &styles);
        let mut rows: Vec<Vec<Cell>> = Vec::new();
        let mut row_number = 0u32;
        let mut empty_rows = 0usize;
        let mut found: Vec<&Element> = Vec::new();
        collect_rows(table, &mut found);
        for row in found {
            let repeat: usize = row
                .attr("table:number-rows-repeated")
                .and_then(|r| r.parse().ok())
                .unwrap_or(1);
            let mut scan = RowScan {
                styles: &styles,
                defaults: &defaults,
                interned: &mut interned,
                merges: &mut sheet.merges,
                row: row_number,
                dressed: &mut dressed,
                unsaved: &mut unsaved,
            };
            let line = scan.read(row);
            row_number += repeat as u32;
            if line.iter().all(Cell::is_empty) {
                empty_rows += repeat;
                continue;
            }
            rows.extend(std::iter::repeat_n(Vec::new(), empty_rows));
            empty_rows = 0;
            cells += line.len() * repeat;
            if cells > MOST_CELLS {
                return Err(Fault::TooBig);
            }
            rows.extend(std::iter::repeat_n(line, repeat));
        }
        sheet.rows = rows;
        sheet.widths = widths;
        corner(&mut sheet);
        read.book.sheets.push(sheet);
    }
    if unsaved > 0 {
        read.notes.push(Note::new(Code::FormulasUnknown));
    }
    if dressed {
        read.dropped.push("fonts, colours and borders".into());
    }
    let package = zip::ZipArchive::new(Cursor::new(input)).map_err(|_| damaged())?;
    if package
        .file_names()
        .flatten()
        .any(|n| n.starts_with("Pictures/"))
    {
        read.dropped.push("pictures".into());
    }
    if package
        .file_names()
        .flatten()
        .any(|n| n.starts_with("Object "))
    {
        read.dropped.push("charts".into());
    }
    Ok(read)
}

fn collect_rows<'a>(e: &'a Element, out: &mut Vec<&'a Element>) {
    for child in e.elements() {
        match child.name.as_str() {
            "table:table-row" => out.push(child),
            "table:table-row-group" | "table:table-header-rows" | "table:table-rows" => {
                collect_rows(child, out);
            }
            _ => {}
        }
    }
}

/// Default cell styles and widths, one for each column.
fn columns(table: &Element, styles: &Styles) -> (Vec<Option<String>>, Vec<Option<f32>>) {
    fn walk(
        e: &Element,
        styles: &Styles,
        defaults: &mut Vec<Option<String>>,
        widths: &mut Vec<Option<f32>>,
    ) {
        for child in e.elements() {
            match child.name.as_str() {
                "table:table-column" => {
                    let repeat: usize = child
                        .attr("table:number-columns-repeated")
                        .and_then(|r| r.parse().ok())
                        .unwrap_or(1)
                        .min(16_384);
                    let width = child
                        .attr("table:style-name")
                        .and_then(|s| styles.widths.get(s))
                        .copied();
                    let default = child
                        .attr("table:default-cell-style-name")
                        .map(String::from);
                    for _ in 0..repeat {
                        defaults.push(default.clone());
                        widths.push(width);
                    }
                }
                "table:table-column-group"
                | "table:table-columns"
                | "table:table-header-columns" => {
                    walk(child, styles, defaults, widths);
                }
                _ => {}
            }
        }
    }
    let (mut defaults, mut widths) = (Vec::new(), Vec::new());
    walk(table, styles, &mut defaults, &mut widths);
    (defaults, widths)
}

/// Moves the cells to the sheet's own corner, as the other readers do.
fn corner(sheet: &mut Sheet) {
    let rows = sheet
        .rows
        .iter()
        .position(|r| !r.iter().all(Cell::is_empty));
    let Some(top) = rows else {
        sheet.rows.clear();
        sheet.merges.clear();
        sheet.widths.clear();
        return;
    };
    let left = sheet
        .rows
        .iter()
        .map(|r| r.iter().position(|c| !c.is_empty()).unwrap_or(usize::MAX))
        .min()
        .unwrap_or(0);
    sheet.rows.drain(..top);
    for row in &mut sheet.rows {
        row.drain(..left.min(row.len()));
    }
    let width = sheet.rows.iter().map(Vec::len).max().unwrap_or(0);
    for row in &mut sheet.rows {
        row.resize(width, Cell::default());
    }
    let width = width as u32;
    let (top, left) = (top as u32, left as u32);
    let height = sheet.rows.len() as u32;
    sheet.merges = sheet
        .merges
        .iter()
        .filter(|m| m[0] >= top && m[1] >= left)
        .map(|m| [m[0] - top, m[1] - left, m[2] - top, m[3] - left])
        .filter(|m| m[0] < height && m[1] < width)
        .collect();
    let widths: Vec<Option<f32>> = sheet
        .widths
        .iter()
        .skip(left as usize)
        .take(width as usize)
        .copied()
        .collect();
    sheet.widths = if widths.iter().any(Option::is_some) {
        widths
    } else {
        Vec::new()
    };
}

/// Where a row is read, and what it learns on the way.
struct RowScan<'a> {
    styles: &'a Styles,
    defaults: &'a [Option<String>],
    interned: &'a mut HashMap<String, Arc<str>>,
    merges: &'a mut Vec<[u32; 4]>,
    row: u32,
    dressed: &'a mut bool,
    unsaved: &'a mut usize,
}

impl RowScan<'_> {
    fn read(&mut self, row: &Element) -> Vec<Cell> {
        let mut line: Vec<Cell> = Vec::new();
        let mut pending = 0usize;
        for cell in row.elements() {
            let covered = match cell.name.as_str() {
                "table:table-cell" => false,
                "table:covered-table-cell" => true,
                _ => continue,
            };
            let repeat: usize = cell
                .attr("table:number-columns-repeated")
                .and_then(|r| r.parse().ok())
                .unwrap_or(1)
                .min(16_384);
            let column = line.len() + pending;
            let style = cell
                .attr("table:style-name")
                .or_else(|| self.defaults.get(column).and_then(Option::as_deref));
            let made = if covered {
                Cell::default()
            } else {
                let (made, unknown) = read_cell(cell, style, self.styles, self.interned);
                *self.unsaved += usize::from(unknown);
                if !made.is_empty() && style.is_some_and(|s| self.styles.is_dressed(s)) {
                    *self.dressed = true;
                }
                let span = |name: &str| {
                    cell.attr(name)
                        .and_then(|n| n.parse::<u32>().ok())
                        .unwrap_or(1)
                        .max(1)
                };
                let (across, down) = (
                    span("table:number-columns-spanned"),
                    span("table:number-rows-spanned"),
                );
                if across > 1 || down > 1 {
                    let first = column as u32;
                    self.merges
                        .push([self.row, first, self.row + down - 1, first + across - 1]);
                }
                made
            };
            if made.is_empty() {
                pending += repeat;
                continue;
            }
            line.extend(std::iter::repeat_n(Cell::default(), pending));
            pending = 0;
            line.extend(std::iter::repeat_n(made, repeat));
        }
        line
    }
}

fn read_cell(
    cell: &Element,
    style: Option<&str>,
    styles: &Styles,
    interned: &mut HashMap<String, Arc<str>>,
) -> (Cell, bool) {
    let kind = cell.attr("office:value-type");
    let text = || paragraphs(cell);
    let code = style
        .and_then(|s| styles.code(s))
        .filter(|c| *c != "General");
    let mut value = match kind {
        Some("float" | "percentage" | "currency") => cell
            .attr("office:value")
            .and_then(number)
            .unwrap_or_else(|| Value::Text(text())),
        Some("date") => cell
            .attr("office:date-value")
            .and_then(date)
            .unwrap_or_else(|| Value::Text(text())),
        Some("time") => match cell.attr("office:time-value").and_then(duration) {
            Some(ms)
                if (0..MILLIS_PER_DAY).contains(&ms) && !code.is_some_and(|c| c.contains("[h")) =>
            {
                Value::Clock(ms as u32)
            }
            Some(ms) => Value::Time(ms),
            None => Value::Text(text()),
        },
        Some("boolean") => Value::Bool(cell.attr("office:boolean-value") == Some("true")),
        Some("string") if cell.attr("calcext:value-type") == Some("error") => Value::Error(text()),
        Some("string") => match cell.attr("office:string-value") {
            Some(s) => Value::Text(s.to_string()),
            None => Value::Text(text()),
        },
        _ => match text() {
            t if t.is_empty() => Value::Empty,
            t => Value::Text(t),
        },
    };
    if matches!(&value, Value::Text(t) if t.is_empty()) {
        value = Value::Empty;
    }
    let mut made = Cell::of(value);
    if !matches!(
        made.value,
        Value::Text(_) | Value::Empty | Value::Bool(_) | Value::Error(_)
    ) {
        made.format = code.map(|c| interned.entry(c.into()).or_insert_with(|| c.into()).clone());
    }
    let mut unknown = false;
    if let Some(formula) = cell.attr("table:formula") {
        let text = excel_formula(formula);
        if made.is_empty() && kind.is_none() {
            made = Cell::of(Value::Unsaved(format!("={text}")));
            unknown = true;
        } else {
            made.formula = Some(text);
        }
    }
    (made, unknown)
}

//! What calamine leaves out of an XLSX file: the widths columns were given,
//! and which parts of the package this converter does not carry over.

use std::collections::HashMap;
use std::io::{BufReader, Cursor};

use quick_xml::Reader;
use quick_xml::events::Event;

use crate::xml;
use crate::zipped;

/// Column widths set by hand: first column, last column, characters.
pub type Widths = Vec<(u32, u32, f32)>;

fn attribute(e: &quick_xml::events::BytesStart, name: &str) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.as_ref() == name.as_bytes())
        .and_then(|a| {
            a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .ok()
                .map(|v| v.into_owned())
        })
}

/// Sheet names and where their XML lives in the package.
fn sheet_paths(input: &[u8]) -> Vec<(String, String)> {
    let part = |path: &str| {
        zipped::part(input, path)
            .ok()
            .flatten()
            .and_then(|text| xml::parse(&text).ok())
    };
    let (Some(book), Some(rels)) = (part("xl/workbook.xml"), part("xl/_rels/workbook.xml.rels"))
    else {
        return Vec::new();
    };
    let target = |id: &str| {
        rels.elements()
            .find(|r| r.attr("Id") == Some(id))
            .and_then(|r| r.attr("Target"))
            .map(|t| match t.strip_prefix('/') {
                Some(absolute) => absolute.to_string(),
                None => format!("xl/{t}"),
            })
    };
    book.find("sheets")
        .into_iter()
        .flat_map(|sheets| sheets.elements())
        .filter_map(|s| Some((s.attr("name")?.to_string(), target(s.attr("r:id")?)?)))
        .collect()
}

/// The `<cols>` of one sheet, which come before any of its cells.
fn read_widths(input: &[u8], path: &str) -> Widths {
    let Ok(mut zip) = zip::ZipArchive::new(Cursor::new(input)) else {
        return Vec::new();
    };
    let Ok(file) = zip.by_name(path) else {
        return Vec::new();
    };
    let mut reader = Reader::from_reader(BufReader::new(file));
    let mut buffer = Vec::new();
    let mut widths = Vec::new();
    while let Ok(event) = reader.read_event_into(&mut buffer) {
        match event {
            Event::Start(ref e) | Event::Empty(ref e) if e.local_name().as_ref() == b"col" => {
                let number = |name: &str| attribute(e, name)?.parse::<u32>().ok();
                let custom = attribute(e, "customWidth").is_some_and(|v| v == "1" || v == "true");
                let width = attribute(e, "width").and_then(|w| w.parse::<f32>().ok());
                if let (true, Some(first), Some(last), Some(width)) =
                    (custom, number("min"), number("max"), width)
                {
                    widths.push((first - 1, last.min(16_384) - 1, width));
                }
            }
            Event::Start(ref e) if e.local_name().as_ref() == b"sheetData" => break,
            Event::Eof => break,
            _ => {}
        }
        buffer.clear();
    }
    widths
}

pub fn widths(input: &[u8]) -> HashMap<String, Widths> {
    sheet_paths(input)
        .into_iter()
        .map(|(name, path)| (name, read_widths(input, &path)))
        .collect()
}

/// Things in the package that the new file will not have.
pub fn left_behind(input: &[u8]) -> Vec<&'static str> {
    let Ok(zip) = zip::ZipArchive::new(Cursor::new(input)) else {
        return Vec::new();
    };
    let has = |prefix: &str| zip.file_names().flatten().any(|n| n.starts_with(prefix));
    let mut left = Vec::new();
    if has("xl/charts/") {
        left.push("charts");
    }
    if has("xl/media/") {
        left.push("pictures");
    }
    left
}

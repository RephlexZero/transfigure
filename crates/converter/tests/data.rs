//! Tabular and structured data: what survives a conversion and what the
//! person is told. Odd inputs live in `fixtures/data/` (see
//! `fixtures/generate.py`); small ones are written inline.

use std::io::Cursor;
use std::path::Path;

use calamine::{Data, Reader};
use converter::Output;
use serde_json::Value;

fn fixture(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/data")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn ext(name: &str) -> &str {
    name.rsplit('.').next().expect("an extension")
}

fn convert(input: &[u8], from: &str, to: &str) -> Result<Output, String> {
    converter::convert_file(
        input,
        &serde_json::json!({ "from": from, "to": to }).to_string(),
    )
}

fn convert_fixture(name: &str, to: &str) -> Output {
    convert(&fixture(name), ext(name), to).unwrap_or_else(|e| panic!("{name} to {to}: {e}"))
}

fn text(part: &converter::Part) -> String {
    String::from_utf8(part.data.clone()).expect("UTF-8 output")
}

fn labels(out: &Output) -> Vec<&str> {
    out.files.iter().map(|p| p.label.as_str()).collect()
}

fn json(out: &Output) -> Value {
    assert_eq!(out.files.len(), 1, "{:?}", labels(out));
    serde_json::from_slice(&out.files[0].data).expect("JSON output")
}

type Sheets = Vec<(String, Vec<Vec<Data>>)>;

fn workbook(data: &[u8]) -> Sheets {
    let mut book = calamine::open_workbook_auto_from_rs(Cursor::new(data)).expect("a workbook");
    book.sheet_names()
        .into_iter()
        .map(|name| {
            let range = book.worksheet_range(&name).expect("a readable sheet");
            let rows = range.rows().map(<[Data]>::to_vec).collect();
            (name, rows)
        })
        .collect()
}

fn names(sheets: &Sheets) -> Vec<&str> {
    sheets.iter().map(|(n, _)| n.as_str()).collect()
}

// ── Workbooks: sheets, order, hidden sheets ─────────────

#[test]
fn xls_and_ods_keep_the_workbook_order_of_their_sheets() {
    for name in ["order.xlsx", "order.xls", "order.ods"] {
        let out = convert_fixture(name, "csv");
        assert_eq!(labels(&out), ["Sales", "Archive"], "{name}");
        assert!(text(&out.files[0]).contains("real data"), "{name}");
        assert!(text(&out.files[1]).contains("old archive"), "{name}");
    }
}

#[test]
fn a_workbook_becomes_one_workbook_with_every_sheet_named() {
    for name in ["order.xls", "order.ods"] {
        let out = convert_fixture(name, "xlsx");
        assert_eq!(out.files.len(), 1, "{name}");
        let sheets = workbook(&out.files[0].data);
        assert_eq!(names(&sheets), ["Sales", "Archive"], "{name}");
        assert_eq!(sheets[0].1[1][0], Data::String("real data".into()));
        assert_eq!(sheets[1].1[0][0], Data::String("old archive".into()));
    }
}

#[test]
fn several_sheets_make_a_json_object_and_one_sheet_an_array() {
    let several = json(&convert_fixture("order.xls", "json"));
    assert_eq!(several["Sales"][0]["item"], "real data");
    assert_eq!(several["Sales"][0]["qty"], 1);
    assert!(several["Archive"].is_array());
    let one = json(&convert_fixture("empty-first.xlsx", "json"));
    assert_eq!(one, serde_json::json!([{"a": 1, "b": 2}]));
}

#[test]
fn tsv_gets_a_file_per_sheet_too() {
    let out = convert_fixture("order.ods", "tsv");
    assert_eq!(labels(&out), ["Sales", "Archive"]);
    assert_eq!(text(&out.files[0]), "item\tqty\nreal data\t1\n");
}

#[test]
fn hidden_and_very_hidden_sheets_are_left_out_and_named() {
    for to in ["csv", "json", "xlsx"] {
        let out = convert_fixture("hidden.xlsx", to);
        assert_eq!(
            out.notes,
            [
                "Left out the hidden sheet “Rates”.",
                "Left out the hidden sheet “Internal”."
            ],
            "{to}"
        );
        match to {
            "xlsx" => assert_eq!(names(&workbook(&out.files[0].data)), ["Visible"]),
            _ => assert!(!text(&out.files[0]).contains("SECRET"), "{to}"),
        }
        assert_eq!(out.files.len(), 1);
        assert_eq!(out.files[0].label, "");
    }
}

#[test]
fn a_workbook_of_only_hidden_sheets_is_converted_and_says_so() {
    let out = convert_fixture("all-hidden.xlsx", "csv");
    assert_eq!(labels(&out), ["Only", "Other"]);
    assert_eq!(
        out.notes,
        ["Every sheet in this workbook is hidden, so all of them were converted."]
    );
}

#[test]
fn sheets_with_no_cells_are_skipped() {
    let out = convert_fixture("empty-first.xlsx", "csv");
    assert_eq!(labels(&out), [""]);
    assert_eq!(text(&out.files[0]), "a,b\n1,2\n");
    let book = workbook(&convert_fixture("empty-first.xlsx", "xlsx").files[0].data);
    assert_eq!(names(&book), ["Data"]);
}

#[test]
fn sheet_names_are_made_valid_and_unique_for_excel() {
    let out = convert_fixture("names.ods", "xlsx");
    let sheets = workbook(&out.files[0].data);
    let names = names(&sheets);
    assert_eq!(names.len(), 6);
    for name in &names {
        assert!(name.encode_utf16().count() <= 31, "{name}");
        assert!(
            !name.contains(['[', ']', ':', '*', '?', '/', '\\']),
            "{name}"
        );
        assert!(!name.starts_with('\'') && !name.ends_with('\''), "{name}");
    }
    let mut lowered: Vec<String> = names.iter().map(|n| n.to_lowercase()).collect();
    lowered.sort();
    lowered.dedup();
    assert_eq!(lowered.len(), 6, "{names:?}");
    assert_eq!(sheets[3].1[0][0], Data::String("four".into()));
    assert_eq!(sheets[4].1[0][0], Data::String("five".into()));
}

// ── Dates and times ─────────────────────────────────────

#[test]
fn dates_in_the_1904_system_are_read_correctly() {
    for to in ["csv", "json"] {
        let out = convert_fixture("d1904.xlsx", to);
        assert!(text(&out.files[0]).contains("2024-02-29"), "{to}");
    }
}

#[test]
fn dates_times_and_durations_keep_their_shapes_and_milliseconds() {
    let out = convert_fixture("dates.xlsx", "csv");
    assert_eq!(
        text(&out.files[0]),
        "kind,value\n\
         date,2024-02-29\n\
         almost midnight,2024-12-31T23:59:59.6\n\
         rounds up,2025-01-01\n\
         millis,2024-03-01T01:02:03.456\n\
         datetime,2024-03-01T12:30:00\n\
         time,08:15:30\n\
         first day,1900-01-01\n\
         duration,36:05:07\n"
    );
}

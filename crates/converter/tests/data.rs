//! Tabular and structured data: what survives a conversion and what the
//! person is told. Odd inputs live in `fixtures/data/` (see
//! `fixtures/generate.py`); small ones are written inline.

use std::io::Cursor;
use std::path::Path;

use calamine::{Data, Reader};
use check::Output;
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
    check::convert_file(
        input,
        &serde_json::json!({ "from": from, "to": to }).to_string(),
    )
}

fn convert_fixture(name: &str, to: &str) -> Output {
    convert(&fixture(name), ext(name), to).unwrap_or_else(|e| panic!("{name} to {to}: {e}"))
}

fn text(part: &check::Part) -> String {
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
            ["2 hidden sheets were left out: Rates, Internal."],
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

// ── Big and precise numbers ─────────────────────────────

const IDS: &str = "user,tweet_id\nann,1234567890123456789\nbob,1234567890123456700\n";

#[test]
fn long_ids_survive_csv_to_xlsx_to_csv() {
    let xlsx = convert(IDS.as_bytes(), "csv", "xlsx").unwrap();
    let sheet = &workbook(&xlsx.files[0].data)[0].1;
    assert_eq!(sheet[1][1], Data::String("1234567890123456789".into()));
    assert_eq!(sheet[2][1], Data::String("1234567890123456700".into()));
    let back = convert(&xlsx.files[0].data, "xlsx", "csv").unwrap();
    assert_eq!(text(&back.files[0]), IDS);
}

#[test]
fn every_digit_count_from_16_to_19_round_trips() {
    let ids = [
        "1234567890123456",
        "98765432109876543",
        "123456789012345678",
    ];
    let csv = format!("id\n{}\n9223372036854775807\n", ids.join("\n"));
    let xlsx = convert(csv.as_bytes(), "csv", "xlsx").unwrap();
    let back = convert(&xlsx.files[0].data, "xlsx", "csv").unwrap();
    assert_eq!(text(&back.files[0]), csv);
}

#[test]
fn json_integers_a_double_cannot_hold_are_written_as_text_in_xlsx() {
    let out = convert(br#"[{"id":9007199254740993,"n":42}]"#, "json", "xlsx").unwrap();
    let sheet = &workbook(&out.files[0].data)[0].1;
    assert_eq!(sheet[1][0], Data::String("9007199254740993".into()));
    assert_eq!(sheet[1][1], Data::Float(42.0));
}

#[test]
fn json_numbers_too_big_or_precise_for_a_double_keep_their_digits_in_csv() {
    let source = br#"{"a":12345678901234567890123,"b":18446744073709551615,"c":0.1234567890123456789,"d":1.5}"#;
    let out = convert(source, "json", "csv").unwrap();
    assert_eq!(
        text(&out.files[0]),
        "a,b,c,d\n12345678901234567890123,18446744073709551615,0.1234567890123456789,1.5\n"
    );
}

#[test]
fn json_to_json_leaves_every_digit_alone() {
    let source = br#"{"a":12345678901234567890123,"c":0.1234567890123456789}"#;
    let out = convert(source, "json", "json").unwrap();
    let text = text(&out.files[0]);
    assert!(text.contains("12345678901234567890123"), "{text}");
    assert!(text.contains("0.1234567890123456789"), "{text}");
}

#[test]
fn toml_cannot_hold_such_numbers_so_it_gets_their_text_and_a_note() {
    let source = br#"{"big":18446744073709551615,"fine":7,"long":0.1234567890123456789}"#;
    let out = convert(source, "json", "toml").unwrap();
    let toml = text(&out.files[0]);
    assert!(toml.contains("big = \"18446744073709551615\""), "{toml}");
    assert!(toml.contains("fine = 7"), "{toml}");
    assert!(toml.contains("long = \"0.1234567890123456789\""), "{toml}");
    assert_eq!(
        out.notes,
        ["Some numbers have more digits than the new format keeps, so they were written as text."]
    );
}

// ── One type per column ─────────────────────────────────

const PRICES: &str = "id,price\na,12.50\nb,12.55\nc,10.00\nd,1.5\n";

fn styles_xml(xlsx: &[u8]) -> String {
    let mut zip = zip::ZipArchive::new(Cursor::new(xlsx)).expect("a zip");
    let mut text = String::new();
    std::io::Read::read_to_string(&mut zip.by_name("xl/styles.xml").unwrap(), &mut text).unwrap();
    text
}

#[test]
fn a_column_of_prices_is_all_numbers_and_shows_its_decimals() {
    let out = convert(PRICES.as_bytes(), "csv", "xlsx").unwrap();
    let sheet = &workbook(&out.files[0].data)[0].1;
    let prices: Vec<&Data> = sheet.iter().skip(1).map(|r| &r[1]).collect();
    assert_eq!(
        prices,
        [
            &Data::Float(12.5),
            &Data::Float(12.55),
            &Data::Float(10.0),
            &Data::Float(1.5)
        ]
    );
    assert!(styles_xml(&out.files[0].data).contains("formatCode=\"0.00\""));
}

#[test]
fn csv_to_json_uses_numbers_only_when_they_print_the_same() {
    let out = convert(PRICES.as_bytes(), "csv", "json").unwrap();
    let prices: Vec<Value> = json(&out)
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["price"].clone())
        .collect();
    assert_eq!(prices, ["12.50", "12.55", "10.00", "1.5"]);
    let plain = convert(b"n,x\n1,0.5\n2,-2.25\n", "csv", "json").unwrap();
    assert_eq!(
        json(&plain),
        serde_json::json!([{"n": 1, "x": 0.5}, {"n": 2, "x": -2.25}])
    );
}

#[test]
fn one_value_that_is_not_a_number_keeps_its_whole_column_as_text() {
    for column in [
        ["00420", "0"],
        ["+44", "7"],
        ["1,000", "5"],
        ["12", "n/a"],
        ["1234567890123456", "7"],
    ] {
        let csv = format!("code\n\"{}\"\n\"{}\"\n", column[0], column[1]);
        let xlsx = convert(csv.as_bytes(), "csv", "xlsx").unwrap();
        let sheet = &workbook(&xlsx.files[0].data)[0].1;
        for (row, expected) in sheet.iter().skip(1).zip(column) {
            assert_eq!(row[0], Data::String(expected.into()), "{column:?}");
        }
        let json = json(&convert(csv.as_bytes(), "csv", "json").unwrap());
        assert_eq!(json[1]["code"], column[1], "{column:?}");
    }
}

#[test]
fn csv_to_tsv_keeps_every_digit_of_every_value() {
    let csv = "a,b\n1.10,007\n2.50,1e3\n";
    let out = convert(csv.as_bytes(), "csv", "tsv").unwrap();
    assert_eq!(text(&out.files[0]), "a\tb\n1.10\t007\n2.50\t1e3\n");
}

// ── Delimited text and JSON as files really come ────────

fn utf16(text: &str, big_endian: bool) -> Vec<u8> {
    std::iter::once(0xfeff)
        .chain(text.encode_utf16())
        .flat_map(|u| {
            if big_endian {
                u.to_be_bytes()
            } else {
                u.to_le_bytes()
            }
        })
        .collect()
}

#[test]
fn utf16_csv_and_tsv_are_read_as_text() {
    for big in [false, true] {
        let csv = utf16("Name,Größe\nJosé,1\n日本,2\n", big);
        let out = convert(&csv, "csv", "json").unwrap();
        assert_eq!(
            json(&out),
            serde_json::json!([{"Name": "José", "Größe": 1}, {"Name": "日本", "Größe": 2}])
        );
        assert!(out.notes.is_empty());
        let tsv = utf16("Name\tGröße\nJosé\t1\n", big);
        let out = convert(&tsv, "tsv", "json").unwrap();
        assert_eq!(
            json(&out),
            serde_json::json!([{"Name": "José", "Größe": 1}])
        );
    }
}

#[test]
fn windows_text_csv_keeps_its_letters_and_says_it_was_a_guess() {
    let out = convert(
        b"Name;Preis\nM\xfcller;5 \x80\nK\xf6ln;3 \x80\n",
        "csv",
        "json",
    )
    .unwrap();
    assert_eq!(
        json(&out),
        serde_json::json!([{"Name": "Müller", "Preis": "5 €"}, {"Name": "Köln", "Preis": "3 €"}])
    );
    assert_eq!(out.notes.len(), 1);
    assert!(out.notes[0].contains("Windows"), "{:?}", out.notes);
}

#[test]
fn json_with_a_byte_order_mark_or_in_utf16_converts_to_tables() {
    let with_mark = [b"\xef\xbb\xbf".as_slice(), br#"[{"a":1}]"#].concat();
    let from_utf16 = utf16(r#"[{"a":1}]"#, false);
    for input in [with_mark, from_utf16] {
        for to in ["csv", "xlsx"] {
            convert(&input, "json", to).unwrap_or_else(|e| panic!("{to}: {e}"));
        }
        assert_eq!(
            text(&convert(&input, "json", "csv").unwrap().files[0]),
            "a\n1\n"
        );
    }
}

#[test]
fn json_in_an_unmarked_old_encoding_says_it_was_a_guess() {
    let out = convert(b"[{\"n\":\"Caf\xe9\"}]", "json", "csv").unwrap();
    assert_eq!(text(&out.files[0]), "n\nCafé\n");
    assert!(out.notes[0].contains("Windows"));
}

#[test]
fn a_sep_line_names_the_delimiter_and_is_not_data() {
    for (input, expected) in [
        ("sep=;\na;b\n1;2\n", "a\tb\n1\t2\n"),
        ("sep=|\r\nx|y\r\n3|4\r\n", "x\ty\n3\t4\n"),
        ("SEP=,\na,b\n1,2\n", "a\tb\n1\t2\n"),
    ] {
        let out = convert(input.as_bytes(), "csv", "tsv").unwrap();
        assert_eq!(text(&out.files[0]), expected, "{input:?}");
    }
}

#[test]
fn the_delimiter_is_the_one_most_records_agree_on() {
    let titled = "My Report\nid;name\n1;x\n2;y\n";
    let out = convert(titled.as_bytes(), "csv", "tsv").unwrap();
    assert_eq!(text(&out.files[0]), "My Report\nid\tname\n1\tx\n2\ty\n");
    let commas_in_the_title = "Report, 2024, draft\nid;name\n1;x\n2;y\n";
    let out = convert(commas_in_the_title.as_bytes(), "csv", "tsv").unwrap();
    assert_eq!(
        text(&out.files[0]),
        "Report, 2024, draft\nid\tname\n1\tx\n2\ty\n"
    );
}

#[test]
fn a_stray_quote_does_not_swallow_the_rest_of_a_csv() {
    let csv = "a,b\nHe said \"hi\",2\n\"unclosed,3\nx,4\ny,5\n";
    let out = convert(csv.as_bytes(), "csv", "json").unwrap();
    assert_eq!(
        json(&out),
        serde_json::json!([
            {"a": "He said \"hi\"", "b": 2},
            {"a": "\"unclosed", "b": 3},
            {"a": "x", "b": 4},
            {"a": "y", "b": 5},
        ])
    );
    assert_eq!(
        out.notes,
        ["A quotation mark was never closed, so it was read as an ordinary character."]
    );
}

#[test]
fn a_well_quoted_csv_gives_no_quote_note() {
    let csv = "a,b\n\"x, y\",\"line\nbreak\"\n\"say \"\"hi\"\"\",2\n";
    let out = convert(csv.as_bytes(), "csv", "json").unwrap();
    assert!(out.notes.is_empty());
    assert_eq!(json(&out)[0]["b"], "line\nbreak");
    assert_eq!(json(&out)[1]["a"], "say \"hi\"");
}

#[test]
fn in_a_tsv_a_quote_opens_a_field_only_if_it_closes_properly() {
    let inch = "a\tb\n\"5 inch\t3\nx\t4\ny\t5\n";
    let out = convert(inch.as_bytes(), "tsv", "json").unwrap();
    assert_eq!(
        json(&out),
        serde_json::json!([
            {"a": "\"5 inch", "b": 3},
            {"a": "x", "b": 4},
            {"a": "y", "b": 5},
        ])
    );
    let proper = "a\tb\n\"one\ttwo\"\t1\n\"say \"\"hi\"\"\"\t2\n";
    let out = convert(proper.as_bytes(), "tsv", "json").unwrap();
    assert_eq!(json(&out)[0]["a"], "one\ttwo");
    assert_eq!(json(&out)[1]["a"], "say \"hi\"");
}

// ── YAML and TOML ───────────────────────────────────────

fn yaml_of(json: &str) -> String {
    text(&convert(json.as_bytes(), "json", "yaml").unwrap().files[0])
}

#[test]
fn strings_yaml_would_read_as_something_else_are_quoted() {
    let risky = [
        "NO",
        "no",
        "No",
        "yes",
        "Yes",
        "ON",
        "off",
        "Off",
        "y",
        "N",
        "true",
        "False",
        "null",
        "Null",
        "~",
        "1:20",
        "12:30:45",
        "1_000",
        "2024-02-29",
        "2024-02-29 10:00:00",
        "2024-01-01",
        "2001-12-14t21:59:43.10-05:00",
        "190:20:30",
        "0o17",
        "0b101",
        "-.5",
        ".nan",
        "=",
        "<<",
        "007",
        "1.0",
        "0x1f",
        "1e3",
        ".inf",
        "a: b",
        "# c",
        "- x",
        " padded",
        "tail ",
        "",
        "line\nbreak",
        "ends:",
        "@home",
        "*star",
        "&anchor",
        "!tag",
        "%dir",
        "'q'",
        "[x]",
        "{y}",
    ];
    for s in risky {
        let doc = serde_json::json!({ "k": s }).to_string();
        let yaml = yaml_of(&doc);
        let quoted = serde_json::to_string(s).unwrap();
        assert_eq!(yaml, format!("k: {quoted}\n"), "{s:?}");
    }
}

#[test]
fn keys_yaml_would_read_as_something_else_are_quoted_too() {
    let yaml = yaml_of(r#"{"no":1,"yes":2,"On":3,"y":4,"1:20":5,"<<":6,"fine":7}"#);
    assert_eq!(
        yaml,
        "\"no\": 1\n\"yes\": 2\n\"On\": 3\n\"y\": 4\n\"1:20\": 5\n\"<<\": 6\nfine: 7\n"
    );
}

#[test]
fn ordinary_strings_stay_unquoted() {
    let yaml =
        yaml_of(r#"{"name":"Alice Smith","path":"usr/local/bin","mail":"a@b.com","code":"x1"}"#);
    assert_eq!(
        yaml,
        "name: Alice Smith\npath: usr/local/bin\nmail: a@b.com\ncode: x1\n"
    );
}

#[test]
fn yaml_written_here_reads_back_the_same_in_a_yaml_1_1_reader() {
    let doc = serde_json::json!({
        "a": ["NO", {"y": "yes", "list": [1, [2, 3], []]}, {}],
        "empty": {},
        "text": "two\nlines",
        "when": "2024-02-29",
        "n": null,
        "t": true
    });
    let yaml = yaml_of(&doc.to_string());
    let back = json(&convert(yaml.as_bytes(), "yaml", "json").unwrap());
    assert_eq!(back, doc, "{yaml}");
}

#[test]
fn numbers_keep_their_digits_in_yaml() {
    let yaml = yaml_of(
        r#"{"a":12345678901234567890123,"b":18446744073709551615,"c":0.1234567890123456789,"e":1e5,"f":-2.50}"#,
    );
    assert_eq!(
        yaml,
        "a: 12345678901234567890123\nb: 18446744073709551615\nc: 0.1234567890123456789\ne: 100000.0\nf: -2.50\n"
    );
}

#[test]
fn yaml_merge_keys_are_applied() {
    let yaml = "defaults: &d {adapter: pg, host: localhost}\n\
                dev: {<<: *d, db: dev}\n\
                several: {<<: [*d, {host: other, extra: 1}], own: 2}\n";
    let out = json(&convert(yaml.as_bytes(), "yaml", "json").unwrap());
    assert_eq!(
        out["dev"],
        serde_json::json!({"adapter": "pg", "host": "localhost", "db": "dev"})
    );
    assert_eq!(
        out["several"],
        serde_json::json!({"adapter": "pg", "host": "localhost", "extra": 1, "own": 2})
    );
    assert!(!text(&convert(yaml.as_bytes(), "yaml", "toml").unwrap().files[0]).contains("<<"));
}

#[test]
fn a_merge_key_that_points_at_nothing_useful_is_a_plain_error() {
    let err = convert(b"a: {<<: 5}\n", "yaml", "json").unwrap_err();
    assert!(err.contains("merge"), "{err}");
    assert!(!err.contains("serde"), "{err}");
}

fn key_order(value: &Value) -> Vec<&str> {
    value
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect()
}

#[test]
fn toml_keeps_the_order_of_its_keys() {
    let toml =
        "title = \"t\"\nzeta = 1\nalpha = 2\n\n[table]\nb = 1\na = 2\n\n[[list]]\nz = 1\ny = 2\n";
    let out = json(&convert(toml.as_bytes(), "toml", "json").unwrap());
    assert_eq!(key_order(&out), ["title", "zeta", "alpha", "table", "list"]);
    assert_eq!(key_order(&out["table"]), ["b", "a"]);
    assert_eq!(key_order(&out["list"][0]), ["z", "y"]);
}

#[test]
fn json_to_toml_keeps_the_order_of_its_keys() {
    let out = convert(br#"{"z":1,"a":2,"m":{"y":1,"b":2}}"#, "json", "toml").unwrap();
    assert_eq!(text(&out.files[0]), "z = 1\na = 2\n\n[m]\ny = 1\nb = 2\n");
}

// ── XML ─────────────────────────────────────────────────

fn xml_to_json(xml: &str) -> Value {
    json(&convert(xml.as_bytes(), "xml", "json").unwrap())
}

fn json_to_xml(json: &str) -> String {
    text(&convert(json.as_bytes(), "json", "xml").unwrap().files[0])
}

#[test]
fn declared_entities_are_expanded_and_unknown_ones_stay_as_written() {
    let xml = r#"<!DOCTYPE r [<!ENTITY co "Acme Ltd"><!ENTITY both "&co; and &co;">]><r a="by &co;"><n>Pay &co; now &eacute;</n><m>&both;</m></r>"#;
    let v = xml_to_json(xml);
    assert_eq!(v["r"]["n"], "Pay Acme Ltd now &eacute;");
    assert_eq!(v["r"]["m"], "Acme Ltd and Acme Ltd");
    assert_eq!(v["r"]["@a"], "by Acme Ltd");
}

#[test]
fn entities_that_multiply_are_refused_with_a_plain_error() {
    let mut dtd = String::from("<!ENTITY a0 \"xxxxxxxxxx\">");
    for i in 1..10 {
        let refs = format!("&a{};", i - 1).repeat(10);
        dtd.push_str(&format!("<!ENTITY a{i} \"{refs}\">"));
    }
    let xml = format!("<!DOCTYPE r [{dtd}]><r>&a9;</r>");
    let err = convert(xml.as_bytes(), "xml", "json").unwrap_err();
    assert!(err.contains("entities"), "{err}");
    let many = format!(
        "<!DOCTYPE r [<!ENTITY big \"{}\">]><r>{}</r>",
        "y".repeat(10_000),
        "&big;".repeat(1000)
    );
    assert!(convert(many.as_bytes(), "xml", "json").is_err());
}

#[test]
fn text_mixed_with_elements_keeps_its_order() {
    let xml = "<p>Hello <b>big</b> world <i>ok</i> end</p>";
    let v = xml_to_json(xml);
    assert_eq!(
        v["p"]["#content"],
        serde_json::json!(["Hello ", {"b": "big"}, " world ", {"i": "ok"}, " end"])
    );
    let back = json_to_xml(&v.to_string());
    assert_eq!(
        back,
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<p>Hello <b>big</b> world <i>ok</i> end</p>\n"
    );
    assert_eq!(xml_to_json(&back), v);
}

#[test]
fn indentation_between_elements_is_still_not_content() {
    let v = xml_to_json("<a>\n  <b>1</b>\n  <c>2</c>\n</a>");
    assert_eq!(v, serde_json::json!({"a": {"b": "1", "c": "2"}}));
}

const NAMESPACED: &str = r#"<s:feed xmlns:s="urn:s" xmlns="urn:d" xmlns:xsi="urn:x" version="2"><s:entry xsi:type="t">v</s:entry></s:feed>"#;

#[test]
fn namespace_declarations_survive_a_trip_through_json() {
    let v = xml_to_json(NAMESPACED);
    assert_eq!(v["s:feed"]["@xmlns:s"], "urn:s");
    assert_eq!(v["s:feed"]["@xmlns"], "urn:d");
    let back = json_to_xml(&v.to_string());
    assert!(back.contains(r#"xmlns:s="urn:s""#), "{back}");
    assert!(
        back.contains(r#"<s:entry xsi:type="t">v</s:entry>"#),
        "{back}"
    );
    assert_eq!(xml_to_json(&back), v);
}

#[test]
fn a_prefix_with_no_declaration_is_made_into_an_ordinary_name() {
    let xml = json_to_xml(r#"{"s:feed":{"@version":"2","@xsi:type":"t","s:entry":"v"}}"#);
    assert!(
        xml.contains(r#"<s_feed version="2" xsi_type="t">"#),
        "{xml}"
    );
    assert!(xml.contains("<s_entry>v</s_entry>"), "{xml}");
}

#[test]
fn characters_xml_forbids_are_left_out_with_a_note() {
    let out = convert(br#"{"a":"x\u0001y\u000bz","b":"fine"}"#, "json", "xml").unwrap();
    let xml = text(&out.files[0]);
    assert!(xml.contains("<a>xyz</a>"), "{xml:?}");
    assert_eq!(
        out.notes,
        ["Some characters can’t be stored in the new format, so they were left out."]
    );
    let clean = convert(br#"{"a":"fine"}"#, "json", "xml").unwrap();
    assert!(clean.notes.is_empty());
}

#[test]
fn keys_that_become_the_same_xml_name_stay_apart() {
    let xml = json_to_xml(r#"{"r":{"first name":"A","first_name":"B"}}"#);
    assert!(
        xml.contains(r#"<first_name name="first name">A</first_name>"#),
        "{xml}"
    );
    assert!(
        xml.contains(r#"<first_name_2 name="first_name">B</first_name_2>"#),
        "{xml}"
    );
}

#[test]
fn nested_and_empty_arrays_keep_their_shape_in_xml() {
    let xml = json_to_xml("[[1,2],[3]]");
    assert_eq!(
        xml,
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<root>\n  <item>\n    <item>1</item>\n    <item>2</item>\n  </item>\n  <item>\n    <item>3</item>\n  </item>\n</root>\n"
    );
    assert!(json_to_xml(r#"{"r":{"a":[],"b":1}}"#).contains("<a/>"));
    assert!(json_to_xml("[]").contains("<root/>"));
}

#[test]
fn line_breaks_in_attributes_are_escaped() {
    let xml = json_to_xml(r#"{"e":{"@v":"a\nb\tc\rd"}}"#);
    assert!(xml.contains(r#"v="a&#10;b&#9;c&#13;d""#), "{xml}");
    assert_eq!(xml_to_json(&xml)["e"]["@v"], "a\nb\tc\rd");
}

#[test]
fn truncated_xml_is_an_error_naming_what_is_open() {
    let err = convert(b"<a><b>x</b><c>y", "xml", "json").unwrap_err();
    assert_eq!(err, "This XML file ends before the <c> element is closed.");
    assert!(convert(b"<a><b>x</b></a>", "xml", "json").is_ok());
}

#[test]
fn broken_xml_gets_a_plain_error_with_a_line_number() {
    let err = convert(b"<a>\n<b>x</a>\n", "xml", "json").unwrap_err();
    assert_eq!(err, "This isn’t valid XML: it goes wrong on line 2.");
    let err = convert(b"just text", "xml", "json").unwrap_err();
    assert_eq!(err, "This XML file has no elements in it.");
}

#[test]
fn absurdly_deep_xml_is_refused_and_dropped_safely() {
    let deep = format!("{}{}", "<a>".repeat(20_000), "</a>".repeat(20_000));
    let err = convert(deep.as_bytes(), "xml", "json").unwrap_err();
    assert!(err.contains("nested") && err.contains("too many"), "{err}");
    let fine = format!("{}x{}", "<a>".repeat(200), "</a>".repeat(200));
    assert!(convert(fine.as_bytes(), "xml", "json").is_ok());
}

#[test]
fn empty_strings_nulls_and_empty_lists_are_told_apart_in_xml() {
    let xml = json_to_xml(r#"{"r":{"s":"","n":null,"l":[]}}"#);
    assert!(
        xml.contains("<s></s>") && xml.contains("<n/>") && xml.contains("<l/>"),
        "{xml}"
    );
    let back = xml_to_json(&xml);
    assert_eq!(
        back["r"],
        serde_json::json!({"s": "", "n": null, "l": null})
    );
}

#[test]
fn document_readers_still_accept_a_truncated_xml_part() {
    use std::io::Write;
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file("word/document.xml", options).unwrap();
    zip.write_all(
        br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>still readable"#,
    )
    .unwrap();
    let docx = zip.finish().unwrap().into_inner();
    let out = convert(&docx, "docx", "txt").unwrap();
    assert!(text(&out.files[0]).contains("still readable"));
}

// ── Errors, formulas and what a spreadsheet loses ───────

#[test]
fn excel_errors_are_written_the_way_excel_shows_them() {
    let out = convert_fixture("errors.xlsx", "csv");
    assert_eq!(
        text(&out.files[0]),
        "what,result\ndiv,#DIV/0!\nna,#N/A\nname,#NAME?\nnull,#NULL!\nnum,#NUM!\nref,#REF!\nvalue,#VALUE!\n"
    );
    let as_json = json(&convert_fixture("errors.xlsx", "json"));
    assert_eq!(as_json[0]["result"], "#DIV/0!");
    assert_eq!(as_json[1]["result"], "#N/A");
}

#[test]
fn a_formula_with_no_saved_result_gives_its_text_and_a_note() {
    let out = convert_fixture("formulas.xlsx", "csv");
    assert_eq!(
        text(&out.files[0]),
        "qty,price,total\n2,3,=A2*B2\n4,5,=A3*B3\n"
    );
    assert_eq!(
        out.notes,
        [
            "1 formula had no saved result, so the formula itself was written. Open and save the workbook in a spreadsheet program first to get the values."
        ]
    );
    assert!(json(&convert_fixture("formulas.xlsx", "json"))[0]["total"] == "=A2*B2");
}

#[test]
fn a_formula_with_a_saved_result_gives_the_result() {
    let out = convert_fixture("formulas-saved.xlsx", "csv");
    assert_eq!(text(&out.files[0]), "qty,price,total\n2,3,6\n4,5,20\n");
    assert!(out.notes.is_empty(), "{:?}", out.notes);
}

// ── What a spreadsheet keeps when it becomes one ────────

fn open_xlsx(data: &[u8]) -> calamine::Xlsx<Cursor<Vec<u8>>> {
    calamine::open_workbook_from_rs(Cursor::new(data.to_vec())).expect("an XLSX workbook")
}

/// A cell's position from its name: `B2` is row 1, column 1.
fn at(name: &str) -> (u32, u32) {
    let letters = name.trim_end_matches(|c: char| c.is_ascii_digit());
    let column = letters
        .bytes()
        .fold(0, |n, b| n * 26 + u32::from(b - b'A' + 1));
    (
        name[letters.len()..].parse::<u32>().unwrap() - 1,
        column - 1,
    )
}

fn code_at(book: &mut calamine::Xlsx<Cursor<Vec<u8>>>, sheet: &str, cell: &str) -> String {
    let styles = book.worksheet_style(sheet).expect("styles");
    let format = styles.get(at(cell)).and_then(|s| s.number_format.clone());
    // LibreOffice writes `yyyy\-mm\-dd`; both mean the same.
    format.map_or("General".into(), |f| f.format_code.replace('\\', ""))
}

fn value_at(book: &mut calamine::Xlsx<Cursor<Vec<u8>>>, sheet: &str, cell: &str) -> Data {
    let range = book.worksheet_range(sheet).expect("a sheet");
    range.get_value(at(cell)).cloned().unwrap_or(Data::Empty)
}

fn serial(data: &Data) -> (f64, bool) {
    match data {
        Data::DateTime(d) => (d.as_f64(), d.is_duration()),
        other => panic!("not a date or time: {other:?}"),
    }
}

fn near(got: f64, expected: f64) {
    assert!((got - expected).abs() < 1e-9, "{got} is not {expected}");
}

const SPREADSHEETS: [&str; 3] = ["typed.xlsx", "typed.xls", "typed.ods"];

#[test]
fn data_15_dates_survive_xls_to_xlsx() {
    for name in SPREADSHEETS {
        let out = convert_fixture(name, "xlsx");
        let mut book = open_xlsx(&out.files[0].data);
        let expected = [
            ("B2", 45351.0, false),
            ("B3", 45352.0 + 12.5 / 24.0, false),
            ("B4", 45352.0 + 3723.456 / 86400.0, false),
            ("B5", (8.0 * 3600.0 + 15.0 * 60.0 + 30.0) / 86400.0, false),
            ("B6", (36.0 * 3600.0 + 5.0 * 60.0 + 7.0) / 86400.0, true),
            ("B7", 1.0, true),
        ];
        for (cell, days, duration) in expected {
            let (got, is_duration) = serial(&value_at(&mut book, "Types", cell));
            near(got, days);
            assert_eq!(is_duration, duration, "{name} {cell}");
        }
    }
}

#[test]
fn data_15_dates_in_1904_workbooks_come_out_as_the_same_days() {
    for name in ["typed1904.xlsx", "typed1904.xls"] {
        let out = convert_fixture(name, "xlsx");
        let mut book = open_xlsx(&out.files[0].data);
        near(serial(&value_at(&mut book, "Sheet", "B2")).0, 45351.0);
        near(
            serial(&value_at(&mut book, "Sheet", "B3")).0,
            45352.0 + 12.5 / 24.0 + 15.0 / 86400.0,
        );
        near(
            serial(&value_at(&mut book, "Sheet", "B4")).0,
            8.25833333333333 / 24.0,
        );
        assert!(serial(&value_at(&mut book, "Sheet", "B5")).1, "{name}");
        let csv = convert_fixture(name, "csv");
        assert_eq!(
            text(&csv.files[0]),
            "kind,value\ndate,2024-02-29\ndatetime,2024-03-01T12:30:15\ntime,08:15:30\nduration,36:05:07\n"
        );
    }
}

#[test]
fn data_15_number_formats_survive() {
    for name in SPREADSHEETS {
        let out = convert_fixture(name, "xlsx");
        let mut book = open_xlsx(&out.files[0].data);
        for (cell, format) in [
            ("B2", "yyyy-mm-dd"),
            ("B3", "yyyy-mm-dd hh:mm:ss"),
            ("B4", "yyyy-mm-dd hh:mm:ss.000"),
            ("B5", "hh:mm:ss"),
            ("B6", "[h]:mm:ss"),
            ("B8", "0.0%"),
            ("B9", "00000"),
            ("B10", "#,##0.00"),
            ("B11", "0.00E+00"),
        ] {
            assert_eq!(code_at(&mut book, "Types", cell), format, "{name} {cell}");
        }
        assert_eq!(value_at(&mut book, "Types", "B8"), Data::Float(0.125));
        assert_eq!(value_at(&mut book, "Types", "B9"), Data::Float(420.0));
        assert_eq!(code_at(&mut book, "Calc", "C2"), "0.00", "{name}");
    }
}

#[test]
fn data_15_merged_cells_and_column_widths_survive() {
    for name in SPREADSHEETS {
        let out = convert_fixture(name, "xlsx");
        let mut book = open_xlsx(&out.files[0].data);
        let merged = book.merge_cells_by_sheet_name("Calc").unwrap();
        assert_eq!(merged.len(), 1, "{name}");
        assert_eq!((merged[0].start, merged[0].end), ((3, 0), (3, 1)), "{name}");
        let widths = [
            ("xl/worksheets/sheet1.xml", 24.0),
            ("xl/worksheets/sheet2.xml", 30.0),
        ];
        for (path, chars) in widths {
            let xml = zip_text(&out.files[0].data, path);
            let width: f64 = xml
                .split("<col ")
                .nth(1)
                .and_then(|col| col.split("width=\"").nth(1))
                .and_then(|w| w.split('"').next())
                .and_then(|w| w.parse().ok())
                .unwrap_or_else(|| panic!("{name} {path}: no column width in {xml}"));
            // Excel adds a little padding to what the person asked for.
            assert!((width - chars).abs() < 1.0, "{name} {path}: {width}");
        }
    }
}

fn zip_text(zip: &[u8], path: &str) -> String {
    let mut zip = zip::ZipArchive::new(Cursor::new(zip)).expect("a zip");
    let mut text = String::new();
    std::io::Read::read_to_string(&mut zip.by_name(path).unwrap(), &mut text).unwrap();
    text
}

#[test]
fn data_15_formulas_travel_with_their_saved_results() {
    for name in SPREADSHEETS {
        let out = convert_fixture(name, "xlsx");
        assert!(
            out.notes.iter().all(|n| !n.contains("formula")),
            "{name}: {:?}",
            out.notes
        );
        let sheet = zip_text(&out.files[0].data, "xl/worksheets/sheet2.xml");
        assert!(sheet.contains("<f>A2*B2</f><v>7</v>"), "{name}: {sheet}");
        assert!(sheet.contains("<f>A3*B3</f><v>21</v>"), "{name}: {sheet}");
        let mut book = open_xlsx(&out.files[0].data);
        assert_eq!(
            book.worksheet_formula("Calc")
                .unwrap()
                .get_value(at("C2"))
                .unwrap(),
            "A2*B2"
        );
    }
}

#[test]
fn data_15_booleans_and_errors_survive() {
    let out = convert_fixture("errors.xlsx", "xlsx");
    let sheet = zip_text(&out.files[0].data, "xl/worksheets/sheet1.xml");
    assert_eq!(sheet.matches("t=\"e\"").count(), 7, "{sheet}");
    let mut book = open_xlsx(&out.files[0].data);
    let name = book.sheet_names()[0].clone();
    assert_eq!(value_at(&mut book, &name, "B2").to_string(), "#DIV/0!");
    let flags = convert(br#"[{"ok":true,"no":false}]"#, "json", "xlsx").unwrap();
    let sheet = zip_text(&flags.files[0].data, "xl/worksheets/sheet1.xml");
    assert_eq!(sheet.matches("t=\"b\"").count(), 2, "{sheet}");
}

#[test]
fn data_15_three_sheets_with_one_hidden_give_two_files_and_a_note() {
    for name in SPREADSHEETS {
        let out = convert_fixture(name, "csv");
        assert_eq!(labels(&out), ["Types", "Calc"], "{name}");
        assert_eq!(
            out.notes,
            ["1 hidden sheet was left out: Hidden."],
            "{name}"
        );
        assert!(
            !out.files.iter().any(|f| text(f).contains("SECRET")),
            "{name}"
        );
    }
}

#[test]
fn data_15_zero_padding_formats_apply_to_csv() {
    for name in SPREADSHEETS {
        let out = convert_fixture(name, "csv");
        let types = text(&out.files[0]);
        assert!(types.contains("padded,00420\n"), "{name}: {types}");
        assert!(types.contains("percent,0.125\n"), "{name}: {types}");
        assert!(types.contains("money,1234.5\n"), "{name}: {types}");
        assert!(types.contains("code,007\n"), "{name}: {types}");
        assert_eq!(
            text(&out.files[1]),
            "qty,price,total\n2,3.5,7.00\n4,5.25,21.00\nmerged across two,,\n"
        );
        let as_json = json(&convert_fixture(name, "json"));
        assert_eq!(as_json["Types"][7]["value"], "00420", "{name}");
        // One zero-padded number makes the whole column text.
        assert_eq!(as_json["Types"][6]["value"], "0.125", "{name}");
    }
}

#[test]
fn data_15_long_ids_keep_their_digits_wherever_the_source_has_them() {
    // A number cell holds a double, so the digits are already gone from the
    // file; the same ids in text cells are not.
    let out = convert_fixture("ids.xlsx", "csv");
    assert_eq!(
        text(&out.files[0]),
        "user,tweet_id,as text\nann,1234567890123457000,1234567890123456789\nbob,123456789012345700,123456789012345678\n"
    );
    let xlsx = convert_fixture("ids.xlsx", "xlsx");
    let sheet = &workbook(&xlsx.files[0].data)[0].1;
    assert_eq!(sheet[1][2], Data::String("1234567890123456789".into()));
    assert_eq!(sheet[2][2], Data::String("123456789012345678".into()));
    let big = convert(br#"[{"id":9007199254740993}]"#, "json", "xlsx").unwrap();
    assert_eq!(
        big.notes,
        [
            "Some numbers have more digits than the new format keeps, so they were written as text: 9007199254740993."
        ]
    );
}

#[test]
fn data_15_what_cannot_be_carried_over_is_named() {
    for name in ["styled.xlsx", "styled.ods", "styled.xls"] {
        let out = convert_fixture(name, "xlsx");
        assert_eq!(
            out.notes,
            ["Not kept: fonts, colours and borders."],
            "{name}"
        );
    }
    for name in [
        "typed.xlsx",
        "typed.xls",
        "typed.ods",
        "formulas-saved.xlsx",
        "merged.xlsx",
        "dates.xlsx",
        "order.xlsx",
    ] {
        let out = convert_fixture(name, "xlsx");
        assert!(
            !out.notes
                .iter()
                .any(|n| n.contains("Not kept") || n.contains("became their results")),
            "{name}: {:?}",
            out.notes
        );
    }
    let csv = convert_fixture("styled.xlsx", "csv");
    assert!(csv.notes.is_empty(), "{:?}", csv.notes);
}

#[test]
fn data_25_errors_and_truth_values_read_the_same_from_ods_and_xls() {
    for name in ["calc.ods", "calc.xls"] {
        let out = convert_fixture(name, "csv");
        assert_eq!(
            text(&out.files[0]),
            "what,result\ndiv,#DIV/0!\nna,#N/A\nvalue,#VALUE!\nyes,true\nno,false\n",
            "{name}"
        );
        let xlsx = convert_fixture(name, "xlsx");
        let sheet = zip_text(&xlsx.files[0].data, "xl/worksheets/sheet1.xml");
        assert_eq!(sheet.matches("t=\"e\"").count(), 3, "{name}: {sheet}");
        assert_eq!(sheet.matches("t=\"b\"").count(), 2, "{name}: {sheet}");
    }
}

#[test]
fn data_16_formulas_without_a_saved_result_stay_text_in_xlsx_too() {
    let out = convert_fixture("formulas.xlsx", "xlsx");
    let sheet = &workbook(&out.files[0].data)[0].1;
    assert_eq!(sheet[1][2], Data::String("=A2*B2".into()));
    assert!(
        out.notes.iter().any(|n| n.contains("no saved result")),
        "{:?}",
        out.notes
    );
}

// ── JSON as APIs and log files write it ─────────────────

#[test]
fn data_20_an_object_with_one_list_becomes_that_lists_rows() {
    let paged = br#"{"count":2,"next":null,"results":[{"id":1,"name":"a"},{"id":2,"name":"b"}]}"#;
    let out = convert(paged, "json", "csv").unwrap();
    assert_eq!(text(&out.files[0]), "id,name\n1,a\n2,b\n");
    assert_eq!(out.notes, ["The rows come from the list “results”."]);
    let wrapped = convert(br#"{"data":[{"x":1},{"x":2}]}"#, "json", "csv").unwrap();
    assert_eq!(text(&wrapped.files[0]), "x\n1\n2\n");
    assert_eq!(wrapped.notes, ["The rows come from the list “data”."]);
}

#[test]
fn data_20_an_object_that_is_not_just_a_wrapper_stays_one_row() {
    let two_lists = br#"{"a":[{"x":1}],"b":[{"y":2}]}"#;
    let out = convert(two_lists, "json", "csv").unwrap();
    assert_eq!(text(&out.files[0]).lines().count(), 2);
    assert!(out.notes.is_empty(), "{:?}", out.notes);
    let tags = br#"{"name":"n","tags":["a","b"]}"#;
    let out = convert(tags, "json", "csv").unwrap();
    assert_eq!(text(&out.files[0]), "name,tags\nn,a; b\n");
    assert!(out.notes.is_empty(), "{:?}", out.notes);
}

#[test]
fn data_20_json_lines_are_read_one_value_to_a_line() {
    for lines in [
        "{\"a\":1,\"b\":\"x\"}\n{\"a\":2,\"b\":\"y\"}\n",
        "{\"a\":1,\"b\":\"x\"}\r\n\r\n{\"a\":2,\"b\":\"y\"}",
        "{\"a\":1,\"b\":\"x\"}{\"a\":2,\"b\":\"y\"}",
    ] {
        let out = convert(lines.as_bytes(), "json", "csv").unwrap();
        assert_eq!(text(&out.files[0]), "a,b\n1,x\n2,y\n", "{lines:?}");
        let as_json = convert(lines.as_bytes(), "json", "json").unwrap();
        assert_eq!(
            json(&as_json),
            serde_json::json!([{"a":1,"b":"x"},{"a":2,"b":"y"}])
        );
    }
}

#[test]
fn data_20_a_broken_line_is_still_an_error_and_one_value_is_still_one_value() {
    let err = convert(b"{\"a\":1}\n{oops\n", "json", "csv").unwrap_err();
    assert!(err.starts_with("Invalid JSON"), "{err}");
    let single = convert(b"{\"a\":1}\n", "json", "json").unwrap();
    assert_eq!(json(&single), serde_json::json!({"a": 1}));
}

#[test]
fn data_20_json_lines_files_are_recognised_by_their_endings() {
    let rows = b"{\"a\":1}\n{\"a\":2}\n";
    for name in ["rows.jsonl", "rows.ndjson", "ROWS.NDJSON"] {
        let seen = formats::sniff(rows, rows, name);
        assert_eq!(seen.id, Some("json"), "{name}");
        assert!(seen.refuse.is_none(), "{name}");
    }
}

// ── YAML tags ───────────────────────────────────────────

#[test]
fn data_23_cloudformation_short_tags_become_their_json_form() {
    let yaml = "Resources:\n  Bucket:\n    Properties:\n      Name: !Ref Names\n      Arn: !GetAtt a.b\n      Other: !GetAtt [c, d]\n      Label: !Sub \"x-${Names}\"\n      Joined: !Join [\",\", [!Ref A, \"z\"]]\n      Env: !If [Prod, !Ref P, !Ref Q]\n      Gate: !Condition IsProd\n";
    let out = convert(yaml.as_bytes(), "yaml", "json").unwrap();
    assert!(out.notes.is_empty(), "{:?}", out.notes);
    let properties = &json(&out)["Resources"]["Bucket"]["Properties"];
    assert_eq!(properties["Name"], serde_json::json!({"Ref": "Names"}));
    assert_eq!(
        properties["Arn"],
        serde_json::json!({"Fn::GetAtt": ["a", "b"]})
    );
    assert_eq!(
        properties["Other"],
        serde_json::json!({"Fn::GetAtt": ["c", "d"]})
    );
    assert_eq!(
        properties["Label"],
        serde_json::json!({"Fn::Sub": "x-${Names}"})
    );
    assert_eq!(
        properties["Joined"],
        serde_json::json!({"Fn::Join": [",", [{"Ref": "A"}, "z"]]})
    );
    assert_eq!(
        properties["Env"],
        serde_json::json!({"Fn::If": ["Prod", {"Ref": "P"}, {"Ref": "Q"}]})
    );
    assert_eq!(
        properties["Gate"],
        serde_json::json!({"Condition": "IsProd"})
    );
}

#[test]
fn data_23_any_other_tag_is_dropped_with_its_name_and_its_value_kept() {
    let out = convert(
        b"a: !Custom thing\nb: !!binary aGVsbG8=\nc: !Custom more\n",
        "yaml",
        "json",
    )
    .unwrap();
    assert_eq!(
        json(&out),
        serde_json::json!({"a": "thing", "b": "aGVsbG8=", "c": "more"})
    );
    assert_eq!(out.notes.len(), 1, "{:?}", out.notes);
    assert!(
        out.notes[0]
            .starts_with("YAML tags were left out and their values kept: !Custom, !!binary"),
        "{:?}",
        out.notes
    );
}

// ── Keys and lists that flatten into the same thing ─────

#[test]
fn data_24_clashing_flattened_names_keep_apart_and_are_named() {
    let out = convert(br#"[{"a.b":1,"a":{"b":2}}]"#, "json", "csv").unwrap();
    assert_eq!(text(&out.files[0]), "a.b,a.b_2\n1,2\n");
    assert_eq!(
        out.notes,
        ["Some names had to change to fit the new format: a.b_2."]
    );
}

#[test]
fn data_24_a_list_whose_item_holds_a_semicolon_is_written_as_json() {
    let out = convert(
        br#"[{"k":["a; b","c"]},{"k":["a","b; c"]},{"k":["a","b","c"]}]"#,
        "json",
        "csv",
    )
    .unwrap();
    let rows: Vec<Vec<String>> = csv::Reader::from_reader(out.files[0].data.as_slice())
        .records()
        .map(|r| r.unwrap().iter().map(String::from).collect())
        .collect();
    assert_eq!(rows[0][0], r#"["a; b","c"]"#);
    assert_eq!(rows[1][0], r#"["a","b; c"]"#);
    assert_eq!(rows[2][0], "a; b; c");
}

#[test]
fn data_24_repeated_and_blank_csv_headers_say_they_were_renamed() {
    let out = convert(b"a,a,\n1,2,3\n", "csv", "json").unwrap();
    assert_eq!(
        json(&out),
        serde_json::json!([{"a": 1, "a_2": 2, "column_3": 3}])
    );
    assert_eq!(
        out.notes,
        ["Some names had to change to fit the new format: a_2, column_3."]
    );
}

// ── Text a spreadsheet would run ────────────────────────

const RISKY: [&str; 6] = [
    "=1+1",
    "@SUM(A1)",
    "+1-800-555-0100",
    "-2+3",
    "-SUM(A1)",
    "\tx",
];
const SAFE: [&str; 6] = [
    "-5",
    "+5",
    "-5.25",
    "+44 20 7946 0958",
    "+44 (0) 20 7946 0958",
    "a=b",
];

#[test]
fn data_26_text_that_starts_like_a_formula_is_kept_exactly_and_counted() {
    let rows: Vec<Value> = RISKY
        .iter()
        .chain(&SAFE)
        .map(|v| serde_json::json!({ "v": v }))
        .collect();
    let source = serde_json::to_vec(&rows).unwrap();
    for to in ["csv", "tsv"] {
        let out = convert(&source, "json", to).unwrap();
        let body = text(&out.files[0]);
        for value in RISKY.iter().chain(&SAFE) {
            let shown = if to == "tsv" {
                value.replace('\t', " ")
            } else {
                (*value).to_string()
            };
            assert!(
                body.contains(&shown),
                "{to}: {value:?} is missing from {body:?}"
            );
        }
        assert_eq!(out.notes.len(), 1, "{to}: {:?}", out.notes);
        assert!(
            out.notes[0].starts_with("Some text starts like a formula, and a spreadsheet program may run it when it opens this file: =1+1, @SUM(A1), +1-800-555-0100 and 3 more."),
            "{to}: {:?}",
            out.notes
        );
    }
}

#[test]
fn data_26_numbers_and_phone_numbers_are_not_formulas() {
    let numbers = convert(
        br#"[{"n":-5,"p":"+44 20 7946 0958","q":"-12.5"}]"#,
        "json",
        "csv",
    )
    .unwrap();
    assert!(numbers.notes.is_empty(), "{:?}", numbers.notes);
    let from_csv = convert(b"a,b\n-5,+44 20 7946 0958\n", "csv", "csv").unwrap();
    assert!(from_csv.notes.is_empty(), "{:?}", from_csv.notes);
    let xlsx = convert(br#"[{"v":"=1+1"}]"#, "json", "xlsx").unwrap();
    assert!(xlsx.notes.is_empty(), "{:?}", xlsx.notes);
    let stored = &workbook(&xlsx.files[0].data)[0].1;
    assert_eq!(stored[1][0], Data::String("=1+1".into()));
}

// ── Values through the other structured formats and back ─

/// A fixed, small random number generator, so that a failure can be repeated.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn pick<'a>(&mut self, of: &[&'a str]) -> &'a str {
        of[self.below(of.len())]
    }
}

const WORDS: [&str; 34] = [
    "alpha",
    "beta",
    "NO",
    "yes",
    "Null",
    "~",
    "1:20",
    "0o17",
    "1e3",
    "2024-01-01",
    "=",
    "<<",
    "007",
    "a: b",
    "# c",
    "- x",
    "x y",
    "tab\there",
    "two\nlines",
    "quote\"s",
    "it's",
    "back\\slash",
    "é",
    "日本",
    "<tag>",
    "a&b",
    "",
    " padded",
    "ends ",
    "true",
    "12",
    "1.50",
    "@home",
    "{y}",
];
const KEYS: [&str; 18] = [
    "a",
    "b",
    "name",
    "id",
    "first name",
    "x-y",
    "k.1",
    "É",
    "",
    "1st",
    "@attr",
    "#text",
    "no",
    "y",
    "a:b",
    "_u",
    "ns:tag",
    "<<",
];

fn generate_string(rng: &mut Rng) -> String {
    let mut text = rng.pick(&WORDS).to_string();
    if rng.below(4) == 0 {
        text.push_str(rng.pick(&WORDS));
    }
    text
}

fn generate_number(rng: &mut Rng) -> Value {
    match rng.below(4) {
        0 => Value::from(rng.next() as i64),
        1 => Value::from(rng.below(2000) as i64 - 1000),
        2 => {
            let f = (rng.below(2_000_000) as f64 - 1e6) / 1000.0;
            serde_json::Number::from_f64(f)
                .filter(|_| f.fract() != 0.0)
                .map_or(Value::from(1), Value::Number)
        }
        _ => serde_json::from_str("18446744073709551615").unwrap(),
    }
}

fn generate(rng: &mut Rng, depth: usize) -> Value {
    let kinds = if depth >= 4 { 5 } else { 8 };
    match rng.below(kinds) {
        0 => Value::Null,
        1 => Value::Bool(rng.below(2) == 0),
        2 | 3 => generate_number(rng),
        4 => Value::String(generate_string(rng)),
        5 | 6 => Value::Array(
            (0..rng.below(4))
                .map(|_| generate(rng, depth + 1))
                .collect(),
        ),
        _ => {
            let mut object = serde_json::Map::new();
            for _ in 0..rng.below(4) {
                object.insert(rng.pick(&KEYS).to_string(), generate(rng, depth + 1));
            }
            Value::Object(object)
        }
    }
}

fn through(value: &Value, from: &str, to: &str) -> Result<(Vec<u8>, Vec<String>), String> {
    let out = convert(value.to_string().as_bytes(), from, to)?;
    Ok((out.files[0].data.clone(), out.notes))
}

/// What a round trip through XML gives back when it can keep the shape: every
/// scalar has become its text, and nothing else has changed.
fn as_text(value: &Value) -> Value {
    match value {
        Value::Array(a) => Value::Array(a.iter().map(as_text).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, v)| (k.clone(), as_text(v))).collect()),
        Value::Bool(_) | Value::Number(_) => {
            Value::String(value.to_string().trim_matches('"').to_string())
        }
        other => other.clone(),
    }
}

fn xml_name(key: &str) -> bool {
    key.chars()
        .next()
        .is_some_and(|c| c.is_alphabetic() || c == '_')
        && key
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

/// One element holds the whole file; anything else goes under `<root>`.
fn xml_root(value: &Value) -> bool {
    value
        .as_object()
        .is_some_and(|o| o.len() == 1 && !o.values().any(Value::is_array))
}

fn xml_holds(value: &Value) -> bool {
    match value {
        // The key is the name of the one element, whatever it looks like.
        Value::Object(o) if xml_root(value) => {
            o.iter().all(|(k, v)| xml_name(k) && xml_holds_inside(v))
        }
        Value::Object(o) => !o.is_empty() && xml_children(o),
        _ => false,
    }
}

/// Keys are names, or `@name` with a text for an attribute, or `#text` for
/// the text of an element that has attributes and nothing else.
fn xml_children(o: &serde_json::Map<String, Value>) -> bool {
    let only_attributes = o.keys().any(|k| k.starts_with('@'))
        && o.keys().all(|k| k == "#text" || k.starts_with('@'));
    o.iter()
        .all(|(k, v)| match (k.as_str(), k.strip_prefix('@')) {
            ("#text", _) => {
                only_attributes
                    && match v {
                        Value::String(s) => !s.is_empty() && s.trim() == s && !s.contains('\r'),
                        Value::Bool(_) | Value::Number(_) => true,
                        _ => false,
                    }
            }
            (_, Some(attribute)) => {
                xml_name(attribute)
                    && !attribute.contains(':')
                    && matches!(v, Value::String(_) | Value::Bool(_) | Value::Number(_))
            }
            _ => xml_name(k) && xml_holds_inside(v),
        })
}

fn xml_holds_inside(value: &Value) -> bool {
    match value {
        Value::String(s) => s.trim() == s && !s.contains('\r'),
        Value::Array(items) => {
            items.len() >= 2 && items.iter().all(|i| !i.is_array() && xml_holds_inside(i))
        }
        Value::Object(o) => !o.is_empty() && xml_children(o),
        _ => true,
    }
}

fn toml_holds(value: &Value) -> bool {
    fn inside(value: &Value) -> bool {
        match value {
            Value::Null => false,
            Value::Number(n) => n.as_i64().is_some() || n.to_string().contains('.'),
            Value::Array(a) => a.iter().all(inside),
            Value::Object(o) => o.values().all(inside),
            _ => true,
        }
    }
    value.is_object() && inside(value)
}

#[test]
fn ten_thousand_generated_values_come_back_from_yaml_toml_and_xml_or_say_why_not() {
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    let (mut held, mut noted) = ([0; 3], [0; 3]);
    for case in 0..10_000 {
        let mut value = generate(&mut rng, 0);
        if rng.below(2) == 0 && !value.is_object() {
            let mut wrapped = serde_json::Map::new();
            wrapped.insert(rng.pick(&["root", "doc", "a"]).into(), value);
            value = Value::Object(wrapped);
        }
        for (i, (to, holds)) in [
            ("yaml", true),
            ("toml", toml_holds(&value)),
            ("xml", value.is_object() && xml_holds(&value)),
        ]
        .into_iter()
        .enumerate()
        {
            let (data, notes) =
                through(&value, "json", to).unwrap_or_else(|e| panic!("{case} {to} {value}: {e}"));
            if holds {
                let (back, _) = through_bytes(&data, to);
                let expected = match (to, xml_root(&value)) {
                    ("xml", true) => as_text(&value),
                    ("xml", false) => serde_json::json!({ "root": as_text(&value) }),
                    _ => value.clone(),
                };
                assert_eq!(
                    back,
                    expected,
                    "case {case}, {to}: {value}\n{}",
                    String::from_utf8_lossy(&data)
                );
                held[i] += 1;
            } else {
                assert!(
                    !notes.is_empty(),
                    "case {case}: {to} changed {value} and said nothing:\n{}",
                    String::from_utf8_lossy(&data)
                );
                noted[i] += 1;
            }
        }
    }
    assert!(
        held.iter().all(|n| *n > 500),
        "too few values could be held: {held:?}"
    );
    assert!(
        noted[1] > 500 && noted[2] > 500,
        "too few values were noted: {noted:?}"
    );
}

fn through_bytes(data: &[u8], from: &str) -> (Value, Vec<String>) {
    let out = convert(data, from, "json")
        .unwrap_or_else(|e| panic!("{from}: {e}\n{}", String::from_utf8_lossy(data)));
    (json(&out), out.notes)
}

#[test]
fn the_namespaces_of_an_atom_feed_and_an_svg_survive_a_trip_through_json() {
    let atom = r#"<feed xmlns="http://www.w3.org/2005/Atom" xmlns:media="http://search.yahoo.com/mrss/"><title>Log</title><entry><title>One</title><media:thumbnail url="a.png"/></entry><entry><title>Two</title></entry></feed>"#;
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="10" height="10"><use xlink:href="#a"/><rect width="5" height="5"/></svg>"##;
    for (source, declarations) in [
        (
            atom,
            &[
                r#"xmlns="http://www.w3.org/2005/Atom""#,
                r#"xmlns:media="http://search.yahoo.com/mrss/""#,
                "<media:thumbnail",
            ][..],
        ),
        (
            svg,
            &[
                r#"xmlns="http://www.w3.org/2000/svg""#,
                r#"xmlns:xlink="http://www.w3.org/1999/xlink""#,
                r##"xlink:href="#a""##,
            ][..],
        ),
    ] {
        let as_json = convert(source.as_bytes(), "xml", "json").unwrap();
        let back = convert(&as_json.files[0].data, "json", "xml").unwrap();
        let xml = text(&back.files[0]);
        for expected in declarations {
            assert!(xml.contains(expected), "{expected} is missing from {xml}");
        }
        assert!(back.notes.is_empty(), "{:?}", back.notes);
    }
}

// ── Archives ────────────────────────────────────────────

fn archive_of(files: &[(&str, Vec<u8>)], to: &str) -> (Vec<u8>, Vec<String>) {
    let inputs = files
        .iter()
        .map(|(name, data)| converter::io::Input::new(*name, "txt", data.clone()))
        .collect();
    let hop = formats::Hop {
        engine: formats::Engine::Archive,
        from: "txt".into(),
        to: to.into(),
    };
    let mut out = converter::io::Files::default();
    let report = converter::run(inputs, &hop, &formats::Job::default(), &mut out).unwrap();
    assert_eq!(out.files.len(), 1);
    assert_eq!(out.files[0].0, format!("Transfigure.{to}"));
    let notes = report.notes.iter().map(formats::Note::words).collect();
    (out.files.remove(0).1, notes)
}

fn zip_names(zip: &[u8]) -> Vec<String> {
    let archive = zip::ZipArchive::new(Cursor::new(zip)).expect("a zip");
    archive
        .file_names()
        .flatten()
        .map(|n| n.to_string())
        .collect()
}

fn tar_names(tar: &[u8]) -> Vec<String> {
    tar::Archive::new(tar)
        .entries()
        .unwrap()
        .map(|e| e.unwrap().path().unwrap().to_string_lossy().into_owned())
        .collect()
}

fn gunzip(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(data), &mut out).unwrap();
    out
}

fn unxz(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    std::io::Read::read_to_end(&mut lzma_rust2::XzReader::new(data, false), &mut out).unwrap();
    out
}

const AWKWARD: [&str; 10] = [
    "tree/a/b/IMG.png",
    "..\\..\\evil.csv",
    "C:\\Users\\Public\\x.csv",
    "back:slash*name?.txt",
    "trailing.",
    "spaced ",
    "CON.txt",
    "Photo.JPG",
    "photo.jpg",
    "tree/a/b/IMG.png",
];

fn assert_safe_and_unique(names: &[String]) {
    assert_eq!(names.len(), AWKWARD.len(), "{names:?}");
    for name in names {
        assert!(!name.contains(['\\', ':', '*', '?']), "{name}");
        assert!(
            !name.starts_with('/') && !name.split('/').any(|p| p == ".." || p == "."),
            "{name}"
        );
        assert!(!name.split('/').any(|p| p.ends_with(['.', ' '])), "{name}");
        assert!(!name.split('/').any(|p| p.starts_with("CON")), "{name}");
    }
    let mut lowered: Vec<String> = names.iter().map(|n| n.to_lowercase()).collect();
    lowered.sort();
    lowered.dedup();
    assert_eq!(lowered.len(), names.len(), "{names:?}");
}

#[test]
fn archives_keep_folders_and_clean_and_number_their_names() {
    let files: Vec<(&str, Vec<u8>)> = AWKWARD
        .iter()
        .map(|n| (*n, n.as_bytes().to_vec()))
        .collect();
    for to in ["zip", "tar.gz", "tar.xz"] {
        let (data, notes) = archive_of(&files, to);
        let names = match to {
            "zip" => zip_names(&data),
            "tar.gz" => tar_names(&gunzip(&data)),
            _ => tar_names(&unxz(&data)),
        };
        assert_safe_and_unique(&names);
        assert_eq!(names[0], "tree/a/b/IMG.png", "{to}");
        assert_eq!(names[9], "tree/a/b/IMG (2).png", "{to}");
        assert!(
            names.contains(&"photo (2).jpg".to_string())
                || names.contains(&"Photo (2).JPG".to_string()),
            "{names:?}"
        );
        assert!(names.contains(&"evil.csv".to_string()), "{names:?}");
        assert_eq!(notes.len(), 1, "{to}: {notes:?}");
        assert!(
            notes[0].starts_with("Some files were renamed inside the archive"),
            "{notes:?}"
        );
    }
    let (sevenz, notes) = archive_of(&files, "7z");
    assert_eq!(&sevenz[..6], b"7z\xbc\xaf\x27\x1c");
    assert_eq!(notes.len(), 1);
    let listed =
        sevenz_rust2::Archive::read(&mut Cursor::new(&sevenz), &sevenz_rust2::Password::empty())
            .unwrap();
    let names: Vec<String> = listed.files.iter().map(|f| f.name.clone()).collect();
    assert_safe_and_unique(&names);
    assert_eq!(names[9], "tree/a/b/IMG (2).png");
}

#[test]
fn zip_stores_what_is_packed_already_and_deflates_the_rest() {
    let packed: Vec<u8> = (0..20_000u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect();
    let text = "the same line, again and again\n".repeat(2000).into_bytes();
    let files = [
        ("photo.JPG", packed.clone()),
        ("scan.pdf", packed.clone()),
        ("book.xlsx", packed.clone()),
        ("notes.txt", text.clone()),
        ("data.csv", text.clone()),
    ];
    let (data, _) = archive_of(&files, "zip");
    let mut archive = zip::ZipArchive::new(Cursor::new(&data)).unwrap();
    for (i, (name, original)) in files.iter().enumerate() {
        let mut entry = archive.by_index(i).unwrap();
        let method = entry.compression();
        let mut body = Vec::new();
        std::io::Read::read_to_end(&mut entry, &mut body).unwrap();
        assert_eq!(&body, original, "{name}");
        let expected = if i < 3 {
            zip::CompressionMethod::Stored
        } else {
            zip::CompressionMethod::Deflated
        };
        assert_eq!(method, expected, "{name}");
        if i >= 3 {
            assert!(
                entry.compressed_size() * 10 < entry.size(),
                "{name} was not deflated"
            );
        }
    }
}

#[test]
fn a_tar_xz_of_text_is_much_smaller_and_reads_back() {
    let text: Vec<u8> = (0..40_000)
        .flat_map(|i| format!("row {} of {}, value {}\n", i, i % 7, i % 13).into_bytes())
        .collect();
    let (xz, _) = archive_of(
        &[("log.txt", text.clone()), ("again.txt", text.clone())],
        "tar.xz",
    );
    assert!(
        xz.len() * 100 < text.len() * 40 * 2,
        "{} bytes for {}",
        xz.len(),
        text.len() * 2
    );
    let tarball = unxz(&xz);
    let mut tar = tar::Archive::new(tarball.as_slice());
    let mut bodies = Vec::new();
    for entry in tar.entries().unwrap() {
        let mut body = Vec::new();
        std::io::Read::read_to_end(&mut entry.unwrap(), &mut body).unwrap();
        bodies.push(body);
    }
    assert_eq!(bodies, [text.clone(), text]);
    let (gz, _) = archive_of(&[("a.txt", b"hello".to_vec())], "tar.gz");
    let tarball = gunzip(&gz);
    let mut tar = tar::Archive::new(tarball.as_slice());
    let mut body = String::new();
    std::io::Read::read_to_string(
        &mut tar.entries().unwrap().next().unwrap().unwrap(),
        &mut body,
    )
    .unwrap();
    assert_eq!(body, "hello");
}

#[test]
fn a_zip_of_more_than_65535_files_is_a_zip64_that_reads_back() {
    let files: Vec<(String, Vec<u8>)> = (0..66_000)
        .map(|i| (format!("d{}/f{i}.jpg", i % 50), vec![b'x'; 3]))
        .collect();
    let borrowed: Vec<(&str, Vec<u8>)> =
        files.iter().map(|(n, d)| (n.as_str(), d.clone())).collect();
    let (data, notes) = archive_of(&borrowed, "zip");
    assert!(notes.is_empty(), "{notes:?}");
    let archive = zip::ZipArchive::new(Cursor::new(&data)).unwrap();
    assert_eq!(archive.len(), 66_000);
    assert!(
        data.windows(4).any(|w| w == b"PK\x06\x06"),
        "no ZIP64 end of central directory"
    );
}

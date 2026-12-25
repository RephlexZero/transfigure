//! Documents going in and out of the shared document model: what survives,
//! what is said about what does not, and what damaged files must not do.
//! The fixtures were made by other tools (see `fixtures/generate.py`).

use std::path::Path;

use check::Output;

fn fixture(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/docs")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn convert_file(data: &[u8], from: &str, to: &str) -> Result<Output, String> {
    check::convert_file(
        data,
        &serde_json::json!({ "from": from, "to": to }).to_string(),
    )
}

fn convert(data: &[u8], from: &str, to: &str) -> Output {
    convert_file(data, from, to).unwrap_or_else(|e| panic!("{from} to {to}: {e}"))
}

fn text_of(output: &Output) -> String {
    String::from_utf8(output.files[0].data.clone()).expect("text output")
}

fn txt_of(data: &[u8], from: &str) -> String {
    text_of(&convert(data, from, "txt"))
}

fn md_of(data: &[u8], from: &str) -> String {
    text_of(&convert(data, from, "md"))
}

// ── RTF ─────────────────────────────────────────────────

#[test]
fn rtf_keeps_paragraph_breaks() {
    let md = md_of(&fixture("simple.rtf"), "rtf");
    assert_eq!(
        md.trim(),
        "First paragraph.\n\nSecond \u{20ac} euro.\n\nThird **bold** word."
    );
}

#[test]
fn rtf_from_a_mac_ends_paragraphs_with_a_backslash() {
    let md = md_of(&fixture("mac.rtf"), "rtf");
    assert_eq!(md.trim(), "Mac line one\n\nMac line two with café au lait");
}

#[test]
fn rtf_from_wordpad_has_named_characters_and_no_eaten_spaces() {
    let md = md_of(&fixture("wordpad.rtf"), "rtf");
    assert!(md.contains("Line two café \u{201c}quoted\u{201d} it\u{2019}s"));
    assert!(md.starts_with("WordPad line one\n\n"));
}

#[test]
fn rtf_with_an_emoji_converts() {
    let md = md_of(&fixture("hand.rtf"), "rtf");
    assert!(md.contains("\u{1f600}"), "{md}");
}

#[test]
fn rtf_lone_surrogate_is_lossy_not_fatal() {
    let rtf = br"{\rtf1\ansi \u-10179?x \u-8704?y}";
    let md = md_of(rtf, "rtf");
    assert!(md.contains('x') && md.contains('y'), "{md}");
}

#[test]
fn rtf_decodes_code_pages() {
    let md = md_of(&fixture("hand.rtf"), "rtf");
    assert!(
        md.contains("Café \u{201c}quoted\u{201d} \u{20ac} 5 \u{10c}ó 你好"),
        "{md}"
    );
    let jp = md_of(&fixture("shiftjis.rtf"), "rtf");
    assert_eq!(jp.trim(), "Plain 日本語 end");
}

#[test]
fn rtf_leaves_out_headers_metadata_and_pictures() {
    let md = md_of(&fixture("hand.rtf"), "rtf");
    for gone in ["HEADERTEXT", "INFOTITLE", "Someone", "89504e47"] {
        assert!(!md.contains(gone), "{gone} in {md}");
    }
}

#[test]
fn rtf_has_formatting_links_lists_and_tables() {
    let md = md_of(&fixture("hand.rtf"), "rtf");
    for expected in [
        "**bold**",
        "*ital*",
        "~~gone~~",
        "[link text](https://example.com)",
        "1. First",
        "- Bullet item",
        "| A1 | B1 |",
        "| A2 | B2 |",
        "line one  \nline two",
    ] {
        assert!(md.contains(expected), "{expected:?} missing from {md}");
    }
}

#[test]
fn rtf_from_libreoffice_keeps_its_structure() {
    let md = md_of(&fixture("lo.rtf"), "rtf");
    assert!(md.starts_with("# Annual report 2026\n"), "{md}");
    assert!(md.contains("## Lists"), "{md}");
    assert!(md.contains("| Wide heading |"), "{md}");
    for gone in ["HEADERTEXT", "FOOTERTEXT", "89504e47"] {
        assert!(!md.contains(gone), "{gone} in {md}");
    }
}

#[test]
fn rtf_from_libreoffice_keeps_emoji_split_by_unicode_skip_counts() {
    let md = md_of(&fixture("lo.rtf"), "rtf");
    assert!(
        md.contains("Emoji: \u{1f600} \u{1f680} \u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467} done."),
        "{md}"
    );
}

#[test]
fn rtf_survives_truncation_at_every_byte() {
    for name in ["hand.rtf", "lo.rtf"] {
        let data = fixture(name);
        for end in 0..data.len() {
            let _ = convert_file(&data[..end], "rtf", "txt");
        }
    }
}

struct Seeded(u64);

impl Seeded {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

#[test]
fn rtf_survives_flipped_bytes() {
    let mut rng = Seeded(0x9e37_79b9_7f4a_7c15);
    for name in ["hand.rtf", "lo.rtf"] {
        let original = fixture(name);
        for _ in 0..2000 {
            let mut data = original.clone();
            for _ in 0..1 + rng.next() % 8 {
                let at = (rng.next() % data.len() as u64) as usize;
                data[at] = rng.next() as u8;
            }
            let _ = convert_file(&data, "rtf", "md");
        }
    }
}

#[test]
fn rtf_groups_nested_far_past_the_stack_do_not_overflow() {
    let mut rtf = br"{\rtf1\ansi ".to_vec();
    rtf.extend(std::iter::repeat_n(b'{', 300_000));
    rtf.extend_from_slice(b"deep");
    rtf.extend(std::iter::repeat_n(b'}', 300_000));
    rtf.push(b'}');
    assert!(md_of(&rtf, "rtf").contains("deep"));
}

#[test]
fn rtf_binary_data_is_skipped_by_length() {
    let rtf = b"{\\rtf1\\ansi before {\\pict\\bin5 }}{}{}\\par after\\par}";
    let md = md_of(rtf, "rtf");
    assert_eq!(md.trim(), "before\n\nafter");
}

#[test]
fn rtf_headings_come_from_outline_levels_and_styles() {
    let rtf = br"{\rtf1\ansi{\fonttbl{\f0 Arial;}}{\stylesheet{\s1\sbasedon0 heading 1;}{\s2\sbasedon1 My head;}}\pard\s1 Title\par \pard\s2 Based\par \pard\outlinelevel2 Level three\par \pard Body \v hidden\v0 text\par}";
    let md = md_of(rtf, "rtf");
    assert_eq!(
        md.trim(),
        "# Title\n\n# Based\n\n### Level three\n\nBody text"
    );
}

#[test]
fn rtf_plain_and_the_zero_forms_end_emphasis() {
    let rtf = br"{\rtf1\ansi \b bold\b0  none \i it\i0  \b\i both\plain  plain\par}";
    let md = md_of(rtf, "rtf");
    assert_eq!(md.trim(), "**bold** none *it* ***both*** plain");
}

#[test]
fn rtf_pictures_are_kept_where_they_are() {
    let md = md_of(&fixture("hand.rtf"), "rtf");
    assert_eq!(occurrences(&md, "![](data:image/png;base64,"), 1, "{md}");
    let out = convert(&fixture("hand.rtf"), "rtf", "md");
    assert!(
        !out.notes.iter().any(|n| n.contains("picture")),
        "{:?}",
        out.notes
    );
}

// ── What a PDF can write ────────────────────────────────

fn md_to_pdf(md: &str) -> Result<Output, String> {
    convert_file(md.as_bytes(), "md", "pdf")
}

fn refusal(md: &str) -> String {
    md_to_pdf(md).expect_err("the PDF should be refused")
}

#[test]
fn pdf_refuses_greek_and_names_it() {
    assert_eq!(
        refusal("Ελληνικά: Καλημέρα κόσμε"),
        "This document has Greek letters, which Transfigure can’t write into a PDF yet. Convert it to .docx or .html instead."
    );
}

#[test]
fn pdf_refuses_every_script_it_cannot_write() {
    let cases = [
        ("Русский: Привет", "Cyrillic letters"),
        ("العربية: مرحبا", "Arabic letters"),
        ("עברית: שלום", "Hebrew letters"),
        ("中文：你好", "Chinese characters"),
        ("日本語：こんにちは", "Japanese characters"),
        ("한국어: 안녕하세요", "Korean letters"),
        ("ไทย สวัสดี", "Thai letters"),
        ("हिन्दी नमस्ते", "Devanagari letters"),
        ("ქართული", "letters from other writing systems"),
    ];
    for (md, name) in cases {
        let error = refusal(md);
        assert!(
            error.starts_with(&format!("This document has {name}, which")),
            "{md}: {error}"
        );
        assert!(
            error.ends_with("Convert it to .docx or .html instead."),
            "{error}"
        );
    }
}

#[test]
fn pdf_names_several_scripts_together() {
    assert!(refusal("Привет, мир. Καλημέρα. 你好").starts_with(
        "This document has Cyrillic letters, Greek letters and Chinese characters, which"
    ));
}

#[test]
fn pdf_refuses_a_script_hidden_in_a_table_a_list_or_code() {
    for md in [
        "| a | b |\n|---|---|\n| x | Привет |\n",
        "- one\n- Привет\n",
        "```\nПривет\n```\n",
        "> quoted Привет\n",
        "# Привет\n",
    ] {
        assert!(refusal(md).contains("Cyrillic letters"), "{md}");
    }
}

#[test]
fn pdf_with_only_symbols_says_which_were_replaced() {
    let out = md_to_pdf("Sum ∑ and 😀 and 🚀 with ∞ and √ and ♠ and ♣.\n").unwrap();
    assert_eq!(
        out.notes,
        ["7 characters couldn’t be drawn: ∑, 😀, 🚀 and 4 more."]
    );
}

#[test]
fn pdf_says_which_letters_lose_their_accents() {
    let out = md_to_pdf("Zażółć gęślą jaźń, Łódź.\n").unwrap();
    assert_eq!(
        out.notes,
        ["9 characters couldn’t be drawn: ż, ł, ć and 6 more."]
    );
    let pdf = lopdf::Document::load_mem(&out.files[0].data).unwrap();
    let text = pdf.extract_text(&[1]).unwrap();
    assert!(text.contains("Zazólc gesla jazn, Lódz."), "{text}");
}

#[test]
fn pdf_needs_no_note_for_what_it_can_write_or_stand_in_for() {
    let out = md_to_pdf("Café naïve “quoted” – € 5 ≤ 6 → 7, e\u{301}.\n").unwrap();
    assert_eq!(out.notes, Vec::<String>::new());
    let pdf = lopdf::Document::load_mem(&out.files[0].data).unwrap();
    let text = pdf.extract_text(&[1]).unwrap();
    assert!(
        text.contains("Café naïve “quoted” – € 5 <= 6 -> 7, é."),
        "{text}"
    );
}

// ── Nothing vanishes without a word ─────────────────────

fn has_note(out: &Output, note: &str) -> bool {
    out.notes.iter().any(|n| n == note)
}

fn occurrences(text: &str, needle: &str) -> usize {
    text.matches(needle).count()
}

#[test]
fn docx_footnotes_and_endnotes_become_a_numbered_notes_list() {
    let txt = txt_of(&fixture("word.docx"), "docx");
    assert!(txt.contains("Footnote here[1] and endnote[2]."), "{txt}");
    assert!(txt.contains("Notes\n-----"), "{txt}");
    assert!(
        txt.contains("1. FOOTNOTEBODY text\n2. ENDNOTEBODY text"),
        "{txt}"
    );
}

#[test]
fn odt_footnotes_become_a_numbered_notes_list() {
    let txt = txt_of(&fixture("lo.odt"), "odt");
    assert!(txt.contains("Footnoted claim[1] continues here."), "{txt}");
    assert!(
        txt.contains("1. FOOTNOTEBODY source is Smith 2024."),
        "{txt}"
    );
}

#[test]
fn rtf_footnotes_become_a_numbered_notes_list() {
    let txt = txt_of(&fixture("hand.rtf"), "rtf");
    assert!(txt.contains("Note[1] after"), "{txt}");
    assert!(txt.contains("1. FOOTNOTEBODY"), "{txt}");
}

#[test]
fn markdown_footnotes_are_numbered_in_order_of_reference() {
    let md = "Text[^b] more[^a] again[^b].\n\n[^a]: Alpha body.\n[^b]: Bravo body.\n";
    let txt = txt_of(md.as_bytes(), "md");
    assert!(txt.contains("Text[1] more[2] again[1]."), "{txt}");
    assert!(txt.contains("1. Bravo body.\n2. Alpha body."), "{txt}");
}

#[test]
fn docx_reads_text_boxes_once() {
    let txt = txt_of(&fixture("word.docx"), "docx");
    assert_eq!(occurrences(&txt, "TEXTBOX words"), 1, "{txt}");
    assert!(txt.contains("Para with text box"), "{txt}");
}

#[test]
fn docx_equations_become_plain_text_and_say_so() {
    let out = convert(&fixture("word.docx"), "docx", "txt");
    assert!(text_of(&out).contains("Math: a+b=c"));
    assert!(
        has_note(&out, "1 equation was written as plain text."),
        "{:?}",
        out.notes
    );
}

#[test]
fn docx_keeps_moved_text_symbols_nested_tables_and_field_links() {
    let md = md_of(&fixture("word.docx"), "docx");
    for expected in [
        "inserted MOVEDTO text",
        "Symbol: α co",
        "NESTEDTABLE cell",
        "[Field link](https://field.example.com)",
    ] {
        assert!(md.contains(expected), "{expected:?} missing from {md}");
    }
}

#[test]
fn docx_hidden_text_stays_hidden() {
    let txt = txt_of(&fixture("word.docx"), "docx");
    assert!(!txt.contains("HIDDENTEXT"), "{txt}");
    assert!(!txt.contains("DELETED"), "{txt}");
}

#[test]
fn pictures_stay_in_the_html_written_from_every_reader() {
    for (name, from) in [
        ("word.docx", "docx"),
        ("lo.docx", "docx"),
        ("lo.odt", "odt"),
        ("lo.rtf", "rtf"),
    ] {
        let out = convert(&fixture(name), from, "html");
        let html = text_of(&out);
        assert_eq!(
            occurrences(&html, "<img src=\"data:image/png;base64,"),
            1,
            "{name}: {html}"
        );
        assert!(
            !out.notes.iter().any(|n| n.contains("picture")),
            "{name}: {:?}",
            out.notes
        );
    }
}

#[test]
fn odt_picture_titles_are_not_body_text() {
    let txt = txt_of(&fixture("lo.odt"), "odt");
    assert!(!txt.lines().any(|l| l.trim() == "Checker picture"), "{txt}");
    assert!(txt.contains("[picture: Checker picture]"), "{txt}");
}

#[test]
fn markdown_pictures_outside_the_file_are_never_fetched_and_keep_their_address() {
    let md = "A ![Alt text](a.png) and ![](data:image/png;base64,AAAA) and ![](https://example.com/p.png).\n";
    let out = convert(md.as_bytes(), "md", "txt");
    assert_eq!(
        text_of(&out).trim(),
        "A Alt text (a.png) and  and https://example.com/p.png."
    );
    assert_eq!(
        out.notes,
        [
            "1 picture was left out: picture.",
            "Files this one points to weren’t fetched, so they are missing: a.png, https://example.com/p.png."
        ]
    );
    let html = text_of(&convert(md.as_bytes(), "md", "html"));
    assert!(html.contains("<a href=\"a.png\">Alt text</a>"), "{html}");
}

#[test]
fn html_pictures_outside_the_file_keep_their_alt_text_as_a_link() {
    let html = r#"<p>Logo: <img alt="Company logo" src="logo.png"> and <img src="b.png"></p>"#;
    let out = convert(html.as_bytes(), "html", "docx");
    assert_eq!(
        out.notes,
        ["Files this one points to weren’t fetched, so they are missing: logo.png, b.png."]
    );
    let back = txt_of(&out.files[0].data, "docx");
    assert!(back.contains("Company logo"), "{back}");
}

// ── Raised and lowered text ─────────────────────────────

const SCRIPTS_HTML: &str = "<p>10<sup>6</sup> and x<sup>n+1</sup> and H<sub>2</sub>O and a<sup>hello world</sup> and b<sub>xyz</sub> and c<sup>q</sup>.</p>";
const SCRIPTS_TEXT: &str = "10⁶ and xⁿ⁺¹ and H₂O and a^(hello world) and b_xyz and c^q.";

#[test]
fn html_superscripts_and_subscripts_reach_text_and_markdown() {
    assert_eq!(txt_of(SCRIPTS_HTML.as_bytes(), "html").trim(), SCRIPTS_TEXT);
    assert_eq!(md_of(SCRIPTS_HTML.as_bytes(), "html").trim(), SCRIPTS_TEXT);
}

#[test]
fn docx_vertical_alignment_is_read() {
    let txt = txt_of(&fixture("word.docx"), "docx");
    assert!(txt.contains("H₂O E=mc² caps normal."), "{txt}");
}

#[test]
fn odt_text_position_is_read() {
    let txt = txt_of(&fixture("lo.odt"), "odt");
    assert!(txt.contains("H₂O, E=mc²."), "{txt}");
}

#[test]
fn rtf_super_and_sub_are_read() {
    let rtf = br"{\rtf1\ansi H{\sub 2}O E=mc{\super 2} x{\super 2\nosupersub  y}\par}";
    assert_eq!(txt_of(rtf, "rtf").trim(), "H₂O E=mc² x² y");
}

#[test]
fn markdown_inline_html_superscripts_are_read() {
    let txt = txt_of(b"E=mc<sup>2</sup> and H<sub>2</sub>O\n", "md");
    assert_eq!(txt.trim(), "E=mc² and H₂O");
}

#[test]
fn html_output_has_sup_and_sub() {
    let out = convert(SCRIPTS_HTML.as_bytes(), "html", "docx");
    let html = text_of(&convert(&out.files[0].data, "docx", "html"));
    assert!(html.contains("10<sup>6</sup>"), "{html}");
    assert!(html.contains("H<sub>2</sub>O"), "{html}");
}

fn zip_text(data: &[u8], name: &str) -> String {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(data)).unwrap();
    let mut text = String::new();
    std::io::Read::read_to_string(&mut zip.by_name(name).unwrap(), &mut text).unwrap();
    text
}

#[test]
fn docx_output_has_vertical_alignment() {
    let out = convert(SCRIPTS_HTML.as_bytes(), "html", "docx");
    let xml = zip_text(&out.files[0].data, "word/document.xml");
    assert!(
        xml.contains(r#"<w:vertAlign w:val="superscript"/>"#),
        "{xml}"
    );
    assert!(xml.contains(r#"<w:vertAlign w:val="subscript"/>"#), "{xml}");
}

#[test]
fn pdf_sets_raised_text_smaller() {
    let out = convert(b"<p>E=mc<sup>2</sup></p>", "html", "pdf");
    let pdf = lopdf::Document::load_mem(&out.files[0].data).unwrap();
    let content = String::from_utf8_lossy(
        &pdf.get_page_content(*pdf.get_pages().get(&1).unwrap())
            .unwrap(),
    )
    .to_string();
    assert!(content.contains("/F1 10.50 Tf"), "{content}");
    assert!(content.contains("/F1 7.35 Tf"), "{content}");
}

#[test]
fn markdown_writer_uses_unicode_or_carets_for_raised_text() {
    let docx = convert(SCRIPTS_HTML.as_bytes(), "html", "docx");
    assert_eq!(md_of(&docx.files[0].data, "docx").trim(), SCRIPTS_TEXT);
}

// ── Tables, lists and styles ────────────────────────────

const MERGED_HTML: &str = r#"<table><tr><th colspan="2">Wide heading</th><th>Total</th></tr><tr><td rowspan="2">Tall</td><td>b2</td><td>c2</td></tr><tr><td>b3</td><td>c3</td></tr></table>"#;

fn assert_merged_table(md: &str) {
    for row in [
        "| Wide heading |  | Total |",
        "| Tall | b2 | c2 |",
        "|  | b3 | c3 |",
    ] {
        assert!(md.contains(row), "{row:?} missing from {md}");
    }
}

#[test]
fn merged_cells_keep_later_cells_in_their_columns() {
    assert_merged_table(&md_of(&fixture("lo.docx"), "docx"));
    assert_merged_table(&md_of(&fixture("lo.odt"), "odt"));
    let from_html = convert(MERGED_HTML.as_bytes(), "html", "docx");
    assert_merged_table(&md_of(&from_html.files[0].data, "docx"));
    let md = md_of(&fixture("word.docx"), "docx");
    assert!(md.contains("| Wide |  | Total |"), "{md}");
    assert!(md.contains("|  | b3 | NESTEDTABLE cell"), "{md}");
}

#[test]
fn merged_cells_keep_their_columns_in_the_html_and_docx_written_from_them() {
    let html = text_of(&convert(&fixture("lo.odt"), "odt", "html"));
    assert!(
        html.contains("<td colspan=\"2\">Wide heading</td><td>Total</td>"),
        "{html}"
    );
    let docx = convert(&fixture("lo.odt"), "odt", "docx");
    assert_merged_table(&md_of(&docx.files[0].data, "docx"));
}

#[test]
fn html_tables_without_header_cells_stay_tables() {
    let html =
        "<p>x</p><table><tr><td>Name</td><td>Qty</td></tr><tr><td>Bolt</td><td>4</td></tr></table>";
    let md = md_of(html.as_bytes(), "html");
    assert!(
        md.contains("| Name") && md.contains("| ---") && md.contains("| Bolt"),
        "{md}"
    );
    let txt = txt_of(html.as_bytes(), "html");
    assert!(txt.contains("Name  Qty\n----  ---\nBolt  4"), "{txt}");
}

#[test]
fn html_table_cells_keep_their_own_paragraphs_and_lists() {
    let html = "<table><tbody><tr><th>A</th><th>B</th></tr><tr><td><p>one</p><p>two</p></td><td>10<sup>6</sup></td></tr></tbody></table>";
    let md = md_of(html.as_bytes(), "html");
    assert!(md.contains("| A ") && md.contains("| one"), "{md}");
    assert!(md.contains("10⁶"), "{md}");
}

#[test]
fn docx_styles_give_numbering_outline_and_emphasis_through_based_on() {
    let md = md_of(&fixture("word.docx"), "docx");
    for expected in [
        "# Styled heading by basedOn",
        "1. Style-numbered item A\n2. Style-numbered item B",
        "- Style bullet item",
        "**Whole paragraph from bold style**",
    ] {
        assert!(md.contains(expected), "{expected:?} missing from {md}");
    }
}

#[test]
fn docx_numbering_continues_after_an_interruption() {
    let md = md_of(&fixture("word.docx"), "docx");
    assert!(
        md.contains("Paragraph interrupting the list.\n\n3. Three (continues numbering)"),
        "{md}"
    );
    let md = md_of(&fixture("lo.docx"), "docx");
    assert!(md.contains("5. Item five\n6. Item six"), "{md}");
    assert!(md.contains("7. Item seven"), "{md}");
}

#[test]
fn odt_numbering_starts_and_continues() {
    let md = md_of(&fixture("lo.odt"), "odt");
    assert!(md.contains("5. Item five\n6. Item six"), "{md}");
    assert!(
        md.contains("Interruption between list parts.\n\n7. Item seven"),
        "{md}"
    );
}

#[test]
fn rtf_numbering_starts_and_continues() {
    let md = md_of(&fixture("lo.rtf"), "rtf");
    assert!(md.contains("5. Item five\n6. Item six"), "{md}");
    assert!(md.contains("7. Item seven"), "{md}");
}

#[test]
fn odt_strikethrough_is_read() {
    let md = md_of(&fixture("lo.odt"), "odt");
    assert!(md.contains("~~struck~~"), "{md}");
}

// ── Tables and plain text on a PDF page ─────────────────

struct Drawn {
    page: usize,
    page_width: f32,
    page_height: f32,
    x: f32,
    y: f32,
    size: f32,
    text: Vec<u8>,
}

fn media_box(pdf: &lopdf::Document, page: lopdf::ObjectId) -> (f32, f32) {
    let dict = pdf.get_dictionary(page).unwrap();
    let numbers: Vec<f32> = dict
        .get(b"MediaBox")
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n.as_float().unwrap())
        .collect();
    (numbers[2], numbers[3])
}

/// Every piece of text a PDF draws, where it starts and how big it is.
fn drawn_text(data: &[u8]) -> Vec<Drawn> {
    let pdf = lopdf::Document::load_mem(data).unwrap();
    let mut drawn = Vec::new();
    for (number, id) in pdf.get_pages() {
        let (page_width, page_height) = media_box(&pdf, id);
        let content = lopdf::content::Content::decode(&pdf.get_page_content(id).unwrap()).unwrap();
        let (mut size, mut at) = (0.0, (0.0, 0.0));
        for op in content.operations {
            match (op.operator.as_str(), op.operands.as_slice()) {
                ("Tf", [_, s]) => size = s.as_float().unwrap(),
                ("Td", [x, y]) => at = (x.as_float().unwrap(), y.as_float().unwrap()),
                ("Tj", [lopdf::Object::String(bytes, _)]) => drawn.push(Drawn {
                    page: number as usize,
                    page_width,
                    page_height,
                    x: at.0,
                    y: at.1,
                    size,
                    text: bytes.clone(),
                }),
                _ => {}
            }
        }
    }
    drawn
}

/// Text inside the page box, judged by where it starts and, at the least
/// width a letter can have, where it ends.
fn assert_inside_the_page(drawn: &[Drawn]) {
    for d in drawn {
        let narrowest = d.text.len() as f32 * d.size * 0.2;
        assert!(
            d.x >= 0.0 && d.y >= 0.0 && d.y <= d.page_height && d.x + narrowest <= d.page_width,
            "page {} text at ({}, {}) size {} outside {}x{}: {:?}",
            d.page,
            d.x,
            d.y,
            d.size,
            d.page_width,
            d.page_height,
            String::from_utf8_lossy(&d.text)
        );
    }
}

fn wide_table_markdown() -> String {
    let heading: String = (0..14).map(|i| format!(" Column heading {i} |")).collect();
    let rule = "---|".repeat(14);
    let rows: String = (0..60)
        .map(|r| {
            let cells: String = (0..14).map(|c| format!(" value-{r}-{c} |")).collect();
            format!("|{cells}\n")
        })
        .collect();
    format!("# Wide\n\n|{heading}\n|{rule}\n{rows}")
}

fn pdf_words(data: &[u8]) -> String {
    let pdf = lopdf::Document::load_mem(data).unwrap();
    let pages: Vec<u32> = pdf.get_pages().keys().copied().collect();
    pdf.extract_text(&pages).unwrap()
}

#[test]
fn pdf_wide_table_stays_on_the_page_with_every_word() {
    let out = md_to_pdf(&wide_table_markdown()).unwrap();
    let data = &out.files[0].data;
    assert_inside_the_page(&drawn_text(data));
    let text = pdf_words(data);
    for word in ["value-0-0", "value-59-13", "Column", "heading", "13"] {
        assert!(text.contains(word), "{word} missing");
    }
    assert_eq!(text.matches("value-").count(), 60 * 14, "a cell was lost");
}

#[test]
fn pdf_one_enormous_cell_continues_over_pages() {
    let md = format!(
        "# Tall\n\n| A | B |\n|---|---|\n| short | {} |\n| next | row |\n\nAfter.\n",
        "long words here ".repeat(900)
    );
    let out = md_to_pdf(&md).unwrap();
    let data = &out.files[0].data;
    let drawn = drawn_text(data);
    assert_inside_the_page(&drawn);
    let text = pdf_words(data);
    assert_eq!(text.matches("long").count(), 900);
    assert_eq!(text.matches("here").count(), 900);
    assert!(text.contains("next") && text.contains("After."));
    let on_first_page: String = drawn
        .iter()
        .filter(|d| d.page == 1)
        .map(|d| String::from_utf8_lossy(&d.text).to_string())
        .collect();
    assert!(
        on_first_page.contains("long"),
        "the header row was left alone on page 1"
    );
}

#[test]
fn pdf_table_with_very_long_words_breaks_them_rather_than_run_off() {
    let word = "x".repeat(400);
    let md = format!("| A | B |\n|---|---|\n| {word} | {word} |\n");
    let out = md_to_pdf(&md).unwrap();
    assert_inside_the_page(&drawn_text(&out.files[0].data));
    let text = pdf_words(&out.files[0].data);
    assert_eq!(text.matches('x').count(), 800);
}

#[test]
fn pdf_text_files_keep_their_indentation_and_columns() {
    let txt = "Title line\n\ndef f(x):\n    if x:\n        return   x\n\nName      Qty   Price\napple       3    1.20\npear       12   10.00\n";
    let out = convert(txt.as_bytes(), "txt", "pdf");
    let text = pdf_words(&out.files[0].data);
    for line in [
        "    if x:",
        "        return   x",
        "Name      Qty   Price",
        "apple       3    1.20",
    ] {
        assert!(text.contains(line), "{line:?} missing from {text:?}");
    }
    let drawn = drawn_text(&out.files[0].data);
    let in_the_code_face = drawn
        .iter()
        .any(|d| String::from_utf8_lossy(&d.text) == "Name      Qty   Price");
    assert!(in_the_code_face);
}

#[test]
fn pdf_text_with_long_lines_in_columns_is_set_smaller_to_fit() {
    let line = format!("{}   end", "column ".repeat(12));
    let txt = format!("{line}\n{line}\n");
    let out = convert(txt.as_bytes(), "txt", "pdf");
    let drawn = drawn_text(&out.files[0].data);
    let lines: Vec<_> = drawn
        .iter()
        .filter(|d| String::from_utf8_lossy(&d.text).trim_end() == line)
        .collect();
    assert_eq!(lines.len(), 2, "a line was wrapped");
    assert!(lines.iter().all(|d| (6.0..9.0).contains(&d.size)));
}

#[test]
fn prose_with_double_spaces_after_full_stops_stays_prose() {
    let doc = convert(b"It ended.  Then it began.  Again.\n", "txt", "md");
    assert_eq!(text_of(&doc).trim(), "It ended.  Then it began.  Again.");
}

// ── Input nested far deeper than anyone writes ──────────

#[test]
fn html_nested_twenty_thousand_deep_converts() {
    let html = format!("{}x{}", "<div>".repeat(20_000), "</div>".repeat(20_000));
    for to in ["md", "txt", "docx", "pdf"] {
        let out = convert(html.as_bytes(), "html", to);
        if to == "md" || to == "txt" {
            assert!(text_of(&out).contains('x'), "{to}");
        }
    }
}

#[test]
fn html_lists_and_quotes_nested_deeper_than_the_cap_keep_their_text() {
    let html = format!(
        "{}deep text{}",
        "<blockquote><ul><li>".repeat(300),
        "</li></ul></blockquote>".repeat(300)
    );
    assert!(txt_of(html.as_bytes(), "html").contains("deep text"));
}

#[test]
fn markdown_quotes_nested_five_thousand_deep_convert() {
    let md = format!("{} deep\n", ">".repeat(5_000));
    for to in ["txt", "md", "html", "docx", "pdf"] {
        let out = convert(md.as_bytes(), "md", to);
        if to == "txt" || to == "md" || to == "html" {
            assert!(text_of(&out).contains("deep"), "{to}");
        }
    }
}

#[test]
fn markdown_lists_nested_hundreds_deep_convert() {
    let md: String = (0..600)
        .map(|i| format!("{}- level {i}\n", "  ".repeat(i)))
        .collect();
    let out = convert(md.as_bytes(), "md", "txt");
    assert!(text_of(&out).contains("level 599"));
}

#[test]
fn markdown_emphasis_and_links_nested_deep_convert() {
    let md = format!("{}x{}\n", "*a _b ".repeat(3_000), " b_ a*".repeat(3_000));
    let out = convert(md.as_bytes(), "md", "docx");
    assert!(!out.files[0].data.is_empty());
    let links = format!("{}x{}\n", "[a ".repeat(2_000), "](u)".repeat(2_000));
    assert!(
        !convert(links.as_bytes(), "md", "pdf").files[0]
            .data
            .is_empty()
    );
}

#[test]
fn nested_docx_tables_and_xml_deep_do_not_overflow() {
    let rtf = format!(
        "{{\\rtf1 {}x{}}}",
        "{\\b ".repeat(50_000),
        "}".repeat(50_000)
    );
    assert!(txt_of(rtf.as_bytes(), "rtf").contains('x'));
}

// ── RTF written by LibreOffice ──────────────────────────

#[test]
fn rtf_cells_that_span_columns_by_their_widths_keep_later_cells_in_their_columns() {
    assert_merged_table(&md_of(&fixture("lo.rtf"), "rtf"));
}

#[test]
fn rtf_footnotes_written_as_extension_destinations_are_kept() {
    let txt = txt_of(&fixture("lo.rtf"), "rtf");
    assert!(txt.contains("Footnoted claim[1] continues here."), "{txt}");
    assert!(
        txt.contains("1. FOOTNOTEBODY source is Smith 2024."),
        "{txt}"
    );
}

// ── Files that can't be read ────────────────────────────

fn locked_pdf(password: &str) -> Vec<u8> {
    use lopdf::encryption::{EncryptionState, EncryptionVersion, Permissions};
    let pdf = convert(b"# Secret plan\n\nbody", "md", "pdf").files[0]
        .data
        .clone();
    let mut doc = lopdf::Document::load_mem(&pdf).expect("our own PDF");
    let id = lopdf::Object::string_literal("0123456789abcdef");
    doc.trailer.set("ID", vec![id.clone(), id]);
    let state = EncryptionState::try_from(EncryptionVersion::V2 {
        document: &doc,
        owner_password: "owner",
        user_password: password,
        key_length: 128,
        permissions: Permissions::all(),
    })
    .expect("encryption state");
    doc.encrypt(&state).expect("encrypt");
    let mut out = Vec::new();
    doc.save_to(&mut out).expect("save");
    out
}

#[test]
fn locked_pdfs_say_so_and_ones_that_only_restrict_printing_open() {
    let err = convert_file(&locked_pdf("letmein"), "pdf", "txt").unwrap_err();
    assert!(err.contains("locked"), "{err}");
    assert!(txt_of(&locked_pdf(""), "pdf").contains("Secret plan"));
}

#[test]
fn empty_and_mislabelled_files_get_a_plain_reason() {
    for from in ["docx", "pdf", "csv", "json", "png", "mp3", "svg"] {
        let to = match from {
            "csv" => "xlsx",
            "json" => "yaml",
            "png" | "svg" => "jpg",
            "mp3" => "wav",
            _ => "html",
        };
        assert_eq!(
            convert_file(b"", from, to).unwrap_err(),
            "This file is empty."
        );
    }
    for from in ["docx", "odt", "pdf"] {
        let err = convert_file(b"just some words", from, "txt").unwrap_err();
        assert!(err.starts_with("This"), "{from}: {err}");
    }
}

#[test]
fn right_to_left_text_from_a_pdf_comes_with_a_warning() {
    let out = convert(&fixture("hebrew.pdf"), "pdf", "txt");
    assert!(
        out.notes.iter().any(|n| n.contains("Hebrew")),
        "{:?}",
        out.notes
    );
}

// ── Nothing that runs ───────────────────────────────────

#[test]
fn text_that_a_page_never_shows_is_left_out() {
    let page = "<html><head><title>Tab name</title></head><body><noscript>Turn it on</noscript>\
                <template>Later</template><p>Fern</p></body></html>";
    for to in ["md", "txt"] {
        let out = convert(page.as_bytes(), "html", to);
        let text = String::from_utf8(out.files[0].data.clone()).unwrap();
        assert_eq!(text.trim(), "Fern", "{to}");
    }
}

const HOSTILE: &str = r##"# Notes

[one](javascript:alert(1)) [two](JaVaScRiPt&#58;alert(1)) [three](vbscript:x) [four](data:text/html,<script>x</script>)
[good](https://example.com/a?b=1&c=2) [mail](mailto:a@example.com) [here](#notes) [near](other.md)

<script>alert(2)</script> <img src="x" onerror="alert(3)"> <a href="java&#9;script:alert(4)">five</a>

<iframe src="https://example.com"></iframe> H<sub>2</sub>O <img alt="dot" src="data:image/gif;base64,R0lGODlhAQABAAAAACw=">

<svg><style><img src=x onerror=alert(5)></style></svg>

- [x] done
"##;

#[test]
fn sec_13_no_output_carries_anything_that_runs() {
    let html = String::from_utf8(
        convert(HOSTILE.as_bytes(), "md", "html").files[0]
            .data
            .clone(),
    )
    .unwrap();
    for (from, to) in [
        ("md", "html"),
        ("md", "docx"),
        ("md", "txt"),
        ("html", "md"),
        ("html", "docx"),
    ] {
        let source = match from {
            "md" => HOSTILE.to_string(),
            _ => format!(
                "<body onload=alert(1)>{}</body>",
                HOSTILE
                    .replace(
                        "[one](javascript:alert(1))",
                        "<a href='javascript:alert(1)'>one</a>"
                    )
                    .replace(
                        "[four](data:text/html,<script>x</script>)",
                        "<a href='data:text/html,x'>four</a>"
                    )
            ),
        };
        let out = convert(source.as_bytes(), from, to);
        assert!(
            out.notes.iter().any(|n| n.contains("run")),
            "{from} to {to}: {:?}",
            out.notes
        );
        if to != "html" {
            continue;
        }
        let text = String::from_utf8(out.files[0].data.clone()).unwrap();
        let lower = text.to_lowercase();
        for bad in [
            "javascript:",
            "vbscript:",
            "data:text/html",
            "<script",
            "onerror",
            "<iframe",
            "onload",
        ] {
            assert!(!lower.contains(bad), "{bad} in {text}");
        }
    }
    for good in [
        r#"href="https://example.com/a?b=1&amp;c=2""#,
        r#"href="mailto:a@example.com""#,
        r##"href="#notes""##,
        r#"href="other.md""#,
        "H<sub>2</sub>O",
        "data:image/gif;base64,",
        r#"type="checkbox""#,
    ] {
        assert!(html.contains(good), "{good} not in {html}");
    }
}

#[test]
fn sec_13_links_that_run_are_dropped_from_every_reader() {
    let rtf =
        br#"{\rtf1 {\field{\*\fldinst HYPERLINK "javascript:alert(1)"}{\fldrslt press}}\par}"#;
    let out = convert(rtf, "rtf", "html");
    let html = String::from_utf8(out.files[0].data.clone()).unwrap();
    assert!(
        html.contains("press") && !html.contains("javascript:"),
        "{html}"
    );
    let docx = convert(b"<a href=\"javascript:alert(1)\">press</a>", "html", "docx");
    let back = convert(&docx.files[0].data, "docx", "html");
    let html = String::from_utf8(back.files[0].data.clone()).unwrap();
    assert!(
        html.contains("press") && !html.contains("javascript:"),
        "{html}"
    );
    assert!(!docx.notes.is_empty());
}

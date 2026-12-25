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
fn doc_0_rtf_keeps_paragraph_breaks() {
    let md = md_of(&fixture("simple.rtf"), "rtf");
    assert_eq!(
        md.trim(),
        "First paragraph.\n\nSecond \u{20ac} euro.\n\nThird **bold** word."
    );
}

#[test]
fn doc_0_rtf_from_a_mac_ends_paragraphs_with_a_backslash() {
    let md = md_of(&fixture("mac.rtf"), "rtf");
    assert_eq!(md.trim(), "Mac line one\n\nMac line two with café au lait");
}

#[test]
fn doc_0_rtf_from_wordpad_has_named_characters_and_no_eaten_spaces() {
    let md = md_of(&fixture("wordpad.rtf"), "rtf");
    assert!(md.contains("Line two café \u{201c}quoted\u{201d} it\u{2019}s"));
    assert!(md.starts_with("WordPad line one\n\n"));
}

#[test]
fn doc_1_rtf_with_an_emoji_converts() {
    let md = md_of(&fixture("hand.rtf"), "rtf");
    assert!(md.contains("\u{1f600}"), "{md}");
}

#[test]
fn doc_1_rtf_lone_surrogate_is_lossy_not_fatal() {
    let rtf = br"{\rtf1\ansi \u-10179?x \u-8704?y}";
    let md = md_of(rtf, "rtf");
    assert!(md.contains('x') && md.contains('y'), "{md}");
}

#[test]
fn doc_2_rtf_decodes_code_pages() {
    let md = md_of(&fixture("hand.rtf"), "rtf");
    assert!(
        md.contains("Café \u{201c}quoted\u{201d} \u{20ac} 5 \u{10c}ó 你好"),
        "{md}"
    );
    let jp = md_of(&fixture("shiftjis.rtf"), "rtf");
    assert_eq!(jp.trim(), "Plain 日本語 end");
}

#[test]
fn doc_2_rtf_leaves_out_headers_metadata_and_picture_data() {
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
fn doc_1_rtf_from_libreoffice_keeps_emoji_split_by_unicode_skip_counts() {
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
fn doc_9_docx_footnotes_and_endnotes_become_a_numbered_notes_list() {
    let txt = txt_of(&fixture("word.docx"), "docx");
    assert!(txt.contains("Footnote here[1] and endnote[2]."), "{txt}");
    assert!(txt.contains("Notes\n-----"), "{txt}");
    assert!(
        txt.contains("1. FOOTNOTEBODY text\n2. ENDNOTEBODY text"),
        "{txt}"
    );
}

#[test]
fn doc_9_odt_footnotes_become_a_numbered_notes_list() {
    let txt = txt_of(&fixture("lo.odt"), "odt");
    assert!(txt.contains("Footnoted claim[1] continues here."), "{txt}");
    assert!(
        txt.contains("1. FOOTNOTEBODY source is Smith 2024."),
        "{txt}"
    );
}

#[test]
fn doc_9_rtf_footnotes_become_a_numbered_notes_list() {
    let txt = txt_of(&fixture("hand.rtf"), "rtf");
    assert!(txt.contains("Note[1] after"), "{txt}");
    assert!(txt.contains("1. FOOTNOTEBODY"), "{txt}");
}

#[test]
fn doc_9_markdown_footnotes_are_numbered_in_order_of_reference() {
    let md = "Text[^b] more[^a] again[^b].\n\n[^a]: Alpha body.\n[^b]: Bravo body.\n";
    let txt = txt_of(md.as_bytes(), "md");
    assert!(txt.contains("Text[1] more[2] again[1]."), "{txt}");
    assert!(txt.contains("1. Bravo body.\n2. Alpha body."), "{txt}");
}

#[test]
fn doc_15_docx_reads_text_boxes_once() {
    let txt = txt_of(&fixture("word.docx"), "docx");
    assert_eq!(occurrences(&txt, "TEXTBOX words"), 1, "{txt}");
    assert!(txt.contains("Para with text box"), "{txt}");
}

#[test]
fn doc_15_docx_equations_become_plain_text_and_say_so() {
    let out = convert(&fixture("word.docx"), "docx", "txt");
    assert!(text_of(&out).contains("Math: a+b=c"));
    assert!(
        has_note(&out, "1 equation was written as plain text."),
        "{:?}",
        out.notes
    );
}

#[test]
fn doc_15_docx_keeps_moved_text_symbols_nested_tables_and_field_links() {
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
fn doc_15_docx_hidden_text_stays_hidden() {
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
fn doc_11_html_superscripts_and_subscripts_reach_text_and_markdown() {
    assert_eq!(txt_of(SCRIPTS_HTML.as_bytes(), "html").trim(), SCRIPTS_TEXT);
    assert_eq!(md_of(SCRIPTS_HTML.as_bytes(), "html").trim(), SCRIPTS_TEXT);
}

#[test]
fn doc_11_docx_vertical_alignment_is_read() {
    let txt = txt_of(&fixture("word.docx"), "docx");
    assert!(txt.contains("H₂O E=mc² caps normal."), "{txt}");
}

#[test]
fn doc_11_odt_text_position_is_read() {
    let txt = txt_of(&fixture("lo.odt"), "odt");
    assert!(txt.contains("H₂O, E=mc²."), "{txt}");
}

#[test]
fn doc_11_rtf_super_and_sub_are_read() {
    let rtf = br"{\rtf1\ansi H{\sub 2}O E=mc{\super 2} x{\super 2\nosupersub  y}\par}";
    assert_eq!(txt_of(rtf, "rtf").trim(), "H₂O E=mc² x² y");
}

#[test]
fn doc_11_markdown_inline_html_superscripts_are_read() {
    let txt = txt_of(b"E=mc<sup>2</sup> and H<sub>2</sub>O\n", "md");
    assert_eq!(txt.trim(), "E=mc² and H₂O");
}

#[test]
fn doc_11_html_output_has_sup_and_sub() {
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
fn doc_11_docx_output_has_vertical_alignment() {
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
fn doc_11_markdown_writer_uses_unicode_or_carets_for_raised_text() {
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
fn doc_12_merged_cells_keep_later_cells_in_their_columns() {
    assert_merged_table(&md_of(&fixture("lo.docx"), "docx"));
    assert_merged_table(&md_of(&fixture("lo.odt"), "odt"));
    let from_html = convert(MERGED_HTML.as_bytes(), "html", "docx");
    assert_merged_table(&md_of(&from_html.files[0].data, "docx"));
    let md = md_of(&fixture("word.docx"), "docx");
    assert!(md.contains("| Wide |  | Total |"), "{md}");
    assert!(md.contains("|  | b3 | NESTEDTABLE cell"), "{md}");
}

#[test]
fn doc_12_merged_cells_keep_their_columns_in_the_html_and_docx_written_from_them() {
    let html = text_of(&convert(&fixture("lo.odt"), "odt", "html"));
    assert!(
        html.contains("<td colspan=\"2\">Wide heading</td><td>Total</td>"),
        "{html}"
    );
    let docx = convert(&fixture("lo.odt"), "odt", "docx");
    assert_merged_table(&md_of(&docx.files[0].data, "docx"));
}

#[test]
fn doc_10_html_tables_without_header_cells_stay_tables() {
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
fn doc_10_html_table_cells_keep_their_own_paragraphs_and_lists() {
    let html = "<table><tbody><tr><th>A</th><th>B</th></tr><tr><td><p>one</p><p>two</p></td><td>10<sup>6</sup></td></tr></tbody></table>";
    let md = md_of(html.as_bytes(), "html");
    assert!(md.contains("| A ") && md.contains("| one"), "{md}");
    assert!(md.contains("10⁶"), "{md}");
}

#[test]
fn doc_13_docx_styles_give_numbering_outline_and_emphasis_through_based_on() {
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
fn doc_14_docx_numbering_continues_after_an_interruption() {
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
fn doc_14_odt_numbering_starts_and_continues() {
    let md = md_of(&fixture("lo.odt"), "odt");
    assert!(md.contains("5. Item five\n6. Item six"), "{md}");
    assert!(
        md.contains("Interruption between list parts.\n\n7. Item seven"),
        "{md}"
    );
}

#[test]
fn doc_14_rtf_numbering_starts_and_continues() {
    let md = md_of(&fixture("lo.rtf"), "rtf");
    assert!(md.contains("5. Item five\n6. Item six"), "{md}");
    assert!(md.contains("7. Item seven"), "{md}");
}

#[test]
fn doc_22_odt_strikethrough_is_read() {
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
fn doc_23_html_nested_twenty_thousand_deep_converts() {
    let html = format!("{}x{}", "<div>".repeat(20_000), "</div>".repeat(20_000));
    for to in ["md", "txt", "docx", "pdf"] {
        let out = convert(html.as_bytes(), "html", to);
        if to == "md" || to == "txt" {
            assert!(text_of(&out).contains('x'), "{to}");
        }
    }
}

#[test]
fn doc_23_html_lists_and_quotes_nested_deeper_than_the_cap_keep_their_text() {
    let html = format!(
        "{}deep text{}",
        "<blockquote><ul><li>".repeat(300),
        "</li></ul></blockquote>".repeat(300)
    );
    assert!(txt_of(html.as_bytes(), "html").contains("deep text"));
}

#[test]
fn doc_23_markdown_quotes_nested_five_thousand_deep_convert() {
    let md = format!("{} deep\n", ">".repeat(5_000));
    for to in ["txt", "md", "html", "docx", "pdf"] {
        let out = convert(md.as_bytes(), "md", to);
        if to == "txt" || to == "md" || to == "html" {
            assert!(text_of(&out).contains("deep"), "{to}");
        }
    }
}

#[test]
fn doc_23_markdown_lists_nested_hundreds_deep_convert() {
    let md: String = (0..600)
        .map(|i| format!("{}- level {i}\n", "  ".repeat(i)))
        .collect();
    let out = convert(md.as_bytes(), "md", "txt");
    assert!(text_of(&out).contains("level 599"));
}

#[test]
fn doc_23_markdown_emphasis_and_links_nested_deep_convert() {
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
fn doc_23_nested_rtf_groups_deep_do_not_overflow() {
    let rtf = format!(
        "{{\\rtf1 {}x{}}}",
        "{\\b ".repeat(50_000),
        "}".repeat(50_000)
    );
    assert!(txt_of(rtf.as_bytes(), "rtf").contains('x'));
}

// ── RTF written by LibreOffice ──────────────────────────

#[test]
fn doc_12_rtf_cells_that_span_columns_by_their_widths_keep_later_cells_in_their_columns() {
    assert_merged_table(&md_of(&fixture("lo.rtf"), "rtf"));
}

#[test]
fn doc_9_rtf_footnotes_written_as_extension_destinations_are_kept() {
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
        // What a document or a Markdown file holds runs nothing either.
        if to == "docx" {
            // Text that looks like a link is only text; what counts is where
            // the file's own links go.
            let rels = String::from_utf8(zip_bytes(
                &out.files[0].data,
                "word/_rels/document.xml.rels",
            ))
            .unwrap()
            .to_lowercase();
            for bad in ["javascript:", "vbscript:", "data:text/html"] {
                assert!(!rels.contains(bad), "{from} to docx: {bad} in {rels}");
            }
            let xml = all_xml(&out.files[0].data).to_lowercase();
            assert!(
                !xml.contains("<script") && !xml.contains("onerror=\""),
                "{from} to docx: {xml}"
            );
        }
        if to == "md" {
            let text = text_of(&out).to_lowercase();
            for bad in ["](javascript:", "](vbscript:", "](data:text/html"] {
                // Typed out as text, with its brackets escaped, it is only words.
                let live = text
                    .match_indices(bad)
                    .any(|(at, _)| !text[..at].ends_with('\\'));
                assert!(!live, "{from} to md: {bad} in {text}");
            }
        }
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
fn sec_13_links_that_run_are_dropped_from_rtf_and_html() {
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

// ── Helpers for what follows ────────────────────────────

fn zip_bytes(data: &[u8], name: &str) -> Vec<u8> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(data)).unwrap();
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut zip.by_name(name).unwrap(), &mut bytes).unwrap();
    bytes
}

fn zip_names(data: &[u8]) -> Vec<String> {
    let zip = zip::ZipArchive::new(std::io::Cursor::new(data)).unwrap();
    zip.file_names()
        .filter_map(Result::ok)
        .map(|n| n.into_owned())
        .collect()
}

/// A file with one of its parts changed, for making documents with something
/// awkward in them out of the ones other programs wrote.
fn with_part_changed(data: &[u8], part: &str, from: &str, to: &str) -> Vec<u8> {
    use std::io::Write;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(data)).unwrap();
    let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for i in 0..zip.len() {
        let mut file = zip.by_index(i).unwrap();
        let name = file.name().unwrap().to_string();
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut file, &mut bytes).unwrap();
        if name == part {
            let text = String::from_utf8(bytes).unwrap();
            assert!(text.contains(from), "{from} not in {part}");
            bytes = text.replace(from, to).into_bytes();
        }
        out.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        out.write_all(&bytes).unwrap();
    }
    out.finish().unwrap().into_inner()
}

fn base64_decode(text: &str) -> Vec<u8> {
    let value = |c: u8| match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    };
    let mut out = Vec::new();
    let (mut bits, mut have) = (0u32, 0);
    for c in text.bytes().filter_map(value) {
        bits = bits << 6 | u32::from(c);
        have += 6;
        if have >= 8 {
            have -= 8;
            out.push((bits >> have) as u8);
            bits &= (1 << have) - 1;
        }
    }
    out
}

/// The pictures an HTML or Markdown file holds in `data:` addresses.
fn data_pictures(text: &str) -> Vec<(String, Vec<u8>)> {
    text.match_indices("data:image/")
        .map(|(at, _)| {
            let rest = &text[at + 5..];
            let (mime, rest) = rest.split_once(";base64,").unwrap();
            let end = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=')))
                .unwrap_or(rest.len());
            (mime.to_string(), base64_decode(&rest[..end]))
        })
        .collect()
}

fn media(data: &[u8]) -> Vec<(String, Vec<u8>)> {
    zip_names(data)
        .into_iter()
        .filter(|n| n.starts_with("word/media/"))
        .map(|n| {
            let bytes = zip_bytes(data, &n);
            (n, bytes)
        })
        .collect()
}

fn pixels(bytes: &[u8]) -> (u32, u32, Vec<u8>) {
    let image = image::load_from_memory(bytes).unwrap().to_rgb8();
    (image.width(), image.height(), image.into_raw())
}

fn all_xml(data: &[u8]) -> String {
    zip_names(data)
        .iter()
        .filter(|n| n.ends_with(".xml"))
        .map(|n| String::from_utf8_lossy(&zip_bytes(data, n)).into_owned())
        .collect::<Vec<_>>()
        .join("\n")
}

fn html_of(data: &[u8], from: &str) -> String {
    text_of(&convert(data, from, "html"))
}

fn docx_of(data: &[u8], from: &str) -> Vec<u8> {
    convert(data, from, "docx").files.remove(0).data
}

fn notes_of(data: &[u8], from: &str, to: &str) -> Vec<String> {
    convert(data, from, to).notes
}

// ── Pictures (DOC4) ─────────────────────────────────────

#[test]
fn doc_4_docx_pictures_come_across_with_their_alt_text_and_their_size() {
    let source = fixture("pictures.docx");
    let html = html_of(&source, "docx");
    let pictures = data_pictures(&html);
    assert_eq!(pictures.len(), 2, "{html}");
    assert_eq!(pictures[0].0, "image/png");
    assert_eq!(pictures[1].0, "image/jpeg");
    // 4 cm and 2 cm, as the document sets them, at 96 pixels to the inch.
    assert!(
        html.contains("alt=\"Checker alt\" width=\"151\" height=\"94\""),
        "{html}"
    );
    assert!(html.contains("alt=\"Gradient alt\" width=\"76\""), "{html}");
}

#[test]
fn doc_4_docx_to_html_and_back_keeps_every_picture_pixel_for_pixel() {
    let source = fixture("pictures.docx");
    let original = media(&source);
    let html = html_of(&source, "docx");
    let back = docx_of(html.as_bytes(), "html");
    let pictures = media(&back);
    // The EMF cannot travel, so it is the two others that go round.
    assert_eq!(pictures.len(), 2, "{:?}", zip_names(&back));
    let by_size = |list: &[(String, Vec<u8>)], png: bool| {
        list.iter()
            .find(|(_, b)| b.starts_with(b"\x89PNG") == png)
            .map(|(_, b)| pixels(b))
            .unwrap()
    };
    for png in [true, false] {
        assert_eq!(
            by_size(&original, png),
            by_size(&pictures, png),
            "png {png}"
        );
    }
    assert!(all_xml(&back).contains("Checker alt"));
}

#[test]
fn doc_4_vml_pictures_are_read_with_the_size_in_their_style() {
    let html = html_of(&fixture("vml.docx"), "docx");
    assert_eq!(data_pictures(&html).len(), 1, "{html}");
    // 80 by 50 points.
    assert!(
        html.contains("alt=\"Old alt\" width=\"107\" height=\"67\""),
        "{html}"
    );
}

#[test]
fn doc_4_every_reader_keeps_its_picture() {
    let png = pixels(&fixture("pic.png"));
    let md = format!(
        "Before ![Checker](data:image/png;base64,{}) after.\n",
        b64(&fixture("pic.png"))
    );
    let html = format!(
        "<p>Before <img alt=\"Checker\" src=\"data:image/png;base64,{}\"> after.</p>",
        b64(&fixture("pic.png"))
    );
    let sources: Vec<(&str, Vec<u8>)> = vec![
        ("docx", fixture("lo.docx")),
        ("docx", fixture("word.docx")),
        ("odt", fixture("lo.odt")),
        ("rtf", fixture("lo.rtf")),
        ("rtf", fixture("hand.rtf")),
        ("md", md.into_bytes()),
        ("html", html.into_bytes()),
    ];
    for (n, (from, data)) in sources.into_iter().enumerate() {
        let out = convert(&data, from, "docx");
        let pictures = media(&out.files[0].data);
        assert_eq!(
            pictures.len(),
            1,
            "{from}: {:?}",
            zip_names(&out.files[0].data)
        );
        // The picture in hand.rtf is only a header; the rest hold all of it.
        if n != 4 {
            assert_eq!(pixels(&pictures[0].1), png, "{from} {n}");
        }
        assert!(
            !out.notes.iter().any(|n| n.contains("picture")),
            "{from}: {:?}",
            out.notes
        );
    }
}

fn b64(bytes: &[u8]) -> String {
    const DIGITS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().fold(0u32, |n, b| n << 8 | u32::from(*b)) << (8 * (3 - chunk.len()));
        for i in 0..=chunk.len() {
            out.push(DIGITS[(n >> (18 - 6 * i) & 63) as usize] as char);
        }
        out.extend(std::iter::repeat_n('=', 3 - chunk.len()));
    }
    out
}

#[test]
fn doc_4_pictures_no_document_can_carry_are_named() {
    let source = fixture("pictures.docx");
    for to in ["html", "md", "docx", "txt"] {
        let notes = notes_of(&source, "docx", to);
        assert!(
            notes
                .iter()
                .any(|n| n.contains("picture") && n.contains("Logo alt")),
            "{to}: {notes:?}"
        );
    }
}

#[test]
fn doc_4_pictures_a_target_cannot_show_are_dropped_and_named() {
    // A document can't hold an SVG, so it is named; HTML and Markdown can.
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="40" height="20" fill="red"/></svg>"#;
    let html = format!(
        "<p><img alt=\"Red box\" src=\"data:image/svg+xml;base64,{}\"></p>",
        b64(svg.as_bytes())
    );
    let out = convert(html.as_bytes(), "html", "docx");
    assert!(
        out.notes
            .iter()
            .any(|n| n.contains("Red box") && n.contains("left out")),
        "{:?}",
        out.notes
    );
    let kept = html_of(html.as_bytes(), "html");
    assert!(kept.contains("data:image/svg+xml;base64,"), "{kept}");
}

#[test]
fn doc_4_pictures_stay_inside_the_page_in_proportion() {
    let png = fixture("pic.png");
    let html = format!(
        "<p><img src=\"data:image/png;base64,{}\" width=\"3000\" height=\"1500\"></p>",
        b64(&png)
    );
    let docx = docx_of(html.as_bytes(), "html");
    let xml = String::from_utf8(zip_bytes(&docx, "word/document.xml")).unwrap();
    let number = |key: &str| -> i64 {
        let at = xml.find(key).unwrap() + key.len();
        xml[at..].split('"').next().unwrap().parse().unwrap()
    };
    let (cx, cy) = (number("<wp:extent cx=\""), number("cy=\""));
    // The page is A4 with margins of an inch: 451.3 points of text.
    assert!(cx <= 5_731_510, "{cx}");
    assert_eq!(cx / 2, cy, "{cx} {cy}");
}

#[test]
fn doc_4_markdown_keeps_small_pictures_in_the_text_and_names_the_big_ones() {
    let small = fixture("pic.png");
    let html = format!(
        "<p><img alt=\"Small\" src=\"data:image/png;base64,{}\"></p>",
        b64(&small)
    );
    let out = convert(html.as_bytes(), "html", "md");
    assert_eq!(data_pictures(&text_of(&out)).len(), 1);
    assert!(out.notes.is_empty(), "{:?}", out.notes);
    // Noise does not compress, so this one is well over 100 KB.
    let mut noise = image::RgbImage::new(256, 256);
    let mut state = 12345u32;
    for pixel in noise.pixels_mut() {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        *pixel = image::Rgb([(state >> 24) as u8, (state >> 16) as u8, (state >> 8) as u8]);
    }
    let mut big = std::io::Cursor::new(Vec::new());
    noise.write_to(&mut big, image::ImageFormat::Png).unwrap();
    let big = big.into_inner();
    assert!(big.len() > 100 * 1024);
    let html = format!(
        "<p><img alt=\"Big noise\" src=\"data:image/png;base64,{}\"></p>",
        b64(&big)
    );
    let out = convert(html.as_bytes(), "html", "md");
    let md = text_of(&out);
    assert!(!md.contains("data:image"), "{}", &md[..md.len().min(200)]);
    assert!(md.contains("Big noise"));
    assert!(
        out.notes
            .iter()
            .any(|n| n.contains("Big noise") && n.contains("left out")),
        "{:?}",
        out.notes
    );
}

#[test]
fn doc_4_pictures_at_an_outside_address_are_never_fetched_and_keep_their_link() {
    let md = "![Remote](https://example.com/p.png)\n";
    let html = html_of(md.as_bytes(), "md");
    assert!(
        html.contains("<a href=\"https://example.com/p.png\">Remote</a>"),
        "{html}"
    );
    assert!(!html.contains("<img"), "{html}");
    let back = md_of(html.as_bytes(), "html");
    assert_eq!(back.trim(), "[Remote](https://example.com/p.png)");
    let notes = notes_of(md.as_bytes(), "md", "html");
    assert_eq!(
        notes,
        [
            "Files this one points to weren’t fetched, so they are missing: https://example.com/p.png."
        ]
    );
}

#[test]
fn doc_4_txt_notes_where_a_picture_was() {
    let out = convert(&fixture("lo.docx"), "docx", "txt");
    let txt = text_of(&out);
    assert!(
        txt.contains("[picture: Checker picture]") || txt.contains("[picture"),
        "{txt}"
    );
    assert!(
        out.notes
            .iter()
            .any(|n| n.contains("1 picture was left out")),
        "{:?}",
        out.notes
    );
}

// ── Small things that must survive every pair (DOC9, DOC11, DOC14) ──

#[test]
fn doc_9_superscript_subscript_note_three_and_a_list_from_five_survive_every_reader() {
    for from in ["docx", "odt", "html", "rtf"] {
        let source = fixture(&format!("features.{from}"));
        let html = html_of(&source, from);
        for expected in [
            "10<sup>6</sup>",
            "H<sub>2</sub>O",
            "<ol start=\"5\">",
            "NOTE THREE",
        ] {
            assert!(
                html.contains(expected),
                "{from} to html: {expected} missing from {html}"
            );
        }
        let docx = docx_of(&source, from);
        let xml = all_xml(&docx);
        assert!(
            xml.contains(r#"<w:vertAlign w:val="superscript"/>"#),
            "{from} to docx"
        );
        assert!(
            xml.contains(r#"<w:vertAlign w:val="subscript"/>"#),
            "{from} to docx"
        );
        assert!(xml.contains("NOTE THREE"), "{from} to docx");
        let numbering = String::from_utf8(zip_bytes(&docx, "word/numbering.xml")).unwrap();
        assert!(
            numbering.contains(r#"<w:start w:val="5"/>"#),
            "{from}: {numbering}"
        );
        // Back through our own reader the list still starts at five.
        let txt = txt_of(&docx, "docx");
        assert!(txt.contains("5. Item five\n6. Item six"), "{from}: {txt}");
    }
}

#[test]
fn doc_9_docx_gets_real_footnotes_with_a_reference_for_each() {
    let docx = docx_of(&fixture("features.odt"), "odt");
    let notes = String::from_utf8(zip_bytes(&docx, "word/footnotes.xml")).unwrap();
    for body in ["NOTE ONE", "NOTE TWO", "NOTE THREE"] {
        assert!(notes.contains(body), "{notes}");
    }
    let document = String::from_utf8(zip_bytes(&docx, "word/document.xml")).unwrap();
    assert_eq!(
        occurrences(&document, "<w:footnoteReference"),
        3,
        "{document}"
    );
    for id in ["1", "2", "3"] {
        assert!(document.contains(&format!(r#"<w:footnoteReference w:id="{id}"/>"#)));
        assert!(notes.contains(&format!(r#"<w:footnote w:id="{id}">"#)));
    }
    // Word wants its separators, and a settings part that names them.
    assert!(notes.contains(r#"w:type="separator""#));
    assert!(zip_names(&docx).contains(&"word/settings.xml".to_string()));
}

#[test]
fn doc_9_html_notes_link_both_ways() {
    let html = html_of(&fixture("features.odt"), "odt");
    for n in 1..=3 {
        assert!(
            html.contains(&format!("id=\"fnref-{n}\" href=\"#fn-{n}\"")),
            "{html}"
        );
        assert!(html.contains(&format!("<li id=\"fn-{n}\"")), "{html}");
        assert!(html.contains(&format!("href=\"#fnref-{n}\"")), "{html}");
    }
}

#[test]
fn doc_9_a_note_referred_to_twice_is_written_twice_in_docx_and_linked_twice_in_html() {
    let md = "Text[^a] and again[^a].\n\n[^a]: Once.\n";
    let docx = docx_of(md.as_bytes(), "md");
    let notes = String::from_utf8(zip_bytes(&docx, "word/footnotes.xml")).unwrap();
    assert_eq!(occurrences(&notes, "Once."), 2, "{notes}");
    let html = html_of(md.as_bytes(), "md");
    assert!(html.contains("id=\"fnref-1-2\""), "{html}");
    assert!(html.contains("href=\"#fnref-1-2\""), "{html}");
}

#[test]
fn doc_11_underline_and_highlight_are_kept() {
    let html = "<p>A <u>under</u> and <mark>marked</mark> and <s>gone</s>.</p>";
    let docx = docx_of(html.as_bytes(), "html");
    let xml = String::from_utf8(zip_bytes(&docx, "word/document.xml")).unwrap();
    assert!(xml.contains(r#"<w:highlight w:val="yellow"/>"#), "{xml}");
    assert!(xml.contains(r#"<w:u w:val="single"/>"#), "{xml}");
    let back = html_of(&docx, "docx");
    assert!(
        back.contains("<u>under</u>") && back.contains("<mark>marked</mark>"),
        "{back}"
    );
    let md = md_of(html.as_bytes(), "html");
    assert!(
        md.contains("<u>under</u>")
            && md.contains("<mark>marked</mark>")
            && md.contains("~~gone~~"),
        "{md}"
    );
}

// ── Tables (DOC10, DOC12, DOC20) ────────────────────────

/// What each row of the grid a DOCX table makes holds, as python-docx reads
/// it: the text of the cell, or `<same>` where one cell reaches across.
fn docx_grid(docx: &[u8]) -> Vec<Vec<String>> {
    let xml = String::from_utf8(zip_bytes(docx, "word/document.xml")).unwrap();
    let table = xml
        .split("<w:tbl>")
        .nth(1)
        .unwrap()
        .split("</w:tbl>")
        .next()
        .unwrap();
    let columns = occurrences(table, "<w:gridCol ");
    let mut grid: Vec<Vec<String>> = Vec::new();
    for row in table.split("<w:tr>").skip(1) {
        let mut cells: Vec<String> = Vec::new();
        for cell in row.split("<w:tc>").skip(1) {
            let span = cell
                .split("<w:gridSpan w:val=\"")
                .nth(1)
                .map_or(1, |s| s.split('"').next().unwrap().parse().unwrap());
            let above = cell.contains("<w:vMerge/>");
            let text: String = cell
                .split("<w:t")
                .skip(1)
                .filter(|t| t.starts_with(['>', ' ']))
                .map(|t| t.split_once('>').unwrap().1.split("</w:t>").next().unwrap())
                .collect();
            let at = cells.len();
            for i in 0..span {
                cells.push(if above {
                    grid.last().map_or(String::new(), |up| up[at + i].clone())
                } else if i == 0 {
                    text.clone()
                } else {
                    "<same>".into()
                });
            }
        }
        assert_eq!(
            cells.len(),
            columns,
            "a row of {cells:?} in {columns} columns"
        );
        grid.push(cells);
    }
    grid
}

#[test]
fn doc_12_the_grid_of_merged_cells_is_the_source_grid() {
    let source = fixture("merged.docx");
    let expected = [
        ["Wide heading", "<same>", "Total"],
        ["Tall", "b2", "c2"],
        ["Tall", "b3", "c3"],
        ["Left", "Join", "<same>"],
    ];
    assert_eq!(docx_grid(&source), expected);
    // After a trip through the model the grid is the same.
    assert_eq!(docx_grid(&docx_of(&source, "docx")), expected);
    let html = html_of(&source, "docx");
    assert!(
        html.contains("<td colspan=\"2\">Wide heading</td>"),
        "{html}"
    );
    assert!(html.contains("<td rowspan=\"2\">Tall</td>"), "{html}");
    assert!(
        html.contains("<td>Left</td><td colspan=\"2\">Join</td>"),
        "{html}"
    );
    assert_eq!(docx_grid(&docx_of(html.as_bytes(), "html")), expected);
    let xml = String::from_utf8(zip_bytes(&docx_of(&source, "docx"), "word/document.xml")).unwrap();
    assert_eq!(occurrences(&xml, "<w:vMerge w:val=\"restart\"/>"), 1);
    assert_eq!(occurrences(&xml, "<w:vMerge/>"), 1);
    assert_eq!(occurrences(&xml, "<w:gridSpan w:val=\"2\"/>"), 2);
}

#[test]
fn doc_12_odt_and_rtf_merges_make_the_same_grid() {
    let expected = [
        ["Wide heading", "<same>", "Total"],
        ["Tall", "b2", "c2"],
        ["Tall", "b3", "c3"],
    ];
    for (name, from) in [("lo.odt", "odt"), ("lo.rtf", "rtf"), ("lo.docx", "docx")] {
        assert_eq!(
            docx_grid(&docx_of(&fixture(name), from)),
            expected,
            "{name}"
        );
    }
}

#[test]
fn doc_10_a_table_without_header_cells_has_no_header_in_docx_and_html() {
    let html = "<table><tr><td>Name</td><td>Qty</td></tr><tr><td>Bolt</td><td>4</td></tr></table>";
    let docx = docx_of(html.as_bytes(), "html");
    let xml = String::from_utf8(zip_bytes(&docx, "word/document.xml")).unwrap();
    assert!(!xml.contains("<w:tblHeader/>"), "{xml}");
    assert_eq!(docx_grid(&docx), [["Name", "Qty"], ["Bolt", "4"]]);
    let back = html_of(html.as_bytes(), "html");
    assert!(
        !back.contains("<th>") && back.contains("<td>Name</td>"),
        "{back}"
    );
}

#[test]
fn doc_20_docx_tables_have_bold_repeating_headers_and_widths_that_follow_the_words() {
    let md = "| Short | A much longer heading with words |\n| --- | --- |\n| a | text under the long one |\n";
    let docx = docx_of(md.as_bytes(), "md");
    let xml = String::from_utf8(zip_bytes(&docx, "word/document.xml")).unwrap();
    assert!(xml.contains("<w:trPr><w:tblHeader/></w:trPr>"), "{xml}");
    let header = xml.split("<w:tr>").nth(1).unwrap();
    assert_eq!(occurrences(header, "<w:b/>"), 2, "{header}");
    let widths: Vec<i64> = xml
        .split("<w:gridCol w:w=\"")
        .skip(1)
        .map(|w| w.split('"').next().unwrap().parse().unwrap())
        .collect();
    assert_eq!(widths.len(), 2, "{xml}");
    assert!(widths[0] < widths[1] / 2, "{widths:?}");
    assert!((widths[0] + widths[1] - 9026).abs() < 30, "{widths:?}");
    // No column is narrower than its longest word needs.
    let longest = "heading".len() as i64 * 112;
    assert!(widths[1] > longest);
    assert!(xml.contains("<w:tblLayout w:type=\"fixed\"/>"));
}

#[test]
fn doc_20_a_tables_own_widths_are_kept() {
    let docx = docx_of(&fixture("merged.docx"), "docx");
    let xml = String::from_utf8(zip_bytes(&docx, "word/document.xml")).unwrap();
    // python-docx's table is three columns of two inches.
    assert_eq!(occurrences(&xml, "<w:gridCol w:w=\"2880\"/>"), 3, "{xml}");
}

// ── Text, encodings, direction (DOC8, DOC16, DOC17) ─────

#[test]
fn doc_8_html_in_its_declared_encoding_and_text_in_windows_encodings_are_read() {
    let latin1 = b"<html><head><meta charset=\"iso-8859-1\"></head><body><p>Caf\xe9 \xa35 na\xefve</p></body></html>";
    assert_eq!(txt_of(latin1, "html").trim(), "Café £5 naïve");
    let cyrillic = b"<meta http-equiv=\"Content-Type\" content=\"text/html; charset=windows-1251\"><p>\xcf\xf0\xe8\xe2\xe5\xf2</p>";
    assert_eq!(txt_of(cyrillic, "html").trim(), "Привет");
    let utf16: Vec<u8> = "\u{feff}Zoë reads\r\n"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    assert_eq!(txt_of(&utf16, "txt").trim(), "Zoë reads");
    let out = convert(b"Caf\xe9 \x93quoted\x94 \xa35\n", "txt", "txt");
    assert_eq!(text_of(&out).trim(), "Café “quoted” £5");
    assert!(
        out.notes.iter().any(|n| n.contains("Windows")),
        "{:?}",
        out.notes
    );
}

#[test]
fn doc_16_text_that_lines_up_in_columns_stays_monospaced_in_every_output() {
    let text = "def f(x):\n    if x:\n        return   x\n\nName      Qty   Price\napple       3    1.20\npear        5    2.50\n";
    let html = html_of(text.as_bytes(), "txt");
    assert!(
        html.contains("<pre><code>def f(x):\n    if x:\n        return   x</code></pre>"),
        "{html}"
    );
    assert!(
        html.contains("<pre><code>Name      Qty   Price\napple       3    1.20"),
        "{html}"
    );
    let md = md_of(text.as_bytes(), "txt");
    assert!(
        md.contains(
            "```\nName      Qty   Price\napple       3    1.20\npear        5    2.50\n```"
        ),
        "{md}"
    );
    let docx = docx_of(text.as_bytes(), "txt");
    let xml = String::from_utf8(zip_bytes(&docx, "word/document.xml")).unwrap();
    assert_eq!(
        occurrences(&xml, "<w:pStyle w:val=\"SourceCode\"/>"),
        6,
        "{xml}"
    );
    // Prose with the double space after a full stop is still prose.
    let prose = html_of(b"One sentence.  Another one.\n", "txt");
    assert!(!prose.contains("<pre>"), "{prose}");
}

#[test]
fn doc_17_right_to_left_paragraphs_are_marked_in_docx_html_and_back() {
    let source = fixture("rtl.docx");
    let html = html_of(&source, "docx");
    assert!(html.contains("<p dir=\"rtl\">שלום עולם</p>"), "{html}");
    assert!(
        html.contains("<p dir=\"rtl\" style=\"text-align:end;\">مرحبا بالعالم</p>"),
        "{html}"
    );
    assert!(html.contains("<p>Left to right again</p>"), "{html}");
    let docx = docx_of(&source, "docx");
    let xml = String::from_utf8(zip_bytes(&docx, "word/document.xml")).unwrap();
    assert_eq!(occurrences(&xml, "<w:bidi/>"), 2, "{xml}");
    assert_eq!(occurrences(&xml, "<w:rtl/>"), 2, "{xml}");
    // From a page that says so, and from letters that say it themselves.
    let from_html = docx_of(
        b"<p dir=\"rtl\">Plain letters</p><p>\xd7\xa9\xd7\x9c\xd7\x95\xd7\x9d</p>",
        "html",
    );
    let xml = String::from_utf8(zip_bytes(&from_html, "word/document.xml")).unwrap();
    assert_eq!(occurrences(&xml, "<w:bidi/>"), 2, "{xml}");
    let md = docx_of("שלום עולם\n\nHello\n".as_bytes(), "md");
    let xml = String::from_utf8(zip_bytes(&md, "word/document.xml")).unwrap();
    assert_eq!(occurrences(&xml, "<w:bidi/>"), 1, "{xml}");
    // Bold Hebrew needs its complex-script bold to show in Word.
    let bold = docx_of("**שלום**\n".as_bytes(), "md");
    let xml = String::from_utf8(zip_bytes(&bold, "word/document.xml")).unwrap();
    assert!(xml.contains("<w:b/><w:bCs/>"), "{xml}");
}

#[test]
fn doc_17_odt_and_rtf_direction_is_read() {
    let html = html_of(&fixture("lo.odt"), "odt");
    assert!(
        html.contains("<p dir=\"rtl\" style=\"text-align:end;\">العربية"),
        "{html}"
    );
    let rtf = br"{\rtf1\ansi\pard\rtlpar\qr \u1513?\u1500?\u1493?\u1501? shalom\par\pard\ltrpar plain\par}";
    let html = html_of(rtf, "rtf");
    assert!(
        html.contains("<p dir=\"rtl\" style=\"text-align:end;\">שלום shalom</p>"),
        "{html}"
    );
}

// ── Markdown that means what it says (DOC18, DOC19) ─────

#[test]
fn doc_18_text_that_looks_like_markdown_stays_text() {
    let text = "Use &copy; and &lt;tag&gt; literally.\n\n---\n\n1) first\n\nIntro line\n# comment\n- dash\n\nA * star, an _under_ and a `tick` and [brackets] and <angle> and ~tilde~ and ^caret^ and $5 and $6 and ==eq==.\n";
    let md = md_of(text.as_bytes(), "txt");
    let html = html_of(md.as_bytes(), "md");
    assert!(
        !html.contains("<h1")
            && !html.contains("<hr")
            && !html.contains("<ul")
            && !html.contains("<ol"),
        "{html}"
    );
    assert!(
        html.contains("Use &amp;copy; and &amp;lt;tag&amp;gt; literally."),
        "{html}"
    );
    // The words that went in are the words that come out.
    let back = txt_of(md.as_bytes(), "md");
    assert_eq!(back.trim(), text.trim(), "{md}");
}

#[test]
fn doc_18_a_link_with_brackets_in_its_address_comes_through_docx() {
    let html = "<p><a href=\"https://e.com/a_(b)c)d\">wiki</a> and <a href=\"https://e.com/a b\">spaced</a></p>";
    let docx = docx_of(html.as_bytes(), "html");
    let md = md_of(&docx, "docx");
    assert!(md.contains("[wiki](<https://e.com/a_(b)c)d>)"), "{md}");
    let html = html_of(md.as_bytes(), "md");
    assert!(html.contains("href=\"https://e.com/a_(b)c)d\""), "{html}");
    assert!(html.contains("href=\"https://e.com/a b\""), "{html}");
}

#[test]
fn doc_19_front_matter_is_the_title_and_not_the_text() {
    let md = "---\ntitle: My post\ntags: [a, b]\n---\n\n# Body\n\nH~2~O, x^2^, ==hi== and $x^2$.\n";
    let html = html_of(md.as_bytes(), "md");
    assert!(html.contains("<title>My post</title>"), "{html}");
    assert!(!html.contains("tags"), "{html}");
    assert!(html.contains("<h1>Body</h1>"), "{html}");
    assert!(
        html.contains(
            "H<sub>2</sub>O, x<sup>2</sup>, <mark>hi</mark> and <span class=\"math\">x^2</span>."
        ),
        "{html}"
    );
    let docx = docx_of(md.as_bytes(), "md");
    let core = String::from_utf8(zip_bytes(&docx, "docProps/core.xml")).unwrap();
    assert!(core.contains("<dc:title>My post</dc:title>"), "{core}");
    let txt = txt_of(md.as_bytes(), "md");
    assert!(!txt.contains("My post") && !txt.contains("tags"), "{txt}");
    assert!(txt.contains("H₂O, x², hi and x^2."), "{txt}");
    // Quoted titles, and a document with no front matter at all.
    let quoted = html_of(b"---\ntitle: \"Say \\\"hi\\\": now\"\n---\nText\n", "md");
    assert!(
        quoted.contains("<title>Say \"hi\": now</title>"),
        "{quoted}"
    );
    assert!(html_of(b"---\n\nText\n", "md").contains("<hr>"));
}

#[test]
fn doc_19_html_title_never_becomes_text_and_front_matter_is_not_written() {
    let out = convert(b"<title>Tab name</title><p>Body</p>", "html", "md");
    assert_eq!(text_of(&out).trim(), "Body");
    assert!(
        out.notes.iter().any(|n| n.contains("title")),
        "{:?}",
        out.notes
    );
}

// ── DOCX nesting (DOC21) ────────────────────────────────

#[test]
fn doc_21_nested_quotes_code_and_lists_keep_their_level_in_docx() {
    let md = "> Outer\n>\n> > Inner\n\n- one\n  - two\n    1. three\n    2. four\n\n  ```\n  code under one\n  ```\n";
    let docx = docx_of(md.as_bytes(), "md");
    let xml = String::from_utf8(zip_bytes(&docx, "word/document.xml")).unwrap();
    let outer = xml.split("Outer").next().unwrap();
    assert!(
        outer
            .rsplit("<w:p>")
            .next()
            .unwrap()
            .contains(r#"<w:ind w:left="720"/>"#),
        "{xml}"
    );
    let inner = xml.split("Inner").next().unwrap();
    assert!(
        inner
            .rsplit("<w:p>")
            .next()
            .unwrap()
            .contains(r#"<w:ind w:left="1440"/>"#),
        "{xml}"
    );
    // Code under an item sits under it, one shaded paragraph to a line.
    let code = xml.split("code under one").next().unwrap();
    assert!(code.rsplit("<w:p>").next().unwrap().contains(r#"<w:pStyle w:val="SourceCode"/><w:spacing w:before="0" w:after="160"/><w:ind w:left="720"/>"#), "{xml}");
    // The numbered list at the third level counts 1, 2 in decimal.
    let numbering = String::from_utf8(zip_bytes(&docx, "word/numbering.xml")).unwrap();
    assert!(
        numbering.contains(r#"<w:lvl w:ilvl="2"><w:start w:val="1"/><w:numFmt w:val="decimal"/>"#),
        "{numbering}"
    );
    assert_eq!(occurrences(&xml, r#"<w:ilvl w:val="2"/>"#), 2, "{xml}");
    let back = txt_of(&docx, "docx");
    assert!(back.contains("1. three\n"), "{back}");
}

#[test]
fn doc_21_lists_of_every_kind_have_real_numbering_at_every_level() {
    let html = "<ul><li>a<ol type=\"a\"><li>b<ol type=\"i\"><li>c</li></ol></li></ol></li></ul><ol start=\"9\" type=\"A\"><li>d</li></ol>";
    let docx = docx_of(html.as_bytes(), "html");
    let numbering = String::from_utf8(zip_bytes(&docx, "word/numbering.xml")).unwrap();
    for (level, format) in [
        (0, "bullet"),
        (1, "lowerLetter"),
        (2, "lowerRoman"),
        (0, "upperLetter"),
    ] {
        assert!(
            numbering.contains(&format!("<w:lvl w:ilvl=\"{level}\"><w:start w:val=\""))
                && numbering.contains(&format!("<w:numFmt w:val=\"{format}\"/>")),
            "{format}: {numbering}"
        );
    }
    assert!(numbering.contains(r#"<w:start w:val="9"/>"#), "{numbering}");
    let back = html_of(&docx, "docx");
    assert!(
        back.contains("<ol type=\"A\" start=\"9\">")
            || back.contains("<ol start=\"9\" type=\"A\">"),
        "{back}"
    );
    assert!(
        back.contains("type=\"a\"") && back.contains("type=\"i\""),
        "{back}"
    );
}

// ── What the readers keep of looks ──────────────────────

#[test]
fn fonts_sizes_colours_and_alignment_go_where_the_target_can_hold_them() {
    let docx = docx_of(&fixture("lo.docx"), "docx");
    let xml = String::from_utf8(zip_bytes(&docx, "word/document.xml")).unwrap();
    assert!(xml.contains(r#"<w:color w:val="FF0000"/>"#), "{xml}");
    assert!(xml.contains(r#"<w:jc w:val="center"/>"#), "{xml}");
    let html = html_of(&fixture("lo.docx"), "docx");
    assert!(
        html.contains("<span style=\"color:#ff0000;\">red</span>"),
        "{html}"
    );
    assert!(
        html.contains("<p style=\"text-align:center;\">Centred line</p>"),
        "{html}"
    );
    let out = convert(&fixture("lo.docx"), "docx", "md");
    assert!(
        out.notes.iter().any(|n| n.contains("text colours")),
        "{:?}",
        out.notes
    );
    // And a font, a size and a colour typed into HTML reach DOCX.
    let styled = "<p style=\"font-family: 'Arial Narrow', sans-serif; font-size: 14pt; color: #0000ff\">Blue words</p>";
    let xml = String::from_utf8(zip_bytes(
        &docx_of(styled.as_bytes(), "html"),
        "word/document.xml",
    ))
    .unwrap();
    assert!(
        xml.contains(r#"w:ascii="Arial Narrow""#)
            && xml.contains(r#"<w:sz w:val="28"/>"#)
            && xml.contains(r#"<w:color w:val="0000FF"/>"#),
        "{xml}"
    );
}

#[test]
fn the_page_size_title_and_language_travel_with_the_document() {
    // python-docx's template is US Letter.
    let docx = docx_of(&fixture("merged.docx"), "docx");
    let xml = String::from_utf8(zip_bytes(&docx, "word/document.xml")).unwrap();
    assert!(
        xml.contains(r#"<w:pgSz w:w="12240" w:h="15840"/>"#),
        "{xml}"
    );
    let html =
        "<html lang=\"de\"><head><title>Grüße</title></head><body><p>Hallo</p></body></html>";
    let docx = docx_of(html.as_bytes(), "html");
    let styles = String::from_utf8(zip_bytes(&docx, "word/styles.xml")).unwrap();
    assert!(styles.contains(r#"<w:lang w:val="de""#), "{styles}");
    let core = String::from_utf8(zip_bytes(&docx, "docProps/core.xml")).unwrap();
    assert!(
        core.contains("<dc:title>Grüße</dc:title>")
            && core.contains("<dc:language>de</dc:language>"),
        "{core}"
    );
    let back = html_of(&docx, "docx");
    assert!(
        back.contains("<html lang=\"de\">") && back.contains("<title>Grüße</title>"),
        "{back}"
    );
}

#[test]
fn header_rows_and_column_widths_come_from_every_reader() {
    let html = html_of(&fixture("lo.docx"), "docx");
    assert!(
        html.contains("<colgroup><col style=\"width:160.6pt\">"),
        "{html}"
    );
    let md = "| a | b |\n| --- | --- |\n| 1 | 2 |\n";
    let html = html_of(&docx_of(md.as_bytes(), "md"), "docx");
    assert!(
        html.contains("<thead>\n<tr><th>a</th><th>b</th></tr>\n</thead>"),
        "{html}"
    );
    // ODT says widths in centimetres.
    let odt = with_part_changed(
        &fixture("lo.odt"),
        "content.xml",
        "style:rel-column-width=\"21845*\"",
        "style:column-width=\"5cm\"",
    );
    let html = html_of(&odt, "odt");
    assert!(
        html.contains("<colgroup><col style=\"width:141.7pt\">"),
        "{html}"
    );
    // RTF marks a header row, and says where each column ends.
    let rtf = br"{\rtf1\ansi\trowd\trhdr\cellx2000\cellx6000\intbl A\cell B\cell\row\trowd\cellx2000\cellx6000\intbl 1\cell 2\cell\row\pard x\par}";
    let html = html_of(rtf, "rtf");
    assert!(
        html.contains("<thead>") && html.contains("<th>A</th>") && html.contains("<td>2</td>"),
        "{html}"
    );
    assert!(
        html.contains("<col style=\"width:100.0pt\"><col style=\"width:200.0pt\">"),
        "{html}"
    );
}

// ── Nothing runs, in anything we write (SEC13) ──────────

#[test]
fn sec_13_links_that_run_are_dropped_from_docx_and_odt() {
    let docx = with_part_changed(
        &fixture("lo.docx"),
        "word/_rels/document.xml.rels",
        "https://example.com/a?b=1&amp;c=2",
        "javascript:alert(document.domain)",
    );
    let odt = with_part_changed(
        &fixture("lo.odt"),
        "content.xml",
        "https://example.com/a?b=1&amp;c=2",
        "javascript:alert(document.domain)",
    );
    for (name, data, from) in [("docx", docx, "docx"), ("odt", odt, "odt")] {
        for to in ["html", "md", "docx", "txt"] {
            let out = convert(&data, from, to);
            let text = if to == "docx" {
                all_xml(&out.files[0].data)
            } else {
                text_of(&out)
            };
            assert!(!text.contains("javascript:"), "{name} to {to}: {text}");
            assert!(text.contains("web link"), "{name} to {to}");
            assert!(
                out.notes.iter().any(|n| n.contains("run")),
                "{name} to {to}: {:?}",
                out.notes
            );
        }
    }
}

#[test]
fn sec_13_svg_pictures_that_run_scripts_are_not_carried_into_any_output() {
    let hostile = r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10" onload="alert(1)"><script>alert(2)</script><rect width="10" height="10"/></svg>"#;
    let calm = r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10"/></svg>"#;
    let page = |svg: &str| {
        format!(
            "<p><img alt=\"Shape\" src=\"data:image/svg+xml;base64,{}\"></p>",
            b64(svg.as_bytes())
        )
    };
    for to in ["html", "md"] {
        let out = convert(page(hostile).as_bytes(), "html", to);
        let text = text_of(&out);
        let lower = text.to_lowercase();
        for bad in ["<script", "onload", "alert"] {
            assert!(!lower.contains(bad), "{to}: {bad} in {text}");
        }
        assert!(!text.contains("data:image/svg"), "{to}: {text}");
        assert!(
            out.notes.iter().any(|n| n.contains("run")),
            "{to}: {:?}",
            out.notes
        );
        let calm_out = text_of(&convert(page(calm).as_bytes(), "html", to));
        assert!(
            calm_out.contains("data:image/svg+xml;base64,"),
            "{to}: {calm_out}"
        );
    }
}

// ── Deep and large (DOC23, SEC14) ───────────────────────

#[test]
fn sec_14_html_nested_a_hundred_thousand_deep_finishes_in_every_shape() {
    let n = 100_000;
    let shapes = [
        format!("{}x{}", "<div>".repeat(n), "</div>".repeat(n)),
        format!(
            "{}x{}",
            "<blockquote><ul><li>".repeat(n),
            "</li></ul></blockquote>".repeat(n)
        ),
        format!("{}x{}", "<b>".repeat(n), "</b>".repeat(n)),
        format!("{}x", "<span><p>".repeat(n)),
        format!(
            "{}x{}",
            "<table><tr><td>".repeat(20_000),
            "</td></tr></table>".repeat(20_000)
        ),
    ];
    for html in shapes {
        for to in ["txt", "docx"] {
            let out = convert_file(html.as_bytes(), "html", to);
            match out {
                Ok(out) if to == "txt" => assert!(text_of(&out).contains('x')),
                Ok(_) => {}
                Err(reason) => assert!(!reason.is_empty()),
            }
        }
    }
}

#[test]
fn sec_14_a_fifty_megabyte_text_file_finishes() {
    let line = "The quick brown fox jumps over the lazy dog. ".repeat(20);
    let text = format!("{line}\n\n").repeat(50 * 1024 * 1024 / (line.len() + 2));
    assert!(text.len() > 50_000_000);
    match convert_file(text.as_bytes(), "txt", "html") {
        Ok(out) => assert!(out.files[0].data.len() > 50_000_000),
        Err(reason) => assert!(!reason.is_empty()),
    }
}

// ── Twenty documents through every pair ─────────────────

/// Whether the tokens of a document are all in some text, each once, in
/// the order they were written.
fn tokens_in_order(text: &str, tokens: &[String]) -> Result<(), String> {
    let mut found: Vec<(usize, &String)> = Vec::new();
    for token in tokens {
        let hits: Vec<usize> = text
            .match_indices(token.as_str())
            .map(|(at, _)| at)
            .collect();
        if hits.len() != 1 {
            return Err(format!("{token} appears {} times", hits.len()));
        }
        found.push((hits[0], token));
    }
    if found.windows(2).any(|w| w[0].0 > w[1].0) {
        return Err(format!("out of order: {found:?}"));
    }
    Ok(())
}

#[test]
fn twenty_documents_come_through_every_pair_with_all_their_words_once_and_in_order() {
    let tokens: serde_json::Value = serde_json::from_slice(&fixture("corpus/tokens.json")).unwrap();
    let mut pairs = 0;
    for (name, list) in tokens.as_object().unwrap() {
        let list: Vec<String> = list
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t.as_str().unwrap().to_string())
            .collect();
        for from in ["docx", "odt", "rtf", "html", "md"] {
            let source = fixture(&format!("corpus/{name}.{from}"));
            for to in ["docx", "html", "md", "txt"] {
                let out = convert(&source, from, to);
                let text = if to == "txt" {
                    text_of(&out)
                } else if to == "docx" {
                    txt_of(&out.files[0].data, "docx")
                } else {
                    txt_of(&out.files[0].data, to)
                };
                tokens_in_order(&text, &list)
                    .unwrap_or_else(|why| panic!("{name}.{from} to {to}: {why}\n{text}"));
                pairs += 1;
            }
        }
    }
    assert_eq!(pairs, 80);
}

#[test]
fn rtf_from_word_wordpad_textedit_and_libreoffice_keeps_its_paragraphs_and_no_picture_data() {
    // The paragraph counts are those of LibreOffice's own text export.
    for (name, paragraphs) in [("simple.rtf", 3), ("wordpad.rtf", 2), ("mac.rtf", 2)] {
        let txt = txt_of(&fixture(name), "rtf");
        assert_eq!(
            txt.trim().split("\n\n").count(),
            paragraphs,
            "{name}: {txt}"
        );
    }
    let txt = txt_of(&fixture("lo.rtf"), "rtf");
    assert!(!txt.contains("89504e47") && !txt.contains("iVBOR"), "{txt}");
    assert!(txt.contains("😀"), "{txt}");
}

// ── Books ───────────────────────────────────────────────

#[test]
fn epub_chapters_come_in_reading_order_with_their_pictures_and_title() {
    let book = fixture("book.epub");
    let txt = txt_of(&book, "epub");
    let tokens: Vec<String> = ["Zq41", "Zq42", "Zq43", "Zq44", "Zq45", "Zq46"]
        .map(String::from)
        .to_vec();
    tokens_in_order(&txt, &tokens).unwrap_or_else(|why| panic!("{why}\n{txt}"));
    // The page that is not in the reading order, and the contents page that
    // is not in the spine, are not part of the text.
    assert!(!txt.contains("Zq99") && !txt.contains("Zq98"), "{txt}");
    let html = html_of(&book, "epub");
    assert!(
        html.contains("<title>The Short Book</title>") && html.contains("<html lang=\"en-GB\">"),
        "{html}"
    );
    // The cover's picture inside a drawing, and the one in the text, even
    // with a space in their file's name.
    let pictures = data_pictures(&html);
    assert_eq!(pictures.len(), 2, "{html}");
    for (_, bytes) in &pictures {
        assert_eq!(pixels(bytes), pixels(&fixture("pic.png")));
    }
    assert!(html.contains("alt=\"Checker\""), "{html}");
    let docx = docx_of(&book, "epub");
    assert_eq!(media(&docx).len(), 2);
    assert!(convert_file(&book, "epub", "pdf").is_ok());
}

#[test]
fn epub_with_copy_protection_is_refused_and_one_with_scrambled_fonts_is_not() {
    let book = fixture("book.epub");
    let with_encryption = |algorithm: &str| {
        use std::io::Write;
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(book.clone())).unwrap();
        let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for i in 0..zip.len() {
            let mut file = zip.by_index(i).unwrap();
            let name = file.name().unwrap().to_string();
            let mut bytes = Vec::new();
            std::io::Read::read_to_end(&mut file, &mut bytes).unwrap();
            out.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            out.write_all(&bytes).unwrap();
        }
        out.start_file(
            "META-INF/encryption.xml",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        let xml = format!(
            "<encryption xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\" xmlns:enc=\"http://www.w3.org/2001/04/xmlenc#\"><enc:EncryptedData><enc:EncryptionMethod Algorithm=\"{algorithm}\"/><enc:CipherData><enc:CipherReference URI=\"OEBPS/text/ch2.xhtml\"/></enc:CipherData></enc:EncryptedData></encryption>"
        );
        out.write_all(xml.as_bytes()).unwrap();
        out.finish().unwrap().into_inner()
    };
    let locked = with_encryption("http://www.w3.org/2001/04/xmlenc#aes128-cbc");
    let reason = convert_file(&locked, "epub", "txt").unwrap_err();
    assert!(reason.contains("copy protection"), "{reason}");
    assert!(
        convert_file(
            &with_encryption("http://www.idpf.org/2008/embedding"),
            "epub",
            "txt"
        )
        .is_ok()
    );
}

// ── Damaged files ───────────────────────────────────────

#[test]
fn damaged_documents_of_every_kind_are_refused_or_read_and_never_panic() {
    let sources = [
        ("docx", "word.docx"),
        ("docx", "pictures.docx"),
        ("odt", "lo.odt"),
        ("epub", "book.epub"),
        ("rtf", "lo.rtf"),
        ("html", "features.html"),
        ("md", "corpus/report.md"),
    ];
    for (from, name) in sources {
        let data = fixture(name);
        let step = (data.len() / 60).max(1);
        for end in (0..data.len()).step_by(step) {
            let _ = convert_file(&data[..end], from, "html");
        }
        let mut state = 0x9e37_79b9u32;
        for round in 0..40 {
            let mut broken = data.clone();
            for _ in 0..1 + round % 4 {
                state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                let at = state as usize % broken.len();
                broken[at] ^= 1 << (state >> 29);
            }
            for to in ["docx", "md"] {
                let _ = convert_file(&broken, from, to);
            }
        }
    }
}

#[test]
fn doc_4_an_rtf_picture_on_its_own_is_a_paragraph_and_not_a_heading() {
    let txt = txt_of(&fixture("lo.rtf"), "rtf");
    assert!(txt.contains("Image below:\n\n[picture]\n\nLists"), "{txt}");
}

#[test]
fn rtf_page_size_title_and_language_are_read() {
    let rtf = br"{\rtf1\ansi\deflang2057\paperw12240\paperh15840\margl1000\margr1000{\info{\title  My  Letter }{\author Nobody}}Hello\par}";
    let out = convert(rtf, "rtf", "docx");
    let xml = String::from_utf8(zip_bytes(&out.files[0].data, "word/document.xml")).unwrap();
    assert!(
        xml.contains(r#"<w:pgSz w:w="12240" w:h="15840"/>"#),
        "{xml}"
    );
    assert!(
        xml.contains(r#"w:left="1000""#) && xml.contains(r#"w:top="1440""#),
        "{xml}"
    );
    let core = String::from_utf8(zip_bytes(&out.files[0].data, "docProps/core.xml")).unwrap();
    assert!(
        core.contains("<dc:title>My Letter</dc:title>")
            && core.contains("<dc:language>en-GB</dc:language>"),
        "{core}"
    );
    assert!(!all_xml(&out.files[0].data).contains("Nobody"));
}

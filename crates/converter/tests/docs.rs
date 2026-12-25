//! Documents going in and out of the shared document model: what survives,
//! what is said about what does not, and what damaged files must not do.
//! The fixtures were made by other tools (see `fixtures/generate.py`).

use std::path::Path;

use converter::Output;

fn fixture(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/docs")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn convert_file(data: &[u8], from: &str, to: &str) -> Result<Output, String> {
    converter::convert_file(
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
fn rtf_says_what_it_leaves_out() {
    let out = convert(&fixture("hand.rtf"), "rtf", "md");
    assert!(
        out.notes
            .contains(&"1 picture in this document was left out.".to_string()),
        "{:?}",
        out.notes
    );
}

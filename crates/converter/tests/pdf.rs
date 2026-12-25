//! PDFs made from documents: every script drawn with the right glyphs,
//! nothing lost or off the page, and what a reader needs to find its way.

use std::collections::{BTreeMap, HashMap};

use check::Output;
use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Document, Object, ObjectId};

fn convert(data: &[u8], from: &str) -> Output {
    let config = serde_json::json!({ "from": from, "to": "pdf" }).to_string();
    check::convert_file(data, &config).unwrap_or_else(|e| panic!("{from}: {e}"))
}

fn of_md(md: &str) -> (Vec<u8>, Vec<String>) {
    let mut out = convert(md.as_bytes(), "md");
    (out.files.remove(0).data, out.notes)
}

fn pdf(md: &str) -> Pages {
    Pages::read(&of_md(md).0)
}

// ── Reading what was drawn ──────────────────────────────

/// One glyph on a page, with y going down from the top.
#[derive(Clone, Debug)]
struct Glyph {
    page: usize,
    x: f32,
    right: f32,
    y: f32,
    size: f32,
    text: String,
    id: u16,
}

struct Font {
    name: String,
    letters: HashMap<u16, String>,
    widths: HashMap<u16, f32>,
    usual: f32,
}

struct Pages {
    doc: Document,
    sizes: Vec<[f32; 2]>,
    glyphs: Vec<Glyph>,
    fonts: Vec<String>,
}

fn number(o: &Object) -> f32 {
    o.as_float().expect("a number")
}

fn words(bytes: &[u8]) -> Vec<u16> {
    let (pairs, _) = bytes.as_chunks();
    pairs.iter().map(|p| u16::from_be_bytes(*p)).collect()
}

impl Font {
    fn read(doc: &Document, font: &Dictionary) -> Self {
        let kid =
            |o: &Object| -> Dictionary { doc.dereference(o).unwrap().1.as_dict().unwrap().clone() };
        let below = font.get(b"DescendantFonts").unwrap();
        let below = kid(&doc.dereference(below).unwrap().1.as_array().unwrap()[0]);
        let descriptor = kid(below.get(b"FontDescriptor").unwrap());
        assert!(
            descriptor.has(b"FontFile2") || descriptor.has(b"FontFile3"),
            "a font isn't embedded"
        );
        let map = font.get(b"ToUnicode").and_then(Object::as_reference);
        let map = doc.get_object(map.unwrap()).unwrap().as_stream().unwrap();
        let map = map.get_plain_content().unwrap();
        let mut widths = HashMap::new();
        let list = below.get(b"W").and_then(Object::as_array).unwrap();
        let mut at = 0;
        while at < list.len() {
            let first = number(&list[at]) as u16;
            if let Ok(each) = list[at + 1].as_array() {
                for (i, w) in each.iter().enumerate() {
                    widths.insert(first + i as u16, number(w));
                }
                at += 2;
            } else {
                for id in first..=number(&list[at + 1]) as u16 {
                    widths.insert(id, number(&list[at + 2]));
                }
                at += 3;
            }
        }
        Self {
            name: String::from_utf8_lossy(font.get(b"BaseFont").unwrap().as_name().unwrap())
                .into_owned(),
            letters: letters(&String::from_utf8(map).unwrap()),
            widths,
            usual: below.get(b"DW").map_or(1000.0, number),
        }
    }
}

/// What each glyph stands for, from a font's map to Unicode.
fn letters(map: &str) -> HashMap<u16, String> {
    let hex = |token: &str| -> Vec<u16> {
        let digits = token.trim_matches(['<', '>']);
        (0..digits.len() / 4)
            .map(|i| u16::from_str_radix(&digits[i * 4..i * 4 + 4], 16).unwrap())
            .collect()
    };
    let mut found = HashMap::new();
    let mut kind = "";
    for line in map.lines() {
        if line.ends_with("beginbfchar") || line.ends_with("beginbfrange") {
            kind = &line[line.find("begin").unwrap()..];
            continue;
        }
        if line.starts_with("endbf") {
            kind = "";
        }
        let tokens: Vec<Vec<u16>> = line
            .replace("><", "> <")
            .split_whitespace()
            .filter(|t| t.starts_with('<'))
            .map(hex)
            .collect();
        match (kind, tokens.as_slice()) {
            ("beginbfchar", [id, text]) => {
                found.insert(id[0], String::from_utf16_lossy(text));
            }
            ("beginbfrange", [first, last, text]) => {
                for id in first[0]..=last[0] {
                    let mut text = text.clone();
                    *text.last_mut().unwrap() += id - first[0];
                    found.insert(id, String::from_utf16_lossy(&text));
                }
            }
            _ => {}
        }
    }
    found
}

impl Pages {
    fn read(data: &[u8]) -> Self {
        let doc = Document::load_mem(data).expect("a PDF that opens");
        let mut pages = Self {
            sizes: Vec::new(),
            glyphs: Vec::new(),
            fonts: Vec::new(),
            doc: doc.clone(),
        };
        for (page, id) in doc.get_pages() {
            pages.page(&doc, page as usize, id);
        }
        pages
    }

    fn page(&mut self, doc: &Document, page: usize, id: ObjectId) {
        let own = doc.get_dictionary(id).unwrap();
        let area = own.get(b"MediaBox").and_then(Object::as_array).unwrap();
        let (width, height) = (number(&area[2]), number(&area[3]));
        self.sizes.push([width, height]);
        let fonts: BTreeMap<Vec<u8>, Font> = doc
            .get_page_fonts(id)
            .unwrap()
            .into_iter()
            .map(|(name, font)| (name, Font::read(doc, font)))
            .collect();
        for font in fonts.values() {
            let name = font.name.split('+').next_back().unwrap();
            let name = name.trim_end_matches("-Identity-H").to_string();
            if !self.fonts.contains(&name) {
                self.fonts.push(name);
            }
        }
        let content = Content::decode(&doc.get_page_content(id).unwrap()).unwrap();
        let (mut font, mut size, mut x, mut y) = (None, 0.0, 0.0, 0.0);
        let mut instead: Option<String> = None;
        for Operation { operator, operands } in content.operations {
            let mut show = |bytes: &[u8], x: &mut f32| {
                let font: &Font = font.expect("a font");
                for id in words(bytes) {
                    let wide = font.widths.get(&id).unwrap_or(&font.usual) * size / 1000.0;
                    let text = match &mut instead {
                        Some(text) => std::mem::take(text),
                        None => font.letters.get(&id).cloned().unwrap_or_default(),
                    };
                    self.glyphs.push(Glyph {
                        page,
                        x: *x,
                        right: *x + wide,
                        y,
                        size,
                        text,
                        id,
                    });
                    *x += wide;
                }
            };
            match (operator.as_str(), operands.as_slice()) {
                ("Tf", [name, s]) => {
                    font = fonts.get(name.as_name().unwrap());
                    size = number(s);
                }
                // The pages are drawn with y going down.
                ("Tm", [.., across, down]) => (x, y) = (number(across), number(down)),
                ("Tj", [Object::String(bytes, _)]) => show(bytes, &mut x),
                ("TJ", [Object::Array(list)]) => {
                    for part in list {
                        match part {
                            Object::String(bytes, _) => show(bytes, &mut x),
                            move_by => x -= number(move_by) * size / 1000.0,
                        }
                    }
                }
                ("BDC", [_, Object::Dictionary(d)]) if d.has(b"ActualText") => {
                    let text = d.get(b"ActualText").and_then(Object::as_str).unwrap();
                    instead = Some(String::from_utf16_lossy(&words(&text[2..])));
                }
                ("EMC", _) => instead = None,
                _ => {}
            }
        }
    }

    /// The text in the order it was drawn. What starts elsewhere than where
    /// the last piece ended is on a line of its own.
    fn text(&self) -> String {
        self.lines().join("\n")
    }

    fn lines(&self) -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        let mut last: Option<&Glyph> = None;
        for glyph in &self.glyphs {
            let goes_on = last.is_some_and(|l| {
                l.page == glyph.page
                    && (l.y - glyph.y).abs() < l.size * 0.5
                    && (glyph.x - l.right).abs() < 1.0
            });
            if !goes_on {
                lines.push(String::new());
            }
            lines.last_mut().unwrap().push_str(&glyph.text);
            last = Some(glyph);
        }
        lines
    }

    fn assert_inside(&self) {
        for g in &self.glyphs {
            let [width, height] = self.sizes[g.page - 1];
            assert!(
                g.x >= 0.0 && g.right <= width && g.y - g.size * 0.7 >= 0.0 && g.y <= height,
                "{g:?} is outside {width} × {height}"
            );
        }
    }

    fn on(&self, page: usize) -> String {
        let own = |g: &&Glyph| g.page == page;
        self.glyphs.iter().filter(own).map(|g| &*g.text).collect()
    }

    /// The page a run of letters is on, spaces left out.
    fn finds(&self, words: &str) -> &Glyph {
        let words: String = words.split_whitespace().collect();
        let mut all = String::new();
        let mut starts = Vec::new();
        for glyph in &self.glyphs {
            for c in glyph.text.chars().filter(|c| !c.is_whitespace()) {
                starts.push((all.len(), glyph));
                all.push(c);
            }
        }
        let at = all
            .find(&words)
            .unwrap_or_else(|| panic!("{words} isn't in {all}"));
        starts.iter().find(|(start, _)| *start == at).unwrap().1
    }

    fn catalog(&self) -> &Dictionary {
        self.doc.catalog().unwrap()
    }

    fn kinds(&self) -> HashMap<String, usize> {
        let mut kinds = HashMap::new();
        for object in self.doc.objects.values() {
            if let Ok(dict) = object.as_dict()
                && let Ok(kind) = dict.get(b"S").and_then(Object::as_name)
                && dict.has(b"K")
            {
                let kind = String::from_utf8_lossy(kind).into_owned();
                *kinds.entry(kind).or_default() += 1;
            }
        }
        kinds
    }
}

// ── Every script ────────────────────────────────────────

const LANGUAGES: [(&str, &str); 16] = [
    ("Polish", "Zażółć gęślą jaźń, Łódź."),
    ("Vietnamese", "Tiếng Việt: Nguyễn Đức."),
    ("Russian", "Съешь же ещё этих мягких булок."),
    ("Greek", "Ξεσκεπάζω την ψυχοφθόρα βδελυγμία."),
    ("Chinese", "我能吞下玻璃而不伤身体。"),
    ("Japanese", "いろはにほへと、東京タワー。"),
    ("Korean", "키스의 고유조건은 입술끼리."),
    ("Thai", "เป็นมนุษย์สุดประเสริฐ"),
    ("Armenian", "Բարեւ աշխարհ"),
    ("Georgian", "გამარჯობა მსოფლიო"),
    ("Amharic", "ሰላም ለዓለም"),
    ("Hebrew", "שלום עולם"),
    ("Arabic", "مرحبا بالعالم"),
    ("Hindi", "नमस्ते दुनिया"),
    ("Tamil", "வணக்கம் உலகம்"),
    ("Khmer", "សួស្តីពិភពលោក"),
];

#[test]
fn every_script_is_written_with_its_own_letters() {
    for (language, text) in LANGUAGES {
        let (data, notes) = of_md(text);
        assert_eq!(notes, Vec::<String>::new(), "{language}");
        let pages = Pages::read(&data);
        assert!(pages.glyphs.iter().all(|g| g.id != 0), "{language}");
        // Shaping changes the order of glyphs, but every letter is there.
        let sorted = |text: &str| {
            let mut all: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
            all.sort_unstable();
            all.into_iter().collect::<String>()
        };
        let drawn = sorted(&pages.on(1));
        for c in sorted(text).chars() {
            assert!(drawn.contains(c), "{language}: {c} isn't in {drawn}");
        }
    }
}

#[test]
fn text_from_left_to_right_comes_out_as_it_went_in() {
    for (language, text) in &LANGUAGES[..11] {
        let drawn = pdf(text).text();
        assert!(drawn.contains(text), "{language}: {drawn}");
    }
}

#[test]
fn arabic_is_one_glyph_a_letter_so_that_readers_turn_it_round_right() {
    let mut glyphs = pdf("السلام في الإسلام").glyphs;
    glyphs.retain(|g| ![" ", "1"].contains(&g.text.as_str()));
    glyphs.sort_by(|a, b| b.x.total_cmp(&a.x));
    let read: Vec<&str> = glyphs.iter().map(|g| g.text.as_str()).collect();
    let letters = "ا|ل|س|\u{fefb}|م|ف|ي|ا|ل|\u{fef9}|س|\u{fefb}|م";
    assert_eq!(read.join("|"), letters);
}

#[test]
fn a_script_is_found_wherever_it_is() {
    for md in [
        "| a | b |\n|---|---|\n| x | Привет |\n",
        "- one\n- Привет\n",
        "```\nПривет\n```\n",
        "> quoted Привет\n",
        "# Привет\n",
        "Text[^1].\n\n[^1]: Привет\n",
    ] {
        let (data, notes) = of_md(md);
        assert_eq!(notes, Vec::<String>::new());
        assert!(Pages::read(&data).text().contains("Привет"), "{md}");
    }
}

#[test]
fn right_to_left_text_starts_at_the_right() {
    let pages = pdf("שלום עולם");
    let right = pages.glyphs.iter().map(|g| g.right).fold(0.0, f32::max);
    assert!((right - (pages.sizes[0][0] - 64.0)).abs() < 1.0, "{right}");
    let first = pages.finds("ש");
    assert!(pages.glyphs.iter().all(|g| g.x <= first.x));
}

#[test]
fn chinese_and_japanese_get_their_own_shapes() {
    assert_eq!(pdf("直角").fonts[0], "NotoSansSC-Regular");
    assert_eq!(pdf("直角です").fonts[0], "NotoSansJP-Regular");
}

#[test]
fn symbols_are_drawn_and_emoji_have_a_note() {
    let (data, notes) = of_md("Sum ∑ and ∞ and √ and ♠ and ♣ ≤ → ☎.\n");
    assert_eq!(notes, Vec::<String>::new());
    assert!(Pages::read(&data).text().contains("♠ and ♣ ≤ → ☎."));
    let (data, notes) = of_md("Go 🚀 now 😀.\n");
    assert_eq!(notes, ["Emoji were drawn in one colour."]);
    assert!(
        Pages::read(&data)
            .text()
            .replace('\n', "")
            .contains("Go 🚀 now 😀.")
    );
}

#[test]
fn letters_that_no_font_has_are_named() {
    let (_, notes) = of_md("A 𓀀 and 𓀁 and 𓀀.\n");
    assert_eq!(notes, ["2 characters couldn’t be drawn: 𓀀, 𓀁."]);
}

#[test]
fn accents_typed_as_separate_letters_stay_on_theirs() {
    let (data, notes) = of_md("Café naïve “quoted” – € 5 ≤ 6 → 7, e\u{301}x.\n");
    assert_eq!(notes, Vec::<String>::new());
    let pages = Pages::read(&data);
    let x = pages.finds("x.");
    let comma = pages.finds(",");
    assert!(x.x - comma.right < x.size, "the accent took its own space");
}

// ── Nothing lost, nothing off the page ──────────────────

fn table(columns: usize, rows: usize) -> String {
    let heads: String = (0..columns).map(|i| format!(" Heading {i} |")).collect();
    let rule = "---|".repeat(columns);
    let rows: String = (0..rows)
        .map(|r| {
            let cells: String = (0..columns).map(|c| format!(" v{r}x{c}z |")).collect();
            format!("|{cells}\n")
        })
        .collect();
    format!("# Wide\n\n|{heads}\n|{rule}\n{rows}")
}

#[test]
fn tables_of_any_width_stay_on_the_page_with_every_cell_once() {
    for columns in [3, 8, 14, 22, 40] {
        let pages = pdf(&table(columns, 30));
        pages.assert_inside();
        let text = pages.text();
        for r in 0..30 {
            for c in 0..columns {
                let times = text.matches(&format!("v{r}x{c}z")).count();
                // The first column is repeated beside later ones.
                assert!(times == 1 || (c == 0 && times > 1), "v{r}x{c}z × {times}");
            }
        }
        for size in pages.glyphs.iter().map(|g| g.size) {
            assert!(size >= 5.0, "text of {size} points");
        }
    }
}

#[test]
fn a_table_that_goes_on_has_its_header_on_every_page() {
    let pages = pdf(&table(4, 120));
    assert!(pages.sizes.len() > 2);
    for page in 1..=pages.sizes.len() {
        assert!(pages.on(page).contains("Heading 3"), "page {page}");
    }
}

#[test]
fn a_heading_is_never_the_last_thing_on_a_page() {
    for lines in 30..50 {
        let md = format!("{}## Next\n\nAfter it.\n", "A line.\n\n".repeat(lines));
        let pages = pdf(&md);
        assert_eq!(
            pages.finds("Next").page,
            pages.finds("After it").page,
            "{lines}"
        );
    }
    let pages = pdf(&table(14, 5));
    assert_eq!(pages.finds("Wide").page, pages.finds("v0x0z").page);
}

#[test]
fn a_cell_taller_than_a_page_goes_on_over_the_next() {
    let md = format!(
        "# Tall\n\n| A | B |\n|---|---|\n| short | {} |\n| next | row |\n\nAfter.\n",
        "long words here ".repeat(900)
    );
    let pages = pdf(&md);
    pages.assert_inside();
    let text = pages.text();
    assert_eq!(text.matches("long").count(), 900);
    assert_eq!(text.matches("here").count(), 900);
    assert!(text.contains("next") && text.contains("After."));
    assert!(pages.on(1).contains("long"), "page 1 has only the header");
}

#[test]
fn very_long_words_are_broken_and_not_run_off() {
    let word = "x".repeat(400);
    let pages = pdf(&format!("| A | B |\n|---|---|\n| {word} | {word} |\n"));
    pages.assert_inside();
    assert_eq!(pages.text().matches('x').count(), 800);
    let pages = pdf(&format!("https://example.com/{}", "part/".repeat(60)));
    pages.assert_inside();
    let ends_well = |line: &String| line.ends_with('/') || line.len() < 3;
    assert!(pages.lines().iter().all(ends_well), "{:?}", pages.lines());
}

#[test]
fn text_files_keep_their_indentation_and_columns() {
    let txt = "Title line\n\ndef f(x):\n    if x:\n        return   x\n\nName      Qty   Price\napple       3    1.20\npear       12   10.00\n";
    let out = convert(txt.as_bytes(), "txt");
    let lines = Pages::read(&out.files[0].data).lines();
    for line in [
        "    if x:",
        "        return   x",
        "Name      Qty   Price",
        "apple       3    1.20",
    ] {
        assert!(lines.iter().any(|l| l == line), "{line:?} not in {lines:?}");
    }
}

#[test]
fn text_with_long_lines_in_columns_is_set_smaller_to_fit() {
    let line = format!("{}   end", "column ".repeat(12));
    let out = convert(format!("{line}\n{line}\n").as_bytes(), "txt");
    let pages = Pages::read(&out.files[0].data);
    assert_eq!(pages.lines().iter().filter(|l| **l == line).count(), 2);
    let size = pages.finds("column").size;
    assert!((6.0..9.0).contains(&size), "{size}");
}

#[test]
fn raised_text_is_smaller_and_higher() {
    let out = convert(b"<p>E=mc<sup>2</sup> H<sub>7</sub></p>", "html");
    let pages = Pages::read(&out.files[0].data);
    let [c, two, seven] = ["c", "2", "7"].map(|letter| pages.finds(letter));
    assert!(two.size < c.size * 0.8 && two.y < c.y - 1.0);
    assert!(seven.size < c.size * 0.8 && seven.y > c.y + 1.0);
}

// ── What a reader needs ─────────────────────────────────

#[test]
fn headings_make_an_outline_and_everything_has_a_tag() {
    let md = "# One\n\nText.\n\n## Two\n\n- a\n- b\n\n| x | y |\n|---|---|\n| 1 | 2 |\n\n# Three\n";
    let pages = pdf(md);
    let outline = pages.catalog().get(b"Outlines").unwrap().as_reference();
    let outline = pages.doc.get_dictionary(outline.unwrap()).unwrap();
    let kids = |of: &Dictionary| -> Vec<Dictionary> {
        let mut found = Vec::new();
        let mut next = of.get(b"First").and_then(Object::as_reference).ok();
        while let Some(id) = next {
            let own = pages.doc.get_dictionary(id).unwrap().clone();
            next = own.get(b"Next").and_then(Object::as_reference).ok();
            found.push(own);
        }
        found
    };
    let top = kids(outline);
    assert_eq!(top.len(), 2);
    assert_eq!(kids(&top[0]).len(), 1);

    let kinds = pages.kinds();
    for (kind, count) in [
        ("H1", 2),
        ("H2", 1),
        ("LI", 2),
        ("TR", 2),
        ("TH", 2),
        ("TD", 2),
    ] {
        assert_eq!(kinds.get(kind), Some(&count), "{kind} in {kinds:?}");
    }
}

#[test]
fn links_lead_out_and_within() {
    let md = "[out](https://example.com/a) and [in](#far-away) and a note[^1].\n\n\
              # Far away\n\nEnd.\n\n[^1]: The note.\n";
    let pages = pdf(md);
    let (mut out, mut within) = (0, 0);
    for object in pages.doc.objects.values() {
        let Ok(dict) = object.as_dict() else { continue };
        if dict.get(b"Subtype").and_then(Object::as_name).ok() == Some(b"Link") {
            out += usize::from(dict.has(b"A"));
            within += usize::from(dict.has(b"Dest"));
        }
    }
    assert_eq!((out, within), (1, 2));
}

#[test]
fn a_pdf_says_what_it_is_called_and_in_which_language() {
    let html = r#"<html lang="pl"><title>Raport</title><body><p>Tekst</p></body></html>"#;
    let out = convert(html.as_bytes(), "html");
    let pages = Pages::read(&out.files[0].data);
    let info = pages
        .doc
        .trailer
        .get(b"Info")
        .and_then(Object::as_reference);
    let info = pages.doc.get_dictionary(info.unwrap()).unwrap();
    let title = info.get(b"Title").and_then(Object::as_str).unwrap();
    assert!(String::from_utf8_lossy(title).contains("Raport"));
    let language = pages.catalog().get(b"Lang").and_then(Object::as_str);
    assert_eq!(language.unwrap(), b"pl");
}

#[test]
fn pages_are_numbered_when_the_source_has_none() {
    let pages = pdf(&"A line.\n\n".repeat(80));
    for page in 1..=pages.sizes.len() {
        assert!(pages.on(page).ends_with(&page.to_string()), "page {page}");
    }
}

#[test]
fn a_jpg_in_a_document_goes_in_as_it_is() {
    let jpg = include_bytes!("fixtures/image.jpg");
    let text = check::one(jpg, "jpg", "base64").unwrap();
    let text = String::from_utf8(text).unwrap();
    let start = if text.starts_with("data:") {
        ""
    } else {
        "data:image/jpeg;base64,"
    };
    let (data, notes) = of_md(&format!("![A picture]({start}{})\n", text.trim()));
    assert_eq!(notes, Vec::<String>::new());
    let doc = Document::load_mem(&data).unwrap();
    let same = |o: &Object| o.as_stream().is_ok_and(|s| s.content == jpg);
    assert!(doc.objects.values().any(same), "the picture was changed");
}

#[test]
fn a_damaged_picture_is_left_out_and_said_so() {
    let (data, notes) = of_md("Before ![Broken](data:image/png;base64,iVBORw0KGgoAAAA=) after.\n");
    assert_eq!(notes, ["1 picture was left out: Broken."]);
    let text = Pages::read(&data).text();
    assert!(text.contains("Before") && text.contains("after."), "{text}");
}

#[test]
fn an_empty_document_makes_one_empty_page() {
    let out = convert(b"", "md");
    assert_eq!(Pages::read(&out.files[0].data).sizes.len(), 1);
}

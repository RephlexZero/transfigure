//! PDF writing: a small layout engine for documents, and image pages.
//!
//! Text uses the PDF standard fonts (Helvetica, Courier) with WinAnsi
//! encoding, so nothing needs embedding. Line breaking uses real glyph
//! widths, which is what keeps wrapped text inside the margins.

use std::io::Write;

use unicode_normalization::UnicodeNormalization;

use crate::doc::{Block, Doc, Span, Style};

// ── Fonts ───────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Font {
    Regular,
    Bold,
    Italic,
    BoldItalic,
    Mono,
    MonoBold,
}

const FONTS: [(Font, &str); 6] = [
    (Font::Regular, "Helvetica"),
    (Font::Bold, "Helvetica-Bold"),
    (Font::Italic, "Helvetica-Oblique"),
    (Font::BoldItalic, "Helvetica-BoldOblique"),
    (Font::Mono, "Courier"),
    (Font::MonoBold, "Courier-Bold"),
];

impl Font {
    fn for_style(st: Style) -> Font {
        match (st.code, st.bold, st.italic) {
            (true, true, _) => Font::MonoBold,
            (true, false, _) => Font::Mono,
            (false, true, true) => Font::BoldItalic,
            (false, true, false) => Font::Bold,
            (false, false, true) => Font::Italic,
            (false, false, false) => Font::Regular,
        }
    }

    fn resource(self) -> usize {
        FONTS.iter().position(|(f, _)| *f == self).expect("listed") + 1
    }

    /// Advance width of a WinAnsi byte in 1/1000 em.
    fn width(self, b: u8) -> f32 {
        if b < 32 {
            return 0.0;
        }
        let table = match self {
            Font::Mono | Font::MonoBold => return 600.0,
            Font::Bold | Font::BoldItalic => &metrics::HELVETICA_BOLD,
            Font::Regular | Font::Italic => &metrics::HELVETICA,
        };
        let w = table[(b - 32) as usize];
        if w == 0 { 556.0 } else { w as f32 }
    }

    fn measure(self, bytes: &[u8], size: f32) -> f32 {
        bytes.iter().map(|b| self.width(*b)).sum::<f32>() * size / 1000.0
    }
}

/// Encode text as WinAnsi (Windows-1252) bytes. Characters outside it fall
/// back to their base letter (č → c) or a close ASCII stand-in; what has
/// neither is written as `?`, which `render_doc` has already said so.
fn winansi(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    for c in text.chars() {
        match (winansi_char(c), stand_in(c)) {
            (Some(b), _) => out.push(b),
            (None, Some(bytes)) => out.extend(bytes),
            (None, None) => out.push(b'?'),
        }
    }
    out
}

/// What to write for a character the encoding lacks, when something plain
/// says the same thing. Empty means it is left out on purpose.
fn stand_in(c: char) -> Option<Vec<u8>> {
    let ascii = |s: &str| Some(s.as_bytes().to_vec());
    match c {
        '\t' => ascii("    "),
        '\u{2212}' | '\u{2010}' | '\u{2011}' => ascii("-"),
        '\u{2192}' => ascii("->"),
        '\u{2190}' => ascii("<-"),
        '\u{2194}' => ascii("<->"),
        '\u{21d2}' => ascii("=>"),
        '\u{2264}' => ascii("<="),
        '\u{2265}' => ascii(">="),
        '\u{2260}' => ascii("!="),
        '\u{2248}' => ascii("~"),
        '\u{2713}' | '\u{2714}' => ascii("v"),
        '\u{2717}' | '\u{2718}' => ascii("x"),
        '\u{25e6}' | '\u{25cb}' => ascii("o"),
        '\u{25aa}' | '\u{25a0}' => ascii("-"),
        '\u{2032}' => ascii("'"),
        '\u{2033}' => ascii("\""),
        '\u{2009}' | '\u{200a}' | '\u{2002}' | '\u{2003}' | '\u{202f}' => ascii(" "),
        '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{feff}' | '\u{fe0e}' | '\u{fe0f}' => {
            Some(Vec::new())
        }
        'ł' => ascii("l"),
        'Ł' => ascii("L"),
        'đ' => ascii("d"),
        'Đ' => ascii("D"),
        'ı' => ascii("i"),
        'ħ' => ascii("h"),
        'Ħ' => ascii("H"),
        'ŧ' => ascii("t"),
        'Ŧ' => ascii("T"),
        _ if c.is_control() => Some(Vec::new()),
        _ => {
            let base: Vec<u8> = c.nfd().filter_map(winansi_char).collect();
            (!base.is_empty()).then_some(base)
        }
    }
}

fn writable(c: char) -> bool {
    winansi_char(c).is_some() || stand_in(c).is_some()
}

// ── What the document needs that the fonts lack ─────────

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Script {
    Greek,
    Cyrillic,
    Armenian,
    Hebrew,
    Arabic,
    Devanagari,
    Thai,
    Han,
    Kana,
    Hangul,
    Other,
}

impl Script {
    fn of(c: char) -> Option<Script> {
        let u = c as u32;
        Some(match u {
            0x370..=0x3ff | 0x1f00..=0x1fff => Script::Greek,
            0x400..=0x52f | 0x1c80..=0x1c8f | 0x2de0..=0x2dff | 0xa640..=0xa69f => Script::Cyrillic,
            0x530..=0x58f => Script::Armenian,
            0x590..=0x5ff | 0xfb1d..=0xfb4f => Script::Hebrew,
            0x600..=0x6ff | 0x750..=0x77f | 0x8a0..=0x8ff | 0xfb50..=0xfdff | 0xfe70..=0xfeff => {
                Script::Arabic
            }
            0x900..=0x97f => Script::Devanagari,
            0xe00..=0xe7f => Script::Thai,
            0x2e80..=0x2fdf
            | 0x3005
            | 0x3007
            | 0x3400..=0x4dbf
            | 0x4e00..=0x9fff
            | 0xf900..=0xfaff
            | 0x20000..=0x2ffff => Script::Han,
            0x3040..=0x30ff | 0x31f0..=0x31ff | 0xff66..=0xff9f => Script::Kana,
            0x1100..=0x11ff | 0x3130..=0x318f | 0xac00..=0xd7af => Script::Hangul,
            _ if c.is_alphabetic() && !is_latin(u) => Script::Other,
            _ => return None,
        })
    }

    fn letters(self) -> &'static str {
        match self {
            Script::Greek => "Greek letters",
            Script::Cyrillic => "Cyrillic letters",
            Script::Armenian => "Armenian letters",
            Script::Hebrew => "Hebrew letters",
            Script::Arabic => "Arabic letters",
            Script::Devanagari => "Devanagari letters",
            Script::Thai => "Thai letters",
            Script::Han => "Chinese characters",
            Script::Kana => "Japanese characters",
            Script::Hangul => "Korean letters",
            Script::Other => "letters from other writing systems",
        }
    }
}

fn is_latin(u: u32) -> bool {
    matches!(u, 0x41..=0x24f | 0x250..=0x2af | 0x1e00..=0x1eff | 0x2c60..=0x2c7f | 0xa720..=0xa7ff)
}

/// What the document asks of the fonts, with the text put into the form the
/// fonts are written from (accents joined to their letters).
struct Needs {
    scripts: Vec<Script>,
    replaced: Vec<char>,
    /// Letters written without their accent or stroke.
    simplified: Vec<char>,
}

fn survey(doc: &mut Doc) -> Needs {
    let mut needs = Needs {
        scripts: Vec::new(),
        replaced: Vec::new(),
        simplified: Vec::new(),
    };
    doc.for_each_text_mut(&mut |text| {
        *text = text.nfc().collect();
        for c in text.chars() {
            if (c.is_whitespace() && c != '\u{a0}') || writable(c) {
                let simplified = c.is_alphabetic() && winansi_char(c).is_none();
                if simplified && !needs.simplified.contains(&c) {
                    needs.simplified.push(c);
                }
                continue;
            }
            match Script::of(c) {
                Some(script) if !needs.scripts.contains(&script) => needs.scripts.push(script),
                Some(_) => {}
                None if !needs.replaced.contains(&c) => needs.replaced.push(c),
                None => {}
            }
        }
    });
    needs
}

fn join_names(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [only] => only.to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

fn refusal(scripts: &[Script]) -> String {
    // Japanese is written with Chinese characters as well; say it once.
    let japanese = scripts.contains(&Script::Kana);
    let names: Vec<&str> = scripts
        .iter()
        .filter(|s| !(japanese && **s == Script::Han))
        .map(|s| s.letters())
        .collect();
    format!(
        "This document has {}, which Transfigure can’t write into a PDF yet. Convert it to .docx or .html instead.",
        join_names(&names)
    )
}

fn some_of(chars: &[char]) -> String {
    const SHOWN: usize = 5;
    let shown: Vec<String> = chars.iter().take(SHOWN).map(char::to_string).collect();
    match chars.len().saturating_sub(SHOWN) {
        0 => shown.join(", "),
        n => format!("{} and {n} more", shown.join(", ")),
    }
}

fn letter_notes(needs: &Needs) -> Vec<String> {
    let simplified = (!needs.simplified.is_empty()).then(|| {
        format!(
            "Some letters are written without their accents in the PDF: {}.",
            some_of(&needs.simplified)
        )
    });
    let replaced = (!needs.replaced.is_empty()).then(|| {
        format!(
            "These characters can’t be written into a PDF yet and show as question marks: {}.",
            some_of(&needs.replaced)
        )
    });
    simplified.into_iter().chain(replaced).collect()
}

fn winansi_char(c: char) -> Option<u8> {
    let u = c as u32;
    if (0x20..=0x7e).contains(&u) || (0xa0..=0xff).contains(&u) {
        return Some(u as u8);
    }
    Some(match c {
        '€' => 0x80,
        '‚' => 0x82,
        'ƒ' => 0x83,
        '„' => 0x84,
        '…' => 0x85,
        '†' => 0x86,
        '‡' => 0x87,
        'ˆ' => 0x88,
        '‰' => 0x89,
        'Š' => 0x8a,
        '‹' => 0x8b,
        'Œ' => 0x8c,
        'Ž' => 0x8e,
        '‘' => 0x91,
        '’' => 0x92,
        '“' => 0x93,
        '”' => 0x94,
        '•' => 0x95,
        '–' => 0x96,
        '—' => 0x97,
        '˜' => 0x98,
        '™' => 0x99,
        'š' => 0x9a,
        '›' => 0x9b,
        'œ' => 0x9c,
        'ž' => 0x9e,
        'Ÿ' => 0x9f,
        _ => return None,
    })
}

fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2 + 2);
    s.push('<');
    for b in bytes {
        s.push_str(&format!("{b:02X}"));
    }
    s.push('>');
    s
}

/// A PDF text string (for metadata), UTF-16BE so any title survives.
fn text_string(s: &str) -> String {
    let mut bytes = vec![0xfe, 0xff];
    for u in s.encode_utf16() {
        bytes.extend_from_slice(&u.to_be_bytes());
    }
    hex(&bytes)
}

// ── Object assembly ─────────────────────────────────────

struct Builder {
    objects: Vec<Vec<u8>>,
}

impl Builder {
    fn new() -> Self {
        Builder {
            objects: Vec::new(),
        }
    }

    /// Reserve an object number to fill in later.
    fn reserve(&mut self) -> usize {
        self.objects.push(Vec::new());
        self.objects.len()
    }

    fn set(&mut self, id: usize, body: Vec<u8>) {
        self.objects[id - 1] = body;
    }

    fn add(&mut self, body: impl Into<Vec<u8>>) -> usize {
        self.objects.push(body.into());
        self.objects.len()
    }

    fn stream(&mut self, dict: &str, data: &[u8], compress: bool) -> usize {
        let (data, filter) = if compress {
            let mut enc =
                flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
            enc.write_all(data).expect("in-memory write");
            (
                enc.finish().expect("in-memory write"),
                " /Filter /FlateDecode",
            )
        } else {
            (data.to_vec(), "")
        };
        let mut body =
            format!("<< {dict}{filter} /Length {} >>\nstream\n", data.len()).into_bytes();
        body.extend_from_slice(&data);
        body.extend_from_slice(b"\nendstream");
        self.add(body)
    }

    fn finish(self, catalog: usize, info: usize) -> Vec<u8> {
        let mut pdf = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
        let mut offsets = Vec::with_capacity(self.objects.len());
        for (i, body) in self.objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
            pdf.extend_from_slice(body);
            pdf.extend_from_slice(b"\nendobj\n");
        }
        let xref = pdf.len();
        pdf.extend_from_slice(format!("xref\n0 {}\n", self.objects.len() + 1).as_bytes());
        pdf.extend_from_slice(b"0000000000 65535 f \n");
        for off in offsets {
            pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root {catalog} 0 R /Info {info} 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                self.objects.len() + 1
            )
            .as_bytes(),
        );
        pdf
    }
}

struct Page {
    ops: String,
    links: Vec<([f32; 4], String)>,
    images: Vec<usize>,
    width: f32,
    height: f32,
}

impl Page {
    fn new(width: f32, height: f32) -> Self {
        Page {
            ops: String::new(),
            links: Vec::new(),
            images: Vec::new(),
            width,
            height,
        }
    }
}

fn assemble(pages: Vec<Page>, title: Option<&str>) -> Vec<u8> {
    let mut b = Builder::new();
    let catalog = b.reserve();
    let pages_id = b.reserve();
    let font_ids: Vec<usize> = FONTS
        .iter()
        .map(|(_, name)| {
            b.add(format!(
                "<< /Type /Font /Subtype /Type1 /BaseFont /{name} /Encoding /WinAnsiEncoding >>"
            ))
        })
        .collect();
    let fonts: String = font_ids
        .iter()
        .enumerate()
        .map(|(i, id)| format!("/F{} {id} 0 R ", i + 1))
        .collect();

    let mut kids = Vec::new();
    for page in pages {
        let (width, height) = (page.width, page.height);
        let content = b.stream("", page.ops.as_bytes(), true);
        let annots: String = page
            .links
            .iter()
            .map(|(r, url)| {
                format!(
                    "<< /Type /Annot /Subtype /Link /Rect [{:.2} {:.2} {:.2} {:.2}] /Border [0 0 0] /A << /S /URI /URI {} >> >> ",
                    r[0],
                    r[1],
                    r[2],
                    r[3],
                    hex(url.as_bytes())
                )
            })
            .collect();
        let xobjects: String = page
            .images
            .iter()
            .enumerate()
            .map(|(i, id)| format!("/Im{} {id} 0 R ", i + 1))
            .collect();
        let page_id = b.add(format!(
            "<< /Type /Page /Parent {pages_id} 0 R /MediaBox [0 0 {width:.2} {height:.2}] /Contents {content} 0 R \
             /Resources << /Font << {fonts}>> /XObject << {xobjects}>> >> /Annots [{annots}] >>"
        ));
        kids.push(page_id);
    }
    let kids_str: String = kids.iter().map(|k| format!("{k} 0 R ")).collect();
    b.set(
        pages_id,
        format!(
            "<< /Type /Pages /Kids [{kids_str}] /Count {} >>",
            kids.len()
        )
        .into_bytes(),
    );
    b.set(
        catalog,
        format!("<< /Type /Catalog /Pages {pages_id} 0 R >>").into_bytes(),
    );
    let mut info = format!("<< /Producer {}", text_string("Transfigure"));
    if let Some(t) = title {
        info.push_str(&format!(" /Title {}", text_string(t)));
    }
    info.push_str(" >>");
    let info = b.add(info);
    b.finish(catalog, info)
}

// ── Document layout ─────────────────────────────────────

const PAGE_W: f32 = 595.28;
const PAGE_H: f32 = 841.89;
const MARGIN_X: f32 = 64.0;
const MARGIN_TOP: f32 = 72.0;
const MARGIN_BOTTOM: f32 = 72.0;
const CONTENT_W: f32 = PAGE_W - 2.0 * MARGIN_X;

const CODE_SIZE: f32 = 9.0;
const CODE_FLOOR: f32 = 6.0;
const BODY_SIZE: f32 = 10.5;
const BODY_LEADING: f32 = 15.0;
const INK: &str = "0.110 0.098 0.090";
const MUTED: &str = "0.340 0.325 0.306";
const LINK: &str = "0.020 0.360 0.760";
const CODE_BG: &str = "0.957 0.953 0.945";
const RULE: &str = "0.820 0.808 0.792";

#[derive(Clone)]
struct Frag {
    bytes: Vec<u8>,
    font: Font,
    size: f32,
    x: f32,
    width: f32,
    /// How far the baseline is lifted (raised text) or dropped (lowered).
    rise: f32,
    style: Style,
    link: Option<String>,
}

#[derive(Clone, Default)]
struct Line {
    frags: Vec<Frag>,
    width: f32,
}

/// Break inline spans into lines no wider than `width`.
fn wrap(inl: &[Span], width: f32, size: f32, base: Style) -> Vec<Line> {
    enum Tok {
        Word(Vec<u8>, Style, Option<String>),
        Space(Style, Option<String>),
        Break,
    }
    let mut toks = Vec::new();
    for span in inl {
        if span.is_break() {
            toks.push(Tok::Break);
            continue;
        }
        let st = Style {
            bold: span.style.bold || base.bold,
            italic: span.style.italic || base.italic,
            code: span.style.code || base.code,
            strike: span.style.strike,
            sup: span.style.sup,
            sub: span.style.sub,
        };
        let mut word = String::new();
        for c in span.text.chars() {
            if c.is_whitespace() && c != '\u{a0}' {
                if !word.is_empty() {
                    toks.push(Tok::Word(winansi(&word), st, span.link.clone()));
                    word.clear();
                }
                toks.push(Tok::Space(st, span.link.clone()));
            } else {
                word.push(c);
            }
        }
        if !word.is_empty() {
            toks.push(Tok::Word(winansi(&word), st, span.link.clone()));
        }
    }

    let size_for = |st: Style| {
        let natural = if st.code { size * 0.92 } else { size };
        if st.sup || st.sub {
            natural * 0.7
        } else {
            natural
        }
    };
    let rise_for = |st: Style| match (st.sup, st.sub) {
        (true, _) => size * 0.35,
        (_, true) => -size * 0.12,
        _ => 0.0,
    };
    let mut lines = vec![Line::default()];
    let mut pending_space: Option<(Style, Option<String>)> = None;

    let push = |line: &mut Line, bytes: Vec<u8>, st: Style, link: Option<String>| {
        let font = Font::for_style(st);
        let sz = size_for(st);
        let w = font.measure(&bytes, sz);
        // Extend the previous fragment when formatting matches.
        if let Some(last) = line.frags.last_mut()
            && last.style == st
            && last.link == link
        {
            last.bytes.extend_from_slice(&bytes);
            last.width += w;
        } else {
            line.frags.push(Frag {
                bytes,
                font,
                size: sz,
                x: line.width,
                width: w,
                rise: rise_for(st),
                style: st,
                link,
            });
        }
        line.width += w;
    };

    for tok in toks {
        match tok {
            Tok::Break => {
                lines.push(Line::default());
                pending_space = None;
            }
            Tok::Space(st, link) => {
                if !lines.last().expect("non-empty").frags.is_empty() {
                    pending_space = Some((st, link));
                }
            }
            Tok::Word(bytes, st, link) => {
                let font = Font::for_style(st);
                let sz = size_for(st);
                let ww = font.measure(&bytes, sz);
                let line = lines.last_mut().expect("non-empty");
                let space_w = pending_space.as_ref().map_or(0.0, |(s, _)| {
                    Font::for_style(*s).measure(b" ", size_for(*s))
                });
                if !line.frags.is_empty() && line.width + space_w + ww > width {
                    lines.push(Line::default());
                    pending_space = None;
                }
                let line = lines.last_mut().expect("non-empty");
                if let Some((s, l)) = pending_space.take() {
                    push(line, b" ".to_vec(), s, l);
                }
                if ww <= width || !line.frags.is_empty() {
                    push(line, bytes, st, link);
                } else {
                    // A single word wider than the line: break it by glyph.
                    let mut chunk = Vec::new();
                    let mut cw = 0.0;
                    for b in bytes {
                        let gw = font.width(b) * sz / 1000.0;
                        if cw + gw > width && !chunk.is_empty() {
                            push(
                                lines.last_mut().expect("non-empty"),
                                std::mem::take(&mut chunk),
                                st,
                                link.clone(),
                            );
                            lines.push(Line::default());
                            cw = 0.0;
                        }
                        chunk.push(b);
                        cw += gw;
                    }
                    push(lines.last_mut().expect("non-empty"), chunk, st, link);
                }
            }
        }
    }
    if lines.len() > 1 && lines.last().is_some_and(|l| l.frags.is_empty()) {
        lines.pop();
    }
    lines
}

struct Layout {
    pages: Vec<Page>,
    y: f32,
    /// Vertical space requested before the next block, collapsed at page tops.
    gap: f32,
    /// A table took the page sideways; the next thing goes on an upright one.
    upright_next: bool,
}

impl Layout {
    fn new() -> Self {
        Layout {
            pages: vec![Page::new(PAGE_W, PAGE_H)],
            y: PAGE_H - MARGIN_TOP,
            gap: 0.0,
            upright_next: false,
        }
    }

    fn page(&mut self) -> &mut Page {
        self.pages.last_mut().expect("at least one page")
    }

    fn page_height(&self) -> f32 {
        self.pages.last().expect("at least one page").height
    }

    fn top(&self) -> f32 {
        self.page_height() - MARGIN_TOP
    }

    /// Start a page like the one before it, or a sideways or upright one.
    fn new_page_of(&mut self, width: f32, height: f32) {
        let page = self.page();
        if page.ops.is_empty() && page.images.is_empty() {
            page.width = width;
            page.height = height;
        } else {
            self.pages.push(Page::new(width, height));
        }
        self.y = self.top();
        self.gap = 0.0;
    }

    fn new_page(&mut self) {
        let (width, height) = {
            let page = self.pages.last().expect("at least one page");
            (page.width, page.height)
        };
        self.pages.push(Page::new(width, height));
        self.y = self.top();
        self.gap = 0.0;
    }

    fn at_top(&self) -> bool {
        self.y >= self.top() - 0.01
    }

    /// Make room for `h` points (plus any pending gap), breaking the page if needed.
    fn reserve(&mut self, h: f32) {
        if std::mem::take(&mut self.upright_next) {
            self.new_page_of(PAGE_W, PAGE_H);
        }
        let gap = if self.at_top() { 0.0 } else { self.gap };
        if self.y - gap - h < MARGIN_BOTTOM && !self.at_top() {
            self.new_page();
        } else {
            self.y -= gap;
        }
        self.gap = 0.0;
    }

    fn space(&mut self, pts: f32) {
        self.gap = self.gap.max(pts);
    }

    fn draw_line(&mut self, line: &Line, x: f32, baseline: f32, color: &str) {
        let page = self.pages.last_mut().expect("page");
        for f in &line.frags {
            let fx = x + f.x;
            let baseline = baseline + f.rise;
            if f.style.code && f.bytes.iter().any(|b| *b != b' ') {
                page.ops.push_str(&format!(
                    "{CODE_BG} rg {:.2} {:.2} {:.2} {:.2} re f\n",
                    fx - 1.0,
                    baseline - f.size * 0.25,
                    f.width + 2.0,
                    f.size * 1.15
                ));
            }
            let fill = if f.link.is_some() { LINK } else { color };
            page.ops.push_str(&format!(
                "BT /F{} {:.2} Tf {fill} rg {fx:.2} {baseline:.2} Td {} Tj ET\n",
                f.font.resource(),
                f.size,
                hex(&f.bytes)
            ));
            if f.link.is_some() || f.style.strike {
                let ly = if f.style.strike {
                    baseline + f.size * 0.3
                } else {
                    baseline - f.size * 0.12
                };
                let stroke = if f.link.is_some() { LINK } else { color };
                page.ops.push_str(&format!(
                    "{stroke} RG 0.6 w {fx:.2} {ly:.2} m {:.2} {ly:.2} l S\n",
                    fx + f.width
                ));
            }
            if let Some(url) = &f.link {
                page.links.push((
                    [
                        fx,
                        baseline - f.size * 0.3,
                        fx + f.width,
                        baseline + f.size * 0.9,
                    ],
                    url.clone(),
                ));
            }
        }
    }

    /// Lay out a paragraph. `marker` is drawn left of the first line (list bullets).
    #[allow(clippy::too_many_arguments)]
    fn paragraph(
        &mut self,
        inl: &[Span],
        x: f32,
        width: f32,
        size: f32,
        leading: f32,
        base: Style,
        color: &str,
        marker: Option<&str>,
        bar: Option<f32>,
    ) {
        let lines = wrap(inl, width, size, base);
        for (i, line) in lines.iter().enumerate() {
            self.reserve(leading);
            let baseline = self.y - leading * 0.78;
            if i == 0
                && let Some(m) = marker
            {
                let bytes = winansi(m);
                let mw = Font::Regular.measure(&bytes, size);
                self.page().ops.push_str(&format!(
                    "BT /F1 {size:.2} Tf {MUTED} rg {:.2} {baseline:.2} Td {} Tj ET\n",
                    x - mw - 6.0,
                    hex(&bytes)
                ));
            }
            if let Some(bx) = bar {
                let y = self.y;
                self.page().ops.push_str(&format!(
                    "{RULE} rg {bx:.2} {:.2} 2 {leading:.2} re f\n",
                    y - leading
                ));
            }
            self.draw_line(line, x, baseline, color);
            self.y -= leading;
        }
    }

    fn blocks(&mut self, blocks: &[Block], x: f32, width: f32, quote_bar: Option<f32>) {
        for b in blocks {
            self.block(b, x, width, quote_bar);
        }
    }

    fn block(&mut self, b: &Block, x: f32, width: f32, bar: Option<f32>) {
        match b {
            Block::Heading(level, inl) => {
                let (size, before) = match level {
                    1 => (21.0, 20.0),
                    2 => (16.0, 18.0),
                    3 => (13.0, 14.0),
                    4 => (11.5, 12.0),
                    _ => (10.5, 10.0),
                };
                let leading = size * 1.28;
                self.space(before);
                // Keep a heading with at least two lines of what follows.
                self.reserve(leading + BODY_LEADING * 2.0);
                let st = Style {
                    bold: true,
                    italic: *level >= 6,
                    ..Style::default()
                };
                self.paragraph(inl, x, width, size, leading, st, INK, None, bar);
                self.space(if *level <= 2 { 8.0 } else { 5.0 });
            }
            Block::Para(inl) => {
                self.paragraph(
                    inl,
                    x,
                    width,
                    BODY_SIZE,
                    BODY_LEADING,
                    Style::default(),
                    if bar.is_some() { MUTED } else { INK },
                    None,
                    bar,
                );
                self.space(8.0);
            }
            Block::List {
                ordered,
                start,
                items,
            } => {
                let indent = 18.0;
                for (i, item) in items.iter().enumerate() {
                    let marker = if *ordered {
                        format!("{}.", *start as usize + i)
                    } else {
                        "\u{2022}".to_string()
                    };
                    for (j, child) in item.iter().enumerate() {
                        match (j, child) {
                            (0, Block::Para(inl)) => {
                                self.paragraph(
                                    inl,
                                    x + indent,
                                    width - indent,
                                    BODY_SIZE,
                                    BODY_LEADING,
                                    Style::default(),
                                    INK,
                                    Some(&marker),
                                    bar,
                                );
                                self.space(3.0);
                            }
                            _ => self.block(child, x + indent, width - indent, bar),
                        }
                    }
                }
                self.space(8.0);
            }
            Block::Quote(inner) => {
                self.blocks(inner, x + 16.0, width - 16.0, Some(x + 2.0));
                self.space(8.0);
            }
            Block::Code(code) => {
                let pad = 8.0;
                let code = code.replace('\t', "    ");
                // Set smaller, down to a floor, so the longest line fits.
                let longest = code.lines().map(|l| l.chars().count()).max().unwrap_or(1);
                let fit = (width - 2.0 * pad) / (longest.max(1) as f32 * 0.6);
                let size = fit.clamp(CODE_FLOOR, CODE_SIZE);
                let leading = size * 1.4;
                let cols = ((width - 2.0 * pad) / (size * 0.6)).floor().max(10.0) as usize;
                let mut lines = Vec::new();
                for raw in code.lines() {
                    let chars: Vec<char> = raw.chars().collect();
                    if chars.is_empty() {
                        lines.push(String::new());
                    }
                    for chunk in chars.chunks(cols) {
                        lines.push(chunk.iter().collect());
                    }
                }
                self.space(4.0);
                for (i, text) in lines.iter().enumerate() {
                    let top_pad = if i == 0 { pad } else { 0.0 };
                    let bottom_pad = if i + 1 == lines.len() { pad } else { 0.0 };
                    let h = leading + top_pad + bottom_pad;
                    self.reserve(h);
                    let y = self.y;
                    self.page().ops.push_str(&format!(
                        "{CODE_BG} rg {x:.2} {:.2} {width:.2} {h:.2} re f\n",
                        y - h
                    ));
                    let baseline = y - top_pad - leading * 0.78;
                    self.page().ops.push_str(&format!(
                        "BT /F5 {size:.2} Tf {INK} rg {:.2} {baseline:.2} Td {} Tj ET\n",
                        x + pad,
                        hex(&winansi(text))
                    ));
                    self.y -= h;
                }
                self.space(10.0);
            }
            Block::Table(rows) => self.table(rows, x, width),
            Block::Rule => {
                self.space(8.0);
                self.reserve(8.0);
                let y = self.y - 4.0;
                self.page().ops.push_str(&format!(
                    "{RULE} RG 0.75 w {x:.2} {y:.2} m {:.2} {y:.2} l S\n",
                    x + width
                ));
                self.y -= 8.0;
                self.space(8.0);
            }
        }
    }

    fn table(&mut self, rows: &[Vec<Vec<Span>>], x: f32, width: f32) {
        let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
        if cols == 0 {
            return;
        }
        let measured = measure_columns(rows, cols);
        let grid = Grid::choose(&measured, x, width);

        let header = grid.layout_row(0, &rows[0]);
        let first_data_lines = rows
            .get(1)
            .map_or(0, |r| grid.layout_row(1, r).lines().min(2));
        self.space(4.0);
        if grid.sideways {
            self.new_page_of(PAGE_H, PAGE_W);
        }
        // A header with nothing under it is no use at the foot of a page.
        self.reserve(header.height(&grid) + first_data_lines as f32 * grid.leading);
        for (r, row) in rows.iter().enumerate() {
            let cells = if r == 0 {
                header.clone()
            } else {
                grid.layout_row(r, row)
            };
            self.draw_row_over_pages(&cells, &header, &grid, r == 0);
        }
        self.space(10.0);
        self.upright_next = grid.sideways;
    }

    /// Draw a row, carrying on at the top of the next page (under the header
    /// again) if it is too tall for what is left of this one.
    fn draw_row_over_pages(
        &mut self,
        cells: &RowLines,
        header: &RowLines,
        grid: &Grid,
        is_header: bool,
    ) {
        let mut from = 0;
        loop {
            let left = cells.lines() - from;
            let room = self.y - MARGIN_BOTTOM - 2.0 * grid.pad;
            let fit = (room / grid.leading).floor().max(0.0) as usize;
            if fit >= left {
                self.draw_row(cells, from..cells.lines(), grid, is_header);
                return;
            }
            // Not even two lines (or one, if that is all there is) fit.
            if fit < left.min(2) && !self.at_top() {
                self.new_page();
                self.draw_row(header, 0..header.lines(), grid, true);
                continue;
            }
            let take = fit.max(1);
            self.draw_row(cells, from..from + take, grid, is_header);
            from += take;
            self.new_page();
            self.draw_row(header, 0..header.lines(), grid, true);
        }
    }

    fn draw_row(
        &mut self,
        cells: &RowLines,
        lines: std::ops::Range<usize>,
        grid: &Grid,
        header: bool,
    ) {
        let (x, pad, leading) = (grid.x, grid.pad, grid.leading);
        let h = lines.len() as f32 * leading + 2.0 * pad;
        self.reserve(h);
        let y = self.y;
        if header {
            self.page().ops.push_str(&format!(
                "{CODE_BG} rg {x:.2} {:.2} {:.2} {h:.2} re f\n",
                y - h,
                grid.width()
            ));
        }
        let mut cx = x;
        for (c, cell) in cells.0.iter().enumerate() {
            for (i, line) in cell.iter().skip(lines.start).take(lines.len()).enumerate() {
                let baseline = y - pad - leading * i as f32 - leading * 0.78;
                self.draw_line(line, cx + pad, baseline, INK);
            }
            cx += grid.widths[c] + 2.0 * pad;
        }
        let by = y - h;
        let table_w = grid.width();
        self.page().ops.push_str(&format!(
            "{RULE} RG 0.5 w {x:.2} {by:.2} m {:.2} {by:.2} l S\n",
            x + table_w
        ));
        if header {
            self.page().ops.push_str(&format!(
                "{RULE} RG 0.5 w {x:.2} {y:.2} m {:.2} {y:.2} l S\n",
                x + table_w
            ));
        }
        self.y -= h;
    }
}

// ── Tables ──────────────────────────────────────────────

const TABLE_SIZE: f32 = 9.5;
const TABLE_FLOOR: f32 = 6.0;
const TABLE_LEADING: f32 = 13.0;
const TABLE_PAD: f32 = 5.0;

/// The widths of a table's columns at the usual size: as wide as their
/// longest line (natural) and as narrow as their longest word (minimum).
struct Measured {
    natural: Vec<f32>,
    minimum: Vec<f32>,
}

fn measure_columns(rows: &[Vec<Vec<Span>>], cols: usize) -> Measured {
    let mut natural = vec![0.0f32; cols];
    let mut minimum = vec![0.0f32; cols];
    for (r, row) in rows.iter().enumerate() {
        let base = Style {
            bold: r == 0,
            ..Style::default()
        };
        for (c, cell) in row.iter().enumerate() {
            let line = wrap(cell, f32::MAX, TABLE_SIZE, base);
            let nat = line.iter().map(|l| l.width).fold(0.0, f32::max);
            natural[c] = natural[c].max(nat);
            for span in cell {
                let font = Font::for_style(Style {
                    bold: span.style.bold || base.bold,
                    ..span.style
                });
                for w in span.text.split_whitespace() {
                    minimum[c] = minimum[c].max(font.measure(&winansi(w), TABLE_SIZE));
                }
            }
        }
    }
    Measured { natural, minimum }
}

/// Where a table goes: its type size, column widths and whether it needs the
/// page turned sideways.
struct Grid {
    x: f32,
    size: f32,
    pad: f32,
    leading: f32,
    widths: Vec<f32>,
    sideways: bool,
}

/// One row laid out: for each column, its lines.
#[derive(Clone)]
struct RowLines(Vec<Vec<Line>>);

impl RowLines {
    fn lines(&self) -> usize {
        self.0.iter().map(Vec::len).max().unwrap_or(1).max(1)
    }

    fn height(&self, grid: &Grid) -> f32 {
        self.lines() as f32 * grid.leading + 2.0 * grid.pad
    }
}

impl Grid {
    fn width(&self) -> f32 {
        self.widths.iter().sum::<f32>() + 2.0 * self.pad * self.widths.len() as f32
    }

    fn layout_row(&self, r: usize, row: &[Vec<Span>]) -> RowLines {
        let base = Style {
            bold: r == 0,
            ..Style::default()
        };
        let empty = Vec::new();
        RowLines(
            (0..self.widths.len())
                .map(|c| {
                    wrap(
                        row.get(c).unwrap_or(&empty),
                        self.widths[c],
                        self.size,
                        base,
                    )
                })
                .collect(),
        )
    }

    /// The largest size from the usual one down to a floor at which the
    /// words fit their columns, trying the page upright, then sideways. A
    /// table that fits neither way is set at the floor with its longest
    /// words broken, and shrunk further only so that every column is as
    /// wide as a letter.
    fn choose(measured: &Measured, x: f32, width: f32) -> Grid {
        let cols = measured.natural.len();
        let sideways_extra = PAGE_H - PAGE_W;
        let grid_at = |size: f32, sideways: bool, widths: Vec<f32>| Grid {
            x,
            size,
            pad: TABLE_PAD * size / TABLE_SIZE,
            leading: TABLE_LEADING * size / TABLE_SIZE,
            widths,
            sideways,
        };
        for sideways in [false, true] {
            let room = width + if sideways { sideways_extra } else { 0.0 };
            let mut size = TABLE_SIZE;
            while size >= TABLE_FLOOR - 0.01 {
                let k = size / TABLE_SIZE;
                let pad = TABLE_PAD * k;
                let avail = room - 2.0 * pad * cols as f32;
                let minimum: Vec<f32> = measured.minimum.iter().map(|m| m * k).collect();
                if minimum.iter().sum::<f32>() <= avail {
                    let natural: Vec<f32> = measured.natural.iter().map(|n| n * k).collect();
                    let widths = share_out(&natural, &minimum, avail);
                    return grid_at(size, sideways, widths);
                }
                size -= 0.5;
            }
        }
        // Sideways, at the floor, breaking what is longer than its share.
        let mut size = TABLE_FLOOR;
        let room = width + sideways_extra;
        loop {
            let k = size / TABLE_SIZE;
            let pad = TABLE_PAD * k;
            let avail = room - 2.0 * pad * cols as f32;
            if avail / cols as f32 >= size || size < 2.0 {
                let minimum: Vec<f32> = measured.minimum.iter().map(|m| m * k).collect();
                let widths = water_fill(&minimum, avail.max(0.0));
                return grid_at(size, true, widths);
            }
            size *= 0.9;
        }
    }
}

/// Column widths for a table that fits: the natural ones if they all fit,
/// otherwise each column's minimum and a share of what is left over.
fn share_out(natural: &[f32], minimum: &[f32], avail: f32) -> Vec<f32> {
    if natural.iter().sum::<f32>() <= avail {
        return natural.to_vec();
    }
    let extra = (avail - minimum.iter().sum::<f32>()).max(0.0);
    let flex: f32 = natural
        .iter()
        .zip(minimum)
        .map(|(n, m)| (n - m).max(0.0))
        .sum::<f32>()
        .max(1.0);
    natural
        .iter()
        .zip(minimum)
        .map(|(n, m)| m + extra * (n - m).max(0.0) / flex)
        .collect()
}

/// Widths that sum to `avail`, giving narrow columns what they ask for and
/// splitting the rest evenly between the wide ones.
fn water_fill(wanted: &[f32], avail: f32) -> Vec<f32> {
    let mut order: Vec<usize> = (0..wanted.len()).collect();
    order.sort_by(|a, b| wanted[*a].total_cmp(&wanted[*b]));
    let mut widths = vec![0.0; wanted.len()];
    let mut left = avail;
    for (done, &i) in order.iter().enumerate() {
        let share = left / (wanted.len() - done) as f32;
        widths[i] = wanted[i].min(share);
        left -= widths[i];
    }
    widths
}

pub fn render_doc(doc: &Doc, notes: &mut Vec<String>) -> Result<Vec<u8>, String> {
    let mut doc = doc.clone();
    let needs = survey(&mut doc);
    if !needs.scripts.is_empty() {
        return Err(refusal(&needs.scripts));
    }
    notes.extend(letter_notes(&needs));
    let mut layout = Layout::new();
    layout.blocks(&doc.blocks, MARGIN_X, CONTENT_W, None);
    let total = layout.pages.len();
    if total > 1 {
        for (i, page) in layout.pages.iter_mut().enumerate() {
            let label = winansi(&format!("{} / {total}", i + 1));
            let w = Font::Regular.measure(&label, 8.0);
            page.ops.push_str(&format!(
                "BT /F1 8 Tf {MUTED} rg {:.2} {:.2} Td {} Tj ET\n",
                (page.width - w) / 2.0,
                MARGIN_BOTTOM / 2.0,
                hex(&label)
            ));
        }
    }
    Ok(assemble(layout.pages, doc.title().as_deref()))
}

// ── Image pages ─────────────────────────────────────────

pub enum ImageData {
    /// JPEG data embedded as it is (DCTDecode); `components` is 1 or 3. `icc`
    /// is there when the colours are not sRGB.
    Jpeg {
        data: Vec<u8>,
        components: u8,
        icc: Option<Vec<u8>>,
    },
    /// Raw 8-bit RGB with optional 8-bit alpha, Flate-compressed.
    Rgb {
        rgb: Vec<u8>,
        alpha: Option<Vec<u8>>,
    },
}

/// One A4 page per image, oriented to match, scaled to fit the margins but
/// never enlarged past its natural size at 96 DPI.
pub struct ImagePages {
    b: Builder,
    catalog: usize,
    pages: usize,
    kids: Vec<usize>,
}

impl ImagePages {
    pub fn new() -> Self {
        let mut b = Builder::new();
        let catalog = b.reserve();
        let pages = b.reserve();
        ImagePages {
            b,
            catalog,
            pages,
            kids: Vec::new(),
        }
    }

    pub fn add(&mut self, width: u32, height: u32, data: ImageData) {
        let landscape = width > height;
        let (pw, ph) = if landscape {
            (PAGE_H, PAGE_W)
        } else {
            (PAGE_W, PAGE_H)
        };
        let margin = 36.0;
        let natural = (width as f32 * 0.75, height as f32 * 0.75);
        let scale = ((pw - 2.0 * margin) / natural.0)
            .min((ph - 2.0 * margin) / natural.1)
            .min(1.0);
        let (dw, dh) = (natural.0 * scale, natural.1 * scale);
        let (dx, dy) = ((pw - dw) / 2.0, (ph - dh) / 2.0);

        let (b, pages_id) = (&mut self.b, self.pages);
        let image = match data {
            ImageData::Jpeg {
                data,
                components,
                icc,
            } => {
                let device = if components == 1 {
                    "/DeviceGray"
                } else {
                    "/DeviceRGB"
                };
                let cs = match icc {
                    Some(icc) => {
                        let profile =
                            b.stream(&format!("/N {components} /Alternate {device}"), &icc, true);
                        format!("[/ICCBased {profile} 0 R]")
                    }
                    None => device.to_string(),
                };
                b.stream(
                &format!(
                    "/Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace {cs} /BitsPerComponent 8 /Filter /DCTDecode"
                ),
                &data,
                false,
            )
            }
            ImageData::Rgb { rgb, alpha } => {
                let smask = alpha.map(|a| {
                b.stream(
                    &format!(
                        "/Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace /DeviceGray /BitsPerComponent 8"
                    ),
                    &a,
                    true,
                )
            });
                let smask = smask.map_or(String::new(), |id| format!(" /SMask {id} 0 R"));
                b.stream(
                &format!(
                    "/Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace /DeviceRGB /BitsPerComponent 8{smask}"
                ),
                &rgb,
                true,
            )
            }
        };
        let ops = format!("q {dw:.2} 0 0 {dh:.2} {dx:.2} {dy:.2} cm /Im1 Do Q\n");
        let content = b.stream("", ops.as_bytes(), true);
        let page = b.add(format!(
        "<< /Type /Page /Parent {pages_id} 0 R /MediaBox [0 0 {pw:.2} {ph:.2}] /Contents {content} 0 R /Resources << /XObject << /Im1 {image} 0 R >> >> >>"
    ));
        self.kids.push(page);
    }

    pub fn finish(mut self) -> Vec<u8> {
        let kids: String = self.kids.iter().map(|k| format!("{k} 0 R ")).collect();
        self.b.set(
            self.pages,
            format!(
                "<< /Type /Pages /Kids [{kids}] /Count {} >>",
                self.kids.len()
            )
            .into_bytes(),
        );
        self.b.set(
            self.catalog,
            format!("<< /Type /Catalog /Pages {} 0 R >>", self.pages).into_bytes(),
        );
        let info = self
            .b
            .add(format!("<< /Producer {} >>", text_string("Transfigure")));
        self.b.finish(self.catalog, info)
    }
}

mod metrics {
    //! Advance widths (1/1000 em) for WinAnsi codes 32–255, taken from
    //! Liberation Sans, which is metric-compatible with Helvetica. Zero marks
    //! codes the encoding leaves undefined.
    pub const HELVETICA: [u16; 224] = [
        278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556,
        556, 556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722,
        722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722,
        667, 944, 667, 667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556, 556, 278, 556,
        556, 222, 222, 500, 222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500,
        500, 334, 260, 334, 584, 0, 556, 0, 222, 556, 333, 1000, 556, 556, 333, 1000, 667, 333,
        1000, 0, 611, 0, 0, 222, 222, 333, 333, 350, 556, 1000, 333, 1000, 500, 333, 944, 0, 500,
        667, 278, 333, 556, 556, 556, 556, 260, 556, 333, 737, 370, 556, 584, 333, 737, 552, 400,
        549, 333, 333, 333, 576, 537, 333, 333, 333, 365, 556, 834, 834, 834, 611, 667, 667, 667,
        667, 667, 667, 1000, 722, 667, 667, 667, 667, 278, 278, 278, 278, 722, 722, 778, 778, 778,
        778, 778, 584, 778, 722, 722, 722, 722, 667, 667, 611, 556, 556, 556, 556, 556, 556, 889,
        500, 556, 556, 556, 556, 278, 278, 278, 278, 556, 556, 556, 556, 556, 556, 556, 549, 611,
        556, 556, 556, 556, 500, 556, 500,
    ];
    pub const HELVETICA_BOLD: [u16; 224] = [
        278, 333, 474, 556, 556, 889, 722, 238, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556,
        556, 556, 556, 556, 556, 556, 556, 556, 333, 333, 584, 584, 584, 611, 975, 722, 722, 722,
        722, 667, 611, 778, 722, 278, 556, 722, 611, 833, 722, 778, 667, 778, 722, 667, 611, 722,
        667, 944, 667, 667, 611, 333, 278, 333, 584, 556, 333, 556, 611, 556, 611, 556, 333, 611,
        611, 278, 278, 556, 278, 889, 611, 611, 611, 611, 389, 556, 333, 611, 556, 778, 556, 556,
        500, 389, 280, 389, 584, 0, 556, 0, 278, 556, 500, 1000, 556, 556, 333, 1000, 667, 333,
        1000, 0, 611, 0, 0, 278, 278, 500, 500, 350, 556, 1000, 333, 1000, 556, 333, 944, 0, 500,
        667, 278, 333, 556, 556, 556, 556, 280, 556, 333, 737, 370, 556, 584, 333, 737, 552, 400,
        549, 333, 333, 333, 576, 556, 333, 333, 333, 365, 556, 834, 834, 834, 611, 722, 722, 722,
        722, 722, 722, 1000, 722, 667, 667, 667, 667, 278, 278, 278, 278, 722, 722, 778, 778, 778,
        778, 778, 584, 778, 722, 722, 722, 722, 667, 667, 611, 556, 556, 556, 556, 556, 556, 889,
        556, 556, 556, 556, 556, 278, 278, 278, 278, 611, 611, 611, 611, 611, 611, 611, 549, 611,
        611, 611, 611, 611, 556, 611, 556,
    ];
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn winansi_maps_typography_and_strips_accents() {
        assert_eq!(winansi("é—“x”"), vec![0xe9, 0x97, 0x93, b'x', 0x94]);
        assert_eq!(winansi("č ł"), b"c l".to_vec());
        assert_eq!(winansi("a→b"), b"a->b".to_vec());
    }

    #[test]
    fn wrap_respects_width() {
        let text = "word ".repeat(200);
        let lines = wrap(&[Span::plain(text)], 200.0, 10.0, Style::default());
        assert!(lines.len() > 10);
        assert!(lines.iter().all(|l| l.width <= 200.01));
    }

    #[test]
    fn long_word_is_split() {
        let lines = wrap(
            &[Span::plain("x".repeat(500))],
            100.0,
            10.0,
            Style::default(),
        );
        assert!(lines.len() > 1);
        assert!(lines.iter().all(|l| l.width <= 100.01));
    }
}

//! A small document model shared by every document format.
//!
//! Each input format has a reader that produces a [`Doc`], and each output
//! format has a writer that consumes one, so any document input converts to
//! any document output with the same structure preserved: headings,
//! paragraphs, emphasis, links, lists, quotes, code and tables.

mod docx;
mod html;
mod html_prep;
mod markdown;
mod odt;
mod pdf_in;
mod rtf;
mod safe;
mod text;

use crate::{Output, text_in};

/// Inline formatting for a run of text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub strike: bool,
    pub sup: bool,
    pub sub: bool,
}

/// A run of text with one style. A `"\n"` span is a hard line break.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub text: String,
    pub style: Style,
    pub link: Option<String>,
}

impl Span {
    pub fn plain(text: impl Into<String>) -> Self {
        Span {
            text: text.into(),
            style: Style::default(),
            link: None,
        }
    }

    pub fn line_break() -> Self {
        Span::plain("\n")
    }

    pub fn is_break(&self) -> bool {
        self.text == "\n"
    }
}

pub type Inlines = Vec<Span>;

const SUPERSCRIPTS: &str = "0⁰1¹2²3³4⁴5⁵6⁶7⁷8⁸9⁹+⁺-⁻−⁻=⁼(⁽)⁾aᵃbᵇcᶜdᵈeᵉfᶠgᵍhʰiⁱjʲkᵏlˡmᵐnⁿoᵒpᵖrʳsˢtᵗuᵘvᵛwʷxˣyʸzᶻAᴬBᴮDᴰEᴱGᴳHᴴIᴵJᴶKᴷLᴸMᴹNᴺOᴼPᴾRᴿTᵀUᵁVⱽWᵂ";
const SUBSCRIPTS: &str = "0₀1₁2₂3₃4₄5₅6₆7₇8₈9₉+₊-₋−₋=₌(₍)₎aₐeₑhₕiᵢjⱼkₖlₗmₘnₙoₒpₚrᵣsₛtₜuᵤvᵥxₓ";

/// Raised or lowered text for a medium with no such thing: Unicode
/// superscripts or subscripts when every character has one (10⁶), otherwise
/// a caret or underscore (10^6 becomes `a^(b c)` when it is not a word).
pub fn script_text(text: &str, raised: bool) -> String {
    let table: Vec<char> = if raised { SUPERSCRIPTS } else { SUBSCRIPTS }
        .chars()
        .collect();
    let mapped: Option<String> = text
        .chars()
        .map(|c| {
            table
                .chunks(2)
                .find(|pair| pair[0] == c)
                .map(|pair| pair[1])
        })
        .collect();
    if let Some(mapped) = mapped.filter(|m| !m.is_empty()) {
        return mapped;
    }
    let mark = if raised { '^' } else { '_' };
    if !text.is_empty() && text.chars().all(char::is_alphanumeric) {
        format!("{mark}{text}")
    } else if text.trim().is_empty() {
        text.to_string()
    } else {
        format!("{mark}({text})")
    }
}

/// What a reader had to leave out of a document, counted so that one plain
/// sentence per kind can say so.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Omitted {
    pub pictures: usize,
    pub equations: usize,
    pub text_boxes: usize,
    pub objects: usize,
}

impl Omitted {
    pub fn report(self, notes: &mut Vec<String>) {
        let kinds = [
            (self.pictures, "picture", "pictures"),
            (self.equations, "equation", "equations"),
            (self.text_boxes, "text box", "text boxes"),
            (self.objects, "embedded object", "embedded objects"),
        ];
        for (count, one, many) in kinds {
            match count {
                0 => {}
                1 => notes.push(format!("1 {one} in this document was left out.")),
                n => notes.push(format!("{n} {many} in this document were left out.")),
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Heading(u8, Inlines),
    Para(Inlines),
    List {
        ordered: bool,
        start: u32,
        items: Vec<Vec<Block>>,
    },
    Quote(Vec<Block>),
    Code(String),
    /// First row is the header.
    Table(Vec<Vec<Inlines>>),
    Rule,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Doc {
    pub blocks: Vec<Block>,
}

impl Doc {
    /// Text of the first heading, used as a document title.
    pub fn title(&self) -> Option<String> {
        self.blocks.iter().find_map(|b| match b {
            Block::Heading(_, inl) => Some(plain_text(inl)),
            _ => None,
        })
    }
}

impl Doc {
    /// Visit every piece of text that will be written: runs, code, cells.
    pub fn for_each_text_mut(&mut self, f: &mut dyn FnMut(&mut String)) {
        blocks_text_mut(&mut self.blocks, f);
    }

    pub fn for_each_span_mut(&mut self, f: &mut dyn FnMut(&mut Span)) {
        blocks_spans_mut(&mut self.blocks, f);
    }
}

fn blocks_text_mut(blocks: &mut [Block], f: &mut dyn FnMut(&mut String)) {
    for block in blocks {
        match block {
            Block::Heading(_, inlines) | Block::Para(inlines) => spans_text_mut(inlines, f),
            Block::List { items, .. } => {
                for item in items {
                    blocks_text_mut(item, f);
                }
            }
            Block::Quote(inner) => blocks_text_mut(inner, f),
            Block::Code(code) => f(code),
            Block::Table(rows) => {
                for cell in rows.iter_mut().flatten() {
                    spans_text_mut(cell, f);
                }
            }
            Block::Rule => {}
        }
    }
}

fn blocks_spans_mut(blocks: &mut [Block], f: &mut dyn FnMut(&mut Span)) {
    for block in blocks {
        match block {
            Block::Heading(_, inlines) | Block::Para(inlines) => {
                inlines.iter_mut().for_each(&mut *f)
            }
            Block::List { items, .. } => {
                for item in items {
                    blocks_spans_mut(item, f);
                }
            }
            Block::Quote(inner) => blocks_spans_mut(inner, f),
            Block::Table(rows) => rows.iter_mut().flatten().flatten().for_each(&mut *f),
            Block::Code(_) | Block::Rule => {}
        }
    }
}

fn spans_text_mut(spans: &mut [Span], f: &mut dyn FnMut(&mut String)) {
    for span in spans {
        f(&mut span.text);
    }
}

/// Footnotes and endnotes, numbered in the order they are referenced, to be
/// listed under a "Notes" heading at the end of the document.
#[derive(Default)]
pub(super) struct NoteList {
    bodies: Vec<Vec<Block>>,
}

impl NoteList {
    /// Keep a note and return the marker that stands for it in the text.
    pub fn add(&mut self, body: Vec<Block>) -> String {
        self.bodies.push(body);
        format!("[{}]", self.bodies.len())
    }

    pub fn append_to(self, blocks: &mut Vec<Block>) {
        if self.bodies.is_empty() {
            return;
        }
        blocks.push(Block::Heading(2, vec![Span::plain("Notes")]));
        blocks.push(Block::List {
            ordered: true,
            start: 1,
            items: self.bodies,
        });
    }
}

/// The address in a `HYPERLINK "…"` field instruction. Links to somewhere
/// inside the document (`\l`) have no address to keep.
pub(super) fn hyperlink_target(instruction: &str) -> Option<String> {
    let rest = instruction.trim().strip_prefix("HYPERLINK")?;
    if rest.contains("\\l ") || rest.contains("\\l\"") {
        return None;
    }
    let rest = rest.trim_start();
    let target = match rest.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next()?,
        None => rest.split_whitespace().next()?,
    };
    (!target.is_empty() && !target.starts_with('\\')).then(|| target.to_string())
}

/// Concatenated text of some inlines, with line breaks as spaces.
pub fn plain_text(inlines: &[Span]) -> String {
    let mut s = String::new();
    for span in inlines {
        if span.is_break() {
            s.push(' ');
        } else {
            s.push_str(&span.text);
        }
    }
    s
}

/// Append text to an inline list, merging with the previous span when the
/// formatting matches so writers don't emit needless markup boundaries.
pub fn push_text(out: &mut Inlines, text: &str, style: Style, link: Option<&str>) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = out.last_mut()
        && !last.is_break()
        && text != "\n"
        && last.style == style
        && last.link.as_deref() == link
    {
        last.text.push_str(text);
        return;
    }
    out.push(Span {
        text: text.to_string(),
        style,
        link: link.map(str::to_string),
    });
}

/// Collapse runs of whitespace (as HTML/XML sources contain) and trim the ends
/// of a paragraph, keeping hard line breaks.
pub fn normalize_inlines(inlines: Inlines) -> Inlines {
    let mut out: Inlines = Vec::new();
    let mut prev_space = true;
    for mut span in inlines {
        if span.is_break() {
            if let Some(last) = out.last_mut() {
                let t = last.text.trim_end().to_string();
                last.text = t;
            }
            out.push(span);
            prev_space = true;
            continue;
        }
        if span.style.code {
            prev_space = span.text.ends_with(' ');
            out.push(span);
            continue;
        }
        let mut t = String::with_capacity(span.text.len());
        for c in span.text.chars() {
            if c.is_whitespace() && c != '\u{a0}' {
                if !prev_space {
                    t.push(' ');
                }
                prev_space = true;
            } else {
                t.push(c);
                prev_space = false;
            }
        }
        span.text = t;
        if !span.text.is_empty() {
            out.push(span);
        }
    }
    while out.last().is_some_and(|s| s.is_break()) {
        out.pop();
    }
    if let Some(last) = out.last_mut()
        && !last.style.code
    {
        let t = last.text.trim_end().to_string();
        last.text = t;
    }
    out.retain(|s| !s.text.is_empty());
    out
}

// ── Readers ─────────────────────────────────────────────

/// Read a document, adding to `notes` whatever the reader had to guess or
/// leave behind.
pub fn read(input: &[u8], from: &str, notes: &mut Vec<String>) -> Result<Doc, String> {
    let mut doc = read_format(input, from, notes)?;
    safe::doc(&mut doc, notes);
    // Headings are bold by definition; explicit bold on them (common in word
    // processor output) would only add noise like `# **Title**`.
    for b in &mut doc.blocks {
        if let Block::Heading(_, inl) = b {
            for s in inl.iter_mut() {
                s.style.bold = false;
            }
            let merged = std::mem::take(inl);
            for s in merged {
                push_text(inl, &s.text, s.style, s.link.as_deref());
            }
        }
    }
    Ok(doc)
}

fn text_of(input: &[u8], from: &str, notes: &mut Vec<String>) -> Result<String, String> {
    let label = (from == "html").then(|| text_in::declared(input)).flatten();
    let (text, note) = text_in::decode(input, label.as_deref())?;
    notes.extend(note);
    Ok(text)
}

/// Read with a tally of what is left out, and say so in `notes`.
fn counted(notes: &mut Vec<String>, read: impl FnOnce(&mut Omitted) -> Doc) -> Doc {
    let mut omitted = Omitted::default();
    let doc = read(&mut omitted);
    omitted.report(notes);
    doc
}

fn read_format(input: &[u8], from: &str, notes: &mut Vec<String>) -> Result<Doc, String> {
    match from {
        "md" => {
            let text = text_of(input, from, notes)?;
            Ok(counted(notes, |omitted| {
                markdown::read_counting(&text, omitted)
            }))
        }
        "html" => {
            let text = text_of(input, from, notes)?;
            Ok(counted(notes, |omitted| html::read(&text, omitted)))
        }
        "txt" => Ok(text::read(&text_of(input, from, notes)?)),
        "docx" => docx::read(input, notes),
        "odt" => odt::read(input, notes),
        "rtf" => rtf::read(input, notes),
        "pdf" => pdf_in::read(input, notes),
        _ => Err(format!("Unsupported document format: {from}")),
    }
}

// ── Writers ─────────────────────────────────────────────

pub fn write(doc: &Doc, to: &str, notes: &mut Vec<String>) -> Result<Vec<u8>, String> {
    match to {
        "md" => Ok(markdown::write(doc).into_bytes()),
        "html" => Ok(html::write(doc).into_bytes()),
        "txt" => Ok(text::write(doc).into_bytes()),
        "docx" => docx::write(doc),
        "pdf" => crate::pdf::render_doc(doc, notes),
        _ => Err(format!("Unsupported document output: {to}")),
    }
}

/// Convert between document formats. A few pairs take a more direct route
/// than the shared model because a dedicated library does better.
pub fn convert(input: &[u8], from: &str, to: &str) -> Result<Output, String> {
    let mut notes = Vec::new();
    let data = match (from, to) {
        // comrak renders every Markdown feature (footnotes, images, raw HTML).
        ("md", "html") => {
            markdown::to_html(&text_of(input, from, &mut notes)?, &mut notes).into_bytes()
        }
        // htmd handles arbitrary real-world HTML better than a round trip.
        ("html", "md") => {
            let clean = safe::html(&text_of(input, from, &mut notes)?, &mut notes);
            html::to_markdown(&clean).into_bytes()
        }
        _ => {
            let doc = read(input, from, &mut notes)?;
            write(&doc, to, &mut notes)?
        }
    };
    Ok(Output::from(data).notes(notes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_text_merges_same_style() {
        let mut v = Vec::new();
        push_text(&mut v, "a", Style::default(), None);
        push_text(&mut v, "b", Style::default(), None);
        push_text(
            &mut v,
            "c",
            Style {
                bold: true,
                ..Style::default()
            },
            None,
        );
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].text, "ab");
    }

    #[test]
    fn normalize_collapses_whitespace() {
        let v = normalize_inlines(vec![Span::plain("  a \n  b  "), Span::plain(" c ")]);
        assert_eq!(plain_text(&v), "a b c");
    }
}

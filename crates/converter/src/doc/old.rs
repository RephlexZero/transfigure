//! The simple document the present readers and writers share. It holds less
//! than `model::Doc`, which takes its place one format at a time.

use formats::{Code, Note, Report};

use super::model;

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
    pub fn report(self, report: &mut Report) {
        if self.pictures > 0 {
            report.note(Note::of(Code::PicturesDropped, self.pictures, [""]));
        }
        let kinds = [
            (self.equations, "equation", "equations"),
            (self.text_boxes, "text box", "text boxes"),
            (self.objects, "embedded object", "embedded objects"),
        ];
        let named: Vec<String> = kinds
            .into_iter()
            .filter(|(count, ..)| *count > 0)
            .map(|(count, one, many)| format!("{count} {}", if count == 1 { one } else { many }))
            .collect();
        if !named.is_empty() {
            report.note(Note::of(Code::ObjectsDropped, named.len(), named));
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
pub struct NoteList {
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
pub fn hyperlink_target(instruction: &str) -> Option<String> {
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

// ── To and from the full model ──────────────────────────

fn to_inline(span: &Span) -> model::Inline {
    if span.is_break() {
        return model::Inline::Break;
    }
    model::Inline::Text {
        text: span.text.clone(),
        style: model::Style {
            bold: span.style.bold,
            italic: span.style.italic,
            strike: span.style.strike,
            code: span.style.code,
            shift: match (span.style.sup, span.style.sub) {
                (true, _) => model::Shift::Super,
                (_, true) => model::Shift::Sub,
                _ => model::Shift::None,
            },
            ..model::Style::default()
        },
        link: span.link.clone(),
    }
}

fn to_para(inlines: &[Span]) -> model::Para {
    model::Para {
        inlines: inlines.iter().map(to_inline).collect(),
        ..model::Para::default()
    }
}

fn to_block(block: &Block) -> model::Block {
    match block {
        Block::Heading(level, inlines) => model::Block::Heading {
            level: *level,
            para: to_para(inlines),
        },
        Block::Para(inlines) => model::Block::Para(to_para(inlines)),
        Block::List {
            ordered,
            start,
            items,
        } => model::Block::List(model::List {
            marks: if *ordered {
                model::Marks::Decimal
            } else {
                model::Marks::Bullet
            },
            start: *start,
            items: items
                .iter()
                .map(|item| item.iter().map(to_block).collect())
                .collect(),
        }),
        Block::Quote(inner) => model::Block::Quote(inner.iter().map(to_block).collect()),
        Block::Code(text) => model::Block::Code {
            language: None,
            text: text.clone(),
        },
        Block::Table(rows) => model::Block::Table(model::Table {
            widths: Vec::new(),
            header_rows: 1,
            rows: rows
                .iter()
                .map(|row| {
                    row.iter()
                        .map(|cell| model::Cell {
                            blocks: vec![model::Block::Para(to_para(cell))],
                            ..model::Cell::default()
                        })
                        .collect()
                })
                .collect(),
        }),
        Block::Rule => model::Block::Rule,
    }
}

fn from_para(para: &model::Para) -> Inlines {
    para.inlines
        .iter()
        .filter_map(|inline| match inline {
            model::Inline::Text { text, style, link } => Some(Span {
                text: text.clone(),
                style: Style {
                    bold: style.bold,
                    italic: style.italic,
                    code: style.code,
                    strike: style.strike,
                    sup: style.shift == model::Shift::Super,
                    sub: style.shift == model::Shift::Sub,
                },
                link: link.clone(),
            }),
            model::Inline::Maths(text) => Some(Span::plain(text.clone())),
            model::Inline::Note(at) => Some(Span::plain(format!("[{}]", at + 1))),
            model::Inline::Break => Some(Span::line_break()),
            model::Inline::Picture(_) => None,
        })
        .collect()
}

fn from_blocks(blocks: &[model::Block]) -> Vec<Block> {
    blocks.iter().filter_map(from_block).collect()
}

fn from_block(block: &model::Block) -> Option<Block> {
    Some(match block {
        model::Block::Heading { level, para } => Block::Heading(*level, from_para(para)),
        model::Block::Para(para) => Block::Para(from_para(para)),
        model::Block::List(list) => Block::List {
            ordered: list.marks != model::Marks::Bullet,
            start: list.start,
            items: list.items.iter().map(|item| from_blocks(item)).collect(),
        },
        model::Block::Quote(inner) => Block::Quote(from_blocks(inner)),
        model::Block::Code { text, .. } => Block::Code(text.clone()),
        model::Block::Table(table) => Block::Table(
            table
                .rows
                .iter()
                .map(|row| row.iter().map(from_cell).collect())
                .collect(),
        ),
        model::Block::Rule => Block::Rule,
        model::Block::PageBreak => return None,
    })
}

fn from_cell(cell: &model::Cell) -> Inlines {
    let mut out = Inlines::new();
    for block in &cell.blocks {
        if let model::Block::Para(para) | model::Block::Heading { para, .. } = block {
            if !out.is_empty() {
                out.push(Span::line_break());
            }
            out.extend(from_para(para));
        }
    }
    out
}

impl From<&Doc> for model::Doc {
    fn from(doc: &Doc) -> Self {
        model::Doc {
            blocks: doc.blocks.iter().map(to_block).collect(),
            ..model::Doc::default()
        }
    }
}

impl From<&model::Doc> for Doc {
    fn from(doc: &model::Doc) -> Self {
        let mut blocks = from_blocks(&doc.blocks);
        let mut notes = NoteList::default();
        for note in &doc.notes {
            notes.add(from_blocks(note));
        }
        notes.append_to(&mut blocks);
        Doc { blocks }
    }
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

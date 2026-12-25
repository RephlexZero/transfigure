//! What every reader builds a `model::Doc` with, and what it has to say
//! about what it could not keep.

use std::collections::BTreeMap;
use std::sync::Arc;

use formats::{Code, Note, Report};

use super::model::{Block, Body, Doc, Inline, PageBox, Para, Picture, Style};
use super::pictures;

/// The notes and pictures that inlines point to, and a tally of what a
/// reader left behind, so that one plain sentence per kind can say so.
#[derive(Default)]
pub struct Parts {
    pub notes: Vec<Vec<Block>>,
    pub pictures: Vec<Picture>,
    /// Pictures in formats no document can carry (EMF, WMF), by name.
    pub dropped: Vec<String>,
    /// Pictures at an address outside the file, which are never fetched.
    pub outside: Vec<String>,
    pub equations: usize,
    /// Things left out, by kind: `embedded object` and its count.
    pub objects: BTreeMap<&'static str, usize>,
    pub hidden_text: bool,
    /// Whether a header or a footer had something to say.
    pub running: bool,
    pub scripts: bool,
    pub title: Option<String>,
    pub language: Option<String>,
    pub page: Option<PageBox>,
    pub body: Option<Body>,
}

impl Parts {
    pub fn add_note(&mut self, body: Vec<Block>) -> usize {
        self.notes.push(body);
        self.notes.len() - 1
    }

    /// Keep a picture if its bytes are one that documents carry, saying so
    /// when they are not.
    pub fn add_picture(
        &mut self,
        bytes: Vec<u8>,
        alt: &str,
        name: &str,
        size: Option<[f32; 2]>,
    ) -> Option<usize> {
        let Some(kind) = pictures::kind(&bytes) else {
            self.dropped.push(describe(alt, name));
            return None;
        };
        let size = size
            .filter(|s| s[0] > 0.0 && s[1] > 0.0)
            .or_else(|| pictures::pixels(&bytes, kind).map(pictures::points));
        self.pictures.push(Picture {
            id: kind.to_string(),
            bytes,
            alt: alt.trim().to_string(),
            size,
        });
        Some(self.pictures.len() - 1)
    }

    pub fn report(&self, report: &mut Report) {
        if !self.dropped.is_empty() {
            report.note(Note::of(
                Code::PicturesDropped,
                self.dropped.len(),
                self.dropped.iter().cloned(),
            ));
        }
        if !self.outside.is_empty() {
            report.note(Note::of(
                Code::OutsideFilesMissing,
                self.outside.len(),
                self.outside.iter().cloned(),
            ));
        }
        if self.equations > 0 {
            report.note(Note::of(Code::EquationsFlattened, self.equations, [""]));
        }
        if !self.objects.is_empty() {
            let named = self.objects.iter().map(|(kind, count)| {
                format!("{count} {kind}{}", if *count == 1 { "" } else { "s" })
            });
            report.note(Note::of(Code::ObjectsDropped, self.objects.len(), named));
        }
        if self.hidden_text {
            report.note(Note::new(Code::HiddenTextSkipped));
        }
        if self.running {
            report.note(Note::about(Code::FormatsDropped, "headers and footers"));
        }
        if self.scripts {
            report.note(Note::new(Code::ScriptsRemoved));
        }
    }

    pub fn finish(self, blocks: Vec<Block>) -> Doc {
        Doc {
            blocks,
            notes: self.notes,
            pictures: self.pictures,
            page: self.page,
            body: self.body,
            title: self.title.filter(|t| !t.trim().is_empty()),
            language: self.language.filter(|l| !l.trim().is_empty()),
        }
    }
}

fn describe(alt: &str, name: &str) -> String {
    if alt.trim().is_empty() {
        name.to_string()
    } else {
        alt.trim().to_string()
    }
}

pub fn text(text: &str, style: &Style) -> Inline {
    Inline::Text {
        text: text.to_string(),
        style: style.clone(),
        link: None,
    }
}

/// Append text to some inlines, merging with the one before when the
/// formatting matches so that writers don't open markup they needn't.
pub fn push_text(out: &mut Vec<Inline>, new: &str, style: &Style, link: Option<&str>) {
    if new.is_empty() {
        return;
    }
    if let Some(Inline::Text {
        text,
        style: last_style,
        link: last_link,
    }) = out.last_mut()
        && last_style == style
        && last_link.as_deref() == link
    {
        text.push_str(new);
        return;
    }
    out.push(Inline::Text {
        text: new.to_string(),
        style: style.clone(),
        link: link.map(str::to_string),
    });
}

pub fn para(inlines: Vec<Inline>) -> Para {
    Para {
        inlines,
        ..Para::default()
    }
}

pub fn plain_para(text: &str) -> Block {
    Block::Para(para(vec![self::text(text, &Style::default())]))
}

/// The text of some inlines, with line breaks as spaces and notes and
/// pictures left out.
pub fn plain_text(inlines: &[Inline]) -> String {
    let mut s = String::new();
    for inline in inlines {
        match inline {
            Inline::Text { text, .. } | Inline::Maths(text) => s.push_str(text),
            Inline::Break => s.push(' '),
            Inline::Picture(_) | Inline::Note(_) => {}
        }
    }
    s
}

/// The text of a block, for a title or a name.
pub fn block_text(block: &Block) -> String {
    match block {
        Block::Heading { para, .. } | Block::Para(para) => plain_text(&para.inlines),
        Block::Code { text, .. } => text.clone(),
        Block::Quote(inner) => inner.iter().map(block_text).collect::<Vec<_>>().join(" "),
        _ => String::new(),
    }
}

/// The document's title: the one it was given, or its first heading.
pub fn title_of(doc: &Doc) -> Option<String> {
    doc.title.clone().or_else(|| {
        doc.blocks.iter().find_map(|b| match b {
            Block::Heading { para, .. } => Some(plain_text(&para.inlines)),
            _ => None,
        })
    })
}

/// Collapse the runs of whitespace that XML and HTML sources contain and
/// trim the ends of a paragraph, keeping hard line breaks and code.
pub fn normalise(inlines: Vec<Inline>) -> Vec<Inline> {
    let mut out: Vec<Inline> = Vec::new();
    let mut after_space = true;
    for inline in inlines {
        match inline {
            Inline::Break => {
                trim_end(&mut out);
                out.push(Inline::Break);
                after_space = true;
            }
            Inline::Text { text, style, link } if style.code => {
                after_space = text.ends_with(' ');
                push_text(&mut out, &text, &style, link.as_deref());
            }
            Inline::Text { text, style, link } => {
                let mut collapsed = String::with_capacity(text.len());
                for c in text.chars() {
                    // A tab in the middle of a line is a tab; one that starts
                    // a paragraph only indents it.
                    let tab_inside = c == '\t' && !after_space;
                    if c.is_whitespace() && c != '\u{a0}' && !tab_inside {
                        if !after_space {
                            collapsed.push(' ');
                        }
                        after_space = true;
                    } else {
                        collapsed.push(c);
                        after_space = false;
                    }
                }
                push_text(&mut out, &collapsed, &style, link.as_deref());
            }
            other => {
                after_space = false;
                out.push(other);
            }
        }
    }
    while matches!(out.last(), Some(Inline::Break)) {
        out.pop();
    }
    trim_end(&mut out);
    out
}

fn trim_end(out: &mut Vec<Inline>) {
    if let Some(Inline::Text { text, style, .. }) = out.last_mut()
        && !style.code
    {
        let kept = text.trim_end_matches(|c: char| c.is_whitespace() && c != '\u{a0}');
        text.truncate(kept.len());
        if text.is_empty() {
            out.pop();
        }
    }
}

/// Whether paragraphs like this one have anything in them.
pub fn is_empty(inlines: &[Inline]) -> bool {
    inlines.iter().all(|i| match i {
        Inline::Text { text, .. } => text.is_empty(),
        Inline::Break => true,
        _ => false,
    })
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

/// Lowest first strong direction in some text: whether it begins in a
/// script written from right to left.
pub fn starts_right_to_left(text: &str) -> bool {
    text.chars()
        .find(|c| c.is_alphabetic())
        .is_some_and(is_right_to_left)
}

pub fn is_right_to_left(c: char) -> bool {
    matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}' | '\u{10800}'..='\u{10fff}' | '\u{1e800}'..='\u{1efff}')
}

const SUPERSCRIPTS: &str = "0⁰1¹2²3³4⁴5⁵6⁶7⁷8⁸9⁹+⁺-⁻−⁻=⁼(⁽)⁾aᵃbᵇcᶜdᵈeᵉfᶠgᵍhʰiⁱjʲkᵏlˡmᵐnⁿoᵒpᵖrʳsˢtᵗuᵘvᵛwʷxˣyʸzᶻAᴬBᴮDᴰEᴱGᴳHᴴIᴵJᴶKᴷLᴸMᴹNᴺOᴼPᴾRᴿTᵀUᵁVⱽWᵂ";
const SUBSCRIPTS: &str = "0₀1₁2₂3₃4₄5₅6₆7₇8₈9₉+₊-₋−₋=₌(₍)₎aₐeₑhₕiᵢjⱼkₖlₗmₘnₙoₒpₚrᵣsₛtₜuᵤvᵥxₓ";

/// Raised or lowered text for a medium with no such thing: Unicode
/// superscripts or subscripts when every character has one (10⁶), otherwise
/// a caret or underscore, with brackets when it is not a word.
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

/// The first picture-bearing, text-bearing or other leaf, for visiting every
/// inline of a document without caring where it sits.
pub fn each_inline_mut(blocks: &mut [Block], f: &mut dyn FnMut(&mut Inline)) {
    for block in blocks {
        match block {
            Block::Heading { para, .. } | Block::Para(para) => {
                para.inlines.iter_mut().for_each(&mut *f)
            }
            Block::List(list) => {
                for item in &mut list.items {
                    each_inline_mut(item, f);
                }
            }
            Block::Quote(inner) => each_inline_mut(inner, f),
            Block::Table(table) => {
                for cell in table.rows.iter_mut().flatten() {
                    each_inline_mut(&mut cell.blocks, f);
                }
            }
            Block::Code { .. } | Block::Rule | Block::PageBreak => {}
        }
    }
}

/// A title that the document has but that no heading says, which a format
/// with no place for titles loses.
pub fn title_unseen(doc: &Doc) -> bool {
    doc.title.as_deref().is_some_and(|t| {
        !t.trim().is_empty()
            && !doc
                .blocks
                .iter()
                .any(|b| matches!(b, Block::Heading { .. }) && block_text(b).trim() == t.trim())
    })
}

/// A font and a size, where they are known.
type Look = (Option<Arc<str>>, Option<f32>);

/// A document's own font and size are what most of its text is set in,
/// whatever its defaults say (word processors often write them on every run
/// instead). Only text that differs from that keeps a font or a size.
/// Gives back what was dropped.
pub fn drop_dominant(blocks: &mut [Block], notes: &mut [Vec<Block>]) -> Look {
    use std::collections::HashMap;
    let mut fonts: HashMap<Option<String>, usize> = HashMap::new();
    let mut sizes: HashMap<Option<u32>, usize> = HashMap::new();
    let mut count = |inline: &mut Inline| {
        if let Inline::Text { text, style, .. } = inline
            && !style.code
        {
            let n = text.chars().count();
            *fonts
                .entry(style.font.as_deref().map(str::to_string))
                .or_default() += n;
            *sizes.entry(style.size.map(f32::to_bits)).or_default() += n;
        }
    };
    each_inline_mut(blocks, &mut count);
    for note in notes.iter_mut() {
        each_inline_mut(note, &mut count);
    }
    fn most<K: Clone>(counts: &HashMap<K, usize>) -> Option<K> {
        counts
            .iter()
            .max_by_key(|(_, n)| **n)
            .map(|(k, _)| k.clone())
    }
    let font = most(&fonts).flatten();
    let size = most(&sizes).flatten();
    if font.is_none() && size.is_none() {
        return (None, None);
    }
    let mut strip = |inline: &mut Inline| {
        if let Inline::Text { style, .. } = inline {
            if font.is_some() && style.font.as_deref().map(str::to_string) == font {
                style.font = None;
            }
            if size.is_some() && style.size.map(f32::to_bits) == size {
                style.size = None;
            }
        }
    };
    each_inline_mut(blocks, &mut strip);
    for note in notes.iter_mut() {
        each_inline_mut(note, &mut strip);
    }
    (font.map(Arc::from), size.map(f32::from_bits))
}

/// Whether every word in a table's first row is set in bold, as the head of
/// a table is, though the file never says it is.
pub fn first_row_is_all_bold(table: &super::model::Table) -> bool {
    let Some(row) = table.rows.first() else {
        return false;
    };
    let mut any = false;
    for cell in row {
        let mut blocks = cell.blocks.clone();
        let mut bold = true;
        each_inline_mut(&mut blocks, &mut |inline| {
            if let Inline::Text { text, style, .. } = inline
                && !text.trim().is_empty()
            {
                any = true;
                bold &= style.bold;
            }
        });
        if !bold {
            return false;
        }
    }
    any
}

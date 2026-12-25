//! Which font file draws which letter. Every file is a pack of its own, so a
//! document brings only the ones it uses.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use harfrust::ShaperFont;

use crate::doc::model::{Block, Doc, Inline, Marks, Style};

type Pack = &'static str;

const SANS: [Pack; 4] = [
    "LiberationSans-Regular",
    "LiberationSans-Bold",
    "LiberationSans-Italic",
    "LiberationSans-BoldItalic",
];
const SERIF: [Pack; 4] = [
    "LiberationSerif-Regular",
    "LiberationSerif-Bold",
    "LiberationSerif-Italic",
    "LiberationSerif-BoldItalic",
];
const MONO: [Pack; 4] = [
    "LiberationMono-Regular",
    "LiberationMono-Bold",
    "LiberationMono-Italic",
    "LiberationMono-BoldItalic",
];
const CARLITO: [Pack; 4] = [
    "Carlito-Regular",
    "Carlito-Bold",
    "Carlito-Italic",
    "Carlito-BoldItalic",
];
const CHINESE: Pack = "NotoSansSC-Regular";
const JAPANESE: Pack = "NotoSansJP-Regular";
const KOREAN: Pack = "NotoSansKR-Regular";
const EMOJI: Pack = "NotoEmoji-Regular";
const MATHS: Pack = "NotoSansMath-Regular";
const SYMBOLS: [Pack; 2] = ["NotoSansSymbols-Regular", "NotoSansSymbols2-Regular"];

/// The face for text set in a named font: one of the same widths where there
/// is one, and otherwise one of its kind.
pub fn face(font: Option<&str>, style: &Style) -> Pack {
    let name = font.unwrap_or_default().to_lowercase();
    let named = |names: &[&str]| names.iter().any(|n| name.contains(n));
    let family = if style.code
        || named(&[
            "mono",
            "courier",
            "consolas",
            "menlo",
            "monaco",
            "typewriter",
        ]) {
        MONO
    } else if named(&["calibri", "carlito"]) {
        CARLITO
    } else if named(&["sans", "arial", "helvetica"]) {
        SANS
    } else if named(&[
        "times",
        "serif",
        "roman",
        "georgia",
        "cambria",
        "garamond",
        "palatino",
        "bookman",
        "century",
        "baskerville",
        "caslon",
        "didot",
        "antiqua",
        "charter",
        "constantia",
        "tinos",
        "minion",
        "book",
    ]) {
        SERIF
    } else {
        SANS
    };
    family[usize::from(style.bold) + 2 * usize::from(style.italic)]
}

/// The first draws each letter whole. The second has more letters, but draws
/// their dots on their own, and PDF readers then find gaps between letters.
const ARABIC: [Pack; 2] = ["TransfigureArabic-Regular", "NotoSansArabic-Regular"];

/// Whose forms the characters shared by Chinese, Japanese and Korean take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Han {
    Chinese,
    Japanese,
    Korean,
}

impl Han {
    fn packs(self) -> [Pack; 3] {
        match self {
            Han::Chinese => [CHINESE, JAPANESE, KOREAN],
            Han::Japanese => [JAPANESE, CHINESE, KOREAN],
            Han::Korean => [KOREAN, CHINESE, JAPANESE],
        }
    }
}

/// The font of a script that has one to itself.
fn script(c: char) -> Option<Pack> {
    Some(match c as u32 {
        0x0530..=0x058f | 0xfb13..=0xfb17 => "NotoSansArmenian-Regular",
        0x0600..=0x06ff | 0x0750..=0x077f | 0xfe70..=0xfefe => ARABIC[0],
        0x0870..=0x08ff | 0xfb50..=0xfdff => ARABIC[1],
        0x0900..=0x097f | 0x1cd0..=0x1cff | 0xa8e0..=0xa8ff => "NotoSansDevanagari-Regular",
        0x0980..=0x09ff => "NotoSansBengali-Regular",
        0x0a00..=0x0a7f => "NotoSansGurmukhi-Regular",
        0x0a80..=0x0aff => "NotoSansGujarati-Regular",
        0x0b80..=0x0bff => "NotoSansTamil-Regular",
        0x0c00..=0x0c7f => "NotoSansTelugu-Regular",
        0x0c80..=0x0cff => "NotoSansKannada-Regular",
        0x0d00..=0x0d7f => "NotoSansMalayalam-Regular",
        0x0d80..=0x0dff => "NotoSansSinhala-Regular",
        0x0e00..=0x0e7f => "NotoSansThai-Regular",
        0x0e80..=0x0eff => "NotoSansLao-Regular",
        0x1000..=0x109f | 0xa9e0..=0xa9ff | 0xaa60..=0xaa7f => "NotoSansMyanmar-Regular",
        0x10a0..=0x10ff | 0x1c90..=0x1cbf | 0x2d00..=0x2d2f => "NotoSansGeorgian-Regular",
        0x1200..=0x139f | 0x2d80..=0x2ddf | 0xab00..=0xab2f => "NotoSansEthiopic-Regular",
        0x1780..=0x17ff | 0x19e0..=0x19ff => "NotoSansKhmer-Regular",
        _ => return None,
    })
}

fn is_han(c: char) -> bool {
    matches!(c as u32,
        0x1100..=0x11ff | 0x2e80..=0x9fff | 0xa960..=0xa97f | 0xac00..=0xd7ff
        | 0xf900..=0xfaff | 0xfe30..=0xfe4f | 0xff00..=0xffef | 0x20000..=0x3ffff)
}

pub fn is_emoji(c: char) -> bool {
    matches!(c as u32, 0x1f000..=0x1fbff | 0x2600..=0x27bf | 0x2b00..=0x2bff | 0xe0020..=0xe007f)
}

/// Characters that say something about their neighbours and draw nothing.
pub fn unseen(c: char) -> bool {
    c.is_control()
        || matches!(c as u32,
            0xad | 0x034f | 0x061c | 0x115f..=0x1160 | 0x180b..=0x180f | 0x200b..=0x200f
            | 0x2028..=0x202e | 0x2060..=0x206f | 0xfe00..=0xfe0f | 0xfeff | 0xfffc
            | 0xe0000..=0xe0fff)
}

/// Where else to look for a letter that the text's own face lacks.
fn others(c: char, main: Pack, han: Han) -> Vec<Pack> {
    let plain = if main.contains("Bold") {
        SANS[1]
    } else {
        SANS[0]
    };
    if let Some(own) = script(c) {
        return if ARABIC.contains(&own) {
            vec![own, ARABIC[1], plain]
        } else {
            vec![own, plain]
        };
    }
    if is_han(c) {
        return han.packs().to_vec();
    }
    let [signs, more] = SYMBOLS;
    match c as u32 {
        0xe000..=0xf8ff | 0xf0000.. => Vec::new(),
        0x1d400..=0x1d7ff => vec![MATHS],
        0x2190..=0x22ff | 0x27c0..=0x27ff | 0x2900..=0x2aff => vec![plain, MATHS, more, signs],
        0x1f000..=0x1fbff => vec![EMOJI, more, signs],
        0x2300..=0x2bff => vec![more, EMOJI, signs, MATHS],
        _ => vec![plain, "NotoSans-Regular", signs, more, MATHS],
    }
}

/// How far a face reaches above and below the line, and the space it asks
/// for between lines, as parts of its size.
#[derive(Clone, Copy, Debug, Default)]
pub struct Reach {
    pub up: f32,
    pub down: f32,
    pub gap: f32,
}

fn reach(data: &[u8]) -> Option<Reach> {
    let word = |at: usize| Some(u16::from_be_bytes(data.get(at..at + 2)?.try_into().ok()?));
    let table = |name: &[u8]| {
        (0..usize::from(word(4)?))
            .map(|i| 12 + 16 * i)
            .find(|at| data.get(*at..at + 4) == Some(name))
            .and_then(|at| {
                Some(u32::from_be_bytes(
                    data.get(at + 8..at + 12)?.try_into().ok()?,
                ))
            })
            .map(|at| at as usize)
    };
    let (head, hhea) = (table(b"head")?, table(b"hhea")?);
    let em = f32::from(word(head + 18)?.max(1));
    let part = |at: usize| word(hhea + at).map(|v| f32::from(v as i16) / em);
    Some(Reach {
        up: part(4)?,
        down: -part(6)?,
        gap: part(8)?.max(0.0),
    })
}

pub struct Face<'a> {
    pub pack: Pack,
    pub shaper: ShaperFont<'a, 'a>,
    pub font: krilla::text::Font,
    pub em: f32,
    pub reach: Reach,
}

struct Bytes(Arc<[u8]>);

impl AsRef<[u8]> for Bytes {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

impl<'a> Face<'a> {
    pub fn new(pack: Pack, data: &Arc<[u8]>, font: &'a harfrust::Font) -> Option<Self> {
        let shared: Arc<dyn AsRef<[u8]> + Send + Sync> = Arc::new(Bytes(data.clone()));
        let krilla = krilla::text::Font::new(shared.into(), 0)?;
        Some(Self {
            pack,
            shaper: ShaperFont::new(font),
            em: krilla.units_per_em(),
            font: krilla,
            reach: reach(data)?,
        })
    }

    fn has(&self, c: char) -> bool {
        self.shaper.nominal_glyph(c as u32).is_some()
    }
}

/// The faces a document is drawn with.
pub struct Faces<'a> {
    pub all: Vec<Face<'a>>,
    han: Han,
    found: RefCell<HashMap<(usize, char), Option<usize>>>,
    /// Letters no font has, and how often each is met.
    pub missing: RefCell<BTreeSet<char>>,
    pub emoji: RefCell<BTreeSet<char>>,
}

impl<'a> Faces<'a> {
    pub fn new(all: Vec<Face<'a>>, han: Han) -> Self {
        Self {
            all,
            han,
            found: RefCell::default(),
            missing: RefCell::default(),
            emoji: RefCell::default(),
        }
    }

    pub fn index(&self, pack: Pack) -> usize {
        self.all.iter().position(|f| f.pack == pack).unwrap_or(0)
    }

    /// The face with this letter: the text's own if it can. Fails with the
    /// pack to fetch before anyone can tell.
    fn look(&self, main: usize, c: char) -> Result<Option<usize>, Pack> {
        if self.all[main].has(c) {
            return Ok(Some(main));
        }
        for pack in others(c, self.all[main].pack, self.han) {
            let Some(at) = self.all.iter().position(|f| f.pack == pack) else {
                return Err(pack);
            };
            if self.all[at].has(c) {
                return Ok(Some(at));
            }
        }
        Ok(None)
    }

    /// As `look`, once every pack is here.
    pub fn of(&self, main: usize, c: char) -> Option<usize> {
        if let Some(found) = self.found.borrow().get(&(main, c)) {
            return *found;
        }
        let found = self.look(main, c).unwrap_or(None);
        self.found.borrow_mut().insert((main, c), found);
        found
    }
}

/// Every piece of text with the face it asks for.
fn each_text(doc: &Doc, tell: &mut dyn FnMut(&str, Pack)) {
    let font = doc.body.as_ref().and_then(|b| b.font.as_deref());
    // The numbers and marks that the layout adds.
    tell("0123456789.", face(font, &Style::default()));
    fn walk(blocks: &[Block], font: Option<&str>, bold: bool, tell: &mut dyn FnMut(&str, Pack)) {
        for block in blocks {
            match block {
                Block::Heading { para, .. } => inlines(&para.inlines, font, true, tell),
                Block::Para(para) => inlines(&para.inlines, font, bold, tell),
                Block::List(list) => {
                    let plain = face(font, &Style::default());
                    if list.marks == Marks::Bullet {
                        tell("•◦▪", plain);
                    }
                    if list.checks.iter().any(Option::is_some) {
                        tell("☑☐", plain);
                    }
                    list.items.iter().for_each(|i| walk(i, font, bold, tell));
                }
                Block::Quote(inner) => walk(inner, font, bold, tell),
                Block::Code { text, .. } => tell(text, MONO[0]),
                Block::Table(table) => {
                    for (r, row) in table.rows.iter().enumerate() {
                        for cell in row {
                            walk(&cell.blocks, font, r < table.header_rows, tell);
                        }
                    }
                }
                Block::Rule | Block::PageBreak => {}
            }
        }
    }
    fn inlines(
        inlines: &[Inline],
        font: Option<&str>,
        bold: bool,
        tell: &mut dyn FnMut(&str, Pack),
    ) {
        for inline in inlines {
            match inline {
                Inline::Text { text, style, .. } => {
                    let style = Style {
                        bold: style.bold || bold,
                        ..style.clone()
                    };
                    tell(text, face(style.font.as_deref().or(font), &style));
                }
                Inline::Maths(text) => tell(text, face(font, &maths())),
                Inline::Picture(_) | Inline::Note(_) | Inline::Break => {}
            }
        }
    }
    walk(&doc.blocks, font, false, tell);
    doc.notes.iter().for_each(|n| walk(n, font, false, tell));
}

pub fn maths() -> Style {
    Style {
        italic: true,
        ..Style::default()
    }
}

/// The packs a document is sure to need, and whose characters it uses.
pub fn first(doc: &Doc) -> (Vec<Pack>, Han) {
    let language = doc.language.as_deref().unwrap_or_default().to_lowercase();
    let mut han = match language.get(..2) {
        Some("ja") => Han::Japanese,
        Some("ko") => Han::Korean,
        _ => Han::Chinese,
    };
    let mut packs = Vec::new();
    let mut any = false;
    each_text(doc, &mut |text, face| {
        let mut want = |pack| {
            if !packs.contains(&pack) {
                packs.push(pack);
            }
        };
        want(face);
        for c in text.chars().filter(|c| *c as u32 > 0x24f) {
            script(c).into_iter().for_each(&mut want);
            any |= is_han(c);
            match c as u32 {
                0x3040..=0x30ff => han = Han::Japanese,
                0xac00..=0xd7ff if han == Han::Chinese => han = Han::Korean,
                _ => {}
            }
        }
    });
    if any {
        packs.push(han.packs()[0]);
    }
    (packs, han)
}

/// The packs still missing before every letter's face is known.
pub fn more(doc: &Doc, faces: &Faces) -> Vec<Pack> {
    let mut packs = Vec::new();
    let mut known = std::collections::HashSet::new();
    each_text(doc, &mut |text, face| {
        let main = faces.index(face);
        for c in text.chars() {
            if unseen(c) || !known.insert((main, c)) {
                continue;
            }
            if let Err(pack) = faces.look(main, c)
                && !packs.contains(&pack)
            {
                packs.push(pack);
            }
        }
    });
    packs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_named_font_gets_the_face_of_its_widths_or_its_kind() {
        let plain = Style::default();
        let of = |name| face(Some(name), &plain);
        assert_eq!(of("Arial"), "LiberationSans-Regular");
        assert_eq!(of("Times New Roman"), "LiberationSerif-Regular");
        assert_eq!(of("Courier New"), "LiberationMono-Regular");
        assert_eq!(of("Calibri Light"), "Carlito-Regular");
        assert_eq!(of("Georgia"), "LiberationSerif-Regular");
        assert_eq!(of("PT Sans"), "LiberationSans-Regular");
        assert_eq!(of("Wide Latin Whatever"), "LiberationSans-Regular");
        let both = Style {
            bold: true,
            italic: true,
            ..Style::default()
        };
        assert_eq!(face(Some("Cambria"), &both), "LiberationSerif-BoldItalic");
    }

    #[test]
    fn letters_in_the_private_range_have_nowhere_else_to_go() {
        assert!(others('\u{f0b7}', SANS[0], Han::Chinese).is_empty());
        assert_eq!(others('字', SANS[0], Han::Japanese)[0], JAPANESE);
    }
}

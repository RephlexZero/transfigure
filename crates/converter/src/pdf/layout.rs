//! Blocks to slabs: strips of page that are kept whole, one under another.
//! A line of text is one, and so is a row of a table, which can be cut.

use std::ops::Range;
use std::rc::Rc;

use super::fonts::{self, Reach, maths};
use super::table;
use super::text::{Glyph, Line, Look, Rgb, Shaped, Shaper, Thing};
use crate::doc::model::{Align, Block, Doc, Inline, List, Marks, Para, Shift, Style};

pub const INK: Rgb = [28, 25, 23];
const MUTED: Rgb = [87, 83, 78];
const LINK: Rgb = [5, 92, 194];
pub const SHADE: Rgb = [244, 243, 241];
pub const EDGE: Rgb = [209, 206, 202];
const MARKED: Rgb = [255, 240, 130];

const BODY: f32 = 10.5;
const CELL: f32 = 9.5;
const CODE: f32 = 9.0;
const SMALLEST_CODE: f32 = 6.0;
const LARGEST: f32 = 400.0;

/// The part of the document that something drawn belongs to, for readers
/// that speak it aloud.
pub type Tag = Option<u32>;

#[derive(Clone, Debug)]
pub enum Kind {
    Heading(u8, String),
    Para,
    List(Marks),
    Item,
    Label,
    Body,
    Quote,
    Code,
    Table,
    Row,
    HeadCell,
    Cell([u32; 2]),
    Figure(String),
    Maths(String),
}

#[derive(Debug)]
pub struct Node {
    pub kind: Kind,
    pub parent: Tag,
}

#[derive(Clone, Debug)]
pub enum Draw {
    Text {
        /// Where the line of writing is, not its top.
        at: [f32; 2],
        face: usize,
        size: f32,
        colour: Rgb,
        /// Made bold by an outline, for a face that has no bold.
        thicken: bool,
        glyphs: Vec<Glyph>,
        text: Rc<str>,
        range: Range<usize>,
        tag: Tag,
    },
    Rect {
        area: [f32; 4],
        colour: Rgb,
    },
    Picture {
        area: [f32; 4],
        index: usize,
        tag: Tag,
    },
    Link {
        area: [f32; 4],
        to: Rc<str>,
    },
}

/// A place that links and the outline lead to.
#[derive(Clone, Debug)]
pub struct Anchor {
    pub name: String,
    /// Its level and words, for a heading.
    pub heading: Option<(u8, String)>,
}

#[derive(Clone, Debug, Default)]
pub struct Slab {
    /// Space above it, unless it starts a page.
    pub gap: f32,
    pub height: f32,
    pub draws: Vec<Draw>,
    /// Never the last thing on a page.
    pub keep: bool,
    pub row: Option<table::Row>,
    /// Bands of colour down its whole height: where, how wide, and whether
    /// they cover the gap above as well.
    pub bands: Vec<(f32, f32, Rgb, bool)>,
    pub anchor: Option<Anchor>,
    pub turn: Option<Turn>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    /// A new page like the one before.
    Page,
    Sideways,
    Upright,
}

impl Slab {
    pub fn shift(&mut self, dx: f32) {
        for draw in &mut self.draws {
            match draw {
                Draw::Text { at, .. } => at[0] += dx,
                Draw::Rect { area, .. } | Draw::Picture { area, .. } | Draw::Link { area, .. } => {
                    area[0] += dx
                }
            }
        }
        for band in &mut self.bands {
            band.0 += dx;
        }
        if let Some(row) = &mut self.row {
            row.cells.iter_mut().for_each(|c| c.x += dx);
        }
    }

    /// The least of it that can stand on a page.
    pub fn least(&self) -> f32 {
        self.row.as_ref().map_or(self.height, table::Row::least)
    }
}

/// What a block is laid out from, with its text shaped once.
pub enum Piece {
    Text(Box<TextPiece>),
    List {
        items: Vec<(Shaped, Vec<Piece>, [Tag; 2])>,
        indent: f32,
        after: f32,
    },
    Quote(Vec<Piece>),
    Code(Vec<Shaped>, Tag),
    Table(table::Piece),
    Rule,
    Turn(Turn),
}

pub struct TextPiece {
    shaped: Shaped,
    align: Align,
    indent: f32,
    space: [f32; 2],
    /// Times the font's own height, or times its size.
    line: Result<f32, f32>,
    keep: bool,
    anchor: Option<Anchor>,
    tag: Tag,
}

/// What surrounds a block.
#[derive(Clone)]
pub struct Around {
    pub size: f32,
    pub colour: Rgb,
    pub bold: bool,
    pub cell: bool,
    pub list: usize,
    pub tag: Tag,
}

pub struct Layout<'a, 'f> {
    pub doc: &'a Doc,
    pub shaper: &'a Shaper<'f>,
    /// The tallest a picture can be.
    pub room: f32,
    /// How wide a table can be on a page turned sideways.
    pub wide: f32,
    pub tags: Vec<Node>,
    /// How large each picture is, unless it can't be drawn.
    pub sizes: &'a [Option<[f32; 2]>],
}

impl Layout<'_, '_> {
    pub fn around(&self) -> Around {
        Around {
            size: self.doc.body.as_ref().map_or(BODY, |b| b.size),
            colour: INK,
            bold: false,
            cell: false,
            list: 0,
            tag: None,
        }
    }

    pub fn tag(&mut self, kind: Kind, parent: Tag) -> Tag {
        self.tags.push(Node { kind, parent });
        Some(self.tags.len() as u32 - 1)
    }

    fn look(&self, style: &Style, link: Option<&str>, around: &Around) -> Look {
        let own = style.size.unwrap_or(around.size).clamp(1.0, LARGEST);
        let size = if style.code && style.size.is_none() {
            own * 0.92
        } else {
            own
        };
        let body = self.doc.body.as_ref().and_then(|b| b.font.as_deref());
        let bold = style.bold || around.bold;
        let pack = fonts::face(
            style.font.as_deref().or(body),
            &Style {
                bold,
                ..style.clone()
            },
        );
        let (size, rise) = match style.shift {
            Shift::None => (size, 0.0),
            Shift::Super => (size * 0.65, size * 0.35),
            Shift::Sub => (size * 0.65, -size * 0.14),
        };
        let blue = link.is_some() && style.colour.is_none();
        Look {
            face: self.shaper.faces.index(pack),
            size,
            rise,
            colour: style
                .colour
                .unwrap_or(if blue { LINK } else { around.colour }),
            behind: match (style.mark, style.code) {
                (true, _) => Some(MARKED),
                (_, true) => Some(SHADE),
                _ => None,
            },
            underline: style.underline || (blue && style.shift == Shift::None),
            strike: style.strike,
            bold,
            link: link.map(Rc::from),
        }
    }

    pub fn shape_plain(&self, text: &str, style: &Style, around: &Around) -> Shaped {
        let look = self.look(style, None, around);
        let text = text.to_string();
        let parts = [(text.len(), look)];
        self.shaper
            .shape(text, &parts, Vec::new(), Default::default())
    }

    fn shape(&self, para: &Para, around: &Around) -> Shaped {
        let mut text = String::new();
        let mut parts: Vec<(usize, Look)> = Vec::new();
        let mut things = Vec::new();
        let ordinary = self.look(&Style::default(), None, around);
        for inline in &para.inlines {
            let look = match inline {
                Inline::Text {
                    text: own,
                    style,
                    link,
                } => {
                    text.extend(own.chars().map(|c| match c {
                        '\n' | '\r' | '\u{85}' | '\u{2029}' => ' ',
                        '\u{fffc}' => '\u{fffd}',
                        c => c,
                    }));
                    self.look(style, link.as_deref(), around)
                }
                Inline::Maths(own) => {
                    text.extend(own.chars().map(|c| if c == '\n' { ' ' } else { c }));
                    self.look(&maths(), None, around)
                }
                Inline::Break => {
                    text.push('\u{2028}');
                    ordinary.clone()
                }
                Inline::Note(index) => {
                    text.push_str(&(index + 1).to_string());
                    let raised = Style {
                        shift: Shift::Super,
                        ..Style::default()
                    };
                    self.look(&raised, Some(&note_name(*index)), around)
                }
                Inline::Picture(index) => {
                    let Some(Some(size)) = self.sizes.get(*index).copied() else {
                        continue;
                    };
                    things.push(Thing {
                        at: text.len(),
                        picture: *index,
                        size,
                    });
                    text.push('\u{fffc}');
                    ordinary.clone()
                }
            };
            let done = parts.last().map_or(0, |l| l.0);
            match parts.last_mut() {
                Some(last) if last.1 == look => last.0 = text.len(),
                _ if done == text.len() => {}
                _ => parts.push((text.len(), look)),
            }
        }
        if parts.is_empty() {
            parts.push((0, ordinary));
        }
        self.shaper.shape(text, &parts, things, para.dir)
    }

    pub fn prepare_all(&mut self, blocks: &[Block], around: &Around) -> Vec<Piece> {
        blocks.iter().map(|b| self.prepare(b, around)).collect()
    }

    pub fn prepare(&mut self, block: &Block, around: &Around) -> Piece {
        match block {
            Block::Heading { level, para } => self.heading(*level, para, around),
            Block::Para(para) => self.para(para, around),
            Block::List(list) => self.list(list, around),
            Block::Quote(inner) => {
                let tag = self.tag(Kind::Quote, around.tag);
                let within = Around {
                    colour: MUTED,
                    tag,
                    ..around.clone()
                };
                Piece::Quote(self.prepare_all(inner, &within))
            }
            Block::Code { text, .. } => {
                let tag = self.tag(Kind::Code, around.tag);
                let around = Around {
                    size: CODE,
                    colour: INK,
                    bold: false,
                    ..around.clone()
                };
                let mono = Style {
                    code: true,
                    size: Some(CODE),
                    ..Style::default()
                };
                let mut look = self.look(&mono, None, &around);
                look.behind = None;
                let text = text.strip_suffix('\n').unwrap_or(text);
                let lines = text
                    .split('\n')
                    .map(|line| {
                        let line = line.trim_end_matches('\r').replace('\t', "    ");
                        let parts = [(line.len(), look.clone())];
                        self.shaper
                            .shape(line, &parts, Vec::new(), Default::default())
                    })
                    .collect();
                Piece::Code(lines, tag)
            }
            Block::Table(table) => Piece::Table(table::prepare(self, table, around)),
            Block::Rule => Piece::Rule,
            Block::PageBreak => Piece::Turn(Turn::Page),
        }
    }

    fn heading(&mut self, level: u8, para: &Para, around: &Around) -> Piece {
        let level = level.clamp(1, 6);
        let at = usize::from(level) - 1;
        let body = around.size;
        let size = body * [2.0, 1.5, 1.25, 1.1, 1.0, 1.0][at];
        let words = words(&para.inlines);
        let tag = self.tag(Kind::Heading(level, words.clone()), around.tag);
        let within = Around {
            size,
            bold: true,
            ..around.clone()
        };
        let shaped = self.shape(para, &within);
        let usual = [
            body * [1.9, 1.7, 1.35, 1.15, 1.0, 1.0][at],
            body * if level <= 2 { 0.75 } else { 0.5 },
        ];
        let space = para.space.unwrap_or(usual);
        let line = match &self.doc.body {
            Some(body) => Ok(para.line.unwrap_or(body.line)),
            None => Err(1.28),
        };
        Piece::Text(Box::new(TextPiece {
            shaped,
            align: para.align,
            indent: para.indent,
            space,
            line,
            keep: true,
            anchor: Some(Anchor {
                name: slug(&words),
                heading: Some((level, words)),
            }),
            tag,
        }))
    }

    fn para(&mut self, para: &Para, around: &Around) -> Piece {
        let alone = match para.inlines.as_slice() {
            [Inline::Picture(index)] => self.doc.pictures.get(*index),
            _ => None,
        };
        let kind = match (alone, para.inlines.as_slice()) {
            (Some(picture), _) => Kind::Figure(picture.alt.clone()),
            (_, [Inline::Maths(text)]) => Kind::Maths(text.clone()),
            _ => Kind::Para,
        };
        let tag = self.tag(kind, around.tag);
        let shaped = self.shape(para, around);
        let tight = around.cell || around.list > 0;
        let (usual, line) = match &self.doc.body {
            Some(body) => (
                if tight { [0.0; 2] } else { body.space },
                Ok(para.line.unwrap_or(if tight { 1.0 } else { body.line })),
            ),
            None => {
                let after = match (around.cell, around.list) {
                    (false, 0) => 8.0,
                    _ => 3.0,
                };
                let usual = if around.cell { 1.37 } else { 1.43 };
                ([0.0, after], Err(para.line.map_or(usual, |l| l * 1.2)))
            }
        };
        let space = para.space.unwrap_or(usual);
        Piece::Text(Box::new(TextPiece {
            shaped,
            align: para.align,
            indent: para.indent,
            space,
            line,
            keep: false,
            anchor: None,
            tag,
        }))
    }

    fn list(&mut self, list: &List, around: &Around) -> Piece {
        let tag = self.tag(Kind::List(list.marks), around.tag);
        let mut items = Vec::new();
        for (i, item) in list.items.iter().enumerate() {
            let number = list.start.saturating_add(i as u32);
            let mark = match list.checks.get(i) {
                Some(Some(true)) => "☑".to_string(),
                Some(Some(false)) => "☐".to_string(),
                _ => marker(list.marks, number, around.list),
            };
            let own = self.tag(Kind::Item, tag);
            let label = self.tag(Kind::Label, own);
            let body = self.tag(Kind::Body, own);
            let within = Around {
                list: around.list + 1,
                tag: body,
                ..around.clone()
            };
            let mark = self.shape_plain(&mark, &Style::default(), around);
            let pieces = self.prepare_all(item, &within);
            items.push((mark, pieces, [label, body]));
        }
        let after = match (&self.doc.body, around.list) {
            (Some(_), 1..) => 0.0,
            (Some(body), _) => body.space[1],
            (None, 1..) => 3.0,
            (None, _) => 8.0,
        };
        Piece::List {
            items,
            indent: if self.doc.body.is_some() { 36.0 } else { 18.0 },
            after,
        }
    }

    /// The narrowest and the widest a piece asks to be.
    pub fn widths(&self, piece: &Piece) -> [f32; 2] {
        let most = |pieces: &[Piece]| {
            pieces
                .iter()
                .map(|p| self.widths(p))
                .fold([0.0f32; 2], |a, b| [a[0].max(b[0]), a[1].max(b[1])])
        };
        match piece {
            Piece::Text(text) => text.shaped.widths().map(|w| w + text.indent),
            Piece::List { items, indent, .. } => items
                .iter()
                .map(|(_, pieces, _)| most(pieces))
                .fold([0.0f32; 2], |a, b| [a[0].max(b[0]), a[1].max(b[1])])
                .map(|w| w + indent),
            Piece::Quote(inner) => most(inner).map(|w| w + 16.0),
            Piece::Code(lines, _) => {
                let widest = lines.iter().map(|l| l.widths()[1]).fold(0.0, f32::max);
                [widest * SMALLEST_CODE / CODE, widest].map(|w| w + 16.0)
            }
            Piece::Table(table) => table.widths(),
            Piece::Rule | Piece::Turn(_) => [0.0; 2],
        }
    }

    /// Pieces one under another, with the larger of two spaces between them.
    pub fn stack(&self, pieces: &[Piece], width: f32, scale: f32) -> (Vec<Slab>, f32) {
        let mut slabs = Vec::new();
        let mut after = 0.0;
        for piece in pieces {
            let (mut own, space) = self.lay(piece, width, scale);
            if let Some(first) = own.first_mut() {
                first.gap = first.gap.max(after);
                after = space;
            }
            slabs.append(&mut own);
        }
        (slabs, after)
    }

    /// A piece as slabs, and the space it wants after it.
    pub fn lay(&self, piece: &Piece, width: f32, scale: f32) -> (Vec<Slab>, f32) {
        match piece {
            Piece::Text(text) => (self.lines(text, width, scale), text.space[1] * scale),
            Piece::List {
                items,
                indent,
                after,
            } => {
                let indent = (indent * scale).min(width / 3.0);
                let (mut slabs, mut space) = (Vec::new(), 0.0f32);
                for (mark, pieces, [label, _]) in items {
                    let (mut own, wants) = self.stack(pieces, width - indent, scale);
                    let rtl = matches!(pieces.first(), Some(Piece::Text(t)) if t.shaped.rtl);
                    if !rtl {
                        own.iter_mut().for_each(|s| s.shift(indent));
                    }
                    if own.is_empty() {
                        own.push(Slab {
                            height: mark.looks[0].size * 1.4 * scale,
                            ..Slab::default()
                        });
                    }
                    let first = &mut own[0];
                    first.gap = first.gap.max(space);
                    // Level with the first line of the item.
                    let line = first.draws.iter().find_map(|d| match d {
                        Draw::Text { at, .. } => Some(at[1]),
                        _ => None,
                    });
                    let y = line.unwrap_or(first.height * 0.75);
                    let [_, wide] = mark.widths().map(|w| w * scale);
                    let x = if rtl {
                        width - indent + 6.0
                    } else if self.doc.body.is_some() && wide < indent / 2.0 - 2.0 {
                        indent / 2.0
                    } else {
                        indent - wide - 6.0 * scale
                    };
                    let all = Line {
                        range: 0..mark.text.len(),
                        last: true,
                    };
                    self.write(
                        mark,
                        &all,
                        [x.max(0.0), y],
                        scale,
                        None,
                        *label,
                        &mut first.draws,
                    );
                    slabs.append(&mut own);
                    space = wants;
                }
                (slabs, (after * scale).max(space))
            }
            Piece::Quote(inner) => {
                let (mut slabs, after) = self.stack(inner, width - 16.0, scale);
                for (i, slab) in slabs.iter_mut().enumerate() {
                    slab.shift(16.0);
                    slab.bands.push((2.0, 2.0, EDGE, i > 0));
                }
                (slabs, after.max(8.0 * scale))
            }
            Piece::Code(lines, tag) => (self.code(lines, *tag, width, scale), 10.0 * scale),
            Piece::Table(table) => table.lay(self, width, scale),
            Piece::Rule => {
                let line = Draw::Rect {
                    area: [0.0, 3.6, width, 0.75],
                    colour: EDGE,
                };
                let slab = Slab {
                    gap: 8.0,
                    height: 8.0,
                    draws: vec![line],
                    ..Slab::default()
                };
                (vec![slab], 8.0)
            }
            Piece::Turn(turn) => {
                let slab = Slab {
                    turn: Some(*turn),
                    ..Slab::default()
                };
                (vec![slab], 0.0)
            }
        }
    }

    fn code(&self, lines: &[Shaped], tag: Tag, width: f32, scale: f32) -> Vec<Slab> {
        const PAD: f32 = 8.0;
        let inner = width - 2.0 * PAD;
        let widest = lines.iter().map(|l| l.widths()[1]).fold(1.0, f32::max);
        // Set smaller, down to a floor, so that the longest line fits.
        let scale = (inner / widest).clamp(SMALLEST_CODE / CODE, 1.0).min(scale);
        let height = CODE * scale * 1.4;
        let edge = |keep| Slab {
            height: PAD,
            keep,
            ..Slab::default()
        };
        let mut slabs = vec![edge(true)];
        for shaped in lines {
            for line in shaped.lines(inner, scale) {
                let mut slab = Slab {
                    height,
                    ..Slab::default()
                };
                let at = [PAD, height * 0.74];
                self.write(shaped, &line, at, scale, None, tag, &mut slab.draws);
                slabs.push(slab);
            }
        }
        if let Some(last) = slabs.last_mut() {
            last.keep = true;
        }
        slabs.push(edge(false));
        slabs[0].gap = 4.0;
        for (i, slab) in slabs.iter_mut().enumerate() {
            slab.bands.push((0.0, width, SHADE, i > 0));
        }
        slabs
    }

    fn lines(&self, piece: &TextPiece, width: f32, scale: f32) -> Vec<Slab> {
        let shaped = &piece.shaped;
        let indent = piece.indent.min(width * 0.6).max(0.0);
        let width = width - indent;
        let lines = shaped.lines(width, scale);
        let count = lines.len();
        let mut slabs = Vec::with_capacity(count);
        for (i, line) in lines.iter().enumerate() {
            let (mut up, mut down, mut gap) = (0.0f32, 0.0f32, 0.0f32);
            let mut size = 0.0f32;
            for look in shaped.looks_in(line) {
                let full = if look.rise == 0.0 {
                    look.size
                } else {
                    look.size / 0.65
                };
                let Reach {
                    up: u,
                    down: d,
                    gap: g,
                } = self.shaper.faces.all[look.face].reach;
                let full = full * scale;
                size = size.max(full);
                (up, down, gap) = (up.max(u * full), down.max(d * full), gap.max(g * full));
            }
            let (mut height, mut base) = match piece.line {
                Ok(times) => {
                    let height = (up + down + gap) * times;
                    (height, height - down)
                }
                Err(times) => {
                    let height = size * times;
                    (height, (height - up - down) / 2.0 + up)
                }
            };
            let (mut tallest, mut spare) = (0.0f32, 0.0);
            for thing in shaped.things.iter().filter(|t| line.range.contains(&t.at)) {
                let [w, h] = self.fitted(thing, width, scale);
                tallest = tallest.max(h);
                spare += thing.size[0] * scale - w;
            }
            if tallest > base {
                height += tallest - base;
                base = tallest;
            }
            let mut slab = Slab {
                gap: if i == 0 { piece.space[0] * scale } else { 0.0 },
                height,
                // No line of a paragraph is left alone on a page.
                keep: piece.keep || (count > 1 && (i == 0 || i + 2 == count)),
                anchor: piece.anchor.clone().filter(|_| i == 0),
                ..Slab::default()
            };
            let fill = (piece.align == Align::Justify && !line.last).then_some(width);
            let wide = shaped.place(line, scale, None).1 - spare;
            let x = match (piece.align, shaped.rtl) {
                (Align::Centre, _) => (width - wide) / 2.0,
                (Align::End, false) | (Align::Start | Align::Justify, true) => {
                    width - fill.unwrap_or(wide)
                }
                _ => 0.0,
            };
            let left = if shaped.rtl { 0.0 } else { indent };
            self.write_in(
                shaped,
                line,
                [left + x.max(0.0), base],
                [scale, width],
                fill,
                piece.tag,
                &mut slab.draws,
            );
            slabs.push(slab);
        }
        slabs
    }

    /// The size a picture is drawn at: its own, unless it wouldn't fit.
    fn fitted(&self, thing: &Thing, width: f32, scale: f32) -> [f32; 2] {
        let [w, h] = thing.size.map(|s| s * scale);
        let fit = (width / w).min(self.room / h).min(1.0);
        [w * fit, h * fit]
    }

    /// A page's number, which is no part of the document.
    pub fn number(&self, shaped: &Shaped, at: [f32; 2], out: &mut Vec<Draw>) {
        let all = Line {
            range: 0..shaped.text.len(),
            last: true,
        };
        self.write(shaped, &all, at, 1.0, None, None, out);
    }

    #[allow(clippy::too_many_arguments)]
    fn write(
        &self,
        shaped: &Shaped,
        line: &Line,
        at: [f32; 2],
        scale: f32,
        fill: Option<f32>,
        tag: Tag,
        out: &mut Vec<Draw>,
    ) {
        self.write_in(shaped, line, at, [scale, f32::MAX], fill, tag, out);
    }

    #[allow(clippy::too_many_arguments)]
    fn write_in(
        &self,
        shaped: &Shaped,
        line: &Line,
        [x, y]: [f32; 2],
        [scale, width]: [f32; 2],
        fill: Option<f32>,
        tag: Tag,
        out: &mut Vec<Draw>,
    ) {
        let (placed, _) = shaped.place(line, scale, fill);
        let mut over = Vec::new();
        for piece in placed {
            let look = &shaped.looks[piece.look];
            let (left, size) = (x + piece.x, look.size * scale);
            let y = y - look.rise * scale;
            if let Some(thing) = shaped.things.iter().find(|t| t.at == piece.range.start) {
                let [w, h] = self.fitted(thing, width, scale);
                out.push(Draw::Picture {
                    area: [left, y - h, w, h],
                    index: thing.picture,
                    tag,
                });
                continue;
            }
            if let Some(colour) = look.behind {
                out.push(Draw::Rect {
                    area: [left - 1.0, y - size * 0.92, piece.width + 2.0, size * 1.18],
                    colour,
                });
            }
            let mut rule = |at: f32| {
                over.push(Draw::Rect {
                    area: [left, y + size * at, piece.width, (size * 0.055).max(0.4)],
                    colour: look.colour,
                });
            };
            if look.underline {
                rule(0.11);
            }
            if look.strike {
                rule(-0.28);
            }
            if let Some(to) = &look.link {
                over.push(Draw::Link {
                    area: [left, y - size * 0.9, piece.width, size * 1.2],
                    to: to.clone(),
                });
            }
            if !piece.glyphs.is_empty() {
                let pack = self.shaper.faces.all[piece.face].pack;
                out.push(Draw::Text {
                    at: [left, y],
                    face: piece.face,
                    size,
                    colour: look.colour,
                    thicken: look.bold && !pack.contains("Bold"),
                    glyphs: piece.glyphs,
                    text: shaped.text.clone(),
                    range: piece.range,
                    tag,
                });
            }
        }
        out.append(&mut over);
    }
}

pub fn cell_size(doc: &Doc) -> f32 {
    doc.body.as_ref().map_or(CELL, |b| b.size)
}

pub fn note_name(index: usize) -> String {
    format!("#note-{}", index + 1)
}

fn words(inlines: &[Inline]) -> String {
    let mut out = String::new();
    for inline in inlines {
        match inline {
            Inline::Text { text, .. } | Inline::Maths(text) => out.push_str(text),
            Inline::Break => out.push(' '),
            Inline::Picture(_) | Inline::Note(_) => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The address a heading has in the web pages that Markdown makes.
fn slug(words: &str) -> String {
    let mut out = String::from("#");
    for c in words.to_lowercase().chars() {
        match c {
            ' ' => out.push('-'),
            c if c.is_alphanumeric() || c == '-' || c == '_' => out.push(c),
            _ => {}
        }
    }
    out
}

/// Whether the document has a link to a place in itself.
pub fn leads_inside(doc: &Doc) -> bool {
    fn any(blocks: &[Block]) -> bool {
        blocks.iter().any(|block| match block {
            Block::Heading { para, .. } | Block::Para(para) => para
                .inlines
                .iter()
                .any(|i| matches!(i, Inline::Text { link: Some(to), .. } if to.starts_with('#'))),
            Block::Quote(inner) => any(inner),
            Block::List(list) => list.items.iter().any(|i| any(i)),
            Block::Table(table) => table.rows.iter().flatten().any(|c| any(&c.blocks)),
            _ => false,
        })
    }
    !doc.notes.is_empty() || any(&doc.blocks)
}

fn marker(marks: Marks, number: u32, depth: usize) -> String {
    let letters = |first: u8| {
        let (mut n, mut out) = (number.max(1), Vec::new());
        while n > 0 {
            out.push(char::from(first + ((n - 1) % 26) as u8));
            n = (n - 1) / 26;
        }
        out.iter().rev().collect::<String>()
    };
    match marks {
        Marks::Bullet => ["•", "◦", "▪"][depth % 3].to_string(),
        Marks::Decimal => format!("{number}."),
        Marks::LowerLetter => format!("{}.", letters(b'a')),
        Marks::UpperLetter => format!("{}.", letters(b'A')),
        Marks::LowerRoman => format!("{}.", roman(number).to_lowercase()),
        Marks::UpperRoman => format!("{}.", roman(number)),
    }
}

fn roman(mut n: u32) -> String {
    if n == 0 || n >= 4000 {
        return n.to_string();
    }
    const PARTS: [(u32, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut out = String::new();
    for (value, letters) in PARTS {
        while n >= value {
            out.push_str(letters);
            n -= value;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_items_are_marked_as_their_list_says() {
        assert_eq!(marker(Marks::LowerLetter, 28, 0), "ab.");
        assert_eq!(marker(Marks::UpperRoman, 1994, 0), "MCMXCIV.");
        assert_eq!(marker(Marks::Decimal, 5, 0), "5.");
        assert_eq!(marker(Marks::Bullet, 5, 1), "◦");
    }

    #[test]
    fn a_heading_has_the_address_that_markdown_links_use() {
        assert_eq!(slug("What’s new, in 2.0?"), "#whats-new-in-20");
    }
}

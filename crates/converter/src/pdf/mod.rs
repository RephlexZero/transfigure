//! Documents to PDF: which fonts, how it is laid out, and onto which pages.

mod fonts;
mod layout;
mod paint;
mod table;
mod text;

use std::collections::VecDeque;
use std::sync::Arc;

use formats::{Code, Fault, Hop, Job, Note, Report, names};

use crate::doc::model::{Doc, PageBox};
use crate::io::{Input, Sink, all, only};
use crate::packs;
use fonts::{Face, Faces};
use krilla::image::Image;
use layout::{Anchor, Around, Draw, Kind, Layout, Slab, Turn};
use paint::Painter;
use text::Shaper;

const A4: PageBox = PageBox {
    width: 595.28,
    height: 841.89,
    margins: [72.0, 64.0, 72.0, 64.0],
};

pub fn run(inputs: Vec<Input>, hop: &Hop, _job: &Job, out: &mut dyn Sink) -> Result<Report, Fault> {
    let mut input = only(inputs)?;
    let doc = Doc::read(&all(&mut *input.data)?)?;
    let mut report = Report::default();
    let pdf = write(&doc, &mut report)?;
    out.file(&names::output(&input.name, &hop.to), &pdf)?;
    Ok(report)
}

fn write(doc: &Doc, report: &mut Report) -> Result<Vec<u8>, Fault> {
    let (mut wanted, han) = fonts::first(doc);
    loop {
        let absent: Vec<String> = wanted
            .iter()
            .filter(|p| packs::get(p).is_err())
            .map(|p| p.to_string())
            .collect();
        if !absent.is_empty() {
            return Err(Fault::Needs { packs: absent });
        }
        let files: Vec<_> = wanted
            .iter()
            .map(|p| packs::get(p))
            .collect::<Result<_, _>>()?;
        let broken = || Fault::from("A font couldn’t be read.");
        let fonts: Vec<harfrust::Font> = files
            .iter()
            .map(|data| {
                let shared: Arc<dyn AsRef<[u8]> + Send + Sync> = Arc::new(data.clone());
                harfrust::Font::new(shared, 0)
            })
            .collect::<Option<_>>()
            .ok_or_else(broken)?;
        let faces: Vec<Face> = wanted
            .iter()
            .zip(files.iter().zip(&fonts))
            .map(|(pack, (data, font))| Face::new(pack, data, font))
            .collect::<Option<_>>()
            .ok_or_else(broken)?;
        let faces = Faces::new(faces, han);
        let more = fonts::more(doc, &faces);
        if more.is_empty() {
            let kern = doc.body.as_ref().is_none_or(|b| b.kern);
            return set(doc, &Shaper::new(faces, kern), report);
        }
        wanted.extend(more);
    }
}

/// Lays the document out and draws it, leaving out any picture that turns
/// out to be damaged.
fn set(doc: &Doc, shaper: &Shaper, report: &mut Report) -> Result<Vec<u8>, Fault> {
    let mut images = paint::images(doc);
    loop {
        shaper.faces.missing.borrow_mut().clear();
        shaper.faces.emoji.borrow_mut().clear();
        let sizes = paint::sizes(doc, &images);
        let mut pages = Pages::new(doc, shaper, &sizes, &images);
        pages.document();
        match pages.finish() {
            Ok((pdf, count)) => {
                report.pages = Some(count);
                notes(doc, shaper, &images, report);
                return Ok(pdf);
            }
            Err(paint::Failed::Picture(index)) => images[index] = None,
            Err(paint::Failed::Other(why)) => return Err(why.into()),
        }
    }
}

fn notes(doc: &Doc, shaper: &Shaper, images: &[Option<Image>], report: &mut Report) {
    let lost: Vec<String> = doc
        .pictures
        .iter()
        .zip(images)
        .filter(|(_, image)| image.is_none())
        .map(|(p, _)| p.alt.clone())
        .collect();
    if !lost.is_empty() {
        report.note(Note::of(Code::PicturesDropped, lost.len(), lost));
    }
    for (code, letters) in [
        (Code::GlyphsMissing, &shaper.faces.missing),
        (Code::EmojiPlain, &shaper.faces.emoji),
    ] {
        let letters = letters.borrow();
        if !letters.is_empty() {
            report.note(Note::of(
                code,
                letters.len(),
                letters.iter().map(char::to_string),
            ));
        }
    }
}

/// Everything on one page.
pub struct Sheet {
    pub size: [f32; 2],
    pub draws: Vec<Draw>,
    pub anchors: Vec<(Anchor, [f32; 2])>,
}

/// Puts slabs onto pages.
struct Pages<'a, 'f> {
    layout: Layout<'a, 'f>,
    painter: Painter<'a, 'f>,
    page: PageBox,
    /// Added when the source has pages without numbers of its own.
    numbered: bool,
    sheet: Sheet,
    y: f32,
    started: bool,
    /// Whether the page is one the writer began, where space at the top was
    /// meant.
    fresh: bool,
    count: usize,
    waiting: VecDeque<Slab>,
    after: f32,
}

impl<'a, 'f> Pages<'a, 'f> {
    fn new(
        doc: &'a Doc,
        shaper: &'a Shaper<'f>,
        sizes: &'a [Option<[f32; 2]>],
        images: &'a [Option<Image>],
    ) -> Self {
        let page = doc.page.filter(usable).unwrap_or(A4);
        let [top, _, bottom, _] = page.margins;
        let layout = Layout {
            doc,
            shaper,
            // A line's own spacing goes above a picture.
            room: page.height - top - bottom - 24.0,
            wide: page.height.max(page.width) - page.margins[1] - page.margins[3],
            tags: Vec::new(),
            sizes,
        };
        let sheet = Sheet {
            size: [page.width, page.height],
            draws: Vec::new(),
            anchors: Vec::new(),
        };
        Self {
            painter: Painter::new(shaper, images, layout::leads_inside(doc)),
            layout,
            page,
            numbered: doc.page.is_none(),
            sheet,
            y: top,
            started: false,
            fresh: doc.body.is_some(),
            count: 0,
            waiting: VecDeque::new(),
            after: 0.0,
        }
    }

    fn document(&mut self) {
        let doc = self.layout.doc;
        let around = self.layout.around();
        for block in &doc.blocks {
            let piece = self.layout.prepare(block, &around);
            self.add(&piece);
        }
        if !doc.notes.is_empty() {
            self.notes(&around);
        }
        self.flow(true);
    }

    fn add(&mut self, piece: &layout::Piece) {
        let [_, right, _, left] = self.page.margins;
        let width = self.page.width - left - right;
        let (mut slabs, after) = self.layout.lay(piece, width, 1.0);
        if let Some(first) = slabs.first_mut() {
            first.gap = first.gap.max(self.after);
            self.after = after;
        }
        self.waiting.extend(slabs);
        self.flow(false);
    }

    /// The notes, all together at the end.
    fn notes(&mut self, around: &Around) {
        self.add(&layout::Piece::Rule);
        let list = self.layout.tag(Kind::Quote, None);
        for (index, note) in self.layout.doc.notes.iter().enumerate() {
            let tag = self.layout.tag(Kind::Para, list);
            let within = Around {
                size: around.size * 0.88,
                list: 1,
                tag,
                ..around.clone()
            };
            let pieces = self.layout.prepare_all(note, &within);
            let mark = format!("{}.", index + 1);
            let mark = self.layout.shape_plain(&mark, &Default::default(), &within);
            let piece = layout::Piece::List {
                items: vec![(mark, pieces, [tag, tag])],
                indent: 24.0,
                after: 3.0,
            };
            self.after = self.after.max(3.0);
            let [_, right, _, left] = self.page.margins;
            let width = self.page.width - left - right;
            let (mut slabs, after) = self.layout.lay(&piece, width, 1.0);
            if let Some(first) = slabs.first_mut() {
                first.gap = first.gap.max(self.after);
                first.anchor.get_or_insert(Anchor {
                    name: layout::note_name(index),
                    heading: None,
                });
                self.after = after;
            }
            self.waiting.extend(slabs);
            self.flow(false);
        }
    }

    fn top(&self) -> f32 {
        self.page.margins[0]
    }

    fn bottom(&self) -> f32 {
        self.sheet.size[1] - self.page.margins[2]
    }

    fn left(&self) -> f32 {
        self.page.margins[3]
    }

    /// Ends this page and starts another, turned if asked.
    fn next(&mut self, size: [f32; 2]) {
        if self.started {
            let blank = Sheet {
                size,
                draws: Vec::new(),
                anchors: Vec::new(),
            };
            let sheet = std::mem::replace(&mut self.sheet, blank);
            self.close(sheet);
        } else {
            self.sheet.size = size;
        }
        self.y = self.top();
        self.started = false;
        self.fresh = false;
    }

    fn close(&mut self, mut sheet: Sheet) {
        self.count += 1;
        if self.numbered {
            let mut around = self.layout.around();
            around.size = 8.0;
            around.colour = [87, 83, 78];
            let number =
                self.layout
                    .shape_plain(&self.count.to_string(), &Default::default(), &around);
            let wide = number.widths()[1];
            let at = [(sheet.size[0] - wide) / 2.0, sheet.size[1] - 34.0];
            self.layout.number(&number, at, &mut sheet.draws);
        }
        self.painter.page(sheet);
    }

    /// Places what is waiting, as far as it is known what must stay together.
    fn flow(&mut self, all: bool) {
        let bound = self.waiting.iter().rev().take_while(|s| s.keep).count();
        let hold = if all { 0 } else { bound };
        while self.waiting.len() > hold {
            let Some(slab) = self.waiting.pop_front() else {
                break;
            };
            if let Some(turn) = slab.turn {
                let [w, h] = [self.page.width, self.page.height];
                match turn {
                    Turn::Page if !self.started => {}
                    Turn::Page => {
                        self.next(self.sheet.size);
                        self.fresh = self.layout.doc.body.is_some();
                    }
                    Turn::Sideways if w >= h => {}
                    Turn::Sideways => self.next([h, w]),
                    Turn::Upright => self.next([w, h]),
                }
                continue;
            }
            if slab.keep && self.turns_after(&slab) {
                // What leads a sideways table goes onto its page.
                self.waiting.push_front(slab);
                continue;
            }
            let gap = if self.started || self.fresh {
                slab.gap
            } else {
                0.0
            };
            let room = self.bottom() - self.y - gap;
            let full = self.bottom() - self.top();
            let mut need = slab.least();
            if slab.keep {
                for next in &self.waiting {
                    need += next.gap + if next.keep { next.height } else { next.least() };
                    if !next.keep || need > full {
                        break;
                    }
                }
                if need > full {
                    need = slab.least();
                }
            }
            if self.started && need > room + 0.01 {
                self.waiting.push_front(slab);
                self.next(self.sheet.size);
                continue;
            }
            if !self.started && self.repeat(&slab) {
                self.waiting.push_front(slab);
                continue;
            }
            if slab.height <= room + 0.01 {
                self.put(slab, gap);
                continue;
            }
            // Too tall for what is left. Only a big row is worth cutting.
            if self.started && slab.height < full * 0.3 {
                self.waiting.push_front(slab);
                self.next(self.sheet.size);
                continue;
            }
            match slab.row.clone() {
                None => self.put(slab, gap),
                Some(row) => {
                    let (here, rest) = match row.split(room, !self.started) {
                        (None, Some(Slab { row: Some(row), .. })) => row.split(room, true),
                        done => done,
                    };
                    let more = rest.is_some();
                    if let Some(here) = here {
                        self.put(here, gap);
                    }
                    if let Some(rest) = rest {
                        self.waiting.push_front(rest);
                    }
                    if more {
                        self.next(self.sheet.size);
                    }
                }
            }
        }
    }

    /// Moves a page turn that follows a heading to before it.
    fn turns_after(&mut self, slab: &Slab) -> bool {
        let next = self.waiting.iter().position(|s| !s.keep);
        let turn = next.filter(|at| self.waiting[*at].turn == Some(Turn::Sideways));
        let above: f32 = self
            .waiting
            .iter()
            .take(turn.unwrap_or(0))
            .map(|s| s.height)
            .sum();
        let sideways = self.page.width >= self.page.height;
        if sideways || turn.is_none() || slab.height + above > self.page.width / 3.0 {
            return false;
        }
        let turn = turn.and_then(|at| self.waiting.remove(at));
        // The caller puts the slab itself back in front.
        if self.started {
            self.next([self.page.height, self.page.width]);
        } else {
            self.sheet.size = [self.page.height, self.page.width];
        }
        turn.is_some()
    }

    /// Puts a table's header above a row that starts a page.
    fn repeat(&mut self, slab: &Slab) -> bool {
        let heads = match &slab.row {
            Some(row) if !row.heads.is_empty() => row.heads.clone(),
            _ => return false,
        };
        let tall: f32 = heads.iter().map(|h| h.height).sum();
        let full = self.bottom() - self.top();
        if tall > full * 0.4 || tall + slab.least() > full {
            return false;
        }
        heads.iter().for_each(|h| self.put(h.clone(), 0.0));
        true
    }

    fn put(&mut self, slab: Slab, gap: f32) {
        let at = [self.left(), self.y + gap];
        if let Some(anchor) = &slab.anchor {
            self.sheet.anchors.push((anchor.clone(), at));
        }
        self.y += gap + slab.height;
        self.started = true;
        draw(slab, at, gap, &mut self.sheet.draws);
    }

    fn finish(mut self) -> Result<(Vec<u8>, u32), paint::Failed> {
        if self.started || self.count == 0 {
            let empty = Sheet {
                size: self.sheet.size,
                draws: Vec::new(),
                anchors: Vec::new(),
            };
            let sheet = std::mem::replace(&mut self.sheet, empty);
            self.close(sheet);
        }
        let pdf = self.painter.finish(self.layout.doc, &self.layout.tags)?;
        Ok((pdf, self.count as u32))
    }
}

/// A slab with its top left corner at a place on the page.
fn draw(slab: Slab, [x, y]: [f32; 2], gap: f32, out: &mut Vec<Draw>) {
    for (left, width, colour, through) in &slab.bands {
        let above = if *through { gap } else { 0.0 };
        out.push(Draw::Rect {
            area: [x + left, y - above, *width, slab.height + above],
            colour: *colour,
        });
    }
    if let Some(row) = slab.row {
        row.draw([x, y], slab.height, out);
    }
    out.extend(slab.draws.into_iter().map(|mut draw| {
        match &mut draw {
            Draw::Text { at, .. } => *at = [at[0] + x, at[1] + y],
            Draw::Rect { area, .. } | Draw::Picture { area, .. } | Draw::Link { area, .. } => {
                area[0] += x;
                area[1] += y;
            }
        }
        draw
    }));
}

/// Whether a page has room for anything between its margins.
fn usable(page: &PageBox) -> bool {
    let [top, right, bottom, left] = page.margins;
    let sound = |v: f32| v.is_finite() && v >= 0.0;
    page.margins.iter().all(|m| sound(*m))
        && page.width <= 14_400.0
        && page.height <= 14_400.0
        && page.width - left - right >= 72.0
        && page.height - top - bottom >= 72.0
}

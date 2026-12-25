//! Draws pages into a PDF, with its links, its outline and the structure
//! that lets it be read aloud.

use std::collections::HashMap;
use std::num::{NonZeroU16, NonZeroU32, NonZeroU64};
use std::rc::Rc;

use krilla::action::{Action, LinkAction};
use krilla::annotation::{Annotation, LinkAnnotation, Target};
use krilla::color::rgb;
use krilla::destination::XyzDestination;
use krilla::error::KrillaError;
use krilla::geom::{PathBuilder, Point, Rect, Size, Transform};
use krilla::image::Image;
use krilla::metadata::Metadata;
use krilla::outline::{Outline, OutlineNode};
use krilla::page::PageSettings;
use krilla::paint::{Fill, Stroke};
use krilla::surface::Surface;
use krilla::tagging as tags;
use krilla::text::{GlyphId, KrillaGlyph};
use krilla::{Data, Document};
use tags::{ArtifactType, ContentTag, SpanTag, Tag as Is, TagGroup, TagTree};

use super::layout::{Draw, Kind, Node, Tag};
use super::text::{Glyph, Rgb, Shaper};
use super::{Anchor, Sheet};
use crate::doc::model::{Doc, Marks, Picture};

pub enum Failed {
    /// A picture is damaged, and the rest would be fine without it.
    Picture(usize),
    Other(String),
}

pub fn images(doc: &Doc) -> Vec<Option<Image>> {
    doc.pictures.iter().map(image).collect()
}

/// How large each picture is shown: as the document says, or else at 96
/// pixels to the inch.
pub fn sizes(doc: &Doc, images: &[Option<Image>]) -> Vec<Option<[f32; 2]>> {
    let size = |(picture, image): (&Picture, &Option<Image>)| {
        let (width, height) = image.as_ref()?.size();
        let own = picture.size.filter(|s| s.iter().all(|v| *v > 0.0));
        own.or(Some([width as f32 * 0.75, height as f32 * 0.75]))
    };
    doc.pictures.iter().zip(images).map(size).collect()
}

fn image(picture: &Picture) -> Option<Image> {
    let data = || Data::from(picture.bytes.clone());
    match picture.id.as_str() {
        "png" => Image::from_png(data(), false).ok(),
        "jpg" => Image::from_jpeg(data(), false).ok(),
        "gif" => Image::from_gif(data(), false).ok(),
        "webp" => Image::from_webp(data(), false).ok(),
        "bmp" => {
            let made = image::load_from_memory_with_format(&picture.bytes, image::ImageFormat::Bmp);
            let pixels = made.ok()?.into_rgba8();
            let (width, height) = pixels.dimensions();
            Some(Image::from_rgba8(pixels.into_raw(), width, height))
        }
        _ => None,
    }
}

enum Child {
    Drawn(tags::Identifier),
    Node(u32),
}

pub struct Painter<'a, 'f> {
    shaper: &'a Shaper<'f>,
    images: &'a [Option<Image>],
    document: Document,
    /// Pages whose links lead to places not drawn yet.
    held: Option<Vec<Sheet>>,
    drawn: usize,
    outline: Vec<(u8, String, XyzDestination)>,
    spoken: HashMap<u32, Vec<Child>>,
}

fn colour([r, g, b]: Rgb) -> rgb::Color {
    rgb::Color::new(r, g, b)
}

impl<'a, 'f> Painter<'a, 'f> {
    /// `hold` when the document has links to places in itself.
    pub fn new(shaper: &'a Shaper<'f>, images: &'a [Option<Image>], hold: bool) -> Self {
        Self {
            shaper,
            images,
            document: Document::new(),
            held: hold.then(Vec::new),
            drawn: 0,
            outline: Vec::new(),
            spoken: HashMap::new(),
        }
    }

    pub fn page(&mut self, sheet: Sheet) {
        match &mut self.held {
            Some(held) => held.push(sheet),
            None => self.paint(sheet, &HashMap::new()),
        }
    }

    fn paint(&mut self, sheet: Sheet, places: &HashMap<String, XyzDestination>) {
        let index = self.drawn;
        self.drawn += 1;
        for (Anchor { heading, .. }, at) in &sheet.anchors {
            if let Some((level, words)) = heading.clone().filter(|h| !h.1.is_empty()) {
                self.outline.push((level, words, place(index, *at)));
            }
        }
        let [width, height] = sheet.size;
        let Some(settings) = PageSettings::from_wh(width, height) else {
            return;
        };
        let mut page = self.document.start_page_with(settings);
        let mut links: Vec<([f32; 4], Rc<str>)> = Vec::new();
        let mut surface = page.surface();
        let mut open: Option<Tag> = None;
        for draw in sheet.draws {
            let tag = match &draw {
                Draw::Text { tag, .. } | Draw::Picture { tag, .. } => *tag,
                Draw::Rect { .. } => None,
                Draw::Link { area, to } => {
                    links.push((*area, to.clone()));
                    continue;
                }
            };
            if open != Some(tag) {
                if open.is_some() {
                    surface.end_tagged();
                }
                let content = match (&draw, tag) {
                    (Draw::Text { .. }, Some(_)) => ContentTag::Span(SpanTag::empty()),
                    (_, Some(_)) => ContentTag::Other,
                    _ => ContentTag::Artifact(tags::Artifact::with_kind(ArtifactType::Other)),
                };
                let drawn = surface.start_tagged(content);
                if let Some(tag) = tag {
                    self.spoken
                        .entry(tag)
                        .or_default()
                        .push(Child::Drawn(drawn));
                }
                open = Some(tag);
            }
            stroke_or_fill(&mut surface, draw, self.shaper, self.images);
        }
        if open.is_some() {
            surface.end_tagged();
        }
        surface.finish();
        for ([x, y, w, h], to) in links {
            let target = match to.strip_prefix('#') {
                Some(_) => match places.get(&*to) {
                    Some(place) => Target::Destination(place.clone().into()),
                    None => continue,
                },
                None => Target::Action(Action::Link(LinkAction::new(to.to_string()))),
            };
            let Some(area) = Rect::from_xywh(x, y, w.max(1.0), h.max(1.0)) else {
                continue;
            };
            page.add_annotation(Annotation::new_link(
                LinkAnnotation::new(area, target),
                Some(to.to_string()),
            ));
        }
        page.finish();
    }

    pub fn finish(mut self, doc: &Doc, nodes: &[Node]) -> Result<Vec<u8>, Failed> {
        if let Some(held) = self.held.take() {
            let mut places = HashMap::new();
            for (index, sheet) in held.iter().enumerate() {
                for (anchor, at) in &sheet.anchors {
                    places
                        .entry(anchor.name.clone())
                        .or_insert_with(|| place(index, *at));
                }
            }
            held.into_iter().for_each(|s| self.paint(s, &places));
        }

        let mut outline = Outline::new();
        let mut rest = self.outline.as_slice();
        while !rest.is_empty() {
            outline.push_child(branch(&mut rest));
        }
        self.document.set_outline(outline);

        let mut metadata = Metadata::new().producer("Transfigure".into());
        let heading = self.outline.first().map(|(_, words, _)| words.clone());
        if let Some(title) = doc.title.clone().or(heading) {
            metadata = metadata.title(title);
        }
        if let Some(language) = &doc.language {
            metadata = metadata.language(language.clone());
        }
        self.document.set_metadata(metadata);

        // A node goes before its later siblings, wherever it was drawn.
        let mut top: Vec<u32> = Vec::new();
        for (i, node) in nodes.iter().enumerate() {
            match node.parent {
                Some(parent) => {
                    let siblings = self.spoken.entry(parent).or_default();
                    siblings.push(Child::Node(i as u32));
                }
                None => top.push(i as u32),
            }
        }
        let mut tree = TagTree::new().with_lang(doc.language.clone());
        for node in top {
            if let Some(group) = group(node, nodes, &mut self.spoken) {
                tree.push(group);
            }
        }
        self.document.set_tag_tree(tree);

        self.document.finish().map_err(|e| match e {
            KrillaError::Image(_, Some(at), _) | KrillaError::SixteenBitImage(_, Some(at)) => {
                Failed::Picture(at.get() as usize - 1)
            }
            other => Failed::Other(format!("The PDF couldn’t be written: {other}.")),
        })
    }
}

fn place(page: usize, [x, y]: [f32; 2]) -> XyzDestination {
    XyzDestination::new(page, Point::from_xy(x, y))
}

/// A heading and the smaller ones under it.
fn branch(rest: &mut &[(u8, String, XyzDestination)]) -> OutlineNode {
    let ((level, words, place), after) = rest.split_first().expect("one is left");
    *rest = after;
    let mut node = OutlineNode::new(words.clone(), place.clone());
    while rest.first().is_some_and(|next| next.0 > *level) {
        node.push_child(branch(rest));
    }
    node
}

fn group(at: u32, nodes: &[Node], spoken: &mut HashMap<u32, Vec<Child>>) -> Option<TagGroup> {
    let children = spoken.remove(&at)?;
    let kind = &nodes[at as usize].kind;
    let mut group = match kind {
        Kind::Heading(level, words) => TagGroup::new(Is::Hn(
            NonZeroU16::new(u16::from(*level)).unwrap_or(NonZeroU16::MIN),
            Some(words.clone()),
        )),
        Kind::Para => TagGroup::new(Is::P),
        Kind::List(marks) => TagGroup::new(Is::L(match marks {
            Marks::Bullet => tags::ListNumbering::Disc,
            Marks::Decimal => tags::ListNumbering::Decimal,
            Marks::LowerLetter => tags::ListNumbering::LowerAlpha,
            Marks::UpperLetter => tags::ListNumbering::UpperAlpha,
            Marks::LowerRoman => tags::ListNumbering::LowerRoman,
            Marks::UpperRoman => tags::ListNumbering::UpperRoman,
        })),
        Kind::Item => TagGroup::new(Is::LI),
        Kind::Label => TagGroup::new(Is::Lbl),
        Kind::Body => TagGroup::new(Is::LBody),
        Kind::Quote => TagGroup::new(Is::BlockQuote),
        Kind::Code => TagGroup::new(Is::Code),
        Kind::Table => TagGroup::new(Is::Table),
        Kind::Row => TagGroup::new(Is::TR),
        Kind::HeadCell => TagGroup::new(Is::TH(tags::TableHeaderScope::Column)),
        Kind::Cell([across, down]) => TagGroup::new(
            Is::TD
                .with_col_span(NonZeroU32::new(*across))
                .with_row_span(NonZeroU32::new(*down)),
        ),
        Kind::Figure(alt) => TagGroup::new(Is::Figure(Some(alt.clone()))),
        Kind::Maths(text) => TagGroup::new(Is::Formula(Some(text.clone()))),
    };
    for child in children {
        match child {
            Child::Drawn(drawn) => group.push(drawn),
            Child::Node(inner) => {
                if let Some(inner) = self::group(inner, nodes, spoken) {
                    group.push(inner);
                }
            }
        }
    }
    (!group.children.is_empty()).then_some(group)
}

fn stroke_or_fill(surface: &mut Surface, draw: Draw, shaper: &Shaper, images: &[Option<Image>]) {
    let fill = |c: Rgb| Fill {
        paint: colour(c).into(),
        ..Fill::default()
    };
    match draw {
        Draw::Text {
            at: [x, y],
            face,
            size,
            colour: ink,
            thicken,
            glyphs,
            text,
            range,
            ..
        } => {
            surface.set_fill(Some(fill(ink)));
            surface.set_stroke(thicken.then(|| Stroke {
                paint: colour(ink).into(),
                width: size * 0.03,
                ..Stroke::default()
            }));
            let mut piece = text[range.clone()].to_string();
            let mut glyphs = drawn(&glyphs, range.start, piece.len(), size);
            join(&mut glyphs, &mut piece);
            let font = shaper.faces.all[face].font.clone();
            surface.draw_glyphs(Point::from_xy(x, y), &glyphs, font, &piece, size, false);
        }
        Draw::Rect {
            area: [x, y, w, h],
            colour: ink,
        } => {
            let Some(area) = Rect::from_xywh(x, y, w, h) else {
                return;
            };
            surface.set_fill(Some(fill(ink)));
            surface.set_stroke(None);
            let mut path = PathBuilder::new();
            path.push_rect(area);
            if let Some(path) = path.finish() {
                surface.draw_path(&path);
            }
        }
        Draw::Picture {
            area: [x, y, w, h],
            index,
            ..
        } => {
            let (Some(Some(image)), Some(size)) = (images.get(index), Size::from_wh(w, h)) else {
                return;
            };
            if let Some(at) = NonZeroU64::new(index as u64 + 1) {
                surface.set_location(at);
            }
            surface.push_transform(&Transform::from_translate(x, y));
            surface.draw_image(image.clone(), size);
            surface.pop();
            surface.reset_location();
        }
        Draw::Link { .. } => {}
    }
}

/// Lam with alef is one glyph, and readers that turn a line of Arabic round
/// turn the two letters round as well, unless they are given as one.
fn join(glyphs: &mut [KrillaGlyph], text: &mut String) {
    for glyph in glyphs {
        let one = match &text[glyph.text_range.clone()] {
            "\u{644}\u{622}" => '\u{fef5}',
            "\u{644}\u{623}" => '\u{fef7}',
            "\u{644}\u{625}" => '\u{fef9}',
            "\u{644}\u{627}" => '\u{fefb}',
            _ => continue,
        };
        let at = text.len();
        text.push(one);
        glyph.text_range = at..text.len();
    }
}

/// Glyphs as the PDF writer wants them: each with the letters it stands for.
fn drawn(glyphs: &[Glyph], from: usize, length: usize, size: f32) -> Vec<KrillaGlyph> {
    let mut starts: Vec<usize> = glyphs.iter().map(|g| g.at as usize - from).collect();
    starts.sort_unstable();
    starts.dedup();
    glyphs
        .iter()
        .map(|g| {
            let at = g.at as usize - from;
            let next = starts.partition_point(|s| *s <= at);
            KrillaGlyph {
                glyph_id: GlyphId::new(g.id),
                text_range: at..starts.get(next).copied().unwrap_or(length),
                x_advance: g.advance / size,
                x_offset: g.shift[0] / size,
                y_offset: g.shift[1] / size,
                y_advance: 0.0,
                location: None,
            }
        })
        .collect()
}

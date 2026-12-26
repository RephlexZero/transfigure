//! What is on a page: letters and where they stand, straight lines, and how
//! many pictures. Lengths are in points, from the upper left corner of the
//! page as it is shown.

use std::collections::{BTreeMap, HashMap};

use hayro_cmap::{BfString, WritingMode};
use hayro_font::FontCache;
use hayro_interpret::font::{Glyph as Drawn, GlyphRun};
use hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
    InterpreterCache, InterpreterSettings, SoftMask, TransformExt, interpret_page,
};
use hayro_syntax::object::{Array, Dict, Name, Stream};
use hayro_syntax::page::Page;
use kurbo::{Affine, BezPath, PathEl, Point, Rect, Shape, Vec2};

#[derive(Clone, Debug, PartialEq)]
pub struct Glyph {
    pub text: String,
    pub x0: f32,
    pub x1: f32,
    pub base: f32,
    pub size: f32,
    pub face: Face,
    /// Into the page's links.
    pub link: Option<usize>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Face {
    pub bold: bool,
    pub italic: bool,
    pub mono: bool,
}

/// A straight line along the page, as thin as it may be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rule {
    pub upright: bool,
    /// Where it lies across its own direction.
    pub at: f32,
    pub from: f32,
    pub to: f32,
}

/// Everything that reads in one direction. Pages have others beside it, such
/// as a note along the margin.
#[derive(Clone, Debug, Default)]
pub struct Layer {
    pub size: [f32; 2],
    pub glyphs: Vec<Glyph>,
    pub rules: Vec<Rule>,
}

#[derive(Debug, Default)]
pub struct Seen {
    /// The one with the most letters is first.
    pub layers: Vec<Layer>,
    pub links: Vec<String>,
    pub pictures: usize,
    /// Letters that don't say which they are.
    pub nameless: usize,
}

const EM: f64 = 1000.0;
/// Below this a picture is decoration.
const PICTURE: f64 = 24.0;
const THIN: f64 = 3.0;

type Turned = BTreeMap<i32, Vec<Glyph>>;
/// Stands in for degrees where the writing runs down the page.
const VERTICAL: i32 = 1000;

struct Eye {
    /// Letters by the way they run, in degrees.
    turned: Turned,
    unseen: Turned,
    rules: Vec<Rule>,
    page: Rect,
    faces: HashMap<u128, Face>,
    links: Vec<(Rect, usize)>,
    pictures: usize,
    nameless: usize,
    /// How deep in marked content, and where content that isn't part of the
    /// text began.
    depth: usize,
    aside: Option<usize>,
}

impl Eye {
    /// Reads along the text's own direction, whichever way that is.
    fn put(&mut self, text: String, at: Affine, wide: f64, face: Face, vertical: bool, seen: bool) {
        let origin = at * Point::ZERO;
        let up = at * Point::new(0.0, EM) - origin;
        let along = at * Point::new(EM, 0.0) - origin;
        if !self.page.contains(origin) || !origin.is_finite() || !up.is_finite() {
            return;
        }
        let angle = along.y.atan2(along.x).to_degrees().rem_euclid(360.0);
        let quarter = (angle / 90.0).round() * 90.0;
        let way = match (angle - quarter).abs() < 8.0 {
            _ if vertical => VERTICAL,
            true => quarter as i32 % 360,
            // The names of rivers on a map.
            false => (angle / 5.0).round() as i32 * 5,
        };
        let end = at * Point::new(wide, 0.0);
        let (w, h) = (self.page.width(), self.page.height());
        let lay = |p: Point| match way {
            0 => p,
            90 | VERTICAL => Point::new(p.y, w - p.x),
            180 => Point::new(w - p.x, h - p.y),
            270 => Point::new(h - p.y, p.x),
            _ => Affine::rotate_about(-angle.to_radians(), self.page.center()) * p,
        };
        let size = up.hypot().max(along.hypot() * 0.1) as f32;
        let (from, to) = match vertical {
            true => (lay(origin), lay(origin) + Vec2::new(size.into(), 0.0)),
            false => (lay(origin), lay(end)),
        };
        if !(0.5..=2000.0).contains(&size) {
            return;
        }
        let middle = origin.midpoint(end) + up * 0.2;
        let link = self.links.iter().find(|(r, _)| r.contains(middle));
        let glyph = Glyph {
            text,
            x0: from.x.min(to.x) as f32,
            x1: from.x.max(to.x) as f32,
            base: from.y as f32,
            size,
            face,
            link: link.map(|(_, i)| *i),
        };
        let all = if seen {
            &mut self.turned
        } else {
            &mut self.unseen
        };
        // Drawn again a hair further along, it is a way to make it bold.
        let near = |g: &&mut Glyph| {
            let apart = (g.x0 - glyph.x0).abs().max((g.base - glyph.base).abs());
            g.text == glyph.text && apart < size * 0.12 && (g.size - size).abs() < 0.1
        };
        let all = all.entry(way).or_default();
        match all.iter_mut().rev().take(400).find(near) {
            Some(twin) if !glyph.text.trim().is_empty() => twin.face.bold = true,
            _ => all.push(glyph),
        }
    }

    fn rule(&mut self, a: Point, b: Point) {
        let (dx, dy) = ((a.x - b.x).abs(), (a.y - b.y).abs());
        let upright = dx < dy;
        if dx.min(dy) > 0.7 || dx.max(dy) < 4.0 {
            return;
        }
        let (at, from, to) = match upright {
            true => ((a.x + b.x) / 2.0, a.y.min(b.y), a.y.max(b.y)),
            false => ((a.y + b.y) / 2.0, a.x.min(b.x), a.x.max(b.x)),
        };
        self.rules.push(Rule {
            upright,
            at: at as f32,
            from: from as f32,
            to: to as f32,
        });
    }
}

fn plain(text: BfString) -> String {
    match text {
        BfString::Char(c) => c.to_string(),
        BfString::String(s) => s,
    }
}

impl<'a> Device<'a> for Eye {
    fn draw_path(&mut self, path: &BezPath, props: DrawProps<'a>, mode: &DrawMode) {
        if self.rules.len() > 20_000 || matches!(mode, DrawMode::Invisible) {
            return;
        }
        let filled = matches!(mode, DrawMode::Fill(_));
        if filled {
            // A line may be drawn as a very thin box.
            for part in subpaths(path) {
                let area = (props.transform * part).bounding_box();
                let middle = area.center();
                if area.height() <= THIN && area.width() > area.height() * 3.0 {
                    self.rule((area.x0, middle.y).into(), (area.x1, middle.y).into());
                } else if area.width() <= THIN && area.height() > area.width() * 3.0 {
                    self.rule((middle.x, area.y0).into(), (middle.x, area.y1).into());
                }
            }
            return;
        }
        let (mut start, mut now) = (Point::ZERO, Point::ZERO);
        for part in path {
            let next = match part {
                PathEl::MoveTo(p) => {
                    start = p;
                    now = p;
                    continue;
                }
                PathEl::LineTo(p) => p,
                PathEl::ClosePath => start,
                PathEl::QuadTo(_, p) | PathEl::CurveTo(_, _, p) => {
                    now = p;
                    continue;
                }
            };
            self.rule(props.transform * now, props.transform * next);
            now = next;
        }
    }

    fn push_clip_path(&mut self, _: &ClipPath) {}

    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'a>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }

    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, mode: &DrawMode) {
        if self.aside.is_some() {
            return;
        }
        let seen = !matches!(mode, DrawMode::Invisible);
        let vertical = run.writing_mode() == WritingMode::Vertical;
        for glyph in run.glyphs() {
            let text = glyph.as_unicode().map(plain).unwrap_or_default();
            let text: String = text
                .chars()
                .filter(|c| !c.is_control() || *c == '\t')
                .collect();
            if text.is_empty() || text.contains('\u{fffd}') {
                self.nameless += usize::from(seen);
                continue;
            }
            let (wide, face) = match &**glyph {
                Drawn::Outline(g) => {
                    let face = self.faces.get(&g.identifier().font_key());
                    (g.advance_width().unwrap_or(500.0), face.copied())
                }
                Drawn::Type3(g) => (g.advance_width().unwrap_or(0.0), None),
            };
            let at = props.transform * glyph.transform();
            self.put(
                text,
                at,
                wide.into(),
                face.unwrap_or_default(),
                vertical,
                seen,
            );
        }
    }

    fn draw_image(&mut self, _: Image<'a, '_>, props: ImageDrawProps<'a>) {
        let area = props
            .transform
            .transform_rect_bbox(Rect::new(0.0, 0.0, 1.0, 1.0));
        let area = area.intersect(self.page);
        if area.width() > PICTURE && area.height() > PICTURE {
            self.pictures += 1;
        }
    }

    fn pop_clip(&mut self) {}

    fn pop_transparency_group(&mut self) {}

    fn begin_marked_content(&mut self, tag: &[u8], _: Option<&Dict<'_>>) {
        self.depth += 1;
        if tag == b"Artifact" && self.aside.is_none() {
            self.aside = Some(self.depth);
        }
    }

    fn end_marked_content(&mut self) {
        if self.aside == Some(self.depth) {
            self.aside = None;
        }
        self.depth = self.depth.saturating_sub(1);
    }
}

fn subpaths(path: &BezPath) -> impl Iterator<Item = BezPath> + '_ {
    let parts = path.elements();
    let starts = parts.iter().enumerate();
    let starts: Vec<usize> = starts
        .filter(|(_, e)| matches!(e, PathEl::MoveTo(_)))
        .map(|(i, _)| i)
        .collect();
    let ends: Vec<usize> = starts
        .iter()
        .skip(1)
        .copied()
        .chain([parts.len()])
        .collect();
    let all = starts.into_iter().zip(ends);
    all.map(|(from, to)| BezPath::from_vec(parts[from..to].to_vec()))
}

/// What the page's fonts look like, by the key that its letters carry.
fn faces<'a>(
    resources: Option<Dict<'a>>,
    settings: &InterpreterSettings,
    cache: &FontCache<'a>,
    found: &mut HashMap<u128, Face>,
    depth: u8,
) {
    let Some(resources) = resources else { return };
    let fonts = resources
        .get::<Dict<'_>>(b"Font" as &[u8])
        .unwrap_or_default();
    for (name, _) in fonts.entries() {
        let Some(dict) = fonts.get::<Dict<'_>>(name.as_ref()) else {
            continue;
        };
        let Some(face) = face(&dict) else { continue };
        let font = cache.font(&dict, &settings.font_resolver, &settings.cmap_resolver);
        let Some(font) = font else { continue };
        // Every letter of a font has the same key.
        let code = font.read_code(b"A\0", 0);
        if let hayro_font::FontGlyph::Outline(g) = font.glyph(font.map_code(code), code) {
            found.insert(g.identifier().font_key(), face);
        }
    }
    let drawings = resources
        .get::<Dict<'_>>(b"XObject" as &[u8])
        .unwrap_or_default();
    if depth == 0 || drawings.entries().count() > 200 {
        return;
    }
    for (name, _) in drawings.entries() {
        let Some(drawing) = drawings.get::<Stream<'_>>(name.as_ref()) else {
            continue;
        };
        let inside = drawing.dict().get::<Dict<'_>>(b"Resources" as &[u8]);
        faces(inside, settings, cache, found, depth - 1);
    }
}

fn face(font: &Dict<'_>) -> Option<Face> {
    let name = font.get::<Name<'_>>(b"BaseFont" as &[u8])?;
    let name = name.as_str().to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| name.contains(w));
    let inner = font.get::<Array<'_>>(b"DescendantFonts" as &[u8]);
    let inner = inner.and_then(|all| all.iter::<Dict<'_>>().next());
    let about = inner
        .as_ref()
        .unwrap_or(font)
        .get::<Dict<'_>>(b"FontDescriptor" as &[u8]);
    let flags = about.as_ref().and_then(|d| d.get::<u32>(b"Flags" as &[u8]));
    let flags = flags.unwrap_or(0);
    let weight = about
        .as_ref()
        .and_then(|d| d.get::<f32>(b"FontWeight" as &[u8]));
    // The fonts of TeX: cmbx is bold, cmti is italic, cmtt is a typewriter.
    let tex = |words: &[&str]| {
        let bare = name.rsplit('+').next().unwrap_or(&name);
        words.iter().any(|w| bare.starts_with(w))
    };
    Some(Face {
        bold: weight.is_some_and(|w| w >= 600.0)
            || flags & 1 << 18 != 0
            || has(&["bold", "black", "heavy", "semibd", "-demi", "medi"])
            || tex(&["cmbx", "cmb1", "sfbx", "cmssbx", "ptmb"]),
        italic: flags & 1 << 6 != 0
            || has(&["italic", "oblique", "-ital", "reguital"])
            || tex(&["cmti", "cmsl", "cmmi", "sfti"]),
        mono: flags & 1 != 0
            || has(&["mono", "courier", "consolas", "menlo", "typewriter"])
            || tex(&["cmtt", "sftt"]),
    })
}

fn links(page: &Page<'_>, at: Affine) -> Vec<(Rect, String)> {
    let mut found = Vec::new();
    let annots = page.raw().get::<Array<'_>>(b"Annots" as &[u8]);
    for annot in annots.iter().flat_map(|a| a.iter::<Dict<'_>>()) {
        let action = annot.get::<Dict<'_>>(b"A" as &[u8]);
        let uri = action.and_then(|a| a.get::<hayro_syntax::object::String<'_>>(b"URI" as &[u8]));
        let area = annot.get::<hayro_syntax::object::Rect>(b"Rect" as &[u8]);
        if let (Some(uri), Some(area)) = (uri, area) {
            let area = Rect::new(area.x0, area.y0, area.x1, area.y1);
            let uri = std::string::String::from_utf8_lossy(uri.as_bytes()).into_owned();
            if ["http:", "https:", "mailto:"]
                .iter()
                .any(|s| uri.starts_with(s))
            {
                found.push((at.transform_rect_bbox(area), uri));
            }
        }
    }
    found
}

pub fn look<'a>(
    page: &Page<'a>,
    cache: &InterpreterCache<'a>,
    fonts: &FontCache<'a>,
    settings: &InterpreterSettings,
) -> Seen {
    let at = page.initial_transform(true).to_kurbo();
    let (w, h) = page.render_dimensions();
    let shown = Rect::new(0.0, 0.0, w.into(), h.into());
    let mut found = HashMap::new();
    let resources = page.raw().get::<Dict<'_>>(b"Resources" as &[u8]);
    faces(resources, settings, fonts, &mut found, 3);
    let links = links(page, at);
    let mut eye = Eye {
        turned: Default::default(),
        unseen: Default::default(),
        rules: Vec::new(),
        page: shown,
        faces: found,
        links: links
            .iter()
            .enumerate()
            .map(|(i, (r, _))| (*r, i))
            .collect(),
        pictures: 0,
        nameless: 0,
        depth: 0,
        aside: None,
    };
    let mut context = Context::new(at, shown, cache, page.xref(), settings.clone());
    interpret_page(page, &mut context, &mut eye);

    // Text that isn't drawn is what a scanner read. It counts where there is
    // no other.
    let count = |all: &Turned| all.values().map(Vec::len).sum::<usize>();
    let scanned = count(&eye.unseen) > count(&eye.turned) * 4;
    let turned = if scanned { eye.unseen } else { eye.turned };
    let mut layers: Vec<Layer> = turned
        .into_iter()
        .map(|(way, glyphs)| Layer {
            size: match way {
                90 | 270 | VERTICAL => [h, w],
                _ => [w, h],
            },
            rules: if way == 0 {
                eye.rules.clone()
            } else {
                Vec::new()
            },
            glyphs,
        })
        .filter(|layer| layer.glyphs.iter().any(|g| !g.text.trim().is_empty()))
        .collect();
    layers.sort_by_key(|layer| std::cmp::Reverse(layer.glyphs.len()));
    Seen {
        layers,
        links: links.into_iter().map(|(_, uri)| uri).collect(),
        pictures: eye.pictures,
        nameless: eye.nameless,
    }
}

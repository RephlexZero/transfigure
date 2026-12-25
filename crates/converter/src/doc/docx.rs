//! DOCX (Office Open XML) reading. The writer is in `docx_write.rs`.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use super::assemble::{
    Parts, drop_dominant, hyperlink_target, is_empty, normalise, para as para_of, push_text,
};
use super::model::{
    Align, Block, Body, Cell as TableCell, Dir, Inline, List, Marks, PageBox, Para, Shift, Style,
    Table,
};
use super::package::{Package, resolve};
use crate::xml::{self, Element};
use formats::{Fault, Report};

const MAX_TABLE_DEPTH: usize = 24;
/// Spans beyond this are damage, not tables.
const MAX_SPAN: usize = 64;
const EMU_PER_POINT: f32 = 12700.0;
const TWIPS_PER_POINT: f32 = 20.0;

// ── Properties ──────────────────────────────────────────

/// What a run or a style says about text, where it says anything.
#[derive(Clone, Default)]
struct RunProps {
    bold: Option<bool>,
    italic: Option<bool>,
    strike: Option<bool>,
    underline: Option<bool>,
    mark: Option<bool>,
    shift: Option<Shift>,
    font: Option<Arc<str>>,
    size: Option<f32>,
    /// `Some(None)` is "automatic", which puts the colour back.
    colour: Option<Option<[u8; 3]>>,
    code: bool,
    /// Set for text above a size, which is in practice for all or none.
    kern: Option<bool>,
}

#[derive(Clone, Default)]
struct ParaProps {
    align: Option<Align>,
    dir: Option<Dir>,
    indent: Option<f32>,
    space: [Option<f32>; 2],
    line: Option<f32>,
}

#[derive(Default)]
struct StyleInfo {
    name: String,
    based_on: Option<String>,
    outline: Option<u8>,
    /// The list (numId) and level the style puts its paragraphs in.
    numbering: Option<(String, u8)>,
    run: RunProps,
    para: ParaProps,
}

#[derive(Clone, Copy)]
struct Level {
    marks: Marks,
    start: u32,
}

type Levels = HashMap<u8, Level>;

#[derive(Default)]
struct Rels {
    targets: HashMap<String, (String, bool)>,
}

struct Ctx<'a> {
    package: &'a Package<'a>,
    rels: RefCell<Rc<Rels>>,
    styles: HashMap<String, StyleInfo>,
    default_style: Option<String>,
    /// The text every paragraph starts from: the document's defaults.
    base: RunProps,
    ordinary: ParaProps,
    /// numId to its levels.
    numbering: HashMap<String, Levels>,
    footnotes: HashMap<String, Element>,
    endnotes: HashMap<String, Element>,
    note_rels: [Rc<Rels>; 2],
    parts: RefCell<Parts>,
    reading_a_note: Cell<bool>,
    depth: Cell<usize>,
    /// The number each list level has reached, by numId, so that a list
    /// broken by other paragraphs carries on counting.
    counters: RefCell<HashMap<(String, u8), u32>>,
}

/// What one paragraph collects besides its own text as its runs are read.
#[derive(Default)]
struct ParaState {
    /// Text boxes anchored in the paragraph, one entry per paragraph in them.
    boxes: Vec<Vec<Inline>>,
    fields: Vec<Field>,
    page_breaks: usize,
}

#[derive(Default)]
struct Field {
    instruction: String,
    link: Option<String>,
    in_result: bool,
}

impl ParaState {
    /// The address of the innermost hyperlink field being read, or the
    /// link the runs sit inside.
    fn link<'a>(&'a self, outer: Option<&'a str>) -> Option<&'a str> {
        self.fields
            .iter()
            .rev()
            .find_map(|f| f.link.as_deref().filter(|_| f.in_result))
            .or(outer)
    }

    fn field_char(&mut self, kind: &str) {
        match kind {
            "begin" => self.fields.push(Field::default()),
            "separate" => {
                if let Some(field) = self.fields.last_mut() {
                    field.in_result = true;
                    field.link = hyperlink_target(&field.instruction);
                }
            }
            "end" => {
                self.fields.pop();
            }
            _ => {}
        }
    }

    fn instruction(&mut self, text: &str) {
        if let Some(field) = self.fields.last_mut().filter(|f| !f.in_result) {
            field.instruction.push_str(text);
        }
    }
}

/// A paragraph before list grouping.
pub(super) enum Item {
    Block(Block),
    ListPara {
        /// Which list, as the file numbers them.
        list: String,
        level: u8,
        marks: Marks,
        start: u32,
        para: Para,
    },
}

pub fn read(input: &[u8], report: &mut Report) -> Result<super::model::Doc, Fault> {
    let package = Package::open(input)?;
    let document = package
        .text("word/document.xml")?
        .ok_or_else(|| "word/document.xml not found — is this a Word document?".to_string())?;
    let (styles, default_style, base, language, ordinary) = read_styles(&package)?;
    let mut parts = Parts {
        language,
        title: read_title(&package),
        ..Parts::default()
    };
    let root = xml::parse(&document)?;
    let body = root
        .find("w:body")
        .ok_or_else(|| "DOCX has no document body".to_string())?;
    parts.page = body
        .elements()
        .filter(|e| e.name == "w:sectPr")
        .last()
        .and_then(page_box);
    for path in package.names() {
        if path.starts_with("word/header") || path.starts_with("word/footer") {
            let part = package.text(&path)?.map(|x| xml::parse(&x)).transpose()?;
            parts.running |= part.is_some_and(|p| !p.text().trim().is_empty());
        }
    }
    let ctx = Ctx {
        rels: RefCell::new(Rc::new(read_rels(
            &package,
            "word/_rels/document.xml.rels",
        )?)),
        note_rels: [
            Rc::new(read_rels(&package, "word/_rels/footnotes.xml.rels")?),
            Rc::new(read_rels(&package, "word/_rels/endnotes.xml.rels")?),
        ],
        package: &package,
        styles,
        default_style,
        base,
        ordinary,
        numbering: read_numbering(&package)?,
        footnotes: read_notes(&package, "footnotes", "w:footnote")?,
        endnotes: read_notes(&package, "endnotes", "w:endnote")?,
        parts: RefCell::new(parts),
        reading_a_note: Cell::new(false),
        depth: Cell::new(0),
        counters: RefCell::default(),
    };
    let mut items = Vec::new();
    body_items(body, &ctx, &mut items);
    let mut blocks = group_lists(items);
    let mut parts = ctx.parts.take();
    let (font, size) = drop_dominant(&mut blocks, &mut parts.notes);
    parts.body = Some(Body {
        font: font.or(ctx.base.font.clone()),
        size: size.or(ctx.base.size).unwrap_or(10.0),
        space: ctx.ordinary.space.map(Option::unwrap_or_default),
        line: ctx.ordinary.line.unwrap_or(1.0),
        kern: ctx.base.kern.unwrap_or(false),
    });
    parts.report(report);
    Ok(parts.finish(blocks))
}

fn read_title(package: &Package) -> Option<String> {
    let core = xml::parse(&package.text("docProps/core.xml").ok()??).ok()?;
    let title = core.find("dc:title")?.text();
    (!title.trim().is_empty()).then(|| title.trim().to_string())
}

fn page_box(sect: &Element) -> Option<PageBox> {
    let size = sect.child("w:pgSz")?;
    let twips = |el: &Element, name: &str| el.attr(name)?.parse::<f32>().ok();
    let (width, height) = (twips(size, "w:w")?, twips(size, "w:h")?);
    let margins = sect.child("w:pgMar");
    let margin = |name: &str| {
        margins
            .and_then(|m| twips(m, name))
            .map_or(72.0, |t| t / TWIPS_PER_POINT)
    };
    (width > 0.0 && height > 0.0).then(|| PageBox {
        width: width / TWIPS_PER_POINT,
        height: height / TWIPS_PER_POINT,
        margins: [
            margin("w:top"),
            margin("w:right"),
            margin("w:bottom"),
            margin("w:left"),
        ],
    })
}

/// The bodies of footnotes or endnotes by id, leaving out the separators.
fn read_notes(
    package: &Package,
    part: &str,
    element: &str,
) -> Result<HashMap<String, Element>, Fault> {
    let mut map = HashMap::new();
    if let Some(x) = package.text(&format!("word/{part}.xml"))? {
        let root = xml::parse(&x)?;
        for note in root.elements().filter(|e| e.name == element) {
            let separator = note.attr("w:type").is_some_and(|t| t != "normal");
            if let (Some(id), false) = (note.attr("w:id"), separator) {
                map.insert(id.to_string(), note.clone());
            }
        }
    }
    Ok(map)
}

fn read_rels(package: &Package, path: &str) -> Result<Rels, Fault> {
    let mut rels = Rels::default();
    if let Some(x) = package.text(path)? {
        let root = xml::parse(&x)?;
        for r in root.elements() {
            if let (Some(id), Some(target)) = (r.attr("Id"), r.attr("Target")) {
                let external = r.attr("TargetMode") == Some("External");
                rels.targets
                    .insert(id.to_string(), (target.to_string(), external));
            }
        }
    }
    Ok(rels)
}

fn on(el: Option<&Element>) -> bool {
    el.is_some_and(|e| !matches!(e.attr("w:val"), Some("0" | "false" | "none" | "off")))
}

fn switch(el: Option<&Element>) -> Option<bool> {
    el.map(|e| on(Some(e)))
}

const MONO_FONTS: &[&str] = &[
    "courier",
    "consolas",
    "menlo",
    "monaco",
    "mono",
    "source code",
    "lucida console",
];

fn is_mono(font: &str) -> bool {
    let f = font.to_lowercase();
    MONO_FONTS.iter().any(|m| f.contains(m))
}

fn hex_colour(value: &str) -> Option<[u8; 3]> {
    let v = value.trim_start_matches('#');
    if v.len() != 6 {
        return None;
    }
    let n = u32::from_str_radix(v, 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

fn read_rpr(rpr: Option<&Element>) -> RunProps {
    let Some(rpr) = rpr else {
        return RunProps::default();
    };
    let mut props = RunProps {
        bold: switch(rpr.child("w:b")),
        italic: switch(rpr.child("w:i")),
        underline: switch(rpr.child("w:u")),
        mark: rpr
            .child("w:highlight")
            .map(|h| !matches!(h.attr("w:val"), Some("none"))),
        kern: rpr.child("w:kern").map(|k| k.attr("w:val") != Some("0")),
        ..RunProps::default()
    };
    if rpr.child("w:strike").is_some() || rpr.child("w:dstrike").is_some() {
        props.strike = Some(on(rpr.child("w:strike")) || on(rpr.child("w:dstrike")));
    }
    if let Some(align) = rpr.child("w:vertAlign").and_then(|v| v.attr("w:val")) {
        props.shift = Some(match align {
            "superscript" => Shift::Super,
            "subscript" => Shift::Sub,
            _ => Shift::None,
        });
    }
    if let Some(fonts) = rpr.child("w:rFonts") {
        let name = ["w:ascii", "w:hAnsi", "w:eastAsia", "w:cs"]
            .iter()
            .find_map(|a| fonts.attr(a).filter(|f| !f.is_empty()));
        if let Some(name) = name {
            props.code = is_mono(name);
            props.font = Some(Arc::from(name));
        }
    }
    props.size = rpr
        .child("w:sz")
        .and_then(|s| s.attr("w:val")?.parse::<f32>().ok())
        .map(|half| half / 2.0)
        .filter(|s| *s > 0.0);
    props.colour = rpr.child("w:color").and_then(|c| {
        let value = c.attr("w:val")?;
        Some(hex_colour(value))
    });
    props
}

fn read_ppr(ppr: Option<&Element>) -> ParaProps {
    let Some(ppr) = ppr else {
        return ParaProps::default();
    };
    let twips = |el: Option<&Element>, name: &str| {
        el.and_then(|e| e.attr(name)?.parse::<f32>().ok())
            .map(|t| t / TWIPS_PER_POINT)
    };
    let ind = ppr.child("w:ind");
    let spacing = ppr.child("w:spacing");
    ParaProps {
        align: ppr.child("w:jc").and_then(|j| match j.attr("w:val")? {
            "left" | "start" => Some(Align::Start),
            "center" => Some(Align::Centre),
            "right" | "end" => Some(Align::End),
            "both" | "distribute" | "justify" => Some(Align::Justify),
            _ => None,
        }),
        dir: ppr
            .child("w:bidi")
            .filter(|b| on(Some(b)))
            .map(|_| Dir::Rtl),
        indent: twips(ind, "w:left").or_else(|| twips(ind, "w:start")),
        space: [twips(spacing, "w:before"), twips(spacing, "w:after")],
        line: spacing
            .filter(|s| matches!(s.attr("w:lineRule"), None | Some("auto")))
            .and_then(|s| s.attr("w:line")?.parse::<f32>().ok())
            .map(|l| l / 240.0)
            .filter(|l| *l > 0.0 && *l < 10.0),
    }
}

type Styles = (
    HashMap<String, StyleInfo>,
    Option<String>,
    RunProps,
    Option<String>,
    ParaProps,
);

fn read_styles(package: &Package) -> Result<Styles, Fault> {
    let mut map = HashMap::new();
    let mut default_style = None;
    let mut base = RunProps::default();
    let mut language = None;
    let mut ordinary = ParaProps::default();
    if let Some(x) = package.text("word/styles.xml")? {
        let root = xml::parse(&x)?;
        if let Some(defaults) = root.child("w:docDefaults") {
            let rpr = defaults
                .child("w:rPrDefault")
                .and_then(|d| d.child("w:rPr"));
            base = read_rpr(rpr);
            if base.font.is_none() {
                base.font = rpr
                    .and_then(|r| r.child("w:rFonts")?.attr("w:asciiTheme"))
                    .and_then(|name| theme_font(package, name.starts_with("major")));
            }
            ordinary = read_ppr(
                defaults
                    .child("w:pPrDefault")
                    .and_then(|d| d.child("w:pPr")),
            );
            language = rpr
                .and_then(|r| r.child("w:lang"))
                .and_then(|l| l.attr("w:val"))
                .map(str::to_string);
        }
        for s in root.elements().filter(|e| e.name == "w:style") {
            let Some(id) = s.attr("w:styleId") else {
                continue;
            };
            if s.attr("w:type") == Some("paragraph") && s.attr("w:default") == Some("1") {
                default_style = Some(id.to_string());
            }
            let name = s
                .child("w:name")
                .and_then(|n| n.attr("w:val"))
                .unwrap_or(id)
                .to_lowercase();
            let ppr = s.child("w:pPr");
            let outline = ppr
                .and_then(|p| p.child("w:outlineLvl"))
                .and_then(|o| o.attr("w:val"))
                .and_then(|v| v.parse::<u8>().ok());
            let numbering = ppr.and_then(|p| p.child("w:numPr")).and_then(|n| {
                let id = n.child("w:numId")?.attr("w:val")?.to_string();
                let level = n
                    .child("w:ilvl")
                    .and_then(|l| l.attr("w:val"))
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0);
                Some((id, level))
            });
            let mut run = read_rpr(s.child("w:rPr"));
            // The names Word gives emphasis even when its style says nothing.
            if name == "strong" {
                run.bold.get_or_insert(true);
            }
            if name == "emphasis" {
                run.italic.get_or_insert(true);
            }
            map.insert(
                id.to_string(),
                StyleInfo {
                    outline,
                    numbering,
                    run,
                    para: read_ppr(ppr),
                    based_on: s
                        .child("w:basedOn")
                        .and_then(|b| b.attr("w:val"))
                        .map(str::to_string),
                    name,
                },
            );
        }
    }
    if let Some(normal) = default_style.as_ref().and_then(|id| map.get(id)) {
        base = merged(&base, &normal.run);
        let own = &normal.para;
        ordinary.space = [0, 1].map(|at| own.space[at].or(ordinary.space[at]));
        ordinary.line = own.line.or(ordinary.line);
    }
    Ok((map, default_style, base, language, ordinary))
}

/// The font a document's theme gives its body or its headings.
fn theme_font(package: &Package, headings: bool) -> Option<Arc<str>> {
    let theme = xml::parse(&package.text("word/theme/theme1.xml").ok()??).ok()?;
    let which = if headings {
        "a:majorFont"
    } else {
        "a:minorFont"
    };
    let name = theme.find(which)?.child("a:latin")?.attr("typeface")?;
    (!name.is_empty()).then(|| Arc::from(name))
}

fn merged(under: &RunProps, over: &RunProps) -> RunProps {
    RunProps {
        bold: over.bold.or(under.bold),
        italic: over.italic.or(under.italic),
        strike: over.strike.or(under.strike),
        underline: over.underline.or(under.underline),
        mark: over.mark.or(under.mark),
        kern: over.kern.or(under.kern),
        shift: over.shift.or(under.shift),
        font: over.font.clone().or_else(|| under.font.clone()),
        size: over.size.or(under.size),
        colour: over.colour.or(under.colour),
        code: if over.font.is_some() {
            over.code
        } else {
            under.code
        },
    }
}

fn numbering_marks(format: &str) -> Marks {
    match format {
        "bullet" | "none" => Marks::Bullet,
        "lowerLetter" => Marks::LowerLetter,
        "upperLetter" => Marks::UpperLetter,
        "lowerRoman" => Marks::LowerRoman,
        "upperRoman" => Marks::UpperRoman,
        _ => Marks::Decimal,
    }
}

fn read_numbering(package: &Package) -> Result<HashMap<String, Levels>, Fault> {
    let mut out = HashMap::new();
    let Some(x) = package.text("word/numbering.xml")? else {
        return Ok(out);
    };
    let root = xml::parse(&x)?;
    let mut abstracts: HashMap<String, Levels> = HashMap::new();
    for a in root.elements().filter(|e| e.name == "w:abstractNum") {
        let Some(id) = a.attr("w:abstractNumId") else {
            continue;
        };
        let mut levels = HashMap::new();
        for l in a.elements().filter(|e| e.name == "w:lvl") {
            let ilvl = l.attr("w:ilvl").and_then(|v| v.parse().ok()).unwrap_or(0);
            let fmt = l
                .child("w:numFmt")
                .and_then(|f| f.attr("w:val"))
                .unwrap_or("bullet");
            let start = l
                .child("w:start")
                .and_then(|s| s.attr("w:val"))
                .and_then(|v| v.parse().ok())
                .unwrap_or(1);
            levels.insert(
                ilvl,
                Level {
                    marks: numbering_marks(fmt),
                    start,
                },
            );
        }
        abstracts.insert(id.to_string(), levels);
    }
    for n in root.elements().filter(|e| e.name == "w:num") {
        let (Some(id), Some(abs)) = (
            n.attr("w:numId"),
            n.child("w:abstractNumId").and_then(|a| a.attr("w:val")),
        ) else {
            continue;
        };
        if let Some(levels) = abstracts.get(abs) {
            let mut levels = levels.clone();
            for o in n.elements().filter(|e| e.name == "w:lvlOverride") {
                let start = o
                    .child("w:startOverride")
                    .and_then(|s| s.attr("w:val"))
                    .and_then(|v| v.parse().ok());
                let ilvl = o.attr("w:ilvl").and_then(|v| v.parse().ok());
                if let (Some(start), Some(ilvl)) = (start, ilvl) {
                    levels
                        .entry(ilvl)
                        .or_insert(Level {
                            marks: Marks::Decimal,
                            start,
                        })
                        .start = start;
                }
            }
            out.insert(id.to_string(), levels);
        }
    }
    Ok(out)
}

// ── The body ────────────────────────────────────────────

fn body_items(parent: &Element, ctx: &Ctx, out: &mut Vec<Item>) {
    for el in parent.elements() {
        match el.name.as_str() {
            "w:p" => paragraph(el, ctx, out),
            "w:tbl" => {
                if let Some(table) = table(el, ctx) {
                    out.push(Item::Block(Block::Table(table)));
                }
            }
            "w:sdt" => {
                if let Some(content) = el.child("w:sdtContent") {
                    body_items(content, ctx, out);
                }
            }
            _ => {}
        }
    }
}

fn paragraph(p: &Element, ctx: &Ctx, out: &mut Vec<Item>) {
    let mut boxes = Vec::new();
    paragraph_item(p, ctx, out, &mut boxes);
    out.extend(
        boxes
            .into_iter()
            .map(|b| Item::Block(Block::Para(para_of(b)))),
    );
}

/// A paragraph style and the styles it is based on, nearest first.
fn style_chain<'a>(ctx: &'a Ctx, id: &str) -> Vec<&'a StyleInfo> {
    let mut chain: Vec<&StyleInfo> = Vec::new();
    let mut next = Some(id);
    while let Some(style) = next.and_then(|id| ctx.styles.get(id)) {
        if chain.len() >= 16 || chain.iter().any(|seen| std::ptr::eq(*seen, style)) {
            break;
        }
        chain.push(style);
        next = style.based_on.as_deref();
    }
    chain
}

/// The first answer along the chain of styles.
fn inherited<T>(chain: &[&StyleInfo], pick: impl Fn(&StyleInfo) -> Option<T>) -> Option<T> {
    chain.iter().find_map(|style| pick(style))
}

fn heading_from_style(chain: &[&StyleInfo]) -> Option<u8> {
    inherited(chain, |style| {
        let name = style.name.as_str();
        if let Some(n) = name.strip_prefix("heading ") {
            n.trim().parse::<u8>().ok()
        } else if name == "title" {
            Some(1)
        } else if name == "subtitle" {
            Some(2)
        } else {
            None
        }
    })
}

fn has_style_named(chain: &[&StyleInfo], is: impl Fn(&str) -> bool) -> bool {
    chain.iter().any(|style| is(&style.name))
}

/// What the styles say about the text of a paragraph, farthest first.
fn style_run(chain: &[&StyleInfo], base: &RunProps) -> RunProps {
    chain
        .iter()
        .rev()
        .fold(base.clone(), |props, style| merged(&props, &style.run))
}

fn paragraph_item(p: &Element, ctx: &Ctx, out: &mut Vec<Item>, boxes: &mut Vec<Vec<Inline>>) {
    let ppr = p.child("w:pPr");
    let style_id = ppr
        .and_then(|x| x.child("w:pStyle"))
        .and_then(|s| s.attr("w:val"))
        .or(ctx.default_style.as_deref())
        .unwrap_or("");
    let chain = style_chain(ctx, style_id);

    let heading = heading_from_style(&chain).or_else(|| {
        ppr.and_then(|x| x.child("w:outlineLvl"))
            .and_then(|o| o.attr("w:val"))
            .and_then(|v| v.parse::<u8>().ok())
            .or(inherited(&chain, |s| s.outline))
            .filter(|l| *l < 9)
            .map(|l| l + 1)
    });
    // Headings are bold, large and coloured by being headings; their
    // style's looks are not the text's.
    let from_style = if heading.is_some() {
        ctx.base.clone()
    } else {
        style_run(&chain, &ctx.base)
    };
    let mut inlines = Vec::new();
    let mut state = ParaState::default();
    runs(p, ctx, &from_style, None, &mut inlines, &mut state);
    boxes.extend(std::mem::take(&mut state.boxes));

    let direct = read_ppr(ppr);
    let mut props = ParaProps::default();
    for style in chain.iter().rev() {
        props = ParaProps {
            align: style.para.align.or(props.align),
            dir: style.para.dir.or(props.dir),
            space: [0, 1].map(|at| style.para.space[at].or(props.space[at])),
            line: style.para.line.or(props.line),
            ..props
        };
    }
    let props = ParaProps {
        align: direct.align.or(props.align),
        dir: direct.dir.or(props.dir),
        space: [0, 1].map(|at| direct.space[at].or(props.space[at])),
        line: direct.line.or(props.line),
        ..direct
    };
    // Only what differs from the rest of the document is worth keeping.
    let usual = ctx.ordinary.space.map(Option::unwrap_or_default);
    let space = [0, 1].map(|at| props.space[at].unwrap_or(usual[at]));
    let space = Some(space).filter(|s| *s != usual || heading.is_some());
    let line = props
        .line
        .filter(|l| *l != ctx.ordinary.line.unwrap_or(1.0));
    let page_before = on(ppr.and_then(|x| x.child("w:pageBreakBefore")));
    if page_before {
        out.push(Item::Block(Block::PageBreak));
    }

    let code_style = has_style_named(&chain, |name| {
        name.contains("preformatted") || name.contains("code") || name == "source text"
    });
    if code_style {
        let text = inlines
            .iter()
            .map(|i| match i {
                Inline::Text { text, .. } => text.as_str(),
                Inline::Break => "\n",
                _ => "",
            })
            .collect::<String>();
        // Consecutive code paragraphs merge into one block.
        if let Some(Item::Block(Block::Code { text: prev, .. })) = out.last_mut() {
            prev.push('\n');
            prev.push_str(&text);
        } else {
            out.push(Item::Block(Block::Code {
                language: None,
                text,
            }));
        }
        page_breaks(out, state.page_breaks);
        return;
    }

    let inlines = normalise(inlines);
    let mut para = Para {
        inlines,
        align: props.align.unwrap_or_default(),
        dir: props.dir.unwrap_or_default(),
        space: space.filter(|_| heading.is_some()),
        ..Para::default()
    };

    if let Some(level) = heading {
        if !is_empty(&para.inlines) {
            out.push(Item::Block(Block::Heading {
                level: level.min(6),
                para,
            }));
        }
        page_breaks(out, state.page_breaks);
        return;
    }

    let direct_numbering = ppr.and_then(|x| x.child("w:numPr"));
    let from_numbering = inherited(&chain, |s| s.numbering.clone());
    let num_id = direct_numbering
        .and_then(|n| n.child("w:numId"))
        .and_then(|n| n.attr("w:val"))
        .map(str::to_string)
        .or_else(|| from_numbering.as_ref().map(|(id, _)| id.clone()));
    let level: u8 = direct_numbering
        .and_then(|n| n.child("w:ilvl"))
        .and_then(|n| n.attr("w:val"))
        .and_then(|v| v.parse().ok())
        .or(from_numbering.map(|(_, level)| level))
        .unwrap_or(0);
    // numId 0 means "numbering removed".
    if let Some(num_id) = num_id.filter(|id| id != "0") {
        let found = ctx
            .numbering
            .get(&num_id)
            .and_then(|l| l.get(&level))
            .copied()
            .unwrap_or(Level {
                marks: Marks::Bullet,
                start: 1,
            });
        let number = if found.marks == Marks::Bullet {
            1
        } else {
            count_item(ctx, &num_id, level, found.start)
        };
        out.push(Item::ListPara {
            list: num_id,
            level,
            marks: found.marks,
            start: number,
            para,
        });
        page_breaks(out, state.page_breaks);
        return;
    }

    let quoted = has_style_named(&chain, |name| {
        matches!(name, "quote" | "intense quote" | "quotations")
    });
    if quoted {
        if !is_empty(&para.inlines) {
            match out.last_mut() {
                Some(Item::Block(Block::Quote(inner))) => inner.push(Block::Para(para)),
                _ => out.push(Item::Block(Block::Quote(vec![Block::Para(para)]))),
            }
        }
        page_breaks(out, state.page_breaks);
        return;
    }

    para.indent = props.indent.unwrap_or(0.0);
    para.space = space;
    para.line = line;
    if !is_empty(&para.inlines) || para.inlines.iter().any(|i| !matches!(i, Inline::Break)) {
        out.push(Item::Block(Block::Para(para)));
    } else if ppr
        .and_then(|x| x.child("w:pBdr"))
        .and_then(|b| b.child("w:bottom"))
        .is_some()
    {
        // An empty paragraph with only a bottom border is a horizontal rule.
        out.push(Item::Block(Block::Rule));
    }
    page_breaks(out, state.page_breaks);
}

fn page_breaks(out: &mut Vec<Item>, count: usize) {
    for _ in 0..count.min(1) {
        out.push(Item::Block(Block::PageBreak));
    }
}

/// The number of the next item at this level of this list: one more than
/// the last, or the level's start. An item restarts the levels below it.
fn count_item(ctx: &Ctx, num_id: &str, level: u8, start: u32) -> u32 {
    let mut counters = ctx.counters.borrow_mut();
    let key = (num_id.to_string(), level);
    let number = counters.get(&key).map_or(start, |last| last + 1);
    counters.retain(|(id, l), _| id != num_id || *l < level);
    counters.insert(key, number);
    number
}

// ── Runs ────────────────────────────────────────────────

fn runs(
    parent: &Element,
    ctx: &Ctx,
    style: &RunProps,
    link: Option<&str>,
    out: &mut Vec<Inline>,
    state: &mut ParaState,
) {
    for el in parent.elements() {
        match el.name.as_str() {
            "w:r" => run(el, ctx, style, link, out, state),
            "w:hyperlink" => {
                let target = el.attr("r:id").and_then(|id| {
                    let rels = ctx.rels.borrow();
                    rels.targets.get(id).map(|(t, _)| t.clone())
                });
                let target = target.or_else(|| el.attr("w:anchor").map(|a| format!("#{a}")));
                runs(el, ctx, style, target.as_deref().or(link), out, state);
            }
            "w:fldSimple" => {
                let target = el.attr("w:instr").and_then(hyperlink_target);
                runs(el, ctx, style, target.as_deref().or(link), out, state);
            }
            // Tracked insertions and moves, smart tags and custom XML all
            // wrap ordinary runs.
            "w:ins" | "w:moveTo" | "w:smartTag" | "w:customXml" => {
                runs(el, ctx, style, link, out, state)
            }
            "w:sdt" => {
                if let Some(c) = el.child("w:sdtContent") {
                    runs(c, ctx, style, link, out, state);
                }
            }
            "m:oMath" | "m:oMathPara" => {
                ctx.parts.borrow_mut().equations += 1;
                out.push(Inline::Maths(math_text(el)));
            }
            "mc:AlternateContent" => {
                if let Some(chosen) = alternative(el) {
                    runs(chosen, ctx, style, link, out, state);
                }
            }
            _ => {}
        }
    }
}

/// Word writes a drawing twice, once for new readers and once for old; one
/// copy is enough.
fn alternative(content: &Element) -> Option<&Element> {
    content
        .child("mc:Choice")
        .or_else(|| content.child("mc:Fallback"))
}

/// What a run looks like, set against what the document looks like
/// everywhere: only the differences are kept.
fn style_of(props: &RunProps, base: &RunProps) -> Style {
    let mut style = Style {
        bold: props.bold.unwrap_or(false),
        italic: props.italic.unwrap_or(false),
        strike: props.strike.unwrap_or(false),
        underline: props.underline.unwrap_or(false),
        mark: props.mark.unwrap_or(false),
        shift: props.shift.unwrap_or_default(),
        code: props.code,
        ..Style::default()
    };
    if !props.code && props.font != base.font {
        style.font = props.font.clone();
    }
    if props.size != base.size {
        style.size = props.size;
    }
    let colour = props.colour.flatten();
    if colour != base.colour.flatten() {
        style.colour = colour;
    }
    style
}

fn run(
    el: &Element,
    ctx: &Ctx,
    outer: &RunProps,
    link: Option<&str>,
    out: &mut Vec<Inline>,
    state: &mut ParaState,
) {
    let rpr = el.child("w:rPr");
    let hidden = on(rpr.and_then(|r| r.child("w:vanish")));
    let mut props = outer.clone();
    if let Some(chain) = rpr
        .and_then(|r| r.child("w:rStyle"))
        .and_then(|s| s.attr("w:val"))
    {
        let chain = style_chain(ctx, chain);
        for style in chain.iter().rev() {
            // A link's own blue and underline are the link's, not the text's.
            let link_style = style.name.contains("hyperlink");
            let mut run = style.run.clone();
            if link_style {
                run.colour = None;
                run.underline = None;
            }
            props = merged(&props, &run);
            if style.name == "source text" || style.name.contains("code") {
                props.code = true;
            }
        }
    }
    props = merged(&props, &read_rpr(rpr));
    let style = style_of(&props, &ctx.base);
    run_content(el, ctx, &style, link, hidden, out, state);
}

fn run_content(
    container: &Element,
    ctx: &Ctx,
    st: &Style,
    link: Option<&str>,
    hidden: bool,
    out: &mut Vec<Inline>,
    state: &mut ParaState,
) {
    for c in container.elements() {
        match c.name.as_str() {
            "w:fldChar" => state.field_char(c.attr("w:fldCharType").unwrap_or("")),
            "w:instrText" => state.instruction(&c.text()),
            "w:t"
            | "w:tab"
            | "w:ptab"
            | "w:br"
            | "w:cr"
            | "w:sym"
            | "w:noBreakHyphen"
            | "w:drawing"
            | "w:pict"
            | "w:object"
            | "w:footnoteReference"
            | "w:endnoteReference"
            | "mc:AlternateContent"
                if hidden =>
            {
                if c.name == "w:t" && !c.text().trim().is_empty() {
                    ctx.parts.borrow_mut().hidden_text = true;
                }
            }
            "w:t" => {
                let link = state.link(link).map(str::to_string);
                push_text(out, &c.text(), st, link.as_deref());
            }
            "w:tab" | "w:ptab" => push_text(out, "\t", st, state.link(link)),
            "w:br" | "w:cr" => {
                if c.attr("w:type") == Some("page") {
                    state.page_breaks += 1;
                } else {
                    out.push(Inline::Break);
                }
            }
            "w:noBreakHyphen" => push_text(out, "-", st, state.link(link)),
            "w:sym" => {
                if let Some(ch) = symbol(c) {
                    push_text(out, &ch.to_string(), st, state.link(link));
                }
            }
            "w:footnoteReference" | "w:endnoteReference" => {
                if let Some(note) = note_reference(c, ctx) {
                    out.push(Inline::Note(note));
                }
            }
            "w:drawing" | "w:pict" => drawing(c, ctx, st, link, out, state),
            "w:object" => {
                *ctx.parts
                    .borrow_mut()
                    .objects
                    .entry("embedded object")
                    .or_default() += 1;
            }
            "mc:AlternateContent" => {
                if let Some(chosen) = alternative(c) {
                    run_content(chosen, ctx, st, link, hidden, out, state);
                }
            }
            _ => {}
        }
    }
}

fn descendants<'a>(el: &'a Element, name: &str, found: &mut Vec<&'a Element>) {
    for child in el.elements() {
        if child.name == name {
            found.push(child);
        } else {
            descendants(child, name, found);
        }
    }
}

/// A drawing or old-style picture holds a picture, the text of a text box,
/// or both. The text is kept after the paragraph; pictures stay where they are.
fn drawing(
    drawing: &Element,
    ctx: &Ctx,
    st: &Style,
    link: Option<&str>,
    out: &mut Vec<Inline>,
    state: &mut ParaState,
) {
    let mut boxes = Vec::new();
    descendants(drawing, "w:txbxContent", &mut boxes);
    for content in &boxes {
        for p in content.elements().filter(|e| e.name == "w:p") {
            let mut inl = Vec::new();
            let mut inner = ParaState::default();
            runs(p, ctx, &ctx.base, None, &mut inl, &mut inner);
            let inl = normalise(inl);
            if !is_empty(&inl) {
                state.boxes.push(inl);
            }
            state.boxes.append(&mut inner.boxes);
        }
    }
    let mut blips = Vec::new();
    descendants(drawing, "a:blip", &mut blips);
    descendants(drawing, "v:imagedata", &mut blips);
    // A picture inside a text box belongs to the box's own paragraphs.
    if !boxes.is_empty() {
        return;
    }
    let alt = descendants_attr(drawing, "wp:docPr", "descr")
        .or_else(|| descendants_attr(drawing, "pic:cNvPr", "descr"))
        .or_else(|| descendants_attr(drawing, "v:imagedata", "o:title"))
        .or_else(|| descendants_attr(drawing, "v:shape", "alt"))
        .unwrap_or_default();
    let size = picture_size(drawing);
    for blip in blips {
        let id = blip
            .attr("r:embed")
            .or_else(|| blip.attr("r:id"))
            .or_else(|| blip.attr("r:link"));
        let Some(id) = id else { continue };
        let rels = ctx.rels.borrow().clone();
        let Some((target, external)) = rels.targets.get(id) else {
            continue;
        };
        if *external {
            let mut parts = ctx.parts.borrow_mut();
            parts.outside.push(target.clone());
            let label = if alt.trim().is_empty() { target } else { &alt };
            drop(parts);
            let mut linked = Vec::new();
            push_text(&mut linked, label, st, link.or(Some(target)));
            out.extend(linked);
            continue;
        }
        let path = resolve("word", target);
        let name = path.rsplit('/').next().unwrap_or(&path).to_string();
        let Some(bytes) = ctx.package.picture(&path) else {
            ctx.parts.borrow_mut().dropped.push(name);
            continue;
        };
        if let Some(index) = ctx.parts.borrow_mut().add_picture(bytes, &alt, &name, size) {
            out.push(Inline::Picture(index));
        }
    }
}

fn descendants_attr(el: &Element, name: &str, attr: &str) -> Option<String> {
    let mut found = Vec::new();
    descendants(el, name, &mut found);
    found
        .iter()
        .find_map(|e| e.attr(attr).filter(|v| !v.trim().is_empty()))
        .map(str::to_string)
}

/// How large the document shows a picture, in points.
fn picture_size(drawing: &Element) -> Option<[f32; 2]> {
    let mut extents = Vec::new();
    descendants(drawing, "wp:extent", &mut extents);
    if let Some(extent) = extents.first() {
        let cx: f32 = extent.attr("cx")?.parse().ok()?;
        let cy: f32 = extent.attr("cy")?.parse().ok()?;
        return Some([cx / EMU_PER_POINT, cy / EMU_PER_POINT]);
    }
    let mut shapes = Vec::new();
    descendants(drawing, "v:shape", &mut shapes);
    let style = shapes.first()?.attr("style")?;
    let length = |name: &str| -> Option<f32> {
        let value = style
            .split(';')
            .find_map(|part| part.trim().strip_prefix(name)?.trim().strip_prefix(':'))?
            .trim();
        let (number, unit) = value.split_at(value.find(|c: char| c.is_alphabetic())?);
        let n: f32 = number.parse().ok()?;
        Some(match unit {
            "pt" => n,
            "in" => n * 72.0,
            "cm" => n * 72.0 / 2.54,
            "mm" => n * 72.0 / 25.4,
            "px" => n * 0.75,
            _ => return None,
        })
    };
    Some([length("width")?, length("height")?])
}

/// The note a footnote or endnote reference points to, whose text goes to
/// the document's notes.
fn note_reference(reference: &Element, ctx: &Ctx) -> Option<usize> {
    let (notes, rels) = if reference.name == "w:footnoteReference" {
        (&ctx.footnotes, &ctx.note_rels[0])
    } else {
        (&ctx.endnotes, &ctx.note_rels[1])
    };
    let note = reference.attr("w:id").and_then(|id| notes.get(id))?;
    if ctx.reading_a_note.replace(true) {
        return None;
    }
    let saved = ctx.rels.replace(rels.clone());
    let mut items = Vec::new();
    body_items(note, ctx, &mut items);
    ctx.rels.replace(saved);
    ctx.reading_a_note.set(false);
    let body = group_lists(items);
    Some(ctx.parts.borrow_mut().add_note(body))
}

/// An equation as the plain text a person would type.
fn math_text(el: &Element) -> String {
    let part = |name: &str| el.child(name).map(math_text).unwrap_or_default();
    match el.name.as_str() {
        "m:t" => el.text(),
        "m:f" => format!("({})/({})", part("m:num"), part("m:den")),
        "m:sSup" => format!("{}^({})", part("m:e"), part("m:sup")),
        "m:sSub" => format!("{}_({})", part("m:e"), part("m:sub")),
        "m:rad" => format!("\u{221a}({})", part("m:e")),
        _ => el.elements().map(math_text).collect(),
    }
}

/// A character picked from a symbol font. Word writes the code in the
/// private range, with the Symbol font's Greek letters and operators.
fn symbol(sym: &Element) -> Option<char> {
    let code = u32::from_str_radix(sym.attr("w:char")?, 16).ok()?;
    let is_symbol_font = sym
        .attr("w:font")
        .is_some_and(|f| f.eq_ignore_ascii_case("symbol"));
    let low = code & 0xff;
    if is_symbol_font && code >= 0xf000 {
        return symbol_font_char(low as u8);
    }
    char::from_u32(code).filter(|c| !('\u{e000}'..='\u{f8ff}').contains(c))
}

fn symbol_font_char(code: u8) -> Option<char> {
    const UPPER: &str = "ΑΒΧΔΕΦΓΗΙϑΚΛΜΝΟΠΘΡΣΤΥςΩΞΨΖ";
    const LOWER: &str = "αβχδεφγηιϕκλμνοπθρστυϖωξψζ";
    match code {
        b'A'..=b'Z' => UPPER.chars().nth(usize::from(code - b'A')),
        b'a'..=b'z' => LOWER.chars().nth(usize::from(code - b'a')),
        0xa3 => Some('\u{2264}'),
        0xa5 => Some('\u{221e}'),
        0xac => Some('\u{2190}'),
        0xae => Some('\u{2192}'),
        0xb0 => Some('\u{b0}'),
        0xb1 => Some('\u{b1}'),
        0xb3 => Some('\u{2265}'),
        0xb4 => Some('\u{d7}'),
        0xb6 => Some('\u{2202}'),
        0xb7 => Some('\u{2022}'),
        0xb9 => Some('\u{2260}'),
        0xd6 => Some('\u{221a}'),
        0xde => Some('\u{21d2}'),
        0xe5 => Some('\u{2211}'),
        0xf2 => Some('\u{222b}'),
        _ => None,
    }
}

// ── Tables ──────────────────────────────────────────────

fn cell_blocks(tc: &Element, ctx: &Ctx) -> Vec<Block> {
    let mut items = Vec::new();
    body_items(tc, ctx, &mut items);
    group_lists(items)
}

fn table(tbl: &Element, ctx: &Ctx) -> Option<Table> {
    if ctx.depth.get() >= MAX_TABLE_DEPTH {
        let text = tbl.text();
        let text = text.trim();
        return (!text.is_empty()).then(|| Table {
            rows: vec![vec![TableCell {
                blocks: vec![super::assemble::plain_para(text)],
                ..TableCell::default()
            }]],
            ..Table::default()
        });
    }
    ctx.depth.set(ctx.depth.get() + 1);
    let widths: Vec<f32> = tbl
        .child("w:tblGrid")
        .map(|g| {
            g.elements()
                .filter(|c| c.name == "w:gridCol")
                .map(|c| {
                    c.attr("w:w")
                        .and_then(|w| w.parse::<f32>().ok())
                        .map_or(0.0, |w| w / TWIPS_PER_POINT)
                })
                .collect()
        })
        .unwrap_or_default();
    let widths = if widths.iter().any(|w| *w <= 0.0) {
        Vec::new()
    } else {
        widths
    };
    let mut rows: Vec<Vec<TableCell>> = Vec::new();
    // For each grid column, the cell above that a merge down would extend.
    let mut above: Vec<Option<(usize, usize)>> = Vec::new();
    let mut header_rows = 0;
    let mut in_header = true;
    for tr in tbl.elements().filter(|e| e.name == "w:tr") {
        let trpr = tr.child("w:trPr");
        if in_header && trpr.is_some_and(|p| p.child("w:tblHeader").is_some()) {
            header_rows += 1;
        } else {
            in_header = false;
        }
        let r = rows.len();
        let mut row: Vec<TableCell> = Vec::new();
        let mut column = 0;
        // Grid columns before the first cell, which a row can leave empty.
        let before = trpr
            .and_then(|p| p.child("w:gridBefore"))
            .and_then(|g| g.attr("w:val"))
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0)
            .min(MAX_SPAN);
        if before > 0 {
            row.push(TableCell {
                across: before as u32,
                ..TableCell::default()
            });
            column = before;
        }
        for tc in tr.elements().filter(|e| e.name == "w:tc") {
            let tcpr = tc.child("w:tcPr");
            let span = tcpr
                .and_then(|p| p.child("w:gridSpan"))
                .and_then(|g| g.attr("w:val"))
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(1)
                .clamp(1, MAX_SPAN);
            let merge = tcpr.and_then(|p| p.child("w:vMerge"));
            let continues = merge.is_some_and(|m| m.attr("w:val") != Some("restart"));
            if continues
                && let Some(Some((from_row, from_cell))) = above.get(column).copied()
                && from_row < r
            {
                rows[from_row][from_cell].down += 1;
                column += span;
                continue;
            }
            // The grey that header cells are given is the table's, not a
            // colour somebody chose for the cell.
            let fill = tcpr
                .and_then(|p| p.child("w:shd"))
                .and_then(|s| s.attr("w:fill"))
                .and_then(hex_colour)
                .filter(|f| !(header_rows > r && *f == [0xf2, 0xf2, 0xf2]));
            row.push(TableCell {
                blocks: cell_blocks(tc, ctx),
                across: span as u32,
                down: 1,
                fill,
            });
            if above.len() < column + span {
                above.resize(column + span, None);
            }
            for slot in &mut above[column..column + span] {
                *slot = Some((r, row.len() - 1));
            }
            column += span;
        }
        rows.push(row);
    }
    ctx.depth.set(ctx.depth.get() - 1);
    rows.retain(|r| !r.is_empty());
    (!rows.is_empty()).then_some(Table {
        widths,
        header_rows,
        rows,
    })
}

// ── Lists ───────────────────────────────────────────────

/// Turn flat numbered paragraphs into nested lists. A paragraph at the top
/// level that belongs to another list than the one before it starts a new
/// list, as it does on the page.
pub(super) fn group_lists(items: Vec<Item>) -> Vec<Block> {
    let mut out = Vec::new();
    let mut run: Vec<(u8, Marks, u32, Para)> = Vec::new();
    let mut run_list = String::new();
    for item in items {
        match item {
            Item::ListPara {
                list,
                level,
                marks,
                start,
                para,
            } => {
                if level == 0 && !run.is_empty() && list != run_list {
                    out.extend(build_list(&run, 0));
                    run.clear();
                }
                if level == 0 {
                    run_list = list;
                }
                run.push((level, marks, start, para));
            }
            Item::Block(b) => {
                if !run.is_empty() {
                    out.extend(build_list(&run, 0));
                    run.clear();
                }
                out.push(b);
            }
        }
    }
    if !run.is_empty() {
        out.extend(build_list(&run, 0));
    }
    out
}

pub(super) fn build_list(items: &[(u8, Marks, u32, Para)], base: u8) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut i = 0;
    while i < items.len() {
        let (_, marks, start, _) = items[i];
        let mut list_items: Vec<Vec<Block>> = Vec::new();
        while i < items.len() {
            let (level, kind, _, para) = &items[i];
            if *level > base && !list_items.is_empty() {
                // Deeper items, of either kind, nest under the previous item.
                let mut j = i;
                while j < items.len() && items[j].0 > base {
                    j += 1;
                }
                let nested = build_list(&items[i..j], base + 1);
                list_items.last_mut().expect("non-empty").extend(nested);
                i = j;
                continue;
            }
            // A different kind of list at the same level starts a new list.
            if *kind != marks && !list_items.is_empty() {
                break;
            }
            list_items.push(vec![Block::Para(para.clone())]);
            i += 1;
        }
        blocks.push(Block::List(List {
            marks,
            start,
            items: list_items,
            checks: Vec::new(),
        }));
    }
    blocks
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::assemble::plain_text;

    fn item(level: u8, marks: Marks, text: &str) -> (u8, Marks, u32, Para) {
        (
            level,
            marks,
            1,
            para_of(vec![crate::doc::assemble::text(text, &Style::default())]),
        )
    }

    #[test]
    fn nested_lists_group_by_level() {
        let items = vec![
            item(0, Marks::Bullet, "a"),
            item(1, Marks::Decimal, "a.1"),
            item(0, Marks::Bullet, "b"),
        ];
        let blocks = build_list(&items, 0);
        assert_eq!(blocks.len(), 1);
        let Block::List(list) = &blocks[0] else {
            panic!()
        };
        assert_eq!(list.marks, Marks::Bullet);
        assert_eq!(list.items.len(), 2);
        let Block::List(nested) = &list.items[0][1] else {
            panic!()
        };
        assert_eq!(nested.marks, Marks::Decimal);
        let Block::Para(p) = &list.items[0][0] else {
            panic!()
        };
        assert_eq!(plain_text(&p.inlines), "a");
    }
}

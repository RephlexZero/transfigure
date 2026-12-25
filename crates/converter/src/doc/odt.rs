//! OpenDocument Text (ODT) reading.

use std::cell::{Cell as Flag, RefCell};
use std::collections::HashMap;
use std::sync::Arc;

use super::assemble::{Parts, drop_dominant, is_empty, normalise, push_text};
use super::model::{
    Align, Block, Body, Cell, Dir, Doc, Inline, List, Marks, PageBox, Para, Shift, Style, Table,
};
use super::package::{Package, resolve};
use crate::xml::{self, Element, Node};
use formats::{Fault, Report};

/// Spreadsheet-style trailing repeats can be huge; what they repeat is empty.
const MOST_REPEAT: usize = 64;
const MAX_DEPTH: usize = 48;

// ── Styles ──────────────────────────────────────────────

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
    /// A size as a percentage of the one it inherits.
    relative_size: Option<f32>,
    colour: Option<[u8; 3]>,
    code: Option<bool>,
}

#[derive(Default)]
struct StyleDef {
    parent: Option<String>,
    run: RunProps,
    align: Option<Align>,
    dir: Option<Dir>,
    list_style: Option<String>,
    column_width: Option<f32>,
    page_break: bool,
}

#[derive(Clone, Copy)]
struct Level {
    marks: Marks,
    start: u32,
}

/// `super 58%`, `sub`, or a signed percentage of the font height.
fn text_position(value: &str) -> Shift {
    let first = value.split_whitespace().next().unwrap_or("");
    match first {
        "super" => Shift::Super,
        "sub" => Shift::Sub,
        _ => match first.trim_end_matches('%').parse::<f32>() {
            Ok(n) if n > 0.0 => Shift::Super,
            Ok(n) if n < 0.0 => Shift::Sub,
            _ => Shift::None,
        },
    }
}

/// A length in points: `1.5cm`, `12pt`, `0.5in`.
fn length(value: &str) -> Option<f32> {
    let value = value.trim();
    let at = value.find(|c: char| c.is_alphabetic())?;
    let n: f32 = value[..at].parse().ok()?;
    Some(match &value[at..] {
        "pt" => n,
        "cm" => n * 72.0 / 2.54,
        "mm" => n * 72.0 / 25.4,
        "in" => n * 72.0,
        "pc" => n * 12.0,
        "px" => n * 0.75,
        _ => return None,
    })
}

fn colour(value: &str) -> Option<[u8; 3]> {
    let hex = value.strip_prefix('#')?;
    let n = u32::from_str_radix(hex, 16)
        .ok()
        .filter(|_| hex.len() == 6)?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

fn is_mono(font: &str) -> bool {
    let f = font.to_lowercase();
    f.contains("mono") || f.contains("courier") || f.contains("consolas")
}

fn read_run(props: Option<&Element>) -> RunProps {
    let Some(p) = props else {
        return RunProps::default();
    };
    let weight = p.attr("fo:font-weight");
    let font = p
        .attr("style:font-name")
        .or_else(|| p.attr("fo:font-family"))
        .map(|f| f.trim_matches(['\'', '"']).to_string())
        .filter(|f| !f.is_empty());
    let (size, relative_size) = match p.attr("fo:font-size") {
        Some(v) if v.ends_with('%') => (None, v.trim_end_matches('%').parse::<f32>().ok()),
        Some(v) => (length(v), None),
        None => (None, None),
    };
    RunProps {
        bold: weight.map(|w| w == "bold" || w.parse::<u16>().is_ok_and(|n| n >= 600)),
        italic: p
            .attr("fo:font-style")
            .map(|v| v == "italic" || v == "oblique"),
        strike: p.attr("style:text-line-through-style").map(|v| v != "none"),
        underline: p.attr("style:text-underline-style").map(|v| v != "none"),
        mark: p
            .attr("fo:background-color")
            .map(|v| colour(v) == Some([255, 255, 0])),
        shift: p.attr("style:text-position").map(text_position),
        code: font.as_deref().map(is_mono),
        font: font.map(|f| Arc::from(f.as_str())),
        size,
        relative_size,
        colour: p.attr("fo:color").map(|c| colour(c).unwrap_or([0, 0, 0])),
    }
}

fn merged(under: &RunProps, over: &RunProps) -> RunProps {
    let size = over
        .size
        .or_else(|| match (over.relative_size, under.size) {
            (Some(pct), Some(size)) => Some(size * pct / 100.0),
            _ => None,
        })
        .or(under.size);
    RunProps {
        bold: over.bold.or(under.bold),
        italic: over.italic.or(under.italic),
        strike: over.strike.or(under.strike),
        underline: over.underline.or(under.underline),
        mark: over.mark.or(under.mark),
        shift: over.shift.or(under.shift),
        font: over.font.clone().or_else(|| under.font.clone()),
        size,
        relative_size: if over.size.is_some() || size.is_some() {
            None
        } else {
            over.relative_size.or(under.relative_size)
        },
        colour: over.colour.or(under.colour),
        code: over.code.or(under.code),
    }
}

struct Ctx<'a> {
    package: &'a Package<'a>,
    styles: HashMap<String, StyleDef>,
    /// The text every paragraph starts from: the document's defaults.
    base: RunProps,
    /// List style to its levels.
    lists: HashMap<String, Vec<Level>>,
    /// (list style, depth) to the number its last item had, for lists that
    /// carry on counting after something in between.
    counted: RefCell<HashMap<(String, usize), u32>>,
    /// Embedded objects (`Object 1`) that are equations, with their text.
    equations: HashMap<String, String>,
    parts: RefCell<Parts>,
    reading_a_note: Flag<bool>,
}

pub fn read(input: &[u8], report: &mut Report) -> Result<Doc, Fault> {
    let package = Package::open(input)?;
    let content = package
        .text("content.xml")?
        .ok_or_else(|| "content.xml not found — is this an OpenDocument file?".to_string())?;
    let mut ctx = Ctx {
        equations: equation_objects(&package),
        package: &package,
        styles: HashMap::new(),
        base: RunProps::default(),
        lists: HashMap::new(),
        counted: RefCell::default(),
        parts: RefCell::default(),
        reading_a_note: Flag::new(false),
    };
    let mut language = None;
    if let Some(styles) = package.text("styles.xml")? {
        let root = xml::parse(&styles)?;
        collect_styles(&root, &mut ctx, &mut language);
        let mut parts = ctx.parts.borrow_mut();
        parts.page = page_box(&root);
        parts.running = has_running(&root);
    }
    let root = xml::parse(&content)?;
    collect_styles(&root, &mut ctx, &mut language);
    if let Some(standard) = ["Standard", "Default_20_Paragraph_Style"]
        .iter()
        .find_map(|n| ctx.styles.get(*n))
    {
        ctx.base = merged(&ctx.base, &standard.run);
    }
    {
        let mut parts = ctx.parts.borrow_mut();
        parts.language = language;
        if let Some(meta) = package.text("meta.xml")?.and_then(|m| xml::parse(&m).ok()) {
            parts.title = meta.find("dc:title").map(|t| t.text());
            if parts.language.is_none() {
                parts.language = meta.find("dc:language").map(|t| t.text());
            }
        }
    }
    let text = root
        .find("office:text")
        .ok_or_else(|| "ODT has no text body".to_string())?;
    let mut blocks = blocks(text, &ctx, None, 0);
    let mut parts = ctx.parts.take();
    let (font, size) = drop_dominant(&mut blocks, &mut parts.notes);
    parts.body = Some(Body {
        font: font.or(ctx.base.font.clone()),
        size: size.or(ctx.base.size).unwrap_or(12.0),
        space: [0.0; 2],
        line: 1.0,
        kern: true,
    });
    parts.report(report);
    Ok(parts.finish(blocks))
}

/// Whether a page has a header or a footer with words in it.
fn has_running(styles: &Element) -> bool {
    let masters = styles.child("office:master-styles");
    masters
        .into_iter()
        .flat_map(Element::elements)
        .flat_map(Element::elements)
        .filter(|e| e.name.starts_with("style:header") || e.name.starts_with("style:footer"))
        .any(|e| e.attr("style:display") != Some("false") && !e.text().trim().is_empty())
}

fn page_box(styles: &Element) -> Option<PageBox> {
    let props = styles
        .child("office:automatic-styles")?
        .elements()
        .find(|e| e.name == "style:page-layout")?
        .child("style:page-layout-properties")?;
    let value = |name: &str| props.attr(name).and_then(length);
    let margin = |name: &str| value(name).unwrap_or(72.0);
    Some(PageBox {
        width: value("fo:page-width")?,
        height: value("fo:page-height")?,
        margins: [
            margin("fo:margin-top"),
            margin("fo:margin-right"),
            margin("fo:margin-bottom"),
            margin("fo:margin-left"),
        ],
    })
}

/// The embedded objects (`Object 1`, …) that hold a formula, with it as
/// the text its StarMath source gives, or else the characters in it.
fn equation_objects(package: &Package) -> HashMap<String, String> {
    let mut found = HashMap::new();
    for name in package.names() {
        let Some(directory) = name.strip_suffix("/content.xml") else {
            continue;
        };
        if !directory.starts_with("Object") {
            continue;
        }
        let Ok(Some(text)) = package.text(&name) else {
            continue;
        };
        if !text.contains("<math") {
            continue;
        }
        let formula = xml::parse(&text).ok().map(|root| {
            root.find("math:annotation")
                .or_else(|| root.find("annotation"))
                .map(|a| a.text())
                .unwrap_or_else(|| root.text())
        });
        found.insert(
            directory.to_string(),
            formula
                .map(|f| f.split_whitespace().collect::<Vec<_>>().join(" "))
                .unwrap_or_default(),
        );
    }
    found
}

fn collect_styles(root: &Element, ctx: &mut Ctx, language: &mut Option<String>) {
    for section in root
        .elements()
        .filter(|e| matches!(e.name.as_str(), "office:styles" | "office:automatic-styles"))
    {
        for s in section.elements() {
            match s.name.as_str() {
                "style:default-style" if s.attr("style:family") == Some("paragraph") => {
                    let props = s.child("style:text-properties");
                    ctx.base = read_run(props);
                    if let Some(p) = props
                        && let Some(lang) = p.attr("fo:language").filter(|l| *l != "zxx")
                    {
                        *language = Some(match p.attr("fo:country").filter(|c| *c != "none") {
                            Some(country) => format!("{lang}-{country}"),
                            None => lang.to_string(),
                        });
                    }
                }
                "style:style" => {
                    let Some(name) = s.attr("style:name") else {
                        continue;
                    };
                    let para = s.child("style:paragraph-properties");
                    let width = s
                        .child("style:table-column-properties")
                        .and_then(|p| p.attr("style:column-width"))
                        .and_then(length);
                    ctx.styles.insert(
                        name.to_string(),
                        StyleDef {
                            parent: s.attr("style:parent-style-name").map(str::to_string),
                            run: read_run(s.child("style:text-properties")),
                            align: para.and_then(|p| match p.attr("fo:text-align")? {
                                "start" | "left" => Some(Align::Start),
                                "center" => Some(Align::Centre),
                                "end" | "right" => Some(Align::End),
                                "justify" => Some(Align::Justify),
                                _ => None,
                            }),
                            dir: para.and_then(|p| match p.attr("style:writing-mode")? {
                                "rl-tb" | "rl" | "tb-rl" => Some(Dir::Rtl),
                                "lr-tb" | "lr" => Some(Dir::Ltr),
                                _ => None,
                            }),
                            list_style: s.attr("style:list-style-name").map(str::to_string),
                            column_width: width,
                            page_break: para
                                .and_then(|p| p.attr("fo:break-before"))
                                .is_some_and(|b| b == "page"),
                        },
                    );
                }
                "text:list-style" => {
                    let Some(name) = s.attr("style:name") else {
                        continue;
                    };
                    let levels = s
                        .elements()
                        .map(|l| {
                            let start = l
                                .attr("text:start-value")
                                .and_then(|v| v.parse().ok())
                                .unwrap_or(1);
                            let marks = if l.name == "text:list-level-style-number" {
                                match l.attr("style:num-format") {
                                    Some("a") => Marks::LowerLetter,
                                    Some("A") => Marks::UpperLetter,
                                    Some("i") => Marks::LowerRoman,
                                    Some("I") => Marks::UpperRoman,
                                    _ => Marks::Decimal,
                                }
                            } else {
                                Marks::Bullet
                            };
                            Level { marks, start }
                        })
                        .collect();
                    ctx.lists.insert(name.to_string(), levels);
                }
                _ => {}
            }
        }
    }
}

/// Style name and its ancestors, nearest first.
fn chain<'a>(ctx: &'a Ctx, name: &'a str) -> Vec<&'a str> {
    let mut out = vec![name];
    let mut cur = name;
    while let Some(parent) = ctx.styles.get(cur).and_then(|s| s.parent.as_deref()) {
        if out.contains(&parent) || out.len() > 16 {
            break;
        }
        out.push(parent);
        cur = parent;
    }
    out
}

fn readable(name: &str) -> String {
    name.replace("_20_", " ").to_lowercase()
}

fn heading_level(ctx: &Ctx, style: &str) -> Option<u8> {
    chain(ctx, style).iter().find_map(|n| {
        let n = readable(n);
        if let Some(l) = n.strip_prefix("heading ") {
            l.trim().parse::<u8>().ok()
        } else if n == "title" {
            Some(1)
        } else if n == "subtitle" {
            Some(2)
        } else {
            None
        }
    })
}

fn style_named(ctx: &Ctx, style: &str, names: &[&str]) -> bool {
    chain(ctx, style)
        .iter()
        .any(|n| names.contains(&readable(n).as_str()))
}

/// What the styles in a chain say about text, farthest first.
fn style_run(ctx: &Ctx, name: &str, start: &RunProps) -> RunProps {
    let mut props = start.clone();
    for n in chain(ctx, name).iter().rev() {
        if let Some(def) = ctx.styles.get(*n) {
            props = merged(&props, &def.run);
        }
        match readable(n).as_str() {
            "strong emphasis" | "strong" => props.bold = Some(true),
            "emphasis" => props.italic = Some(true),
            "source text" | "teletype" | "example" => props.code = Some(true),
            _ => {}
        }
    }
    props
}

fn style_of(props: &RunProps, base: &RunProps) -> Style {
    let mut style = Style {
        bold: props.bold.unwrap_or(false),
        italic: props.italic.unwrap_or(false),
        strike: props.strike.unwrap_or(false),
        underline: props.underline.unwrap_or(false),
        mark: props.mark.unwrap_or(false),
        shift: props.shift.unwrap_or_default(),
        code: props.code.unwrap_or(false),
        ..Style::default()
    };
    if !style.code && props.font != base.font {
        style.font = props.font.clone();
    }
    if props.size != base.size {
        style.size = props.size;
    }
    if props.colour != base.colour && props.colour != Some([0, 0, 0]) {
        style.colour = props.colour;
    }
    style
}

// ── Blocks ──────────────────────────────────────────────

fn blocks(parent: &Element, ctx: &Ctx, list_style: Option<&str>, depth: usize) -> Vec<Block> {
    let mut out = Vec::new();
    if depth >= MAX_DEPTH {
        let text = parent.text();
        let text = text.trim();
        if !text.is_empty() {
            out.push(super::assemble::plain_para(text));
        }
        return out;
    }
    for el in parent.elements() {
        match el.name.as_str() {
            "text:h" => {
                let level = el
                    .attr("text:outline-level")
                    .and_then(|v| v.parse::<u8>().ok())
                    .unwrap_or(1);
                let style = el.attr("text:style-name").unwrap_or("");
                let inlines = normalise(inlines(el, ctx, &ctx.base, depth));
                if !is_empty(&inlines) {
                    if breaks_before(ctx, style) {
                        out.push(Block::PageBreak);
                    }
                    out.push(Block::Heading {
                        level: level.clamp(1, 6),
                        para: para_props(ctx, style, inlines),
                    });
                }
            }
            "text:p" => {
                let style = el.attr("text:style-name").unwrap_or("");
                if style_named(ctx, style, &["preformatted text", "source text", "code"]) {
                    let text = raw_text(el);
                    if let Some(Block::Code { text: prev, .. }) = out.last_mut() {
                        prev.push('\n');
                        prev.push_str(&text);
                    } else {
                        out.push(Block::Code {
                            language: None,
                            text,
                        });
                    }
                    continue;
                }
                let heading = heading_level(ctx, style);
                let from_style = if heading.is_some() {
                    ctx.base.clone()
                } else {
                    style_run(ctx, style, &ctx.base)
                };
                let inl = normalise(inlines(el, ctx, &from_style, depth));
                if is_empty(&inl) {
                    continue;
                }
                if breaks_before(ctx, style) {
                    out.push(Block::PageBreak);
                }
                let para = para_props(ctx, style, inl);
                if let Some(level) = heading {
                    out.push(Block::Heading {
                        level: level.clamp(1, 6),
                        para,
                    });
                } else if style_named(ctx, style, &["quotations", "quote"]) {
                    match out.last_mut() {
                        Some(Block::Quote(inner)) => inner.push(Block::Para(para)),
                        _ => out.push(Block::Quote(vec![Block::Para(para)])),
                    }
                } else {
                    out.push(Block::Para(para));
                }
            }
            "text:list" => {
                let ls = el.attr("text:style-name").or(list_style);
                let level = ls
                    .and_then(|n| ctx.lists.get(n))
                    .and_then(|levels| levels.get(depth.min(levels.len().saturating_sub(1))))
                    .copied();
                let Level {
                    marks,
                    start: style_start,
                } = level
                    .or_else(|| {
                        list_from_paragraphs(el, ctx).map(|marks| Level { marks, start: 1 })
                    })
                    .unwrap_or(Level {
                        marks: Marks::Bullet,
                        start: 1,
                    });
                let items: Vec<Vec<Block>> = el
                    .elements()
                    .filter(|e| matches!(e.name.as_str(), "text:list-item" | "text:list-header"))
                    .map(|item| blocks(item, ctx, ls, depth + 1))
                    .filter(|b| !b.is_empty())
                    .collect();
                if items.is_empty() {
                    continue;
                }
                let key = (ls.unwrap_or("").to_string(), depth);
                let continues = el.attr("text:continue-numbering") == Some("true")
                    || el.attr("text:continue-list").is_some();
                let restarted_at = el
                    .elements()
                    .find_map(|item| item.attr("text:start-value"))
                    .and_then(|v| v.parse().ok());
                let start = restarted_at.unwrap_or_else(|| {
                    let last = ctx.counted.borrow().get(&key).copied();
                    match last {
                        Some(last) if continues => last + 1,
                        _ => style_start,
                    }
                });
                ctx.counted
                    .borrow_mut()
                    .insert(key, start + items.len() as u32 - 1);
                out.push(Block::List(List {
                    marks,
                    start: if marks == Marks::Bullet { 1 } else { start },
                    items,
                    checks: Vec::new(),
                }));
            }
            "table:table" => {
                if let Some(table) = table(el, ctx, depth) {
                    out.push(Block::Table(table));
                }
            }
            "text:section" | "text:index-body" | "table:table-header-rows" => {
                out.extend(blocks(el, ctx, list_style, depth + 1))
            }
            _ => {}
        }
    }
    out
}

/// Whether the style starts a new page, which is how a page break is made.
fn breaks_before(ctx: &Ctx, style: &str) -> bool {
    chain(ctx, style)
        .iter()
        .any(|n| ctx.styles.get(*n).is_some_and(|s| s.page_break))
}

fn para_props(ctx: &Ctx, style: &str, inlines: Vec<Inline>) -> Para {
    let mut align = Align::Start;
    let mut dir = Dir::Auto;
    for n in chain(ctx, style).iter().rev() {
        if let Some(def) = ctx.styles.get(*n) {
            align = def.align.unwrap_or(align);
            dir = def.dir.unwrap_or(dir);
        }
    }
    Para {
        inlines,
        align,
        dir,
        ..Para::default()
    }
}

/// Some producers attach the list style to the paragraphs instead.
fn list_from_paragraphs(list: &Element, ctx: &Ctx) -> Option<Marks> {
    let p = list.find("text:p")?;
    let style = ctx.styles.get(p.attr("text:style-name")?)?;
    ctx.lists
        .get(style.list_style.as_deref()?)
        .and_then(|l| l.first().map(|level| level.marks))
}

fn inlines(el: &Element, ctx: &Ctx, base: &RunProps, depth: usize) -> Vec<Inline> {
    let mut out = Vec::new();
    collect(el, ctx, base, None, &mut out, depth);
    out
}

fn collect(
    el: &Element,
    ctx: &Ctx,
    props: &RunProps,
    link: Option<&str>,
    out: &mut Vec<Inline>,
    depth: usize,
) {
    if depth >= MAX_DEPTH * 2 {
        push_text(out, &el.text(), &style_of(props, &ctx.base), link);
        return;
    }
    let style = style_of(props, &ctx.base);
    for n in &el.children {
        match n {
            Node::Text(t) => push_text(out, t, &style, link),
            Node::Elem(c) => match c.name.as_str() {
                "text:span" => {
                    let inner = c
                        .attr("text:style-name")
                        .map_or_else(|| props.clone(), |s| style_run(ctx, s, props));
                    collect(c, ctx, &inner, link, out, depth + 1);
                }
                "text:a" => collect(c, ctx, props, c.attr("xlink:href").or(link), out, depth + 1),
                "text:s" => {
                    let n = c
                        .attr("text:c")
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(1usize);
                    // Keep explicit spaces through whitespace normalisation.
                    push_text(out, &"\u{a0}".repeat(n.min(64)), &style, link);
                }
                "text:tab" => push_text(out, "\t", &style, link),
                "text:line-break" => out.push(Inline::Break),
                "text:note" => {
                    if let Some(note) = note(c, ctx, depth) {
                        out.push(Inline::Note(note));
                    }
                }
                "draw:frame" => frame(c, ctx, props, link, out, depth),
                // A picture's title and description are not body text.
                "svg:title" | "svg:desc" | "office:annotation" | "text:bookmark-ref" => {}
                _ => collect(c, ctx, props, link, out, depth + 1),
            },
        }
    }
}

fn frame_size(frame: &Element) -> Option<[f32; 2]> {
    let width = frame.attr("svg:width").and_then(length)?;
    let height = frame.attr("svg:height").and_then(length)?;
    (width > 0.0 && height > 0.0).then_some([width, height])
}

/// A frame holds a picture, an object such as a formula, or a text box.
fn frame(
    frame: &Element,
    ctx: &Ctx,
    props: &RunProps,
    link: Option<&str>,
    out: &mut Vec<Inline>,
    depth: usize,
) {
    if let Some(image) = frame.child("draw:image") {
        let alt = frame
            .child("svg:desc")
            .or_else(|| frame.child("svg:title"))
            .map(|d| d.text())
            .unwrap_or_default();
        let href = image.attr("xlink:href").unwrap_or("");
        let style = style_of(props, &ctx.base);
        let size = frame_size(frame);
        if let Some(data) = image.child("office:binary-data") {
            let bytes = super::pictures::from_data_url(&format!(
                "data:;base64,{}",
                data.text().split_whitespace().collect::<String>()
            ));
            if let Some(bytes) = bytes
                && let Some(i) = ctx
                    .parts
                    .borrow_mut()
                    .add_picture(bytes, &alt, "picture", size)
            {
                out.push(Inline::Picture(i));
            }
        } else if href.contains("://") || href.starts_with("file:") {
            ctx.parts.borrow_mut().outside.push(href.to_string());
            let label = if alt.trim().is_empty() {
                href
            } else {
                alt.trim()
            };
            push_text(out, label, &style, Some(link.unwrap_or(href)));
        } else if !href.is_empty() {
            let path = resolve("", href.trim_start_matches('#'));
            let name = path.rsplit('/').next().unwrap_or(&path).to_string();
            match ctx.package.picture(&path) {
                Some(bytes) => {
                    if let Some(i) = ctx.parts.borrow_mut().add_picture(bytes, &alt, &name, size) {
                        out.push(Inline::Picture(i));
                    }
                }
                None => ctx.parts.borrow_mut().dropped.push(name),
            }
        }
    } else if let Some(object) = frame.child("draw:object") {
        let directory = object
            .attr("xlink:href")
            .map(|h| h.trim_start_matches("./").to_string());
        match directory.and_then(|d| ctx.equations.get(&d)) {
            Some(formula) => {
                ctx.parts.borrow_mut().equations += 1;
                out.push(Inline::Maths(formula.clone()));
            }
            None => {
                *ctx.parts
                    .borrow_mut()
                    .objects
                    .entry("embedded object")
                    .or_default() += 1;
            }
        }
    } else {
        collect(frame, ctx, props, link, out, depth + 1);
    }
}

/// The note a footnote or endnote is, whose text goes to the document's
/// notes.
fn note(note: &Element, ctx: &Ctx, depth: usize) -> Option<usize> {
    let body = note.child("text:note-body")?;
    if ctx.reading_a_note.replace(true) {
        return None;
    }
    let inner = blocks(body, ctx, None, depth + 1);
    ctx.reading_a_note.set(false);
    Some(ctx.parts.borrow_mut().add_note(inner))
}

/// Text of a preformatted paragraph with explicit spaces restored.
fn raw_text(el: &Element) -> String {
    let mut s = String::new();
    for n in &el.children {
        match n {
            Node::Text(t) => s.push_str(t),
            Node::Elem(c) => match c.name.as_str() {
                "text:s" => {
                    let n = c
                        .attr("text:c")
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(1usize);
                    s.push_str(&" ".repeat(n.min(256)));
                }
                "text:tab" => s.push('\t'),
                "text:line-break" => s.push('\n'),
                _ => s.push_str(&raw_text(c)),
            },
        }
    }
    s
}

// ── Tables ──────────────────────────────────────────────

fn repeats(el: &Element, name: &str) -> usize {
    el.attr(name)
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(1)
        .clamp(1, MOST_REPEAT)
}

fn table(tbl: &Element, ctx: &Ctx, depth: usize) -> Option<Table> {
    let mut widths: Vec<Option<f32>> = Vec::new();
    let mut row_elems: Vec<(&Element, bool)> = Vec::new();
    for e in tbl.elements() {
        match e.name.as_str() {
            "table:table-column" => {
                let width = e
                    .attr("table:style-name")
                    .and_then(|s| ctx.styles.get(s))
                    .and_then(|s| s.column_width);
                widths.extend(std::iter::repeat_n(
                    width,
                    repeats(e, "table:number-columns-repeated"),
                ));
            }
            "table:table-columns" | "table:table-header-columns" => {
                for c in e.elements().filter(|c| c.name == "table:table-column") {
                    let width = c
                        .attr("table:style-name")
                        .and_then(|s| ctx.styles.get(s))
                        .and_then(|s| s.column_width);
                    widths.extend(std::iter::repeat_n(
                        width,
                        repeats(c, "table:number-columns-repeated"),
                    ));
                }
            }
            "table:table-row" => row_elems.push((e, false)),
            "table:table-header-rows" => row_elems.extend(
                e.elements()
                    .filter(|r| r.name == "table:table-row")
                    .map(|r| (r, true)),
            ),
            "table:table-rows" => row_elems.extend(
                e.elements()
                    .filter(|r| r.name == "table:table-row")
                    .map(|r| (r, false)),
            ),
            _ => {}
        }
    }
    let mut rows: Vec<Vec<Cell>> = Vec::new();
    let mut header_rows = 0;
    for (tr, header) in row_elems {
        let mut row: Vec<Cell> = Vec::new();
        for tc in tr.elements() {
            // Cells covered by a merged one are not cells of their own.
            if tc.name != "table:table-cell" {
                continue;
            }
            let content = blocks(tc, ctx, None, depth + 1);
            let across = tc
                .attr("table:number-columns-spanned")
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(1)
                .clamp(1, 64);
            let down = tc
                .attr("table:number-rows-spanned")
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(1)
                .clamp(1, 1000);
            let cell = Cell {
                blocks: content,
                across,
                down,
                fill: None,
            };
            for _ in 0..repeats(tc, "table:number-columns-repeated") {
                row.push(cell.clone());
            }
        }
        while row.len() > 1
            && row
                .last()
                .is_some_and(|c| c.blocks.is_empty() && c.across == 1 && c.down == 1)
        {
            row.pop();
        }
        if row.is_empty() {
            continue;
        }
        // Rows repeated to fill a sheet are empty, and one says it.
        let empty = row.iter().all(|c| c.blocks.is_empty());
        let again = if empty {
            1
        } else {
            repeats(tr, "table:number-rows-repeated")
        };
        for _ in 0..again {
            rows.push(row.clone());
            if header && header_rows == rows.len() - 1 {
                header_rows += 1;
            }
        }
    }
    if rows.is_empty() {
        return None;
    }
    let total = rows.len();
    for (r, row) in rows.iter_mut().enumerate() {
        for cell in row {
            cell.down = cell.down.min((total - r) as u32);
        }
    }
    let columns = rows
        .iter()
        .map(|r| r.iter().map(|c| c.across as usize).sum::<usize>())
        .max()
        .unwrap_or(0);
    let widths = if widths.len() >= columns
        && columns > 0
        && widths[..columns].iter().all(Option::is_some)
    {
        widths[..columns].iter().flatten().copied().collect()
    } else {
        Vec::new()
    };
    Some(Table {
        widths,
        header_rows,
        rows,
    })
}

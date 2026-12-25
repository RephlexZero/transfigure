//! OpenDocument Text (ODT) reading.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

use super::old::{
    Block, Doc, Inlines, NoteList, Omitted, Span, Style, normalize_inlines, push_text,
};
use crate::xml::{self, Element, Node};
use crate::zipped;
use formats::{Fault, Report};

#[derive(Default)]
struct StyleDef {
    parent: Option<String>,
    bold: Option<bool>,
    italic: Option<bool>,
    strike: Option<bool>,
    mono: bool,
    position: Option<Position>,
    list_style: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Position {
    Normal,
    Raised,
    Lowered,
}

/// `super 58%`, `sub`, or a signed percentage of the font height.
fn text_position(value: &str) -> Position {
    let first = value.split_whitespace().next().unwrap_or("");
    match first {
        "super" => Position::Raised,
        "sub" => Position::Lowered,
        _ => match first.trim_end_matches('%').parse::<f32>() {
            Ok(n) if n > 0.0 => Position::Raised,
            Ok(n) if n < 0.0 => Position::Lowered,
            _ => Position::Normal,
        },
    }
}

#[derive(Default)]
struct Ctx {
    styles: HashMap<String, StyleDef>,
    /// list style → per-level "is numbered" and first number
    lists: HashMap<String, Vec<(bool, u32)>>,
    /// (list style, depth) → the number its last item had, for lists that
    /// carry on counting after something in between.
    counted: RefCell<HashMap<(String, usize), u32>>,
    /// Embedded objects (`Object 1`) that are equations.
    equations: HashSet<String>,
    notes: RefCell<NoteList>,
    reading_a_note: Cell<bool>,
    omitted: RefCell<Omitted>,
}

pub fn read(input: &[u8], report: &mut Report) -> Result<Doc, Fault> {
    let content = zipped::part(input, "content.xml")?
        .ok_or_else(|| "content.xml not found — is this an OpenDocument file?".to_string())?;
    let mut ctx = Ctx {
        equations: equation_objects(input),
        ..Ctx::default()
    };
    if let Some(styles) = zipped::part(input, "styles.xml")? {
        collect_styles(&xml::parse(&styles)?, &mut ctx);
    }
    let root = xml::parse(&content)?;
    collect_styles(&root, &mut ctx);
    let text = root
        .find("office:text")
        .ok_or_else(|| "ODT has no text body".to_string())?;
    let mut blocks = blocks(text, &ctx, None, 0);
    ctx.notes.take().append_to(&mut blocks);
    ctx.omitted.take().report(report);
    Ok(Doc { blocks })
}

/// The embedded objects (`Object 1`, …) that hold a formula.
fn equation_objects(input: &[u8]) -> HashSet<String> {
    let Ok(mut zip) = zip::ZipArchive::new(std::io::Cursor::new(input)) else {
        return HashSet::new();
    };
    let names: Vec<String> = (0..zip.len())
        .filter_map(|i| {
            zip.by_index(i)
                .ok()
                .and_then(|f| f.name().ok().map(|n| n.to_string()))
        })
        .filter_map(|n| n.strip_suffix("/content.xml").map(str::to_string))
        .filter(|n| n.starts_with("Object"))
        .collect();
    let mut found = HashSet::new();
    for name in names {
        let mut text = String::new();
        let read = zip
            .by_name(&format!("{name}/content.xml"))
            .ok()
            .and_then(|mut f| std::io::Read::read_to_string(&mut f, &mut text).ok());
        if read.is_some() && text.contains("<math") {
            found.insert(name);
        }
    }
    found
}

fn collect_styles(root: &Element, ctx: &mut Ctx) {
    for section in root
        .elements()
        .filter(|e| matches!(e.name.as_str(), "office:styles" | "office:automatic-styles"))
    {
        for s in section.elements() {
            match s.name.as_str() {
                "style:style" => {
                    let Some(name) = s.attr("style:name") else {
                        continue;
                    };
                    let props = s.child("style:text-properties");
                    let weight = props.and_then(|p| p.attr("fo:font-weight"));
                    let font = props
                        .and_then(|p| p.attr("style:font-name"))
                        .unwrap_or("")
                        .to_lowercase();
                    ctx.styles.insert(
                        name.to_string(),
                        StyleDef {
                            parent: s.attr("style:parent-style-name").map(str::to_string),
                            bold: weight
                                .map(|w| w == "bold" || w.parse::<u16>().is_ok_and(|n| n >= 600)),
                            italic: props
                                .and_then(|p| p.attr("fo:font-style"))
                                .map(|v| v == "italic" || v == "oblique"),
                            strike: props
                                .and_then(|p| p.attr("style:text-line-through-style"))
                                .map(|v| v != "none"),
                            mono: font.contains("mono") || font.contains("courier"),
                            position: props
                                .and_then(|p| p.attr("style:text-position"))
                                .map(text_position),
                            list_style: s.attr("style:list-style-name").map(str::to_string),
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
                            (l.name == "text:list-level-style-number", start)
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

fn heading_level(ctx: &Ctx, style: &str) -> Option<u8> {
    chain(ctx, style).iter().find_map(|n| {
        let n = n.replace("_20_", " ").to_lowercase();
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
    chain(ctx, style).iter().any(|n| {
        let n = n.replace("_20_", " ").to_lowercase();
        names.contains(&n.as_str())
    })
}

fn span_style(ctx: &Ctx, name: &str, mut st: Style) -> Style {
    let ch = chain(ctx, name);
    if let Some(b) = ch
        .iter()
        .find_map(|n| ctx.styles.get(*n).and_then(|s| s.bold))
    {
        st.bold = b;
    }
    if let Some(i) = ch
        .iter()
        .find_map(|n| ctx.styles.get(*n).and_then(|s| s.italic))
    {
        st.italic = i;
    }
    if let Some(strike) = ch
        .iter()
        .find_map(|n| ctx.styles.get(*n).and_then(|s| s.strike))
    {
        st.strike = strike;
    }
    if let Some(position) = ch
        .iter()
        .find_map(|n| ctx.styles.get(*n).and_then(|s| s.position))
    {
        st.sup = position == Position::Raised;
        st.sub = position == Position::Lowered;
    }
    if ch
        .iter()
        .any(|n| ctx.styles.get(*n).is_some_and(|s| s.mono))
    {
        st.code = true;
    }
    for n in &ch {
        match n.replace("_20_", " ").to_lowercase().as_str() {
            "strong emphasis" | "strong" => st.bold = true,
            "emphasis" => st.italic = true,
            "source text" | "teletype" | "example" => st.code = true,
            _ => {}
        }
    }
    st
}

fn blocks(parent: &Element, ctx: &Ctx, list_style: Option<&str>, depth: usize) -> Vec<Block> {
    let mut out = Vec::new();
    for el in parent.elements() {
        match el.name.as_str() {
            "text:h" => {
                let level = el
                    .attr("text:outline-level")
                    .and_then(|v| v.parse::<u8>().ok())
                    .unwrap_or(1);
                let inl = normalize_inlines(inlines(el, ctx, Style::default()));
                if !inl.is_empty() {
                    out.push(Block::Heading(level.clamp(1, 6), inl));
                }
            }
            "text:p" => {
                let style = el.attr("text:style-name").unwrap_or("");
                if style_named(ctx, style, &["preformatted text", "source text", "code"]) {
                    let text = raw_text(el);
                    if let Some(Block::Code(prev)) = out.last_mut() {
                        prev.push('\n');
                        prev.push_str(&text);
                    } else {
                        out.push(Block::Code(text));
                    }
                    continue;
                }
                let base = span_style(ctx, style, Style::default());
                let inl = normalize_inlines(inlines(el, ctx, base));
                if inl.is_empty() {
                    continue;
                }
                if let Some(level) = heading_level(ctx, style) {
                    out.push(Block::Heading(level.clamp(1, 6), inl));
                } else if style_named(ctx, style, &["quotations", "quote"]) {
                    out.push(Block::Quote(vec![Block::Para(inl)]));
                } else {
                    out.push(Block::Para(inl));
                }
            }
            "text:list" => {
                let ls = el.attr("text:style-name").or(list_style);
                let level = ls
                    .and_then(|n| ctx.lists.get(n))
                    .and_then(|levels| levels.get(depth.min(levels.len().saturating_sub(1))))
                    .copied();
                let (ordered, style_start) = level
                    .or_else(|| list_from_paragraphs(el, ctx).map(|o| (o, 1)))
                    .unwrap_or((false, 1));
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
                out.push(Block::List {
                    ordered,
                    start,
                    items,
                });
            }
            "table:table" => out.push(table(el, ctx)),
            "text:section" | "text:index-body" | "table:table-header-rows" => {
                out.extend(blocks(el, ctx, list_style, depth))
            }
            _ => {}
        }
    }
    out
}

/// Some producers attach the list style to the paragraphs instead.
fn list_from_paragraphs(list: &Element, ctx: &Ctx) -> Option<bool> {
    let p = list.find("text:p")?;
    let style = ctx.styles.get(p.attr("text:style-name")?)?;
    ctx.lists
        .get(style.list_style.as_deref()?)
        .and_then(|l| l.first().map(|(ordered, _)| *ordered))
}

fn inlines(el: &Element, ctx: &Ctx, style: Style) -> Inlines {
    let mut out = Vec::new();
    collect(el, ctx, style, None, &mut out);
    out
}

fn collect(el: &Element, ctx: &Ctx, style: Style, link: Option<&str>, out: &mut Inlines) {
    for n in &el.children {
        match n {
            Node::Text(t) => push_text(out, t, style, link),
            Node::Elem(c) => match c.name.as_str() {
                "text:span" => {
                    let st = c
                        .attr("text:style-name")
                        .map_or(style, |s| span_style(ctx, s, style));
                    collect(c, ctx, st, link, out);
                }
                "text:a" => collect(c, ctx, style, c.attr("xlink:href").or(link), out),
                "text:s" => {
                    let n = c
                        .attr("text:c")
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(1usize);
                    // Keep explicit spaces through whitespace normalisation.
                    push_text(out, &"\u{a0}".repeat(n.min(64)), style, link);
                }
                "text:tab" => push_text(out, "\t", style, link),
                "text:line-break" => out.push(Span::line_break()),
                "text:note" => {
                    let marker = note_marker(c, ctx);
                    push_text(out, &marker, style, None);
                }
                "draw:frame" => frame(c, ctx, style, link, out),
                // A picture's title and description are not body text.
                "svg:title" | "svg:desc" | "office:annotation" | "text:bookmark-ref" => {}
                _ => collect(c, ctx, style, link, out),
            },
        }
    }
}

/// A frame holds a picture, an object such as a formula, or a text box.
/// Pictures and objects are left out and counted; a text box's text stays.
fn frame(frame: &Element, ctx: &Ctx, style: Style, link: Option<&str>, out: &mut Inlines) {
    if frame.child("draw:image").is_some() {
        ctx.omitted.borrow_mut().pictures += 1;
    } else if let Some(object) = frame.child("draw:object") {
        let directory = object
            .attr("xlink:href")
            .map(|h| h.trim_start_matches("./").to_string());
        let mut omitted = ctx.omitted.borrow_mut();
        if directory.is_some_and(|d| ctx.equations.contains(&d)) {
            omitted.equations += 1;
        } else {
            omitted.objects += 1;
        }
    } else {
        collect(frame, ctx, style, link, out);
    }
}

/// The marker for a footnote or endnote, whose text goes in the Notes list.
fn note_marker(note: &Element, ctx: &Ctx) -> String {
    let Some(body) = note.child("text:note-body") else {
        return String::new();
    };
    if ctx.reading_a_note.replace(true) {
        return String::new();
    }
    let blocks = blocks(body, ctx, None, 0);
    ctx.reading_a_note.set(false);
    ctx.notes.borrow_mut().add(blocks)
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

fn table(tbl: &Element, ctx: &Ctx) -> Block {
    let mut rows = Vec::new();
    let mut row_elems = Vec::new();
    for e in tbl.elements() {
        match e.name.as_str() {
            "table:table-row" => row_elems.push(e),
            "table:table-header-rows" | "table:table-rows" => {
                row_elems.extend(e.elements().filter(|r| r.name == "table:table-row"))
            }
            _ => {}
        }
    }
    for tr in row_elems {
        let mut row = Vec::new();
        let cells = tr.elements().filter(|e| {
            matches!(
                e.name.as_str(),
                "table:table-cell" | "table:covered-table-cell"
            )
        });
        for tc in cells {
            // Cells covered by a merged one stay in the row, empty, so that
            // the cells after them keep their columns.
            let mut cell: Inlines = Vec::new();
            for p in tc
                .elements()
                .filter(|e| matches!(e.name.as_str(), "text:p" | "text:h"))
            {
                let inl = normalize_inlines(inlines(p, ctx, Style::default()));
                if inl.is_empty() {
                    continue;
                }
                if !cell.is_empty() {
                    cell.push(Span::line_break());
                }
                cell.extend(inl);
            }
            let repeat = tc
                .attr("table:number-columns-repeated")
                .and_then(|v| v.parse().ok())
                .unwrap_or(1usize);
            // Spreadsheet-style trailing repeats can be huge; they are empty.
            for _ in 0..repeat.min(64) {
                row.push(cell.clone());
            }
        }
        while row.last().is_some_and(|c: &Inlines| c.is_empty()) {
            row.pop();
        }
        rows.push(row);
    }
    Block::Table(rows)
}

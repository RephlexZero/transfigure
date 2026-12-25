//! Markdown reading (with `comrak`) and writing. What the writer puts out is
//! written so that reading it again gives the same document back.

use std::collections::HashMap;
use std::fmt::Write as _;

use comrak::nodes::{AstNode, ListType, NodeValue, TableAlignment};
use comrak::{Arena, Options};
use formats::{Code, Note, Report};

use super::assemble::{Parts, is_empty, push_text, script_text, title_unseen};
use super::model::{
    Align, Block, Cell, Doc, Inline, List, Marks, Para, Picture, Shift, Style, Table,
};
use super::safe::link_goes_somewhere;
use super::{html, pictures};

fn options() -> Options<'static> {
    let mut o = Options::default();
    o.extension.table = true;
    o.extension.strikethrough = true;
    o.extension.subscript = true;
    o.extension.superscript = true;
    o.extension.autolink = true;
    o.extension.tasklist = true;
    o.extension.footnotes = true;
    o.extension.math_dollars = true;
    o.extension.front_matter_delimiter = Some("---".to_string());
    o
}

/// Nesting deeper than this is flattened: nobody writes it by hand, and
/// every level costs stack.
const MAX_DEPTH: usize = 100;

// ── Reader ──────────────────────────────────────────────

pub fn read(md: &str, report: &mut Report) -> Doc {
    let arena = Arena::new();
    let root = comrak::parse_document(&arena, md, &options());
    let mut ctx = Ctx {
        depth: 0,
        parts: Parts::default(),
        definitions: HashMap::new(),
        markers: HashMap::new(),
        in_note: false,
    };
    for child in root.children() {
        let value = child.data.borrow().value.clone();
        match value {
            NodeValue::FootnoteDefinition(d) => {
                ctx.in_note = true;
                let body = blocks(child, &mut ctx);
                ctx.in_note = false;
                ctx.definitions.insert(d.name, body);
            }
            NodeValue::FrontMatter(text) => front_matter(&text, &mut ctx.parts),
            _ => {}
        }
    }
    let blocks = blocks(root, &mut ctx);
    ctx.parts.report(report);
    ctx.parts.finish(blocks)
}

/// The title and language of a document, as its front matter says.
fn front_matter(text: &str, parts: &mut Parts) {
    for line in text.lines() {
        if line.starts_with([' ', '\t', '-', '#']) {
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = unquote(value.trim());
        match key.trim().to_ascii_lowercase().as_str() {
            "title" if parts.title.is_none() && !value.is_empty() => parts.title = Some(value),
            "lang" | "language" if parts.language.is_none() && !value.is_empty() => {
                parts.language = Some(value)
            }
            _ => {}
        }
    }
}

fn unquote(value: &str) -> String {
    let bytes = value.as_bytes();
    if value.len() >= 2 && bytes[0] == b'"' && bytes[value.len() - 1] == b'"' {
        let mut out = String::new();
        let mut escaped = false;
        for c in value[1..value.len() - 1].chars() {
            match (escaped, c) {
                (true, 'n') => out.push('\n'),
                (true, c) => out.push(c),
                (false, '\\') => {
                    escaped = true;
                    continue;
                }
                (false, c) => out.push(c),
            }
            escaped = false;
        }
        out
    } else if value.len() >= 2 && bytes[0] == b'\'' && bytes[value.len() - 1] == b'\'' {
        value[1..value.len() - 1].replace("''", "'")
    } else {
        value.to_string()
    }
}

struct Ctx {
    depth: usize,
    parts: Parts,
    /// Footnote name to its body, until it is first referred to.
    definitions: HashMap<String, Vec<Block>>,
    /// Footnote name to the note it became.
    markers: HashMap<String, usize>,
    in_note: bool,
}

fn blocks<'a>(node: &'a AstNode<'a>, ctx: &mut Ctx) -> Vec<Block> {
    if ctx.depth >= MAX_DEPTH {
        return flattened_blocks(node, ctx);
    }
    ctx.depth += 1;
    let out = blocks_within(node, ctx);
    ctx.depth -= 1;
    out
}

fn para(inlines: Vec<Inline>) -> Para {
    Para {
        inlines,
        ..Para::default()
    }
}

/// Everything under a node as one level of blocks, for nesting too deep to
/// keep.
fn flattened_blocks<'a>(node: &'a AstNode<'a>, ctx: &mut Ctx) -> Vec<Block> {
    let mut out = Vec::new();
    for descendant in node.descendants().skip(1) {
        let value = descendant.data.borrow().value.clone();
        match value {
            NodeValue::Paragraph => out.push(Block::Para(para(inlines_of(descendant, ctx)))),
            NodeValue::Heading(h) => out.push(Block::Heading {
                level: h.level,
                para: para(inlines_of(descendant, ctx)),
            }),
            NodeValue::CodeBlock(c) => out.push(Block::Code {
                language: None,
                text: c.literal.trim_end_matches('\n').to_string(),
            }),
            NodeValue::HtmlBlock(h) => out.extend(html::read_fragment(&h.literal, &mut ctx.parts)),
            _ => {}
        }
    }
    out.retain(|b| !matches!(b, Block::Para(p) if is_empty(&p.inlines)));
    out
}

fn alignment(a: TableAlignment) -> Align {
    match a {
        TableAlignment::Center => Align::Centre,
        TableAlignment::Right => Align::End,
        TableAlignment::Left | TableAlignment::None => Align::Start,
    }
}

fn blocks_within<'a>(node: &'a AstNode<'a>, ctx: &mut Ctx) -> Vec<Block> {
    let mut out = Vec::new();
    for child in node.children() {
        let value = child.data.borrow().value.clone();
        match value {
            NodeValue::Paragraph => {
                let inlines = inlines_of(child, ctx);
                if !is_empty(&inlines) {
                    out.push(Block::Para(para(inlines)));
                }
            }
            NodeValue::Heading(h) => out.push(Block::Heading {
                level: h.level,
                para: para(inlines_of(child, ctx)),
            }),
            NodeValue::List(l) => {
                let ordered = l.list_type == ListType::Ordered;
                let mut checks = Vec::new();
                let mut items = Vec::new();
                for item in child.children() {
                    let check = match item.data.borrow().value {
                        NodeValue::TaskItem(mark) => Some(mark.is_some()),
                        _ => None,
                    };
                    checks.push(check);
                    items.push(blocks(item, ctx));
                }
                out.push(Block::List(List {
                    marks: if ordered {
                        Marks::Decimal
                    } else {
                        Marks::Bullet
                    },
                    start: if ordered { l.start as u32 } else { 1 },
                    items,
                    checks: if checks.iter().any(Option::is_some) {
                        checks
                    } else {
                        Vec::new()
                    },
                }));
            }
            NodeValue::BlockQuote | NodeValue::MultilineBlockQuote(_) | NodeValue::Alert(_) => {
                out.push(Block::Quote(blocks(child, ctx)))
            }
            NodeValue::CodeBlock(c) => out.push(Block::Code {
                language: c
                    .info
                    .split_whitespace()
                    .next()
                    .map(|l| l.trim_matches(['{', '}', '.']).to_string())
                    .filter(|l| !l.is_empty()),
                text: c.literal.trim_end_matches('\n').to_string(),
            }),
            NodeValue::ThematicBreak => out.push(Block::Rule),
            NodeValue::Table(t) => {
                let mut rows = Vec::new();
                let mut header_rows = 0;
                for (r, row) in child.children().enumerate() {
                    if matches!(row.data.borrow().value, NodeValue::TableRow(true)) {
                        header_rows = r + 1;
                    }
                    let mut cells = Vec::new();
                    for (c, cell) in row.children().enumerate() {
                        let align = t.alignments.get(c).copied().map_or(Align::Start, alignment);
                        cells.push(Cell {
                            blocks: vec![Block::Para(Para {
                                inlines: inlines_of(cell, ctx),
                                align,
                                ..Para::default()
                            })],
                            ..Cell::default()
                        });
                    }
                    rows.push(cells);
                }
                if !rows.is_empty() {
                    out.push(Block::Table(Table {
                        widths: Vec::new(),
                        header_rows,
                        rows,
                    }));
                }
            }
            NodeValue::HtmlBlock(h) => out.extend(html::read_fragment(&h.literal, &mut ctx.parts)),
            NodeValue::FootnoteDefinition(_) | NodeValue::FrontMatter(_) => {}
            _ => out.extend(blocks(child, ctx)),
        }
    }
    out
}

fn inlines_of<'a>(node: &'a AstNode<'a>, ctx: &mut Ctx) -> Vec<Inline> {
    let mut out = Vec::new();
    collect(node, &Style::default(), None, &mut out, ctx);
    out
}

fn collect<'a>(
    node: &'a AstNode<'a>,
    style: &Style,
    link: Option<&str>,
    out: &mut Vec<Inline>,
    ctx: &mut Ctx,
) {
    if ctx.depth >= 2 * MAX_DEPTH {
        for descendant in node.descendants().skip(1) {
            if let NodeValue::Text(t) = &descendant.data.borrow().value {
                push_text(out, t, style, link);
            }
        }
        return;
    }
    ctx.depth += 1;
    collect_within(node, style, link, out, ctx);
    ctx.depth -= 1;
}

/// State that raw HTML tags open and close among the siblings between them.
#[derive(Default)]
struct Raw {
    skipping: Option<String>,
    link: Option<String>,
    has_link: bool,
}

fn collect_within<'a>(
    node: &'a AstNode<'a>,
    style: &Style,
    link: Option<&str>,
    out: &mut Vec<Inline>,
    ctx: &mut Ctx,
) {
    let mut style = style.clone();
    let mut raw = Raw::default();
    for child in node.children() {
        let value = child.data.borrow().value.clone();
        let link_now = if raw.has_link {
            raw.link.as_deref()
        } else {
            link
        };
        if raw.skipping.is_some() && !matches!(value, NodeValue::HtmlInline(_)) {
            continue;
        }
        match value {
            NodeValue::Text(t) => marked(&t, &style, link_now, out),
            NodeValue::SoftBreak => push_text(out, " ", &style, link_now),
            NodeValue::LineBreak => out.push(Inline::Break),
            NodeValue::Code(c) => push_text(
                out,
                &c.literal,
                &Style {
                    code: true,
                    ..style.clone()
                },
                link_now,
            ),
            NodeValue::Emph => collect(
                child,
                &Style {
                    italic: true,
                    ..style.clone()
                },
                link_now,
                out,
                ctx,
            ),
            NodeValue::Strong => collect(
                child,
                &Style {
                    bold: true,
                    ..style.clone()
                },
                link_now,
                out,
                ctx,
            ),
            NodeValue::Strikethrough => collect(
                child,
                &Style {
                    strike: true,
                    ..style.clone()
                },
                link_now,
                out,
                ctx,
            ),
            NodeValue::Superscript => collect(
                child,
                &Style {
                    shift: Shift::Super,
                    ..style.clone()
                },
                link_now,
                out,
                ctx,
            ),
            NodeValue::Subscript => collect(
                child,
                &Style {
                    shift: Shift::Sub,
                    ..style.clone()
                },
                link_now,
                out,
                ctx,
            ),
            NodeValue::Underline => collect(
                child,
                &Style {
                    underline: true,
                    ..style.clone()
                },
                link_now,
                out,
                ctx,
            ),
            NodeValue::Link(l) => collect(child, &style, Some(&l.url), out, ctx),
            NodeValue::Image(l) => {
                let mut alt = Vec::new();
                collect(child, &Style::default(), None, &mut alt, ctx);
                let alt = super::assemble::plain_text(&alt);
                picture(&alt, &l.url, &style, link_now, out, ctx);
            }
            NodeValue::Math(m) => out.push(Inline::Maths(m.literal)),
            NodeValue::FootnoteReference(r) => {
                match footnote(&r.name, ctx) {
                    Some(note) => out.push(Inline::Note(note)),
                    None => push_text(out, &format!("[^{}]", r.name), &style, link_now),
                };
            }
            NodeValue::HtmlInline(h) => html_inline(&h, &mut style, &mut raw, link, out, ctx),
            _ => collect(child, &style, link_now, out, ctx),
        }
    }
}

/// Text with `==highlight==` in it, which Markdown has no standard for.
fn marked(text: &str, style: &Style, link: Option<&str>, out: &mut Vec<Inline>) {
    let mut rest = text;
    let mut on = style.mark;
    while let Some(at) = find_mark(rest, on) {
        push_text(
            out,
            &rest[..at],
            &Style {
                mark: on,
                ..style.clone()
            },
            link,
        );
        rest = &rest[at + 2..];
        on = !on;
    }
    push_text(
        out,
        rest,
        &Style {
            mark: on,
            ..style.clone()
        },
        link,
    );
}

/// Where a `==` opens a highlight (followed by a letter) or closes one
/// (after a letter) in this text.
fn find_mark(text: &str, closing: bool) -> Option<usize> {
    let mut from = 0;
    while let Some(i) = text[from..].find("==") {
        let at = from + i;
        let before = text[..at].chars().next_back();
        let after = text[at + 2..].chars().next();
        let ok = if closing {
            before.is_some_and(|c| !c.is_whitespace())
        } else {
            after.is_some_and(|c| !c.is_whitespace() && c != '=') && text[at + 2..].contains("==")
        };
        if ok && !text[at + 2..].starts_with('=') {
            return Some(at);
        }
        from = at + 2;
    }
    None
}

/// A picture keeps its bytes when its address holds them, and otherwise
/// stays as its description linked to the address, which is never fetched.
fn picture(
    alt: &str,
    source: &str,
    style: &Style,
    link: Option<&str>,
    out: &mut Vec<Inline>,
    ctx: &mut Ctx,
) {
    let source = source.trim();
    if source.is_empty() {
        push_text(out, alt, style, link);
    } else if source.len() > 5 && source[..5].eq_ignore_ascii_case("data:") {
        match pictures::from_data_url(source) {
            Some(bytes) => {
                if let Some(i) = ctx.parts.add_picture(bytes, alt, "picture", None) {
                    out.push(Inline::Picture(i));
                }
            }
            None => ctx.parts.dropped.push(if alt.is_empty() {
                "picture".to_string()
            } else {
                alt.to_string()
            }),
        }
    } else {
        ctx.parts.outside.push(source.to_string());
        let label = if alt.trim().is_empty() { source } else { alt };
        push_text(out, label, style, Some(link.unwrap_or(source)));
    }
}

/// The attribute `name` of an opening tag, quoted either way.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(found) = lower[from..].find(name) {
        let at = from + found;
        from = at + name.len();
        let before_ok = at > 0 && lower.as_bytes()[at - 1].is_ascii_whitespace();
        let rest = lower[from..].trim_start();
        if before_ok && rest.starts_with('=') {
            let value = tag[tag.len() - rest.len() + 1..].trim_start();
            return Some(match value.chars().next()? {
                quote @ ('"' | '\'') => value[1..].split(quote).next()?.to_string(),
                _ => value
                    .split(|c: char| c.is_whitespace() || c == '>')
                    .next()?
                    .to_string(),
            });
        }
    }
    None
}

/// Inline tags change the style of what follows until they are closed:
/// the tags our own writer uses for what Markdown has no marks for, and the
/// usual ones people write by hand.
fn html_inline(
    tag: &str,
    style: &mut Style,
    raw: &mut Raw,
    link: Option<&str>,
    out: &mut Vec<Inline>,
    ctx: &mut Ctx,
) {
    let lower = tag.to_ascii_lowercase();
    let closing = lower.starts_with("</");
    let name: String = lower
        .trim_start_matches(['<', '/'])
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect();
    if let Some(open) = &raw.skipping {
        if closing && *open == name {
            raw.skipping = None;
        }
        return;
    }
    if super::safe::runs_something(tag) {
        ctx.parts.scripts = true;
    }
    let on = !closing;
    match name.as_str() {
        "br" => out.push(Inline::Break),
        "b" | "strong" => style.bold = on,
        "i" | "em" => style.italic = on,
        "u" | "ins" => style.underline = on,
        "s" | "del" | "strike" => style.strike = on,
        "mark" => style.mark = on,
        "code" | "kbd" | "tt" => style.code = on,
        "sup" => style.shift = if on { Shift::Super } else { Shift::None },
        "sub" => style.shift = if on { Shift::Sub } else { Shift::None },
        "a" => {
            raw.has_link = on;
            raw.link = on
                .then(|| attribute(tag, "href"))
                .flatten()
                .filter(|h| !h.is_empty());
            raw.has_link = raw.link.is_some();
        }
        "img" => {
            let alt = attribute(tag, "alt").unwrap_or_default();
            let source = attribute(tag, "src").unwrap_or_default();
            let link = if raw.has_link {
                raw.link.as_deref()
            } else {
                link
            };
            picture(&alt, &source, style, link, out, ctx);
        }
        "script" | "style" | "iframe" | "noscript" | "template" | "title" | "textarea" if on => {
            if !tag.ends_with("/>") {
                raw.skipping = Some(name);
            }
            if matches!(lower.as_str(), s if s.starts_with("<script") || s.starts_with("<iframe")) {
                ctx.parts.scripts = true;
            }
        }
        _ => {}
    }
}

fn footnote(name: &str, ctx: &mut Ctx) -> Option<usize> {
    if ctx.in_note {
        return None;
    }
    if let Some(note) = ctx.markers.get(name) {
        return Some(*note);
    }
    let body = ctx.definitions.remove(name)?;
    let note = ctx.parts.add_note(body);
    ctx.markers.insert(name.to_string(), note);
    Some(note)
}

// ── Writer ──────────────────────────────────────────────

/// Pictures larger than this are not put into the text of a Markdown file.
const MOST_PICTURE: usize = 100 * 1024;

#[derive(Default)]
struct Lost {
    title: bool,
    colours: bool,
    fonts: bool,
    sizes: bool,
    alignment: bool,
    merged: bool,
    numbering: bool,
    page_breaks: bool,
    boxes: bool,
}

struct Writer<'a> {
    doc: &'a Doc,
    dropped: Vec<String>,
    lost: Lost,
    /// Notes that something refers to.
    in_table: bool,
}

pub fn write(doc: &Doc, report: &mut Report) -> String {
    let mut w = Writer {
        doc,
        dropped: Vec::new(),
        lost: Lost::default(),
        in_table: false,
    };
    let mut s = String::new();
    w.lost.title = title_unseen(doc);
    let first = true;
    s.push_str(&w.blocks(&doc.blocks, first));
    for (i, note) in doc.notes.iter().enumerate() {
        let body = w.blocks(note, false);
        let body = body.trim_end();
        let mut lines = body.lines();
        let _ = writeln!(s, "[^{}]: {}", i + 1, lines.next().unwrap_or(""));
        for line in lines {
            if line.is_empty() {
                s.push('\n');
            } else {
                let _ = writeln!(s, "    {line}");
            }
        }
        s.push('\n');
    }
    while s.ends_with("\n\n") {
        s.pop();
    }
    w.report(report);
    s
}

impl Writer<'_> {
    fn report(&self, report: &mut Report) {
        if !self.dropped.is_empty() {
            report.note(Note::of(
                Code::PicturesDropped,
                self.dropped.len(),
                self.dropped.iter().cloned(),
            ));
        }
        let kinds = [
            (self.lost.title, "the document’s title"),
            (self.lost.colours, "text colours"),
            (self.lost.fonts, "fonts"),
            (self.lost.sizes, "text sizes"),
            (self.lost.alignment, "centred and right-aligned text"),
            (self.lost.merged, "merged table cells"),
            (self.lost.numbering, "lettered and roman numbering"),
            (self.lost.page_breaks, "page breaks"),
            (self.lost.boxes, "check boxes before anything but text"),
        ];
        let named: Vec<&str> = kinds.iter().filter(|k| k.0).map(|k| k.1).collect();
        if !named.is_empty() {
            report.note(Note::of(Code::FormatsDropped, named.len(), named));
        }
    }

    /// `opening` is whether these blocks come first in the file or in a list
    /// item, where `---` is not a rule.
    fn blocks(&mut self, blocks: &[Block], opening: bool) -> String {
        let mut s = String::new();
        for (i, b) in blocks.iter().enumerate() {
            match b {
                Block::Heading { level, para } => {
                    let text = self.inlines(&para.inlines).replace('\n', " ");
                    if para.align != Align::Start {
                        self.lost.alignment = true;
                    }
                    let mut text = text.trim().to_string();
                    if text.ends_with('#') {
                        text.pop();
                        text.push_str("\\#");
                    }
                    let _ = write!(
                        s,
                        "{} {text}\n\n",
                        "#".repeat((*level).clamp(1, 6) as usize)
                    );
                }
                Block::Para(para) => {
                    if para.align != Align::Start {
                        self.lost.alignment = true;
                    }
                    let text = self.inlines(&para.inlines);
                    s.push_str(&escape_line_starts(&text));
                    s.push_str("\n\n");
                }
                Block::List(list) => {
                    let same_next = matches!(blocks.get(i + 1), Some(Block::List(next))
                        if (next.marks == Marks::Bullet) == (list.marks == Marks::Bullet));
                    s.push_str(&self.list(list));
                    s.push('\n');
                    // Two lists in a row would run together as one.
                    if same_next {
                        s.push_str("<!-- -->\n\n");
                    }
                }
                Block::Quote(inner) => {
                    let body = self.blocks(inner, false);
                    for line in body.trim_end().lines() {
                        if line.is_empty() {
                            s.push_str(">\n");
                        } else {
                            s.push_str("> ");
                            s.push_str(line);
                            s.push('\n');
                        }
                    }
                    if body.trim().is_empty() {
                        s.push_str(">\n");
                    }
                    s.push('\n');
                }
                Block::Code { language, text } => {
                    let mut fence = "```".to_string();
                    while text.contains(&fence) {
                        fence.push('`');
                    }
                    let info = language
                        .as_deref()
                        .filter(|l| {
                            !l.is_empty() && !l.contains(|c: char| c.is_whitespace() || c == '`')
                        })
                        .unwrap_or("");
                    let _ = write!(s, "{fence}{info}\n{text}\n{fence}\n\n");
                }
                Block::Table(table) => {
                    s.push_str(&self.table(table));
                    s.push('\n');
                }
                Block::Rule => s.push_str(if opening && i == 0 {
                    "***\n\n"
                } else {
                    "---\n\n"
                }),
                Block::PageBreak => self.lost.page_breaks = true,
            }
        }
        s
    }

    fn list(&mut self, list: &List) -> String {
        let mut s = String::new();
        if !matches!(list.marks, Marks::Bullet | Marks::Decimal) {
            self.lost.numbering = true;
        }
        for (i, item) in list.items.iter().enumerate() {
            let mut marker = match list.marks {
                Marks::Bullet => "- ".to_string(),
                _ => format!("{}. ", list.start as usize + i),
            };
            // A box only means one in front of a paragraph.
            match list.checks.get(i).copied().flatten() {
                Some(ticked) if matches!(item.first(), Some(Block::Para(_))) => {
                    marker.push_str(if ticked { "[x] " } else { "[ ] " })
                }
                Some(_) => self.lost.boxes = true,
                None => {}
            }
            // A nested list follows its paragraph directly, keeping the
            // list tight.
            let mut body = String::new();
            for (k, child) in item.iter().enumerate() {
                let part = self.blocks(std::slice::from_ref(child), k == 0);
                body.push_str(part.trim_end());
                // Two lists in a row would run together as one.
                if let (Block::List(this), Some(Block::List(next))) = (child, item.get(k + 1))
                    && (this.marks == Marks::Bullet) == (next.marks == Marks::Bullet)
                {
                    body.push_str("\n\n<!-- -->");
                }
                if let Some(next) = item.get(k + 1) {
                    body.push_str(
                        // Only a list that may start a paragraph's next line
                        // can follow it without a blank one.
                        if matches!(next, Block::List(l) if l.marks == Marks::Bullet || l.start == 1)
                            && matches!(child, Block::Para(_))
                        {
                            "\n"
                        } else {
                            "\n\n"
                        },
                    );
                }
            }
            let body = body.trim_end();
            let pad = " ".repeat(list_marker_width(list, i));
            s.push_str(&marker);
            for (j, line) in body.lines().enumerate() {
                if j > 0 {
                    s.push('\n');
                    if !line.is_empty() {
                        s.push_str(&pad);
                    }
                }
                s.push_str(line);
            }
            s.push('\n');
        }
        s
    }

    fn table(&mut self, table: &Table) -> String {
        let rows = table.grid();
        let cols = rows.first().map_or(0, Vec::len);
        if cols == 0 {
            return String::new();
        }
        if table
            .rows
            .iter()
            .flatten()
            .any(|c| c.across > 1 || c.down > 1)
        {
            self.lost.merged = true;
        }
        let saved = std::mem::replace(&mut self.in_table, true);
        let mut s = String::new();
        let mut delimiter = String::from("|");
        for (c, cell) in rows[0].iter().enumerate() {
            let align = cell
                .and_then(|cell| match cell.blocks.first() {
                    Some(Block::Para(p)) => Some(p.align),
                    _ => None,
                })
                .or_else(|| {
                    // A column is as aligned as the first cell in it that says.
                    rows.iter()
                        .find_map(|row| match row.get(c)?.and_then(|c| c.blocks.first()) {
                            Some(Block::Para(p)) if p.align != Align::Start => Some(p.align),
                            _ => None,
                        })
                })
                .unwrap_or(Align::Start);
            delimiter.push_str(match align {
                Align::Start | Align::Justify => " --- |",
                Align::Centre => " :---: |",
                Align::End => " ---: |",
            });
        }
        for (r, row) in rows.iter().enumerate() {
            s.push('|');
            for cell in row {
                s.push(' ');
                if let Some(cell) = cell {
                    s.push_str(&self.cell_text(&cell.blocks));
                }
                s.push_str(" |");
            }
            s.push('\n');
            if r == 0 {
                s.push_str(&delimiter);
                s.push('\n');
            }
        }
        self.in_table = saved;
        s
    }

    /// A cell on one line: its paragraphs divided by line breaks.
    fn cell_text(&mut self, blocks: &[Block]) -> String {
        let mut parts: Vec<String> = Vec::new();
        for block in blocks {
            match block {
                Block::Heading { para, .. } | Block::Para(para) => {
                    parts.push(self.inlines(&para.inlines))
                }
                Block::Code { text, .. } => parts.push(code_span(text, self.in_table)),
                Block::Quote(inner) => parts.push(self.cell_text(inner)),
                Block::List(list) => {
                    for (i, item) in list.items.iter().enumerate() {
                        let m = if list.marks == Marks::Bullet {
                            "- ".to_string()
                        } else {
                            format!("{}\\. ", list.start as usize + i)
                        };
                        parts.push(format!("{m}{}", self.cell_text(item)));
                    }
                }
                Block::Table(table) => {
                    for row in table.grid() {
                        let cells: Vec<String> = row
                            .iter()
                            .flatten()
                            .map(|c| self.cell_text(&c.blocks))
                            .collect();
                        parts.push(cells.join(" \\| "));
                    }
                }
                Block::Rule | Block::PageBreak => {}
            }
        }
        parts
            .into_iter()
            .map(|p| p.replace('\n', " "))
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>()
            .join("<br>")
    }

    // ── Inlines ──

    fn inlines(&mut self, inlines: &[Inline]) -> String {
        let mut s = String::new();
        let mut i = 0;
        while i < inlines.len() {
            if let Inline::Text {
                link: Some(url), ..
            } = &inlines[i]
                && link_goes_somewhere(url)
            {
                let url = url.clone();
                let mut label = String::new();
                let mut plain = String::new();
                while let Some(Inline::Text {
                    text,
                    link: Some(l),
                    ..
                }) = inlines.get(i)
                {
                    if *l != url {
                        break;
                    }
                    label.push_str(&self.inline(inlines, i));
                    plain.push_str(text);
                    i += 1;
                }
                if plain == url
                    && label == escape_text(&url)
                    && url.contains(':')
                    && !url.contains(['<', '>', ' '])
                {
                    let _ = write!(s, "<{url}>");
                } else {
                    let _ = write!(s, "[{label}]({})", destination(&url));
                }
                continue;
            }
            s.push_str(&self.inline(inlines, i));
            i += 1;
        }
        s
    }

    fn inline(&mut self, inlines: &[Inline], at: usize) -> String {
        match &inlines[at] {
            Inline::Text { text, style, .. } => self.text(text, style, inlines, at),
            Inline::Break => {
                if self.in_table {
                    "<br>".into()
                } else {
                    "  \n".into()
                }
            }
            Inline::Maths(text) => {
                if text.contains(['$', '\n'])
                    || text.trim().is_empty()
                    || text.starts_with(' ')
                    || text.ends_with(' ')
                {
                    code_span(text, self.in_table)
                } else {
                    format!("${text}$")
                }
            }
            Inline::Note(n) => {
                if *n < self.doc.notes.len() {
                    format!("[^{}]", n + 1)
                } else {
                    String::new()
                }
            }
            Inline::Picture(p) => match self.doc.pictures.get(*p) {
                Some(picture) => self.picture(picture),
                None => String::new(),
            },
        }
    }

    fn picture(&mut self, picture: &Picture) -> String {
        let alt = escape_text(&picture.alt).replace('\n', " ");
        let fits = !picture.bytes.is_empty()
            && picture.bytes.len() <= MOST_PICTURE
            && pictures::KINDS.contains(&picture.id.as_str());
        if fits {
            return format!(
                "![{alt}]({})",
                pictures::data_url(&picture.id, &picture.bytes)
            );
        }
        self.dropped.push(if picture.alt.trim().is_empty() {
            format!("{} picture", picture.id)
        } else {
            picture.alt.trim().to_string()
        });
        alt
    }

    fn text(&mut self, text: &str, style: &Style, inlines: &[Inline], at: usize) -> String {
        if style.colour.is_some() {
            self.lost.colours = true;
        }
        if style.font.is_some() {
            self.lost.fonts = true;
        }
        if style.size.is_some() {
            self.lost.sizes = true;
        }
        if style.shift != Shift::None {
            // Raised and lowered text as Markdown can carry it: the Unicode
            // characters, or a caret or underscore in front of what the
            // escaping leaves alone.
            let script = script_text(text, style.shift == Shift::Super);
            let body = if script.starts_with(['^', '_']) && script != text {
                let (mark, rest) = script.split_at(1);
                format!("{mark}{}", escape_text(rest))
            } else {
                escape_text(&script)
            };
            return wrap_flags(body, style, false, inlines, at);
        }
        let body = if style.code {
            code_span(text, self.in_table)
        } else {
            escape_text(text)
        };
        wrap_flags(body, style, !style.code, inlines, at)
    }
}

fn list_marker_width(list: &List, i: usize) -> usize {
    match list.marks {
        Marks::Bullet => 2,
        _ => format!("{}", list.start as usize + i).len() + 2,
    }
}

/// Whether the inline next to some text carries marks that touch it: a
/// space between them keeps the marks apart.
fn marked_against(inline: Option<&Inline>, before: bool) -> bool {
    match inline {
        Some(Inline::Text { text, style, .. })
            if style.bold
                || style.italic
                || style.strike
                || style.shift != Shift::None
                || style.code =>
        {
            let edge = if before {
                text.chars().next_back()
            } else {
                text.chars().next()
            };
            edge.is_some_and(|c| !c.is_whitespace())
        }
        Some(Inline::Maths(_)) => before,
        _ => false,
    }
}

/// Emphasis around some text. The marks `*` and `~~` only mean emphasis
/// when they hug letters and nothing else marked sits against them; in
/// other places the HTML tags say the same without a doubt.
fn wrap_flags(
    body: String,
    style: &Style,
    may_use_marks: bool,
    inlines: &[Inline],
    at: usize,
) -> String {
    let lead = body.len() - body.trim_start().len();
    let trail = body.len() - body.trim_end().len();
    let core = body.trim();
    let hugs = core.chars().next().is_some_and(|c| c.is_alphanumeric())
        && core
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric());
    let previous = at.checked_sub(1).and_then(|p| inlines.get(p));
    let neighbours_marked = (lead == 0 && marked_against(previous, true))
        || (trail == 0 && marked_against(inlines.get(at + 1), false));
    let marks_ok = may_use_marks && hugs && !neighbours_marked && !core.contains("&#");
    let mut inner = core.to_string();
    if inner.is_empty() {
        return body;
    }
    let mut mark = String::new();
    if style.bold {
        mark.push_str("**");
    }
    if style.italic {
        mark.push('*');
    }
    if style.strike {
        if marks_ok {
            mark.push_str("~~");
        } else {
            inner = format!("<s>{inner}</s>");
        }
    }
    if !marks_ok {
        if style.italic {
            inner = format!("<em>{inner}</em>");
        }
        if style.bold {
            inner = format!("<strong>{inner}</strong>");
        }
        mark.clear();
    }
    if style.underline {
        inner = format!("<u>{inner}</u>");
    }
    if style.mark {
        inner = format!("<mark>{inner}</mark>");
    }
    let close: String = mark.chars().rev().collect();
    format!(
        "{}{mark}{inner}{close}{}",
        &body[..lead],
        &body[body.len() - trail..]
    )
}

fn code_span(text: &str, in_table: bool) -> String {
    let text = &if in_table {
        text.replace('|', "\\|")
    } else {
        text.to_string()
    };
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let ticks = "`".repeat(longest + 1);
    let pad = if text.starts_with(['`', ' ']) || text.ends_with(['`', ' ']) {
        " "
    } else {
        ""
    };
    format!("{ticks}{pad}{}{pad}{ticks}", text.replace('\n', " "))
}

/// What can stand for an address in a link.
fn destination(url: &str) -> String {
    let url = url.replace('\n', "%0A");
    let plain = !url.is_empty() && !url.contains([' ', '(', ')', '<', '>', '\t']);
    if plain {
        escape_destination(&url)
    } else {
        format!(
            "<{}>",
            escape_destination(&url.replace('<', "%3C").replace('>', "%3E"))
        )
    }
}

fn escape_destination(url: &str) -> String {
    let mut s = String::new();
    for (i, c) in url.char_indices() {
        if c == '\\' || (c == '&' && entity_follows(&url[i + 1..])) {
            s.push('\\');
        }
        s.push(c);
    }
    s
}

fn entity_follows(rest: &str) -> bool {
    let name: String = rest
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '#')
        .collect();
    !name.is_empty() && rest[name.len()..].starts_with(';')
}

/// Text with what Markdown reads as markup made plain.
fn escape_text(text: &str) -> String {
    let mut s = String::with_capacity(text.len());
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    for (n, &(i, c)) in chars.iter().enumerate() {
        match c {
            '\\' | '*' | '_' | '`' | '[' | ']' | '<' | '~' | '^' | '$' | '|' => {
                s.push('\\');
                s.push(c);
            }
            '&' if entity_follows(&text[i + 1..]) => s.push_str("\\&"),
            // Whatever comes next might be a link, which `!` would make a picture.
            '!' if n + 1 == chars.len() => s.push_str("\\!"),
            '=' if chars.get(n + 1).is_some_and(|(_, d)| *d == '=') => {
                // `==` would mean a highlight; a comment between keeps the two apart.
                s.push_str("=<!---->");
            }
            '\n' => s.push_str("  \n"),
            c if c.is_control() && c != '\t' => {}
            c => s.push(c),
        }
    }
    s
}

/// Stop a line that happens to start like a heading, a list item or a rule
/// from being read back as one.
fn escape_line_starts(text: &str) -> String {
    let mut out = Vec::new();
    for line in text.split('\n') {
        out.push(escape_line_start(line));
    }
    out.join("\n")
}

fn escape_line_start(line: &str) -> String {
    if let Some(rest) = line.strip_prefix(' ') {
        return format!("&#32;{rest}");
    }
    if let Some(rest) = line.strip_prefix('\t') {
        return format!("&#9;{rest}");
    }
    let first = line.chars().next();
    let after = line.chars().nth(1);
    let spaced = after.is_none_or(|c| c.is_whitespace());
    match first {
        Some('#') => {
            let hashes = line.chars().take_while(|c| *c == '#').count();
            let next = line.chars().nth(hashes);
            if hashes <= 6 && next.is_none_or(|c| c.is_whitespace()) {
                return format!("\\{line}");
            }
        }
        Some('>') => return format!("\\{line}"),
        Some('-' | '+') if spaced || line.trim().chars().all(|c| c == first.unwrap_or(' ')) => {
            return format!("\\{line}");
        }
        Some('=') if line.trim().chars().all(|c| c == '=') => return format!("\\{line}"),
        Some(c) if c.is_ascii_digit() => {
            let digits = line.chars().take_while(char::is_ascii_digit).count();
            let rest = &line[digits..];
            if digits <= 9
                && (rest.starts_with(". ") || rest.starts_with(") ") || rest == "." || rest == ")")
            {
                return format!("{}\\{rest}", &line[..digits]);
            }
        }
        _ => {}
    }
    line.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::assemble::text as run_of;
    use crate::doc::model::PageBox;

    fn text(s: &str) -> Inline {
        run_of(s, &Style::default())
    }

    fn styled(s: &str, f: impl FnOnce(&mut Style)) -> Inline {
        let mut style = Style::default();
        f(&mut style);
        run_of(s, &style)
    }

    #[test]
    fn roundtrip_structure() {
        let md = "# Title\n\nSome **bold** and *it* and `code` [link](https://x.y).\n\n- a\n- b\n  1. c\n\n> quote\n\n| h | i |\n| --- | --- |\n| 1 | 2 |\n\n```\nx < y\n```\n";
        let doc = read(md, &mut Report::default());
        assert!(matches!(doc.blocks[0], Block::Heading { level: 1, .. }));
        let out = write(&doc, &mut Report::default());
        assert_eq!(read(&out, &mut Report::default()), doc, "markdown:\n{out}");
    }

    #[test]
    fn literal_markup_is_escaped() {
        let doc = Doc {
            blocks: vec![Block::Para(para(vec![text(
                "2 * 3 = 6 and 1. not a list &copy; ==x== H~2~O x^2^ $5 and $6",
            )]))],
            ..Doc::default()
        };
        let out = write(&doc, &mut Report::default());
        assert_eq!(read(&out, &mut Report::default()), doc, "markdown:\n{out}");
    }

    #[test]
    fn lines_that_look_structural_stay_text() {
        for line in [
            "# comment",
            "- dash",
            "1) first",
            "---",
            "===",
            "> not a quote",
            "+ plus",
            "    four spaces",
        ] {
            let doc = Doc {
                blocks: vec![Block::Para(para(vec![
                    text("Intro line"),
                    Inline::Break,
                    text(line),
                ]))],
                ..Doc::default()
            };
            let out = write(&doc, &mut Report::default());
            assert_eq!(read(&out, &mut Report::default()), doc, "{line:?}: {out:?}");
        }
    }

    #[test]
    fn emphasis_keeps_spaces_outside_markers() {
        let doc = Doc {
            blocks: vec![Block::Para(para(vec![
                text("a"),
                styled(" bold ", |s| s.bold = true),
                text("b"),
            ]))],
            ..Doc::default()
        };
        let out = write(&doc, &mut Report::default());
        assert_eq!(out.trim(), "a **bold** b");
    }

    #[test]
    fn front_matter_is_the_title_and_not_the_text() {
        let doc = read(
            "---\ntitle: My post\ntags: [a, b]\n---\n\n# Body\n",
            &mut Report::default(),
        );
        assert_eq!(doc.title.as_deref(), Some("My post"));
        assert_eq!(doc.blocks.len(), 1);
    }

    #[test]
    fn subscript_superscript_highlight_and_maths_are_read() {
        let doc = read("H~2~O x^2^ ==hi== $x^2$ ~~gone~~\n", &mut Report::default());
        let Block::Para(p) = &doc.blocks[0] else {
            panic!()
        };
        let shifts: Vec<Shift> = p
            .inlines
            .iter()
            .filter_map(|i| match i {
                Inline::Text { style, .. } if style.shift != Shift::None => Some(style.shift),
                _ => None,
            })
            .collect();
        assert_eq!(shifts, [Shift::Sub, Shift::Super]);
        assert!(
            p.inlines.iter().any(
                |i| matches!(i, Inline::Text { style, text, .. } if style.mark && text == "hi")
            )
        );
        assert!(
            p.inlines
                .iter()
                .any(|i| matches!(i, Inline::Maths(m) if m == "x^2"))
        );
        assert!(p.inlines.iter().any(
            |i| matches!(i, Inline::Text { style, text, .. } if style.strike && text == "gone")
        ));
    }

    #[test]
    fn page_is_not_part_of_markdown() {
        let doc = Doc {
            page: Some(PageBox {
                width: 1.0,
                height: 1.0,
                margins: [0.0; 4],
            }),
            ..Doc::default()
        };
        assert_eq!(write(&doc, &mut Report::default()), "");
    }

    // ── Reading what was written ──

    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }

        fn chance(&mut self, one_in: usize) -> bool {
            self.below(one_in) == 0
        }
    }

    /// Pieces of text, with a good share of what Markdown reads as markup.
    /// None of them makes an address, which would be turned into a link.
    const PIECES: &[&str] = &[
        "alpha", "beta", "gamma", "x", "7", "*", "**", "_", "__", "`", "``", "[", "]", "(", ")",
        "<", ">", "<b>", "</i>", "<!--", "&", "&copy;", "&#35;", "~", "~~", "^", "$", "$5", "|",
        "\\", "\\*", "#", "##", "-", "--", "---", "+", "1.", "2)", "=", "==", "===", "!", "!", ":",
        "\"", "'", "é", "日本", "😀", "a b", "  ", "{", "}", "...", "%", "/",
    ];

    fn words(rng: &mut Rng, most: usize) -> String {
        let mut text = String::new();
        for _ in 0..1 + rng.below(most) {
            if !text.is_empty() && rng.chance(2) {
                text.push(' ');
            }
            text.push_str(PIECES[rng.below(PIECES.len())]);
        }
        text
    }

    fn solid(text: &str) -> bool {
        !text.trim().is_empty()
    }

    fn inlines(rng: &mut Rng, breaks: bool, notes: &mut usize) -> Vec<Inline> {
        let mut out: Vec<Inline> = Vec::new();
        for _ in 0..1 + rng.below(4) {
            let mut text = words(rng, 4);
            let mut style = Style::default();
            let styled = rng.chance(2);
            if styled {
                // Emphasis hugs its words; spaces around it are not in it.
                text = text.trim().to_string();
                match rng.below(7) {
                    0 => style.bold = true,
                    1 => style.italic = true,
                    2 => style.strike = true,
                    3 => style.underline = true,
                    4 => style.mark = true,
                    5 => style.code = true,
                    _ => {
                        style.bold = true;
                        style.italic = true;
                    }
                }
            }
            if !solid(&text) {
                continue;
            }
            let link = rng.chance(5).then(|| {
                [
                    "https://example.com/a_(b)c",
                    "https://x.y/p?q=1&r=2",
                    "#frag",
                    "other.md",
                ][rng.below(4)]
                .to_string()
            });
            if breaks
                && !out.is_empty()
                && !matches!(out.last(), Some(Inline::Break))
                && rng.chance(6)
            {
                out.push(Inline::Break);
            }
            if let Some(Inline::Text {
                text: last,
                style: last_style,
                link: last_link,
            }) = out.last_mut()
                && *last_style == style
                && *last_link == link
            {
                last.push_str(&text);
                continue;
            }
            out.push(Inline::Text { text, style, link });
        }
        if rng.chance(8) {
            out.push(Inline::Maths(
                ["x^2", "a+b", "\\frac{1}{2}"][rng.below(3)].to_string(),
            ));
        }
        if *notes < 2 && rng.chance(6) {
            out.push(Inline::Note(*notes));
            *notes += 1;
        }
        if rng.chance(10) {
            out.push(Inline::Picture(0));
        }
        // What starts or ends a paragraph is trimmed by whoever reads it.
        if let Some(Inline::Text { text, style, .. }) = out.first_mut()
            && !style.code
        {
            *text = text.trim_start().to_string();
        }
        if let Some(Inline::Text { text, style, .. }) = out.last_mut()
            && !style.code
        {
            *text = text.trim_end().to_string();
        }
        out.retain(|i| !matches!(i, Inline::Text { text, .. } if text.is_empty()));
        while matches!(out.last(), Some(Inline::Break)) {
            out.pop();
        }
        while matches!(out.first(), Some(Inline::Break)) {
            out.remove(0);
        }
        // A line break takes the spaces on either side of it with it.
        for at in 0..out.len() {
            if !matches!(out[at], Inline::Break) {
                continue;
            }
            if let Some(Inline::Text { text, style, .. }) = out.get_mut(at.wrapping_sub(1))
                && !style.code
            {
                *text = text.trim_end().to_string();
            }
            if let Some(Inline::Text { text, style, .. }) = out.get_mut(at + 1)
                && !style.code
            {
                *text = text.trim_start().to_string();
            }
        }
        out.retain(|i| !matches!(i, Inline::Text { text, .. } if text.is_empty()));
        // Two pieces next to each other that came out the same are one.
        let mut merged: Vec<Inline> = Vec::new();
        for i in out {
            match (merged.last_mut(), &i) {
                (
                    Some(Inline::Text { text, style, link }),
                    Inline::Text {
                        text: more,
                        style: s2,
                        link: l2,
                    },
                ) if style == s2 && link == l2 => text.push_str(more),
                _ => merged.push(i),
            }
        }
        merged
    }

    fn para_of(rng: &mut Rng, breaks: bool, notes: &mut usize) -> Option<Para> {
        let inlines = inlines(rng, breaks, notes);
        (!inlines.is_empty()).then(|| Para {
            inlines,
            ..Para::default()
        })
    }

    fn blocks(rng: &mut Rng, depth: usize, notes: &mut usize) -> Vec<Block> {
        let mut out = Vec::new();
        for _ in 0..1 + rng.below(3) {
            let block = match rng.below(if depth > 1 { 3 } else { 8 }) {
                0 | 1 => para_of(rng, true, notes).map(Block::Para),
                2 => para_of(rng, false, notes).map(|para| Block::Heading {
                    level: 1 + rng.below(6) as u8,
                    para,
                }),
                3 => {
                    let ordered = rng.chance(2);
                    let marks = if ordered {
                        Marks::Decimal
                    } else {
                        Marks::Bullet
                    };
                    let items: Vec<Vec<Block>> = (0..1 + rng.below(3))
                        .map(|_| blocks(rng, depth + 1, notes))
                        .collect();
                    let checks = if rng.chance(4) {
                        items
                            .iter()
                            .map(|item| {
                                matches!(item.first(), Some(Block::Para(_))).then(|| rng.chance(2))
                            })
                            .collect()
                    } else {
                        Vec::new()
                    };
                    let checks: Vec<Option<bool>> = if checks.iter().any(Option::is_some) {
                        checks
                    } else {
                        Vec::new()
                    };
                    Some(Block::List(List {
                        marks,
                        start: if ordered { rng.below(13) as u32 } else { 1 },
                        items,
                        checks,
                    }))
                }
                4 => Some(Block::Quote(blocks(rng, depth + 1, notes))),
                5 => {
                    let lines: Vec<String> = (0..1 + rng.below(3)).map(|_| words(rng, 3)).collect();
                    let text = lines.join("\n");
                    let text = text.trim_end().to_string();
                    let text = if text.trim().is_empty() {
                        "code".to_string()
                    } else {
                        text
                    };
                    let text = text.trim_start_matches('\n').to_string();
                    Some(Block::Code {
                        language: rng.chance(3).then(|| "rust".to_string()),
                        text,
                    })
                }
                6 => {
                    let columns = 1 + rng.below(3);
                    let aligns: Vec<Align> = (0..columns)
                        .map(|_| [Align::Start, Align::Centre, Align::End][rng.below(3)])
                        .collect();
                    let rows: Vec<Vec<Cell>> = (0..1 + rng.below(3))
                        .map(|_| {
                            (0..columns)
                                .map(|c| {
                                    let mut para =
                                        para_of(rng, false, notes).unwrap_or_else(|| Para {
                                            inlines: vec![Inline::Text {
                                                text: "x".into(),
                                                style: Style::default(),
                                                link: None,
                                            }],
                                            ..Para::default()
                                        });
                                    para.align = aligns[c];
                                    Cell {
                                        blocks: vec![Block::Para(para)],
                                        ..Cell::default()
                                    }
                                })
                                .collect()
                        })
                        .collect();
                    Some(Block::Table(Table {
                        widths: Vec::new(),
                        header_rows: 1,
                        rows,
                    }))
                }
                _ => Some(Block::Rule),
            };
            out.extend(block);
        }
        out
    }

    fn document(rng: &mut Rng) -> Doc {
        let mut notes_made = 0;
        let blocks = blocks(rng, 0, &mut notes_made);
        let mut doc = Doc {
            blocks,
            ..Doc::default()
        };
        doc.notes = (0..notes_made)
            .map(|n| {
                vec![Block::Para(Para {
                    inlines: vec![Inline::Text {
                        text: format!("note {n} {}", words(rng, 2)).trim().to_string(),
                        style: Style::default(),
                        link: None,
                    }],
                    ..Para::default()
                })]
            })
            .collect();
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x02\0\0\0\x01\x08\x02\0\0\0".to_vec();
        doc.pictures = vec![crate::doc::model::Picture {
            id: "png".into(),
            bytes: png,
            alt: "A [pic] *alt*".into(),
            size: Some([1.5, 0.75]),
        }];
        doc
    }

    /// The notes are numbered in the order they are met, and every place
    /// a picture is has a picture of its own.
    fn renumber(doc: &mut Doc) {
        let mut order: Vec<usize> = Vec::new();
        let mut pictures = 0;
        let mut visit = |inline: &mut Inline| match inline {
            Inline::Note(n) => {
                let at = order.iter().position(|o| o == n).unwrap_or_else(|| {
                    order.push(*n);
                    order.len() - 1
                });
                *n = at;
            }
            Inline::Picture(p) => {
                *p = pictures;
                pictures += 1;
            }
            _ => {}
        };
        crate::doc::assemble::each_inline_mut(&mut doc.blocks, &mut visit);
        let old = std::mem::take(&mut doc.notes);
        doc.notes = order.iter().map(|o| old[*o].clone()).collect();
        let picture = doc.pictures[0].clone();
        doc.pictures = vec![picture; pictures];
    }

    /// Where the first block that is not as it was starts to differ.
    fn first_difference(back: &[Block], doc: &[Block]) -> String {
        for (n, (a, b)) in back.iter().zip(doc).enumerate() {
            if a != b {
                let (a, b) = (format!("{a:?}"), format!("{b:?}"));
                let at = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count();
                let around = |s: &str| {
                    s.chars()
                        .skip(at.saturating_sub(120))
                        .take(260)
                        .collect::<String>()
                };
                return format!(
                    "block {n}\n read: ...{}\n made: ...{}",
                    around(&a),
                    around(&b)
                );
            }
        }
        format!("{} blocks read and {} made", back.len(), doc.len())
    }

    #[test]
    fn what_is_written_is_what_is_read_for_generated_documents() {
        let mut rng = Rng(0x2545_f491_4f6c_dd1d);
        for case in 0..3000 {
            let mut doc = document(&mut rng);
            renumber(&mut doc);
            if !doc.blocks.iter().any(|b| {
                matches!(
                    b,
                    Block::Para(_) | Block::Heading { .. } | Block::List(_) | Block::Quote(_)
                )
            }) {
                continue;
            }
            let out = write(&doc, &mut Report::default());
            let back = read(&out, &mut Report::default());
            assert!(
                back.blocks == doc.blocks,
                "case {case}: {}\nwritten as:\n{out}",
                first_difference(&back.blocks, &doc.blocks)
            );
            assert!(
                back.notes == doc.notes,
                "case {case}: notes\n read: {:?}\n made: {:?}\nwritten as:\n{}",
                back.notes,
                doc.notes,
                out.rsplit("\n\n").take(3).collect::<Vec<_>>().join("\n\n")
            );
            assert_eq!(back.pictures, doc.pictures, "case {case}");
        }
    }
}

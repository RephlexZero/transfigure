//! HTML reading, straight into the document model. The page is parsed the
//! way a browser parses it, so broken markup comes out as a browser would
//! show it. The writer is in `html_write.rs`.

use std::sync::Arc;

use formats::Report;

use super::assemble::{Parts, is_empty, normalise, push_text};
use super::dom::{self, Handle};
use super::model::{Align, Block, Cell, Dir, Doc, Inline, List, Marks, Para, Shift, Style, Table};
use super::{pictures, safe};

/// Elements nested more deeply than anyone writes by hand are flattened to
/// their text: every level costs stack, and the browser's has 1 MB.
const MAX_DEPTH: usize = 96;
const MAX_ACROSS: u32 = 64;
const MAX_DOWN: u32 = 1000;

/// Elements whose content is not part of the page's text.
const SKIPPED: &[&str] = &[
    "script", "style", "noscript", "template", "head", "iframe", "object", "embed", "canvas",
    "audio", "video", "select", "datalist", "map", "title", "meta", "link", "base", "param",
    "source", "track", "frame", "frameset", "dialog", "input",
];

const CONTAINERS: &[&str] = &[
    "html", "body", "div", "section", "article", "main", "header", "footer", "nav", "aside",
    "form", "fieldset", "figure", "address", "details", "summary", "center", "hgroup", "menu",
    "dir", "tbody", "thead", "tfoot", "colgroup", "optgroup", "legend", "dl", "ruby",
];

pub fn read(html: &str, report: &mut Report) -> Doc {
    let mut parts = Parts::default();
    parts.scripts |= safe::runs_something(html);
    let tree = dom::parse(html);
    if let Some(root) = find(&tree, "html") {
        parts.language = root
            .attr("lang")
            .or_else(|| root.attr("xml:lang"))
            .filter(|l| !l.trim().is_empty());
    }
    parts.title = find(&tree, "title").map(|t| collapse(&descendant_text(&t)));
    let mut reader = Reader {
        parts: &mut parts,
        loader: None,
    };
    let ctx = Ctx::default();
    let mut blocks = reader.container(&tree, &ctx, 0);
    // The page's own direction, when it says one on its outermost elements.
    let page_dir = find(&tree, "html")
        .and_then(|h| h.attr("dir"))
        .or_else(|| find(&tree, "body").and_then(|b| b.attr("dir")))
        .and_then(|d| direction(&d));
    if let Some(dir) = page_dir {
        set_default_direction(&mut blocks, dir);
    }
    parts.report(report);
    parts.finish(blocks)
}

/// Blocks from a piece of HTML in the middle of another document, such as
/// raw HTML in Markdown.
pub fn read_fragment(html: &str, parts: &mut Parts) -> Vec<Block> {
    read_with(html, parts, None)
}

/// Where a picture that is not in the page itself might be found, such as
/// in the book a chapter belongs to.
pub type Loader<'l> = &'l dyn Fn(&str) -> Option<Vec<u8>>;

/// Blocks from a piece of HTML, with pictures looked up by `loader`.
pub fn read_with(html: &str, parts: &mut Parts, loader: Option<Loader>) -> Vec<Block> {
    parts.scripts |= safe::runs_something(html);
    let tree = dom::parse(html);
    let mut reader = Reader { parts, loader };
    reader.container(&tree, &Ctx::default(), 0)
}

fn set_default_direction(blocks: &mut [Block], dir: Dir) {
    for block in blocks {
        match block {
            Block::Heading { para, .. } | Block::Para(para) if para.dir == Dir::Auto => {
                para.dir = dir
            }
            _ => {}
        }
    }
}

fn find(node: &Handle, tag: &str) -> Option<Handle> {
    let mut stack = vec![node.clone()];
    while let Some(n) = stack.pop() {
        if n.tag() == Some(tag) {
            return Some(n);
        }
        let children = n.children.borrow();
        stack.extend(children.iter().rev().cloned());
    }
    None
}

/// The text of everything under a node, without recursion.
fn descendant_text(node: &Handle) -> String {
    let mut out = String::new();
    let mut stack = vec![node.clone()];
    while let Some(n) = stack.pop() {
        if let Some(t) = n.text() {
            out.push_str(&t);
        }
        let children = n.children.borrow();
        stack.extend(children.iter().rev().cloned());
    }
    out
}

fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

// ── Reading state ───────────────────────────────────────

#[derive(Clone, Default)]
struct Ctx {
    style: Style,
    link: Option<String>,
    align: Align,
    dir: Dir,
    /// Whitespace means what it says.
    pre: bool,
}

struct Reader<'p> {
    parts: &'p mut Parts,
    loader: Option<Loader<'p>>,
}

fn direction(value: &str) -> Option<Dir> {
    match value.trim().to_ascii_lowercase().as_str() {
        "rtl" => Some(Dir::Rtl),
        "ltr" => Some(Dir::Ltr),
        _ => None,
    }
}

fn alignment(value: &str) -> Option<Align> {
    match value.trim().to_ascii_lowercase().as_str() {
        "left" | "start" => Some(Align::Start),
        "center" | "middle" | "-webkit-center" => Some(Align::Centre),
        "right" | "end" => Some(Align::End),
        "justify" => Some(Align::Justify),
        _ => None,
    }
}

fn is_hidden(node: &Handle) -> bool {
    if node.attr("hidden").is_some() {
        return true;
    }
    node.attr("style").is_some_and(|css| {
        declarations(&css).any(|(name, value)| {
            (name == "display" && value == "none") || (name == "visibility" && value == "hidden")
        })
    })
}

/// `name: value` pairs of an inline style: the name in lower case, the value
/// as it was written.
fn declarations(css: &str) -> impl Iterator<Item = (String, String)> + '_ {
    css.split(';').filter_map(|part| {
        let (name, value) = part.split_once(':')?;
        let value = value.replace("!important", "");
        Some((name.trim().to_ascii_lowercase(), value.trim().to_string()))
    })
}

fn css_colour(value: &str) -> Option<[u8; 3]> {
    let value = value.trim();
    if let Some(hex) = value.strip_prefix('#') {
        return match hex.len() {
            3 => {
                let n = u32::from_str_radix(hex, 16).ok()?;
                let c = |shift: u32| (((n >> shift) & 0xf) as u8) * 17;
                Some([c(8), c(4), c(0)])
            }
            6 => {
                let n = u32::from_str_radix(hex, 16).ok()?;
                Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
            }
            _ => None,
        };
    }
    if let Some(args) = value
        .strip_prefix("rgb(")
        .or_else(|| value.strip_prefix("rgba("))
    {
        let nums: Vec<u8> = args
            .trim_end_matches(')')
            .split([',', ' ', '/'])
            .filter(|n| !n.is_empty())
            .take(3)
            .filter_map(|n| n.trim().parse::<f32>().ok())
            .map(|n| n.round().clamp(0.0, 255.0) as u8)
            .collect();
        return (nums.len() == 3).then(|| [nums[0], nums[1], nums[2]]);
    }
    Some(match value {
        "red" => [255, 0, 0],
        "green" => [0, 128, 0],
        "blue" => [0, 0, 255],
        "yellow" => [255, 255, 0],
        "orange" => [255, 165, 0],
        "purple" => [128, 0, 128],
        "gray" | "grey" => [128, 128, 128],
        "white" => [255, 255, 255],
        "navy" => [0, 0, 128],
        "maroon" => [128, 0, 0],
        "teal" => [0, 128, 128],
        _ => return None,
    })
}

fn css_points(value: &str) -> Option<f32> {
    let value = value.trim();
    let (number, unit) = value.split_at(value.find(|c: char| c.is_alphabetic() || c == '%')?);
    let n: f32 = number.trim().parse().ok()?;
    let points = match unit {
        "pt" => n,
        "px" => n * 0.75,
        "pc" => n * 12.0,
        "in" => n * 72.0,
        "cm" => n * 72.0 / 2.54,
        "mm" => n * 72.0 / 25.4,
        _ => return None,
    };
    (points > 0.0 && points < 1000.0).then_some(points)
}

const MONO_FAMILIES: &[&str] = &[
    "monospace",
    "courier",
    "consolas",
    "menlo",
    "monaco",
    "lucida console",
    "source code",
];

/// What an element's own `style` (and the old attributes before it) change
/// about the text and paragraphs inside it.
fn apply_css(node: &Handle, ctx: &mut Ctx) {
    if let Some(dir) = node.attr("dir").and_then(|d| direction(&d)) {
        ctx.dir = dir;
    }
    if let Some(align) = node.attr("align").and_then(|a| alignment(&a)) {
        ctx.align = align;
    }
    if node.tag() == Some("font") {
        if let Some(colour) = node
            .attr("color")
            .and_then(|c| css_colour(&c.to_ascii_lowercase()))
        {
            set_colour(&mut ctx.style, colour);
        }
        if let Some(face) = node.attr("face") {
            set_font(&mut ctx.style, &face);
        }
    }
    let Some(css) = node.attr("style") else {
        return;
    };
    for (name, value) in declarations(&css) {
        let written = value;
        let value = written.to_ascii_lowercase();
        match name.as_str() {
            "font-weight" => {
                ctx.style.bold = value == "bold"
                    || value == "bolder"
                    || value.parse::<u16>().is_ok_and(|n| n >= 600)
            }
            "font-style" => ctx.style.italic = matches!(value.as_str(), "italic" | "oblique"),
            "text-decoration" | "text-decoration-line" => {
                if value.contains("underline") {
                    ctx.style.underline = true;
                }
                if value.contains("line-through") {
                    ctx.style.strike = true;
                }
            }
            "color" => {
                if let Some(c) = css_colour(&value) {
                    set_colour(&mut ctx.style, c);
                }
            }
            "background-color" | "background" => {
                if css_colour(value.split_whitespace().next().unwrap_or("")) == Some([255, 255, 0])
                {
                    ctx.style.mark = true;
                }
            }
            "font-size" => {
                if let Some(points) = css_points(&value) {
                    ctx.style.size = Some(points);
                }
            }
            "font-family" => {
                if let Some(first) = written.split(',').next() {
                    set_font(&mut ctx.style, first);
                }
            }
            "vertical-align" => match value.as_str() {
                "super" => ctx.style.shift = Shift::Super,
                "sub" => ctx.style.shift = Shift::Sub,
                _ => {}
            },
            "text-align" => {
                if let Some(a) = alignment(&value) {
                    ctx.align = a;
                }
            }
            "direction" => {
                if let Some(d) = direction(&value) {
                    ctx.dir = d;
                }
            }
            _ => {}
        }
    }
}

fn set_colour(style: &mut Style, colour: [u8; 3]) {
    // Black is what text is when nobody says otherwise.
    style.colour = (colour != [0, 0, 0]).then_some(colour);
}

fn set_font(style: &mut Style, family: &str) {
    let name = family.trim().trim_matches(['"', '\'']).trim();
    let lower = name.to_ascii_lowercase();
    if MONO_FAMILIES.iter().any(|m| lower.contains(m)) {
        style.code = true;
    } else if !name.is_empty()
        && !matches!(
            lower.as_str(),
            "serif" | "sans-serif" | "inherit" | "initial" | "cursive" | "fantasy" | "system-ui"
        )
    {
        style.font = Some(Arc::from(name));
    }
}

// ── Blocks ──────────────────────────────────────────────

impl Reader<'_> {
    /// The blocks that make up the children of a node.
    fn container(&mut self, node: &Handle, ctx: &Ctx, depth: usize) -> Vec<Block> {
        let mut out = Vec::new();
        let mut run = Vec::new();
        self.children(node, ctx, depth, &mut out, &mut run);
        self.flush(&mut run, ctx, &mut out);
        out
    }

    fn children(
        &mut self,
        node: &Handle,
        ctx: &Ctx,
        depth: usize,
        out: &mut Vec<Block>,
        run: &mut Vec<Inline>,
    ) {
        let kids: Vec<Handle> = node.children.borrow().clone();
        for kid in &kids {
            self.node(kid, ctx, depth, out, run);
        }
    }

    /// A paragraph from the inlines gathered so far, unless they say nothing.
    fn flush(&mut self, run: &mut Vec<Inline>, ctx: &Ctx, out: &mut Vec<Block>) {
        let inlines = normalise(std::mem::take(run));
        if !is_empty(&inlines) {
            out.push(Block::Para(Para {
                inlines,
                align: ctx.align,
                dir: ctx.dir,
                ..Para::default()
            }));
        }
    }

    fn heading(&mut self, node: &Handle, level: u8, ctx: &Ctx, depth: usize, out: &mut Vec<Block>) {
        let mut inner = ctx.clone();
        apply_css(node, &mut inner);
        let mut run = Vec::new();
        self.children(node, &inner, depth + 1, &mut Vec::new(), &mut run);
        let inlines = normalise(run);
        if !is_empty(&inlines) {
            out.push(Block::Heading {
                level,
                para: Para {
                    inlines,
                    align: inner.align,
                    dir: inner.dir,
                    ..Para::default()
                },
            });
        }
    }

    fn node(
        &mut self,
        node: &Handle,
        ctx: &Ctx,
        depth: usize,
        out: &mut Vec<Block>,
        run: &mut Vec<Inline>,
    ) {
        if let Some(text) = node.text() {
            if ctx.pre {
                push_text(run, &text, &ctx.style, ctx.link.as_deref());
            } else {
                // Newlines and tabs in markup are only spaces.
                let spaced = text.replace(['\n', '\r', '\t'], " ");
                push_text(run, &spaced, &ctx.style, ctx.link.as_deref());
            }
            return;
        }
        let Some(tag) = node.tag() else { return };
        if depth >= MAX_DEPTH {
            self.flatten(node, ctx, run);
            return;
        }
        if SKIPPED.contains(&tag) {
            return;
        }
        if is_hidden(node) {
            self.parts.hidden_text = true;
            return;
        }
        let mut inner = ctx.clone();
        match tag {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.flush(run, ctx, out);
                let level = tag.as_bytes()[1] - b'0';
                self.heading(node, level, ctx, depth, out);
            }
            "p" | "dt" | "dd" | "li" | "figcaption" | "caption" | "summary" | "legend" => {
                self.flush(run, ctx, out);
                apply_css(node, &mut inner);
                if tag == "dt" {
                    inner.style.bold = true;
                }
                let mut inside = Vec::new();
                let mut paragraph = Vec::new();
                self.children(node, &inner, depth + 1, &mut inside, &mut paragraph);
                self.flush(&mut paragraph, &inner, &mut inside);
                out.append(&mut inside);
            }
            "br" => {
                if ctx.pre {
                    push_text(run, "\n", &ctx.style, ctx.link.as_deref());
                } else {
                    run.push(Inline::Break);
                }
            }
            "hr" => {
                self.flush(run, ctx, out);
                out.push(Block::Rule);
            }
            "blockquote" => {
                self.flush(run, ctx, out);
                apply_css(node, &mut inner);
                let blocks = self.container(node, &inner, depth + 1);
                if !blocks.is_empty() {
                    out.push(Block::Quote(blocks));
                }
            }
            "pre" => {
                self.flush(run, ctx, out);
                out.push(self.code(node));
            }
            "ul" | "ol" => {
                self.flush(run, ctx, out);
                apply_css(node, &mut inner);
                if let Some(list) = self.list(node, &inner, depth) {
                    out.push(Block::List(list));
                }
            }
            "table" => {
                self.flush(run, ctx, out);
                self.table(node, ctx, depth, out);
            }
            "img" => self.image(node, ctx, run),
            "svg" => {
                // A cover page is often a picture inside a drawing.
                let held = find(node, "image")
                    .and_then(|i| i.attr("href"))
                    .and_then(|src| self.loader.and_then(|load| load(&src)).map(|b| (src, b)));
                match held {
                    Some((src, bytes)) => {
                        let name = src.rsplit('/').next().unwrap_or(&src).to_string();
                        if let Some(i) = self.parts.add_picture(bytes, "", &name, None) {
                            run.push(Inline::Picture(i));
                        }
                    }
                    None => *self.parts.objects.entry("inline drawing").or_default() += 1,
                }
            }
            "math" => {
                self.parts.equations += 1;
                run.push(Inline::Maths(collapse(&descendant_text(node))));
            }
            "a" => {
                apply_css(node, &mut inner);
                if let Some(href) = node.attr("href") {
                    inner.link = Some(href.trim().to_string()).filter(|h| !h.is_empty());
                }
                self.children(node, &inner, depth + 1, out, run);
            }
            _ if CONTAINERS.contains(&tag) => {
                self.flush(run, ctx, out);
                apply_css(node, &mut inner);
                if tag == "center" {
                    inner.align = Align::Centre;
                }
                let mut paragraph = Vec::new();
                self.children(node, &inner, depth + 1, out, &mut paragraph);
                self.flush(&mut paragraph, &inner, out);
            }
            _ => {
                self.inline_style(tag, &mut inner);
                apply_css(node, &mut inner);
                self.children(node, &inner, depth + 1, out, run);
            }
        }
    }

    fn inline_style(&mut self, tag: &str, ctx: &mut Ctx) {
        match tag {
            "b" | "strong" => ctx.style.bold = true,
            "i" | "em" | "cite" | "var" | "dfn" => ctx.style.italic = true,
            "u" | "ins" => ctx.style.underline = true,
            "s" | "strike" | "del" => ctx.style.strike = true,
            "code" | "kbd" | "samp" | "tt" => ctx.style.code = true,
            "mark" => ctx.style.mark = true,
            "sup" => ctx.style.shift = Shift::Super,
            "sub" => ctx.style.shift = Shift::Sub,
            _ => {}
        }
    }

    /// Past the depth anyone nests by hand: only the words are kept.
    fn flatten(&mut self, node: &Handle, ctx: &Ctx, run: &mut Vec<Inline>) {
        let mut stack = vec![node.clone()];
        while let Some(n) = stack.pop() {
            if let Some(t) = n.text() {
                push_text(
                    run,
                    &t.replace(['\n', '\r', '\t'], " "),
                    &ctx.style,
                    ctx.link.as_deref(),
                );
                continue;
            }
            match n.tag() {
                Some(tag) if SKIPPED.contains(&tag) => {}
                Some("br") => run.push(Inline::Break),
                Some(tag) => {
                    let block = matches!(
                        tag,
                        "p" | "div"
                            | "li"
                            | "tr"
                            | "h1"
                            | "h2"
                            | "h3"
                            | "h4"
                            | "h5"
                            | "h6"
                            | "blockquote"
                            | "pre"
                            | "ul"
                            | "ol"
                            | "table"
                    );
                    let children = n.children.borrow();
                    stack.extend(children.iter().rev().cloned());
                    if block {
                        push_text(run, " ", &ctx.style, ctx.link.as_deref());
                    }
                }
                None => {
                    let children = n.children.borrow();
                    stack.extend(children.iter().rev().cloned());
                }
            }
        }
    }

    fn code(&mut self, node: &Handle) -> Block {
        let mut text = String::new();
        let mut language = None;
        let mut stack: Vec<Handle> = node.children.borrow().iter().rev().cloned().collect();
        while let Some(n) = stack.pop() {
            if let Some(t) = n.text() {
                text.push_str(&t);
                continue;
            }
            match n.tag() {
                Some("br") => text.push('\n'),
                Some(tag) if SKIPPED.contains(&tag) => {}
                Some(tag) => {
                    if tag == "code" && language.is_none() {
                        language = n.attr("class").and_then(|c| {
                            c.split_whitespace()
                                .find_map(|w| w.strip_prefix("language-"))
                                .map(str::to_string)
                        });
                    }
                    stack.extend(n.children.borrow().iter().rev().cloned());
                }
                None => {}
            }
        }
        let text = text.strip_prefix('\n').unwrap_or(&text);
        Block::Code {
            language,
            text: text.trim_end_matches('\n').to_string(),
        }
    }

    fn list(&mut self, node: &Handle, ctx: &Ctx, depth: usize) -> Option<List> {
        let ordered = node.tag() == Some("ol");
        let mut marks = if ordered {
            Marks::Decimal
        } else {
            Marks::Bullet
        };
        if ordered && let Some(kind) = node.attr("type") {
            marks = match kind.as_str() {
                "a" => Marks::LowerLetter,
                "A" => Marks::UpperLetter,
                "i" => Marks::LowerRoman,
                "I" => Marks::UpperRoman,
                _ => Marks::Decimal,
            };
        }
        if let Some(css) = node.attr("style") {
            for (name, value) in declarations(&css) {
                if name == "list-style-type" {
                    marks = match value.to_ascii_lowercase().as_str() {
                        "lower-alpha" | "lower-latin" => Marks::LowerLetter,
                        "upper-alpha" | "upper-latin" => Marks::UpperLetter,
                        "lower-roman" => Marks::LowerRoman,
                        "upper-roman" => Marks::UpperRoman,
                        "decimal" | "decimal-leading-zero" => Marks::Decimal,
                        "disc" | "circle" | "square" | "none" => Marks::Bullet,
                        _ => marks,
                    };
                }
            }
        }
        let start = if marks == Marks::Bullet {
            1
        } else {
            node.attr("start")
                .and_then(|s| s.trim().parse::<i64>().ok())
                .map_or(1, |s| s.clamp(0, 1 << 30) as u32)
        };
        let mut items = Vec::new();
        let mut checks = Vec::new();
        let mut any_check = false;
        let kids: Vec<Handle> = node.children.borrow().clone();
        for kid in &kids {
            match kid.tag() {
                Some("li") => {
                    if is_hidden(kid) {
                        self.parts.hidden_text = true;
                        continue;
                    }
                    let mut inner = ctx.clone();
                    apply_css(kid, &mut inner);
                    let check = task_box(kid);
                    any_check |= check.is_some();
                    checks.push(check);
                    items.push(self.container(kid, &inner, depth + 1));
                }
                // A list inside a list without an item of its own belongs to
                // the item before it.
                Some("ul" | "ol") => {
                    if let Some(nested) = self.list(kid, ctx, depth + 1) {
                        match items.last_mut() {
                            Some(last) => last.push(Block::List(nested)),
                            None => {
                                items.push(vec![Block::List(nested)]);
                                checks.push(None);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        Some(List {
            marks,
            start,
            items,
            checks: if any_check { checks } else { Vec::new() },
        })
        .filter(|l| !l.items.is_empty())
    }

    fn image(&mut self, node: &Handle, ctx: &Ctx, run: &mut Vec<Inline>) {
        let src = node.attr("src").unwrap_or_default();
        let src = src.trim();
        let alt = node.attr("alt").unwrap_or_default();
        let length = |name: &str| -> Option<f32> {
            let v = node.attr(name)?;
            let n: f32 = v.trim().trim_end_matches("px").parse().ok()?;
            (n > 0.0 && n < 100_000.0).then_some(n * 0.75)
        };
        let size = length("width").zip(length("height")).map(|(w, h)| [w, h]);
        if src.is_empty() {
            push_text(run, &alt, &ctx.style, ctx.link.as_deref());
            return;
        }
        if src.len() > 5 && src[..5].eq_ignore_ascii_case("data:") {
            match pictures::from_data_url(src) {
                Some(bytes) => {
                    if let Some(i) = self.parts.add_picture(bytes, &alt, "picture", size) {
                        run.push(Inline::Picture(i));
                    }
                }
                None => self.parts.dropped.push(if alt.is_empty() {
                    "picture".to_string()
                } else {
                    alt
                }),
            }
            return;
        }
        if let Some(bytes) = self.loader.and_then(|load| load(src)) {
            let name = src.rsplit('/').next().unwrap_or(src).to_string();
            if let Some(i) = self.parts.add_picture(bytes, &alt, &name, size) {
                run.push(Inline::Picture(i));
            }
            return;
        }
        // Never fetched: the address stays, as a link, under its description.
        self.parts.outside.push(src.to_string());
        let label = if alt.trim().is_empty() {
            src
        } else {
            alt.trim()
        };
        let link = ctx.link.as_deref().unwrap_or(src);
        push_text(run, label, &ctx.style, Some(link));
    }
}

/// The box of a task list item, when the item has one before its text.
fn task_box(item: &Handle) -> Option<bool> {
    let mut at = item.clone();
    for _ in 0..3 {
        let kids: Vec<Handle> = at.children.borrow().clone();
        let first = kids
            .iter()
            .find(|k| k.tag().is_some() || k.text().is_some_and(|t| !t.trim().is_empty()))?;
        if first.tag() == Some("input") && first.attr("type").as_deref() == Some("checkbox") {
            return Some(first.attr("checked").is_some());
        }
        if first.tag() == Some("p") {
            at = first.clone();
        } else {
            return None;
        }
    }
    None
}

// ── Tables ──────────────────────────────────────────────

impl Reader<'_> {
    fn table(&mut self, node: &Handle, ctx: &Ctx, depth: usize, out: &mut Vec<Block>) {
        let mut rows: Vec<Vec<(Cell, bool)>> = Vec::new();
        let mut in_head: Vec<bool> = Vec::new();
        let mut caption = Vec::new();
        let mut column_widths: Vec<Option<f32>> = Vec::new();
        self.table_part(
            node,
            ctx,
            depth,
            false,
            &mut rows,
            &mut in_head,
            &mut caption,
            &mut column_widths,
        );
        out.extend(caption);
        let count = rows.len();
        let mut header_rows = 0;
        while header_rows < count
            && (in_head[header_rows]
                || (!rows[header_rows].is_empty() && rows[header_rows].iter().all(|(_, th)| *th)))
        {
            header_rows += 1;
        }
        let mut cells: Vec<Vec<Cell>> = rows
            .into_iter()
            .map(|r| r.into_iter().map(|(c, _)| c).collect())
            .collect();
        cells.retain(|r| !r.is_empty());
        header_rows = header_rows.min(cells.len());
        let total = cells.len();
        for (r, row) in cells.iter_mut().enumerate() {
            for cell in row {
                cell.down = cell.down.min((total - r) as u32).max(1);
            }
        }
        if cells.is_empty() {
            return;
        }
        let columns = cells
            .iter()
            .map(|r| r.iter().map(|c| c.across as usize).sum::<usize>())
            .max()
            .unwrap_or(0);
        let widths = if column_widths.len() >= columns
            && columns > 0
            && column_widths[..columns].iter().all(Option::is_some)
        {
            column_widths[..columns].iter().flatten().copied().collect()
        } else {
            Vec::new()
        };
        out.push(Block::Table(Table {
            widths,
            header_rows,
            rows: cells,
        }));
    }

    #[allow(clippy::too_many_arguments)]
    fn table_part(
        &mut self,
        node: &Handle,
        ctx: &Ctx,
        depth: usize,
        head: bool,
        rows: &mut Vec<Vec<(Cell, bool)>>,
        in_head: &mut Vec<bool>,
        caption: &mut Vec<Block>,
        widths: &mut Vec<Option<f32>>,
    ) {
        let kids: Vec<Handle> = node.children.borrow().clone();
        for kid in &kids {
            match kid.tag() {
                Some("thead") => {
                    self.table_part(kid, ctx, depth, true, rows, in_head, caption, widths)
                }
                Some("tbody" | "tfoot") => {
                    self.table_part(kid, ctx, depth, false, rows, in_head, caption, widths)
                }
                Some("caption") => {
                    let mut inner = Vec::new();
                    let mut run = Vec::new();
                    self.node(kid, ctx, depth + 1, &mut inner, &mut run);
                    caption.append(&mut inner);
                }
                Some("colgroup") => {
                    self.table_part(kid, ctx, depth, head, rows, in_head, caption, widths)
                }
                Some("col") => {
                    let n = kid
                        .attr("span")
                        .and_then(|s| s.parse::<usize>().ok())
                        .unwrap_or(1)
                        .clamp(1, 64);
                    let width = kid.attr("width").and_then(|w| {
                        let v: f32 = w.trim().trim_end_matches("px").parse().ok()?;
                        (!w.contains('%') && v > 0.0).then_some(v * 0.75)
                    });
                    widths.extend(std::iter::repeat_n(width, n));
                }
                Some("tr") => {
                    let mut row = Vec::new();
                    let mut inner = ctx.clone();
                    apply_css(kid, &mut inner);
                    let cells: Vec<Handle> = kid.children.borrow().clone();
                    for cell in &cells {
                        let Some(tag @ ("td" | "th")) = cell.tag() else {
                            continue;
                        };
                        let span = |name: &str, most: u32| {
                            cell.attr(name)
                                .and_then(|v| v.trim().parse::<u32>().ok())
                                .map_or(1, |n| n.clamp(1, most))
                        };
                        let mut cell_ctx = inner.clone();
                        apply_css(cell, &mut cell_ctx);
                        let blocks = self.container(cell, &cell_ctx, depth + 1);
                        row.push((
                            Cell {
                                blocks,
                                across: span("colspan", MAX_ACROSS),
                                down: span("rowspan", MAX_DOWN),
                                fill: cell
                                    .attr("bgcolor")
                                    .and_then(|c| css_colour(&c.to_ascii_lowercase())),
                            },
                            tag == "th",
                        ));
                        if rows.is_empty() && widths.len() < row.len() {
                            let w = cell.attr("width").and_then(|w| {
                                let v: f32 = w.trim().trim_end_matches("px").parse().ok()?;
                                (!w.contains('%') && v > 0.0).then_some(v * 0.75)
                            });
                            let across = row.last().map_or(1, |(c, _)| c.across);
                            widths.extend(std::iter::repeat_n(w, across as usize));
                        }
                    }
                    rows.push(row);
                    in_head.push(head);
                }
                _ => {
                    // Anything else directly in a table (stray text, a form)
                    // is moved before it by browsers; its words are kept.
                    if kid.tag().is_some_and(|t| !SKIPPED.contains(&t)) {
                        let mut run = Vec::new();
                        self.node(kid, ctx, depth + 1, caption, &mut run);
                        self.flush(&mut run, ctx, caption);
                    }
                }
            }
        }
    }
}

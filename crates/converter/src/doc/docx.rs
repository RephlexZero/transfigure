//! DOCX (Office Open XML) reading and writing.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use super::{
    Block, Doc, Inlines, NoteList, Omitted, Span, Style, hyperlink_target, normalize_inlines,
    push_text,
};
use crate::xml::{self, Element};

// ── Reader ──────────────────────────────────────────────

#[derive(Default)]
struct StyleInfo {
    name: String,
    based_on: Option<String>,
    bold: Option<bool>,
    italic: Option<bool>,
    outline: Option<u8>,
    /// The list (numId) and level the style puts its paragraphs in.
    numbering: Option<(String, u8)>,
}

/// ilvl → (ordered, start)
type Levels = HashMap<u8, (bool, u32)>;

struct Ctx {
    rels: HashMap<String, String>,
    styles: HashMap<String, StyleInfo>,
    /// numId → its levels
    numbering: HashMap<String, Levels>,
    footnotes: HashMap<String, Element>,
    endnotes: HashMap<String, Element>,
    notes: RefCell<NoteList>,
    reading_a_note: Cell<bool>,
    omitted: RefCell<Omitted>,
    equations_kept_as_text: Cell<usize>,
    /// The number each list level has reached, by numId, so that a list
    /// broken by other paragraphs carries on counting.
    counters: RefCell<HashMap<(String, u8), u32>>,
}

/// What one paragraph collects besides its own text as its runs are read.
#[derive(Default)]
struct ParaState {
    /// Text boxes anchored in the paragraph, one entry per paragraph in them.
    boxes: Vec<Inlines>,
    fields: Vec<Field>,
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
        ordered: bool,
        start: u32,
        inlines: Inlines,
    },
}

pub fn read(input: &[u8], notes: &mut Vec<String>) -> Result<Doc, String> {
    let document = xml::zip_entry(input, "word/document.xml")?
        .ok_or_else(|| "word/document.xml not found — is this a Word document?".to_string())?;
    let ctx = Ctx {
        rels: read_rels(input)?,
        styles: read_styles(input)?,
        numbering: read_numbering(input)?,
        footnotes: read_notes(input, "footnotes", "w:footnote")?,
        endnotes: read_notes(input, "endnotes", "w:endnote")?,
        notes: RefCell::default(),
        reading_a_note: Cell::new(false),
        omitted: RefCell::default(),
        equations_kept_as_text: Cell::new(0),
        counters: RefCell::default(),
    };
    let root = xml::parse(&document)?;
    let body = root
        .find("w:body")
        .ok_or_else(|| "DOCX has no document body".to_string())?;
    let mut items = Vec::new();
    body_items(body, &ctx, &mut items);
    let mut blocks = group_lists(items);
    ctx.notes.take().append_to(&mut blocks);
    let equations = ctx.equations_kept_as_text.get();
    if equations > 0 {
        let (count, noun) = if equations == 1 {
            ("1 equation".to_string(), "was")
        } else {
            (format!("{equations} equations"), "were")
        };
        notes.push(format!(
            "{count} in this document {noun} turned into plain text."
        ));
    }
    ctx.omitted.take().report(notes);
    Ok(Doc { blocks })
}

/// The bodies of footnotes or endnotes by id, leaving out the separators.
fn read_notes(input: &[u8], part: &str, element: &str) -> Result<HashMap<String, Element>, String> {
    let mut map = HashMap::new();
    if let Some(x) = xml::zip_entry(input, &format!("word/{part}.xml"))? {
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

fn read_rels(input: &[u8]) -> Result<HashMap<String, String>, String> {
    let mut map = HashMap::new();
    if let Some(x) = xml::zip_entry(input, "word/_rels/document.xml.rels")? {
        let root = xml::parse(&x)?;
        for r in root.elements() {
            if let (Some(id), Some(target)) = (r.attr("Id"), r.attr("Target")) {
                map.insert(id.to_string(), target.to_string());
            }
        }
    }
    Ok(map)
}

fn on(el: Option<&Element>) -> bool {
    el.is_some_and(|e| !matches!(e.attr("w:val"), Some("0" | "false" | "none" | "off")))
}

fn read_styles(input: &[u8]) -> Result<HashMap<String, StyleInfo>, String> {
    let mut map = HashMap::new();
    if let Some(x) = xml::zip_entry(input, "word/styles.xml")? {
        let root = xml::parse(&x)?;
        for s in root.elements().filter(|e| e.name == "w:style") {
            let Some(id) = s.attr("w:styleId") else {
                continue;
            };
            let name = s
                .child("w:name")
                .and_then(|n| n.attr("w:val"))
                .unwrap_or(id)
                .to_lowercase();
            let rpr = s.child("w:rPr");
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
            let switch = |tag: &str, named: bool| {
                rpr.and_then(|r| r.child(tag))
                    .map(|e| on(Some(e)))
                    .or(named.then_some(true))
            };
            map.insert(
                id.to_string(),
                StyleInfo {
                    bold: switch("w:b", name == "strong"),
                    italic: switch("w:i", name == "emphasis"),
                    outline,
                    numbering,
                    based_on: s
                        .child("w:basedOn")
                        .and_then(|b| b.attr("w:val"))
                        .map(str::to_string),
                    name,
                },
            );
        }
    }
    Ok(map)
}

fn read_numbering(input: &[u8]) -> Result<HashMap<String, Levels>, String> {
    let mut out = HashMap::new();
    let Some(x) = xml::zip_entry(input, "word/numbering.xml")? else {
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
            levels.insert(ilvl, (!matches!(fmt, "bullet" | "none"), start));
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
                    levels.entry(ilvl).or_insert((true, start)).1 = start;
                }
            }
            out.insert(id.to_string(), levels);
        }
    }
    Ok(out)
}

fn body_items(parent: &Element, ctx: &Ctx, out: &mut Vec<Item>) {
    for el in parent.elements() {
        match el.name.as_str() {
            "w:p" => paragraph(el, ctx, out),
            "w:tbl" => out.push(Item::Block(table(el, ctx))),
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
    out.extend(boxes.into_iter().map(|b| Item::Block(Block::Para(b))));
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

fn paragraph_item(p: &Element, ctx: &Ctx, out: &mut Vec<Item>, boxes: &mut Vec<Inlines>) {
    let ppr = p.child("w:pPr");
    let style_id = ppr
        .and_then(|x| x.child("w:pStyle"))
        .and_then(|s| s.attr("w:val"))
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
    // Headings are bold by being headings; their style's emphasis is not
    // the text's.
    let from_style = if heading.is_some() {
        Style::default()
    } else {
        Style {
            bold: inherited(&chain, |s| s.bold).unwrap_or(false),
            italic: inherited(&chain, |s| s.italic).unwrap_or(false),
            ..Style::default()
        }
    };
    let mut inl = Vec::new();
    let mut state = ParaState::default();
    runs(p, ctx, from_style, None, &mut inl, &mut state);
    boxes.extend(state.boxes);

    let code_style = has_style_named(&chain, |name| {
        name.contains("preformatted") || name.contains("code") || name == "source text"
    });
    if code_style {
        let text: String = inl.iter().map(|s| s.text.as_str()).collect();
        // Consecutive code paragraphs merge into one block.
        if let Some(Item::Block(Block::Code(prev))) = out.last_mut() {
            prev.push('\n');
            prev.push_str(&text);
        } else {
            out.push(Item::Block(Block::Code(text)));
        }
        return;
    }

    let inl = normalize_inlines(inl);

    if let Some(level) = heading {
        if !inl.is_empty() {
            out.push(Item::Block(Block::Heading(level.min(6), inl)));
        }
        return;
    }

    let direct = ppr.and_then(|x| x.child("w:numPr"));
    let from_numbering = inherited(&chain, |s| s.numbering.clone());
    let num_id = direct
        .and_then(|n| n.child("w:numId"))
        .and_then(|n| n.attr("w:val"))
        .map(str::to_string)
        .or_else(|| from_numbering.as_ref().map(|(id, _)| id.clone()));
    let level: u8 = direct
        .and_then(|n| n.child("w:ilvl"))
        .and_then(|n| n.attr("w:val"))
        .and_then(|v| v.parse().ok())
        .or(from_numbering.map(|(_, level)| level))
        .unwrap_or(0);
    // numId 0 means "numbering removed".
    if let Some(num_id) = num_id.filter(|id| id != "0") {
        let (ordered, start) = ctx
            .numbering
            .get(&num_id)
            .and_then(|l| l.get(&level))
            .copied()
            .unwrap_or((false, 1));
        let number = if ordered {
            count_item(ctx, &num_id, level, start)
        } else {
            start
        };
        out.push(Item::ListPara {
            list: num_id,
            level,
            ordered,
            start: number,
            inlines: inl,
        });
        return;
    }

    let quoted = has_style_named(&chain, |name| {
        matches!(name, "quote" | "intense quote" | "quotations")
    });
    if quoted {
        if !inl.is_empty() {
            out.push(Item::Block(Block::Quote(vec![Block::Para(inl)])));
        }
        return;
    }

    if !inl.is_empty() {
        out.push(Item::Block(Block::Para(inl)));
    } else if ppr
        .and_then(|x| x.child("w:pBdr"))
        .and_then(|b| b.child("w:bottom"))
        .is_some()
    {
        // An empty paragraph with only a bottom border is a horizontal rule.
        out.push(Item::Block(Block::Rule));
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

const MONO_FONTS: &[&str] = &[
    "courier",
    "consolas",
    "menlo",
    "monaco",
    "mono",
    "source code",
    "lucida console",
];

fn runs(
    parent: &Element,
    ctx: &Ctx,
    style: Style,
    link: Option<&str>,
    out: &mut Inlines,
    state: &mut ParaState,
) {
    for el in parent.elements() {
        match el.name.as_str() {
            "w:r" => run(el, ctx, style, link, out, state),
            "w:hyperlink" => {
                let target = el
                    .attr("r:id")
                    .and_then(|id| ctx.rels.get(id))
                    .map(String::as_str);
                runs(el, ctx, style, target.or(link), out, state);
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
                ctx.equations_kept_as_text
                    .set(ctx.equations_kept_as_text.get() + 1);
                push_text(out, &math_text(el), style, state.link(link));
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

fn run_style(el: &Element, ctx: &Ctx, base: Style) -> Style {
    let mut st = base;
    let Some(rpr) = el.child("w:rPr") else {
        return st;
    };
    if let Some(s) = rpr
        .child("w:rStyle")
        .and_then(|s| s.attr("w:val"))
        .and_then(|id| ctx.styles.get(id))
    {
        st.bold |= s.bold.unwrap_or(false);
        st.italic |= s.italic.unwrap_or(false);
        st.code |= s.name.contains("code") || s.name == "source text";
    }
    if rpr.child("w:b").is_some() {
        st.bold = on(rpr.child("w:b"));
    }
    if rpr.child("w:i").is_some() {
        st.italic = on(rpr.child("w:i"));
    }
    st.strike |= on(rpr.child("w:strike")) || on(rpr.child("w:dstrike"));
    if let Some(align) = rpr.child("w:vertAlign").and_then(|v| v.attr("w:val")) {
        st.sup = align == "superscript";
        st.sub = align == "subscript";
    }
    if let Some(font) = rpr.child("w:rFonts").and_then(|f| f.attr("w:ascii")) {
        let f = font.to_lowercase();
        st.code |= MONO_FONTS.iter().any(|m| f.contains(m));
    }
    st
}

fn run(
    el: &Element,
    ctx: &Ctx,
    style: Style,
    link: Option<&str>,
    out: &mut Inlines,
    state: &mut ParaState,
) {
    let hidden = on(el.child("w:rPr").and_then(|r| r.child("w:vanish")));
    let st = run_style(el, ctx, style);
    run_content(el, ctx, st, link, hidden, out, state);
}

fn run_content(
    container: &Element,
    ctx: &Ctx,
    st: Style,
    link: Option<&str>,
    hidden: bool,
    out: &mut Inlines,
    state: &mut ParaState,
) {
    for c in container.elements() {
        match c.name.as_str() {
            "w:fldChar" => state.field_char(c.attr("w:fldCharType").unwrap_or("")),
            "w:instrText" => state.instruction(&c.text()),
            _ if hidden => {}
            "w:t" => {
                let link = state.link(link).map(str::to_string);
                push_text(out, &c.text(), st, link.as_deref());
            }
            "w:tab" | "w:ptab" => push_text(out, "\t", st, state.link(link)),
            "w:br" | "w:cr" => {
                if c.attr("w:type") != Some("page") {
                    out.push(Span::line_break());
                }
            }
            "w:noBreakHyphen" => push_text(out, "-", st, state.link(link)),
            "w:sym" => {
                if let Some(ch) = symbol(c) {
                    push_text(out, &ch.to_string(), st, state.link(link));
                }
            }
            "w:footnoteReference" | "w:endnoteReference" => {
                let marker = note_marker(c, ctx);
                push_text(out, &marker, st, None);
            }
            "w:drawing" | "w:pict" => picture_or_box(c, ctx, state),
            "w:object" => ctx.omitted.borrow_mut().objects += 1,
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
/// or both. The text is kept after the paragraph; pictures are counted.
fn picture_or_box(drawing: &Element, ctx: &Ctx, state: &mut ParaState) {
    let mut boxes = Vec::new();
    descendants(drawing, "w:txbxContent", &mut boxes);
    for content in &boxes {
        for p in content.elements().filter(|e| e.name == "w:p") {
            let mut inl = Vec::new();
            let mut inner = ParaState::default();
            runs(p, ctx, Style::default(), None, &mut inl, &mut inner);
            let inl = normalize_inlines(inl);
            if !inl.is_empty() {
                state.boxes.push(inl);
            }
            state.boxes.append(&mut inner.boxes);
        }
    }
    let mut pictures = Vec::new();
    descendants(drawing, "a:blip", &mut pictures);
    descendants(drawing, "v:imagedata", &mut pictures);
    if !pictures.is_empty() && boxes.is_empty() {
        ctx.omitted.borrow_mut().pictures += 1;
    }
}

/// The marker for a footnote or endnote, whose text goes in the Notes list.
fn note_marker(reference: &Element, ctx: &Ctx) -> String {
    let notes = if reference.name == "w:footnoteReference" {
        &ctx.footnotes
    } else {
        &ctx.endnotes
    };
    let Some(note) = reference.attr("w:id").and_then(|id| notes.get(id)) else {
        return String::new();
    };
    if ctx.reading_a_note.replace(true) {
        return String::new();
    }
    let mut items = Vec::new();
    body_items(note, ctx, &mut items);
    ctx.reading_a_note.set(false);
    ctx.notes.borrow_mut().add(group_lists(items))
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

/// The text of a cell: its paragraphs one under another, and a table inside
/// it as one line per row.
fn cell_inlines(tc: &Element, ctx: &Ctx) -> Inlines {
    let mut cell: Inlines = Vec::new();
    let mut add = |inl: Inlines| {
        if !inl.is_empty() {
            if !cell.is_empty() {
                cell.push(Span::line_break());
            }
            cell.extend(inl);
        }
    };
    for child in tc.elements() {
        match child.name.as_str() {
            "w:p" => {
                let mut inl = Vec::new();
                let mut state = ParaState::default();
                runs(child, ctx, Style::default(), None, &mut inl, &mut state);
                add(normalize_inlines(inl));
                for line in state.boxes {
                    add(line);
                }
            }
            "w:tbl" => {
                for tr in child.elements().filter(|e| e.name == "w:tr") {
                    let mut line: Inlines = Vec::new();
                    for (i, nested) in tr.elements().filter(|e| e.name == "w:tc").enumerate() {
                        if i > 0 {
                            line.push(Span::plain(" | "));
                        }
                        line.extend(cell_inlines(nested, ctx));
                    }
                    add(line);
                }
            }
            _ => {}
        }
    }
    cell
}

fn table(tbl: &Element, ctx: &Ctx) -> Block {
    let mut rows = Vec::new();
    for tr in tbl.elements().filter(|e| e.name == "w:tr") {
        let mut row: Vec<Inlines> = Vec::new();
        // Grid columns before the first cell, which a row can leave empty.
        let before = tr
            .child("w:trPr")
            .and_then(|p| p.child("w:gridBefore"))
            .and_then(|g| g.attr("w:val"))
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0);
        row.resize(before.min(MAX_SPAN), Vec::new());
        for tc in tr.elements().filter(|e| e.name == "w:tc") {
            row.push(cell_inlines(tc, ctx));
            // A cell across several columns is followed by empty ones, so
            // that the cells after it stay in their own columns.
            let span = tc
                .child("w:tcPr")
                .and_then(|p| p.child("w:gridSpan"))
                .and_then(|g| g.attr("w:val"))
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(1);
            row.resize(row.len() + span.clamp(1, MAX_SPAN) - 1, Vec::new());
        }
        rows.push(row);
    }
    Block::Table(rows)
}

/// Spans beyond this are damage, not tables.
const MAX_SPAN: usize = 64;

/// Turn flat numbered paragraphs into nested lists. A paragraph at the top
/// level that belongs to another list than the one before it starts a new
/// list, as it does on the page.
pub(super) fn group_lists(items: Vec<Item>) -> Vec<Block> {
    let mut out = Vec::new();
    let mut run: Vec<(u8, bool, u32, Inlines)> = Vec::new();
    let mut run_list = String::new();
    for item in items {
        match item {
            Item::ListPara {
                list,
                level,
                ordered,
                start,
                inlines,
            } => {
                if level == 0 && !run.is_empty() && list != run_list {
                    out.extend(build_list(&run, 0));
                    run.clear();
                }
                if level == 0 {
                    run_list = list;
                }
                run.push((level, ordered, start, inlines));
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

pub(super) fn build_list(items: &[(u8, bool, u32, Inlines)], base: u8) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut i = 0;
    while i < items.len() {
        let (_, ordered, start, _) = items[i];
        let mut list_items: Vec<Vec<Block>> = Vec::new();
        while i < items.len() {
            let (level, ord, _, inl) = &items[i];
            if *level > base && !list_items.is_empty() {
                // Deeper items, of either list type, nest under the previous item.
                let mut j = i;
                while j < items.len() && items[j].0 > base {
                    j += 1;
                }
                let nested = build_list(&items[i..j], base + 1);
                list_items.last_mut().expect("non-empty").extend(nested);
                i = j;
                continue;
            }
            // A different list type at the same level starts a new list.
            if *ord != ordered && !list_items.is_empty() {
                break;
            }
            list_items.push(vec![Block::Para(inl.clone())]);
            i += 1;
        }
        blocks.push(Block::List {
            ordered,
            start,
            items: list_items,
        });
    }
    blocks
}

// ── Writer ──────────────────────────────────────────────

const BULLET_NUM: usize = 1;
const FIRST_ORDERED_NUM: usize = 2;
const MONO: &str = r#"<w:rFonts w:ascii="Consolas" w:hAnsi="Consolas" w:cs="Consolas"/>"#;
const GREY: &str = r#"<w:shd w:val="clear" w:color="auto" w:fill="F2F2F2"/>"#;
const HEAD: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;
const W_NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;
const R_NS: &str =
    r#"xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const OOXML: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml";

#[derive(Default)]
struct Writer {
    body: String,
    links: Vec<String>,
    /// (level, first number) of each ordered list, in order.
    ordered: Vec<(usize, u32)>,
}

pub fn write(doc: &Doc) -> Result<Vec<u8>, String> {
    let mut w = Writer::default();
    for b in &doc.blocks {
        w.block(b, 0, None);
    }
    let document = format!(
        r#"{HEAD}<w:document {W_NS} {R_NS}><w:body>{}<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/></w:sectPr></w:body></w:document>"#,
        w.body
    );
    let entry = |name: &str, data: String| crate::archive::ArchiveEntry {
        name: name.to_string(),
        data: data.into_bytes(),
    };
    crate::archive::create_zip(&[
        entry("[Content_Types].xml", content_types()),
        entry(
            "_rels/.rels",
            format!(
                r#"{HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/officeDocument" Target="word/document.xml"/></Relationships>"#
            ),
        ),
        entry("word/document.xml", document),
        entry("word/_rels/document.xml.rels", w.rels()),
        entry("word/styles.xml", styles()),
        entry("word/numbering.xml", w.numbering()),
    ])
}

fn content_types() -> String {
    let parts: String = [
        ("document", "document.main"),
        ("styles", "styles"),
        ("numbering", "numbering"),
    ]
    .iter()
    .map(|(part, kind)| {
        format!(r#"<Override PartName="/word/{part}.xml" ContentType="{OOXML}.{kind}+xml"/>"#)
    })
    .collect();
    format!(
        r#"{HEAD}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>{parts}</Types>"#
    )
}

fn styles() -> String {
    let headings: String = [40, 32, 26, 24, 22, 22]
        .iter()
        .enumerate()
        .map(|(i, size)| {
            let n = i + 1;
            let before = if n == 1 { 360 } else { 240 };
            let italic = if n == 6 { "<w:i/>" } else { "" };
            format!(
                r#"<w:style w:type="paragraph" w:styleId="Heading{n}"><w:name w:val="heading {n}"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before="{before}" w:after="120"/><w:outlineLvl w:val="{i}"/></w:pPr><w:rPr><w:b/>{italic}<w:sz w:val="{size}"/></w:rPr></w:style>"#
            )
        })
        .collect();
    format!(
        r#"{HEAD}<w:styles {W_NS}><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Calibri" w:eastAsia="Calibri" w:hAnsi="Calibri" w:cs="Calibri"/><w:sz w:val="22"/></w:rPr></w:rPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style>{headings}<w:style w:type="character" w:styleId="Hyperlink"><w:name w:val="Hyperlink"/><w:rPr><w:color w:val="0563C1"/><w:u w:val="single"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Quote"><w:name w:val="Quote"/><w:basedOn w:val="Normal"/><w:pPr><w:ind w:left="720"/></w:pPr><w:rPr><w:i/><w:color w:val="57534E"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="SourceCode"><w:name w:val="Source Code"/><w:basedOn w:val="Normal"/><w:pPr><w:spacing w:before="0" w:after="0"/></w:pPr><w:rPr>{MONO}<w:sz w:val="19"/></w:rPr></w:style></w:styles>"#
    )
}

fn levels_xml(format: impl Fn(usize) -> (&'static str, String)) -> String {
    (0..9)
        .map(|l| {
            let (kind, text) = format(l);
            let left = 720 * (l + 1);
            format!(
                r#"<w:lvl w:ilvl="{l}"><w:start w:val="1"/><w:numFmt w:val="{kind}"/><w:lvlText w:val="{text}"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="{left}" w:hanging="360"/></w:pPr></w:lvl>"#
            )
        })
        .collect()
}

/// Text for an XML part: escaped, without the control characters XML bans.
fn safe(s: &str) -> String {
    let kept: String = s
        .chars()
        .filter(|&c| c >= ' ' && !matches!(c, '\u{fffe}' | '\u{ffff}'))
        .collect();
    xml::escape(&kept)
}

fn p_xml(props: &str, runs: &str) -> String {
    format!("<w:p><w:pPr>{props}</w:pPr>{runs}</w:p>")
}

fn styled(style: &str) -> String {
    format!(r#"<w:pStyle w:val="{style}"/>"#)
}

impl Writer {
    fn rels(&self) -> String {
        let links: String = self
            .links
            .iter()
            .enumerate()
            .map(|(i, url)| {
                format!(
                    r#"<Relationship Id="link{i}" Type="{REL}/hyperlink" Target="{}" TargetMode="External"/>"#,
                    safe(url)
                )
            })
            .collect();
        format!(
            r#"{HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/styles" Target="styles.xml"/><Relationship Id="rId2" Type="{REL}/numbering" Target="numbering.xml"/>{links}</Relationships>"#
        )
    }

    fn numbering(&self) -> String {
        let bullets = levels_xml(|l| {
            (
                "bullet",
                ["\u{2022}", "\u{25e6}", "\u{25aa}"][l % 3].to_string(),
            )
        });
        let numbers = levels_xml(|l| {
            (
                ["decimal", "lowerLetter", "lowerRoman"][l % 3],
                format!("%{}.", l + 1),
            )
        });
        let ordered: String = self
            .ordered
            .iter()
            .enumerate()
            .map(|(i, &(depth, start))| {
                let starts: String = (0..9)
                    .map(|l| {
                        let first = if l == depth { start } else { 1 };
                        format!(
                            r#"<w:lvlOverride w:ilvl="{l}"><w:startOverride w:val="{first}"/></w:lvlOverride>"#
                        )
                    })
                    .collect();
                format!(
                    r#"<w:num w:numId="{}"><w:abstractNumId w:val="1"/>{starts}</w:num>"#,
                    i + FIRST_ORDERED_NUM
                )
            })
            .collect();
        format!(
            r#"{HEAD}<w:numbering {W_NS}><w:abstractNum w:abstractNumId="0"><w:multiLevelType w:val="hybridMultilevel"/>{bullets}</w:abstractNum><w:abstractNum w:abstractNumId="1"><w:multiLevelType w:val="multilevel"/>{numbers}</w:abstractNum><w:num w:numId="{BULLET_NUM}"><w:abstractNumId w:val="0"/></w:num>{ordered}</w:numbering>"#
        )
    }

    fn para(&mut self, props: &str, inl: &[Span]) {
        let runs = self.inlines(inl);
        self.body.push_str(&p_xml(props, &runs));
    }

    /// `list` is the numbering to apply to the first paragraph of a list item.
    fn block(&mut self, b: &Block, depth: usize, list: Option<(usize, usize)>) {
        match b {
            Block::Heading(level, inl) => {
                self.para(&styled(&format!("Heading{}", (*level).clamp(1, 6))), inl);
            }
            Block::Para(inl) => {
                let props = match list {
                    Some((num, level)) => format!(
                        r#"<w:numPr><w:ilvl w:val="{level}"/><w:numId w:val="{num}"/></w:numPr><w:spacing w:after="40"/>"#
                    ),
                    None if depth > 0 => format!(
                        r#"<w:spacing w:after="120"/><w:ind w:left="{}"/>"#,
                        720 * depth
                    ),
                    None => r#"<w:spacing w:after="120"/>"#.to_string(),
                };
                self.para(&props, inl);
            }
            Block::List {
                ordered,
                start,
                items,
            } => {
                let num = if *ordered {
                    self.ordered.push((depth.min(8), *start));
                    self.ordered.len() - 1 + FIRST_ORDERED_NUM
                } else {
                    BULLET_NUM
                };
                for item in items {
                    for (i, child) in item.iter().enumerate() {
                        let numbering = (i == 0).then_some((num, depth.min(8)));
                        match child {
                            Block::List { .. } => self.block(child, depth + 1, None),
                            _ => self.block(child, depth + 1, numbering),
                        }
                    }
                }
            }
            Block::Quote(inner) => {
                for child in inner {
                    match child {
                        Block::Para(inl) => self.para(&styled("Quote"), inl),
                        other => self.block(other, depth + 1, None),
                    }
                }
            }
            Block::Code(code) => {
                let lines: Vec<String> = code.lines().map(run_text).collect();
                self.body.push_str(&p_xml(
                    &format!(r#"{}<w:spacing w:after="160"/>"#, styled("SourceCode")),
                    &format!(
                        "<w:r><w:rPr>{GREY}</w:rPr>{}</w:r>",
                        lines.join("<w:br/>")
                    ),
                ));
            }
            Block::Table(rows) => self.table(rows),
            Block::Rule => self.body.push_str(&p_xml(
                r#"<w:pBdr><w:bottom w:val="single" w:sz="6" w:space="1" w:color="BFBFBF"/></w:pBdr>"#,
                "",
            )),
        }
    }

    fn table(&mut self, rows: &[Vec<Inlines>]) {
        let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
        if cols == 0 {
            return;
        }
        let borders: String = ["top", "left", "bottom", "right", "insideH", "insideV"]
            .iter()
            .map(|side| {
                format!(r#"<w:{side} w:val="single" w:sz="4" w:space="0" w:color="auto"/>"#)
            })
            .collect();
        let grid = format!(r#"<w:gridCol w:w="{}"/>"#, 9026 / cols).repeat(cols);
        self.body.push_str(&format!(
            r#"<w:tbl><w:tblPr><w:tblW w:w="5000" w:type="pct"/><w:tblBorders>{borders}</w:tblBorders></w:tblPr><w:tblGrid>{grid}</w:tblGrid>"#
        ));
        for (r, row) in rows.iter().enumerate() {
            let header = "<w:trPr><w:tblHeader/></w:trPr>";
            self.body.push_str("<w:tr>");
            self.body.push_str(if r == 0 { header } else { "" });
            for c in 0..cols {
                let runs = match row.get(c) {
                    Some(inl) => self.inlines(inl),
                    None => String::new(),
                };
                let fill = if r == 0 { GREY } else { "" };
                self.body.push_str(&format!(
                    "<w:tc><w:tcPr>{fill}</w:tcPr><w:p>{runs}</w:p></w:tc>"
                ));
            }
            self.body.push_str("</w:tr>");
        }
        self.body.push_str("</w:tbl><w:p/>");
    }

    fn inlines(&mut self, inl: &[Span]) -> String {
        let mut out = String::new();
        let mut i = 0;
        while i < inl.len() {
            let span = &inl[i];
            if span.is_break() {
                out.push_str("<w:r><w:br/></w:r>");
                i += 1;
            } else if let Some(url) = &span.link {
                let id = self.links.len();
                self.links.push(url.clone());
                out.push_str(&format!(r#"<w:hyperlink r:id="link{id}">"#));
                while i < inl.len() && inl[i].link.as_ref() == Some(url) {
                    out.push_str(&r_xml(&inl[i], r#"<w:rStyle w:val="Hyperlink"/>"#));
                    i += 1;
                }
                out.push_str("</w:hyperlink>");
            } else {
                out.push_str(&r_xml(span, ""));
                i += 1;
            }
        }
        out
    }
}

fn run_text(text: &str) -> String {
    text.split('\t')
        .map(|part| match part {
            "" => String::new(),
            _ => format!(r#"<w:t xml:space="preserve">{}</w:t>"#, safe(part)),
        })
        .collect::<Vec<_>>()
        .join("<w:tab/>")
}

fn r_xml(span: &Span, style: &str) -> String {
    let st = span.style;
    let mut props = style.to_string();
    if st.code {
        props.push_str(MONO);
    }
    for (on, tag) in [
        (st.bold, "<w:b/>"),
        (st.italic, "<w:i/>"),
        (st.strike, "<w:strike/>"),
        (st.code, r#"<w:sz w:val="20"/>"#),
        (st.code, GREY),
        (st.sup, r#"<w:vertAlign w:val="superscript"/>"#),
        (st.sub, r#"<w:vertAlign w:val="subscript"/>"#),
    ] {
        if on {
            props.push_str(tag);
        }
    }
    format!("<w:r><w:rPr>{props}</w:rPr>{}</w:r>", run_text(&span.text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_lists_group_by_level() {
        let items = vec![
            (0, false, 1, vec![Span::plain("a")]),
            (1, true, 1, vec![Span::plain("a.1")]),
            (0, false, 1, vec![Span::plain("b")]),
        ];
        let blocks = build_list(&items, 0);
        assert_eq!(blocks.len(), 1);
        let Block::List { items, ordered, .. } = &blocks[0] else {
            panic!()
        };
        assert!(!ordered);
        assert_eq!(items.len(), 2);
        assert!(matches!(items[0][1], Block::List { ordered: true, .. }));
    }

    #[test]
    fn write_then_read_roundtrip() {
        let doc = super::super::markdown::read(
            "# Title\n\nSome **bold** and *italic* with a [link](https://example.com).\n\n- one\n- two\n  1. nested\n\n| a | b |\n| --- | --- |\n| 1 | 2 |\n",
        );
        let bytes = write(&doc).unwrap();
        let back = read(&bytes, &mut Vec::new()).unwrap();
        assert_eq!(back, doc);
    }
}

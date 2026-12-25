//! DOCX (Office Open XML) reading and writing.

use std::collections::HashMap;

use super::{Block, Doc, Inlines, Span, Style, normalize_inlines, push_text};
use crate::xml::{self, Element};

// ── Reader ──────────────────────────────────────────────

#[derive(Default)]
struct StyleInfo {
    name: String,
    bold: bool,
    italic: bool,
    outline: Option<u8>,
}

/// ilvl → (ordered, start)
type Levels = HashMap<u8, (bool, u32)>;

struct Ctx {
    rels: HashMap<String, String>,
    styles: HashMap<String, StyleInfo>,
    /// numId → its levels
    numbering: HashMap<String, Levels>,
}

/// A paragraph before list grouping.
pub(super) enum Item {
    Block(Block),
    ListPara {
        level: u8,
        ordered: bool,
        start: u32,
        inlines: Inlines,
    },
}

pub fn read(input: &[u8]) -> Result<Doc, String> {
    let document = xml::zip_entry(input, "word/document.xml")?
        .ok_or_else(|| "word/document.xml not found — is this a Word document?".to_string())?;
    let ctx = Ctx {
        rels: read_rels(input)?,
        styles: read_styles(input)?,
        numbering: read_numbering(input)?,
    };
    let root = xml::parse(&document)?;
    let body = root
        .find("w:body")
        .ok_or_else(|| "DOCX has no document body".to_string())?;
    let mut items = Vec::new();
    body_items(body, &ctx, &mut items);
    Ok(Doc {
        blocks: group_lists(items),
    })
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
            let outline = s
                .child("w:pPr")
                .and_then(|p| p.child("w:outlineLvl"))
                .and_then(|o| o.attr("w:val"))
                .and_then(|v| v.parse::<u8>().ok());
            map.insert(
                id.to_string(),
                StyleInfo {
                    bold: on(rpr.and_then(|r| r.child("w:b"))) || name == "strong",
                    italic: on(rpr.and_then(|r| r.child("w:i"))) || name == "emphasis",
                    outline,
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
            out.insert(id.to_string(), levels.clone());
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
    let ppr = p.child("w:pPr");
    let style_id = ppr
        .and_then(|x| x.child("w:pStyle"))
        .and_then(|s| s.attr("w:val"))
        .unwrap_or("");
    let style = ctx.styles.get(style_id);
    let name = style.map(|s| s.name.as_str()).unwrap_or("");

    let mut inl = Vec::new();
    runs(p, ctx, Style::default(), None, &mut inl);

    let code_style =
        name.contains("preformatted") || name.contains("code") || name == "source text";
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

    let heading = if let Some(n) = name.strip_prefix("heading ") {
        n.trim().parse::<u8>().ok()
    } else if name == "title" {
        Some(1)
    } else if name == "subtitle" {
        Some(2)
    } else {
        ppr.and_then(|x| x.child("w:outlineLvl"))
            .and_then(|o| o.attr("w:val"))
            .and_then(|v| v.parse::<u8>().ok())
            .or(style.and_then(|s| s.outline))
            .filter(|l| *l < 9)
            .map(|l| l + 1)
    };

    if let Some(level) = heading {
        if !inl.is_empty() {
            out.push(Item::Block(Block::Heading(level.min(6), inl)));
        }
        return;
    }

    if let Some(num) = ppr.and_then(|x| x.child("w:numPr")) {
        let num_id = num
            .child("w:numId")
            .and_then(|n| n.attr("w:val"))
            .unwrap_or("0");
        let level: u8 = num
            .child("w:ilvl")
            .and_then(|n| n.attr("w:val"))
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        // numId 0 means "numbering removed".
        if num_id != "0" {
            let (ordered, start) = ctx
                .numbering
                .get(num_id)
                .and_then(|l| l.get(&level))
                .copied()
                .unwrap_or((false, 1));
            out.push(Item::ListPara {
                level,
                ordered,
                start,
                inlines: inl,
            });
            return;
        }
    }

    if name == "quote" || name == "intense quote" || name == "quotations" {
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

const MONO_FONTS: &[&str] = &[
    "courier",
    "consolas",
    "menlo",
    "monaco",
    "mono",
    "source code",
    "lucida console",
];

fn runs(parent: &Element, ctx: &Ctx, style: Style, link: Option<&str>, out: &mut Inlines) {
    for el in parent.elements() {
        match el.name.as_str() {
            "w:r" => {
                let mut st = style;
                if let Some(rpr) = el.child("w:rPr") {
                    if let Some(s) = rpr
                        .child("w:rStyle")
                        .and_then(|s| s.attr("w:val"))
                        .and_then(|id| ctx.styles.get(id))
                    {
                        st.bold |= s.bold;
                        st.italic |= s.italic;
                        st.code |= s.name.contains("code") || s.name == "source text";
                    }
                    if rpr.child("w:b").is_some() {
                        st.bold = on(rpr.child("w:b"));
                    }
                    if rpr.child("w:i").is_some() {
                        st.italic = on(rpr.child("w:i"));
                    }
                    st.strike |= on(rpr.child("w:strike")) || on(rpr.child("w:dstrike"));
                    if let Some(font) = rpr.child("w:rFonts").and_then(|f| f.attr("w:ascii")) {
                        let f = font.to_lowercase();
                        st.code |= MONO_FONTS.iter().any(|m| f.contains(m));
                    }
                }
                for c in el.elements() {
                    match c.name.as_str() {
                        "w:t" => push_text(out, &c.text(), st, link),
                        "w:tab" | "w:ptab" => push_text(out, "\t", st, link),
                        "w:br" | "w:cr" => {
                            if c.attr("w:type") != Some("page") {
                                out.push(Span::line_break());
                            }
                        }
                        "w:noBreakHyphen" => push_text(out, "-", st, link),
                        _ => {}
                    }
                }
            }
            "w:hyperlink" => {
                let target = el
                    .attr("r:id")
                    .and_then(|id| ctx.rels.get(id))
                    .map(String::as_str);
                runs(el, ctx, style, target.or(link), out);
            }
            // Tracked insertions, smart tags, content controls and simple
            // fields all wrap ordinary runs.
            "w:ins" | "w:smartTag" | "w:fldSimple" | "w:customXml" => {
                runs(el, ctx, style, link, out)
            }
            "w:sdt" => {
                if let Some(c) = el.child("w:sdtContent") {
                    runs(c, ctx, style, link, out);
                }
            }
            _ => {}
        }
    }
}

fn table(tbl: &Element, ctx: &Ctx) -> Block {
    let mut rows = Vec::new();
    for tr in tbl.elements().filter(|e| e.name == "w:tr") {
        let mut row = Vec::new();
        for tc in tr.elements().filter(|e| e.name == "w:tc") {
            let mut cell: Inlines = Vec::new();
            for p in tc.elements().filter(|e| e.name == "w:p") {
                let mut inl = Vec::new();
                runs(p, ctx, Style::default(), None, &mut inl);
                let inl = normalize_inlines(inl);
                if inl.is_empty() {
                    continue;
                }
                if !cell.is_empty() {
                    cell.push(Span::line_break());
                }
                cell.extend(inl);
            }
            row.push(cell);
        }
        rows.push(row);
    }
    Block::Table(rows)
}

/// Turn flat numbered paragraphs into nested lists.
pub(super) fn group_lists(items: Vec<Item>) -> Vec<Block> {
    let mut out = Vec::new();
    let mut run: Vec<(u8, bool, u32, Inlines)> = Vec::new();
    for item in items {
        match item {
            Item::ListPara {
                level,
                ordered,
                start,
                inlines,
            } => run.push((level, ordered, start, inlines)),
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
        let back = read(&bytes).unwrap();
        assert_eq!(back, doc);
    }
}

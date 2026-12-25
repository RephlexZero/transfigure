//! DOCX writing, from the whole of the document model.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use formats::{Code, Fault, Note, Report};

use super::assemble::{plain_text, starts_right_to_left, title_of};
use super::model::{
    Align, Block, Cell, Dir, Doc, Inline, List, Marks, Para, Picture, Shift, Style, Table,
};
use super::pictures;
use super::safe::link_goes_somewhere;
use crate::xml;

const HEAD: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;
const W_NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;
const R_NS: &str =
    r#"xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;
const DRAWING_NS: &str = r#"xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture""#;
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const OOXML: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml";
const MONO: &str = r#"<w:rFonts w:ascii="Consolas" w:hAnsi="Consolas" w:cs="Consolas"/>"#;
const GREY: &str = "F2F2F2";
const TWIPS: f32 = 20.0;
const EMU: f32 = 12700.0;
const A4: [f32; 2] = [595.3, 841.9];
const MARGIN: f32 = 72.0;
/// Word reads at most nine levels of nesting.
const LEVELS: usize = 9;
const INDENT_STEP: i32 = 720;
const NOTE_STYLE: &str = r#"<w:pStyle w:val="FootnoteText"/>"#;
/// The number a footnote's text begins with, which links it back.
const NOTE_MARK: &str = r#"<w:r><w:rPr><w:rStyle w:val="FootnoteReference"/></w:rPr><w:footnoteRef/></w:r><w:r><w:t xml:space="preserve"> </w:t></w:r>"#;

/// Pictures a word processor will show: the others are left out.
fn embeds(kind: &str) -> bool {
    matches!(kind, "png" | "jpg" | "gif" | "bmp")
}

struct Rel {
    id: String,
    kind: &'static str,
    target: String,
    external: bool,
}

struct Media {
    name: String,
    bytes: Vec<u8>,
}

struct ListDef {
    marks: Marks,
    start: u32,
    level: usize,
}

#[derive(Clone, Copy, Default)]
struct Ctx {
    /// Left indent in twips that content gets inside lists and quotes.
    indent: i32,
    /// Lists this content sits inside.
    depth: usize,
    /// Header rows set their text in bold.
    bold: bool,
}

struct Writer<'a> {
    doc: &'a Doc,
    rels: Vec<Rel>,
    media: Vec<Media>,
    lists: Vec<ListDef>,
    /// Which model note each footnote of the file is a copy of.
    footnotes: Vec<usize>,
    in_note: bool,
    /// The next paragraph is a footnote's first and starts with its number.
    note_mark_due: bool,
    /// Width in points that what is being written has to fit in.
    avail: f32,
    dropped: Vec<String>,
    drawings: u32,
    first_free_rel: usize,
}

pub fn write(doc: &Doc, report: &mut Report) -> Result<Vec<u8>, Fault> {
    let page = doc
        .page
        .map_or((A4, [MARGIN; 4]), |p| ([p.width, p.height], p.margins));
    let mut w = Writer {
        doc,
        rels: Vec::new(),
        media: Vec::new(),
        lists: Vec::new(),
        footnotes: Vec::new(),
        in_note: false,
        note_mark_due: false,
        avail: (page.0[0] - page.1[1] - page.1[3]).max(72.0),
        dropped: Vec::new(),
        drawings: 0,
        first_free_rel: 10,
    };
    let mut body = String::new();
    w.blocks(&doc.blocks, Ctx::default(), &mut body);
    let document_rels = std::mem::take(&mut w.rels);

    let footnotes = if w.footnotes.is_empty() {
        None
    } else {
        Some(w.footnotes_part())
    };
    let (note_xml, note_rels) = footnotes.unwrap_or_default();

    if !w.dropped.is_empty() {
        report.note(Note::of(
            Code::PicturesDropped,
            w.dropped.len(),
            w.dropped.iter().cloned(),
        ));
    }

    let section = section_xml(doc, page);
    let document = format!(
        r#"{HEAD}<w:document {W_NS} {R_NS} {DRAWING_NS}><w:body>{body}{section}</w:body></w:document>"#
    );
    let has_notes = !note_xml.is_empty();
    let mut parts: Vec<(String, Vec<u8>)> = vec![
        (
            "[Content_Types].xml".into(),
            content_types(&w, doc, has_notes).into(),
        ),
        ("_rels/.rels".into(), root_rels(doc).into()),
        ("word/document.xml".into(), document.into()),
        (
            "word/_rels/document.xml.rels".into(),
            rels_xml(&document_rels, &fixed_rels(has_notes)).into(),
        ),
        ("word/styles.xml".into(), styles(doc).into()),
        ("word/numbering.xml".into(), w.numbering().into()),
        ("word/settings.xml".into(), settings(has_notes).into()),
    ];
    if has_notes {
        parts.push(("word/footnotes.xml".into(), note_xml.into()));
        if !note_rels.is_empty() {
            parts.push((
                "word/_rels/footnotes.xml.rels".into(),
                rels_xml(&note_rels, "").into(),
            ));
        }
    }
    if title_of_property(doc).is_some() || doc.language.is_some() {
        parts.push(("docProps/core.xml".into(), core_xml(doc).into()));
    }
    for media in &w.media {
        parts.push((format!("word/media/{}", media.name), media.bytes.clone()));
    }
    super::package::write(&parts)
}

/// The title set on the document, not the first heading standing in for one.
fn title_of_property(doc: &Doc) -> Option<String> {
    title_of(doc).filter(|t| !t.trim().is_empty())
}

fn section_xml(_doc: &Doc, page: ([f32; 2], [f32; 4])) -> String {
    let ([width, height], [top, right, bottom, left]) = page;
    let t = |points: f32| (points * TWIPS).round() as i64;
    let landscape = if width > height {
        r#" w:orient="landscape""#
    } else {
        ""
    };
    format!(
        r#"<w:sectPr><w:pgSz w:w="{}" w:h="{}"{landscape}/><w:pgMar w:top="{}" w:right="{}" w:bottom="{}" w:left="{}" w:header="708" w:footer="708" w:gutter="0"/></w:sectPr>"#,
        t(width),
        t(height),
        t(top),
        t(right),
        t(bottom),
        t(left)
    )
}

fn content_types(w: &Writer, doc: &Doc, has_notes: bool) -> String {
    let mut parts = String::new();
    let mut add = |part: &str, kind: &str| {
        let _ = write!(
            parts,
            r#"<Override PartName="/word/{part}.xml" ContentType="{OOXML}.{kind}+xml"/>"#
        );
    };
    add("document", "document.main");
    add("styles", "styles");
    add("numbering", "numbering");
    add("settings", "settings");
    if has_notes {
        add("footnotes", "footnotes");
    }
    if title_of_property(doc).is_some() || doc.language.is_some() {
        parts.push_str(r#"<Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/>"#);
    }
    let kinds: BTreeSet<&str> = w
        .media
        .iter()
        .filter_map(|m| m.name.rsplit('.').next())
        .collect();
    let mut defaults = String::new();
    for ext in kinds {
        let mime = match ext {
            "jpeg" => "image/jpeg",
            other => pictures::mime(other),
        };
        let _ = write!(
            defaults,
            r#"<Default Extension="{ext}" ContentType="{mime}"/>"#
        );
    }
    format!(
        r#"{HEAD}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>{defaults}{parts}</Types>"#
    )
}

fn root_rels(doc: &Doc) -> String {
    let core = if title_of_property(doc).is_some() || doc.language.is_some() {
        r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/>"#
    } else {
        ""
    };
    format!(
        r#"{HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/officeDocument" Target="word/document.xml"/>{core}</Relationships>"#
    )
}

fn core_xml(doc: &Doc) -> String {
    let title = title_of_property(doc)
        .map(|t| format!("<dc:title>{}</dc:title>", safe(&t)))
        .unwrap_or_default();
    let language = doc
        .language
        .as_ref()
        .map(|l| format!("<dc:language>{}</dc:language>", safe(l)))
        .unwrap_or_default();
    format!(
        r#"{HEAD}<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/">{title}{language}</cp:coreProperties>"#
    )
}

fn settings(has_notes: bool) -> String {
    let notes = if has_notes {
        r#"<w:footnotePr><w:footnote w:id="-1"/><w:footnote w:id="0"/></w:footnotePr>"#
    } else {
        ""
    };
    format!(r#"{HEAD}<w:settings {W_NS}>{notes}</w:settings>"#)
}

fn rels_xml(rels: &[Rel], fixed: &str) -> String {
    let mut s = format!(
        r#"{HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{fixed}"#
    );
    for rel in rels {
        let mode = if rel.external {
            r#" TargetMode="External""#
        } else {
            ""
        };
        let _ = write!(
            s,
            r#"<Relationship Id="{}" Type="{REL}/{}" Target="{}"{mode}/>"#,
            rel.id,
            rel.kind,
            xml::escape_attribute(&rel.target)
        );
    }
    s.push_str("</Relationships>");
    s
}

/// The parts of the file that the body always points to.
fn fixed_rels(has_notes: bool) -> String {
    let mut s = format!(
        r#"<Relationship Id="rId1" Type="{REL}/styles" Target="styles.xml"/><Relationship Id="rId2" Type="{REL}/numbering" Target="numbering.xml"/><Relationship Id="rId3" Type="{REL}/settings" Target="settings.xml"/>"#
    );
    if has_notes {
        let _ = write!(
            s,
            r#"<Relationship Id="rId4" Type="{REL}/footnotes" Target="footnotes.xml"/>"#
        );
    }
    s
}

fn styles(doc: &Doc) -> String {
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
    // A document that does not say its language is not given one.
    let language = doc
        .language
        .as_deref()
        .map(|l| format!(r#"w:val="{}" "#, attr(l)))
        .unwrap_or_default();
    format!(
        r#"{HEAD}<w:styles {W_NS}><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Calibri" w:eastAsia="Calibri" w:hAnsi="Calibri" w:cs="Calibri"/><w:sz w:val="22"/><w:szCs w:val="22"/><w:lang {language}w:eastAsia="en-US" w:bidi="ar-SA"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="120" w:line="276" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style>{headings}<w:style w:type="character" w:default="1" w:styleId="DefaultParagraphFont"><w:name w:val="Default Paragraph Font"/><w:uiPriority w:val="1"/><w:semiHidden/></w:style><w:style w:type="character" w:styleId="Hyperlink"><w:name w:val="Hyperlink"/><w:rPr><w:color w:val="0563C1"/><w:u w:val="single"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Quote"><w:name w:val="Quote"/><w:basedOn w:val="Normal"/><w:qFormat/><w:pPr><w:ind w:left="720"/></w:pPr><w:rPr><w:i/><w:color w:val="57534E"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="SourceCode"><w:name w:val="Source Code"/><w:basedOn w:val="Normal"/><w:pPr><w:shd w:val="clear" w:color="auto" w:fill="{GREY}"/><w:spacing w:before="0" w:after="0" w:line="240" w:lineRule="auto"/></w:pPr><w:rPr>{MONO}<w:sz w:val="19"/><w:szCs w:val="19"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="ListParagraph"><w:name w:val="List Paragraph"/><w:basedOn w:val="Normal"/><w:qFormat/><w:pPr><w:spacing w:after="40"/></w:pPr></w:style><w:style w:type="paragraph" w:styleId="FootnoteText"><w:name w:val="footnote text"/><w:basedOn w:val="Normal"/><w:pPr><w:spacing w:after="0" w:line="240" w:lineRule="auto"/></w:pPr><w:rPr><w:sz w:val="20"/><w:szCs w:val="20"/></w:rPr></w:style><w:style w:type="character" w:styleId="FootnoteReference"><w:name w:val="footnote reference"/><w:rPr><w:vertAlign w:val="superscript"/></w:rPr></w:style></w:styles>"#
    )
}

/// Text for an XML part: escaped, without the control characters XML bans.
fn safe(s: &str) -> String {
    xml::escape(&xml::clean(s))
}

fn attr(s: &str) -> String {
    xml::escape_attribute(&xml::clean(s))
}

fn hex(colour: [u8; 3]) -> String {
    format!("{:02X}{:02X}{:02X}", colour[0], colour[1], colour[2])
}

fn half_points(points: f32) -> i64 {
    (points * 2.0).round().max(1.0) as i64
}

fn twips(points: f32) -> i64 {
    (points * TWIPS).round() as i64
}

/// Whether a paragraph is set from right to left: said so, or begins in a
/// script that is.
fn right_to_left(para: &Para) -> bool {
    match para.dir {
        Dir::Rtl => true,
        Dir::Ltr => false,
        Dir::Auto => {
            let first = para.inlines.iter().find_map(|i| match i {
                Inline::Text { text, .. } if text.chars().any(char::is_alphabetic) => {
                    Some(text.as_str())
                }
                _ => None,
            });
            first.is_some_and(starts_right_to_left)
        }
    }
}

fn numbering_level(l: usize, marks: Marks, start: u32) -> String {
    let (format, text) = match marks {
        Marks::Bullet => (
            "bullet",
            ["\u{2022}", "\u{25e6}", "\u{25aa}"][l % 3].to_string(),
        ),
        Marks::Decimal => ("decimal", format!("%{}.", l + 1)),
        Marks::LowerLetter => ("lowerLetter", format!("%{}.", l + 1)),
        Marks::UpperLetter => ("upperLetter", format!("%{}.", l + 1)),
        Marks::LowerRoman => ("lowerRoman", format!("%{}.", l + 1)),
        Marks::UpperRoman => ("upperRoman", format!("%{}.", l + 1)),
    };
    let left = INDENT_STEP as usize * (l + 1);
    format!(
        r#"<w:lvl w:ilvl="{l}"><w:start w:val="{start}"/><w:numFmt w:val="{format}"/><w:lvlText w:val="{text}"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="{left}" w:hanging="360"/></w:pPr></w:lvl>"#
    )
}

impl Writer<'_> {
    fn numbering(&self) -> String {
        let mut abstracts = String::new();
        let mut nums = String::new();
        for (i, list) in self.lists.iter().enumerate() {
            let levels: String = (0..LEVELS)
                .map(|l| {
                    if l == list.level {
                        numbering_level(l, list.marks, list.start)
                    } else {
                        numbering_level(l, Marks::Bullet, 1)
                    }
                })
                .collect();
            let _ = write!(
                abstracts,
                r#"<w:abstractNum w:abstractNumId="{i}"><w:multiLevelType w:val="multilevel"/>{levels}</w:abstractNum>"#
            );
            let _ = write!(
                nums,
                r#"<w:num w:numId="{}"><w:abstractNumId w:val="{i}"/></w:num>"#,
                i + 1
            );
        }
        format!(r#"{HEAD}<w:numbering {W_NS}>{abstracts}{nums}</w:numbering>"#)
    }

    fn rel(&mut self, kind: &'static str, target: String, external: bool) -> String {
        let id = format!("rId{}", self.first_free_rel + self.rels.len());
        self.rels.push(Rel {
            id: id.clone(),
            kind,
            target,
            external,
        });
        id
    }

    fn footnotes_part(&mut self) -> (String, Vec<Rel>) {
        self.in_note = true;
        self.first_free_rel = 1;
        let mut out = format!(
            r#"{HEAD}<w:footnotes {W_NS} {R_NS} {DRAWING_NS}><w:footnote w:type="separator" w:id="-1"><w:p><w:pPr><w:spacing w:after="0" w:line="240" w:lineRule="auto"/></w:pPr><w:r><w:separator/></w:r></w:p></w:footnote><w:footnote w:type="continuationSeparator" w:id="0"><w:p><w:pPr><w:spacing w:after="0" w:line="240" w:lineRule="auto"/></w:pPr><w:r><w:continuationSeparator/></w:r></w:p></w:footnote>"#
        );
        let which = std::mem::take(&mut self.footnotes);
        for (n, note) in which.iter().enumerate() {
            let mut body = String::new();
            let blocks = self.doc.notes.get(*note).map_or(&[][..], Vec::as_slice);
            self.note_mark_due = true;
            self.blocks(blocks, Ctx::default(), &mut body);
            if self.note_mark_due {
                self.note_mark_due = false;
                body.insert_str(
                    0,
                    &format!("<w:p><w:pPr>{NOTE_STYLE}</w:pPr>{NOTE_MARK}</w:p>"),
                );
            }
            let _ = write!(out, r#"<w:footnote w:id="{}">{body}</w:footnote>"#, n + 1);
        }
        out.push_str("</w:footnotes>");
        (out, std::mem::take(&mut self.rels))
    }

    // ── Blocks ──

    fn blocks(&mut self, blocks: &[Block], ctx: Ctx, out: &mut String) {
        for block in blocks {
            self.block(block, ctx, out);
        }
    }

    fn block(&mut self, block: &Block, ctx: Ctx, out: &mut String) {
        match block {
            Block::Heading { level, para } => {
                let style = format!(r#"<w:pStyle w:val="Heading{}"/>"#, (*level).clamp(1, 6));
                self.paragraph(&style, para, ctx, out);
            }
            Block::Para(para) => self.paragraph("", para, ctx, out),
            Block::List(list) => self.list(list, ctx, out),
            Block::Quote(inner) => {
                let inside = Ctx {
                    indent: ctx.indent + INDENT_STEP,
                    ..ctx
                };
                for child in inner {
                    match child {
                        Block::Para(para) => {
                            self.paragraph(r#"<w:pStyle w:val="Quote"/>"#, para, inside, out)
                        }
                        other => self.block(other, inside, out),
                    }
                }
            }
            Block::Code { text, .. } => {
                let lines: Vec<&str> = text.split('\n').collect();
                for (i, line) in lines.iter().enumerate() {
                    let mut props = String::from(r#"<w:pStyle w:val="SourceCode"/>"#);
                    if i + 1 == lines.len() {
                        props.push_str(r#"<w:spacing w:before="0" w:after="160"/>"#);
                    }
                    if ctx.indent > 0 {
                        let _ = write!(props, r#"<w:ind w:left="{}"/>"#, ctx.indent);
                    }
                    let runs = if line.is_empty() {
                        String::new()
                    } else {
                        format!("<w:r>{}</w:r>", run_text(line))
                    };
                    let _ = write!(out, "<w:p><w:pPr>{props}</w:pPr>{runs}</w:p>");
                }
            }
            Block::Table(table) => self.table(table, ctx, out),
            Block::Rule => {
                let _ = write!(
                    out,
                    r#"<w:p><w:pPr><w:pBdr><w:bottom w:val="single" w:sz="6" w:space="1" w:color="BFBFBF"/></w:pBdr></w:pPr></w:p>"#
                );
            }
            Block::PageBreak => out.push_str(r#"<w:p><w:r><w:br w:type="page"/></w:r></w:p>"#),
        }
    }

    fn list(&mut self, list: &List, ctx: Ctx, out: &mut String) {
        let level = ctx.depth.min(LEVELS - 1);
        self.lists.push(ListDef {
            marks: list.marks,
            start: list.start.max(1),
            level,
        });
        let num = self.lists.len();
        let inside = Ctx {
            indent: ctx.indent + INDENT_STEP,
            depth: ctx.depth + 1,
            ..ctx
        };
        for (i, item) in list.items.iter().enumerate() {
            let mark = list.checks.get(i).copied().flatten();
            let numbering = format!(
                r#"<w:pStyle w:val="ListParagraph"/><w:numPr><w:ilvl w:val="{level}"/><w:numId w:val="{num}"/></w:numPr>"#
            );
            let mut rest = item.as_slice();
            match item.first() {
                Some(Block::Para(para)) => {
                    let para = with_box(para, mark);
                    self.paragraph(
                        &numbering,
                        &para,
                        Ctx {
                            indent: 0,
                            ..inside
                        },
                        out,
                    );
                    rest = &item[1..];
                }
                Some(Block::Heading { para, .. }) => {
                    let para = with_box(para, mark);
                    self.paragraph(
                        &numbering,
                        &para,
                        Ctx {
                            indent: 0,
                            ..inside
                        },
                        out,
                    );
                    rest = &item[1..];
                }
                _ => {
                    let empty = with_box(&Para::default(), mark);
                    self.paragraph(
                        &numbering,
                        &empty,
                        Ctx {
                            indent: 0,
                            ..inside
                        },
                        out,
                    );
                }
            }
            self.blocks(rest, inside, out);
        }
    }

    /// A paragraph. `lead` is what its properties start with: a style or
    /// numbering, which come before the rest in the file.
    fn paragraph(&mut self, lead: &str, para: &Para, ctx: Ctx, out: &mut String) {
        let rtl = right_to_left(para);
        let mut props = lead.to_string();
        if rtl {
            props.push_str("<w:bidi/>");
        }
        let [before, after] = para.space;
        if before > 0.0 || after > 0.0 {
            let _ = write!(
                props,
                r#"<w:spacing w:before="{}" w:after="{}"/>"#,
                twips(before),
                twips(after)
            );
        }
        let left = ctx.indent.max(0) as i64 + twips(para.indent);
        if left > 0 && !lead.contains("numPr") {
            let _ = write!(props, r#"<w:ind w:left="{left}"/>"#);
        }
        match para.align {
            Align::Start => {}
            Align::Centre => props.push_str(r#"<w:jc w:val="center"/>"#),
            Align::End => props.push_str(r#"<w:jc w:val="right"/>"#),
            Align::Justify => props.push_str(r#"<w:jc w:val="both"/>"#),
        }
        let mut runs = self.inlines(&para.inlines, ctx.bold, rtl);
        if std::mem::take(&mut self.note_mark_due) {
            runs.insert_str(0, NOTE_MARK);
            if !props.contains("pStyle") {
                props.insert_str(0, NOTE_STYLE);
            }
        }
        let _ = write!(out, "<w:p><w:pPr>{props}</w:pPr>{runs}</w:p>");
    }

    // ── Tables ──

    fn table(&mut self, table: &Table, ctx: Ctx, out: &mut String) {
        let rows = place(table);
        let cols = rows
            .iter()
            .map(|r| r.iter().map(Placed::span).sum::<usize>())
            .max()
            .unwrap_or(0);
        if cols == 0 {
            return;
        }
        let total = self.avail;
        let widths = column_widths(table, cols, total);
        let borders: String = ["top", "left", "bottom", "right", "insideH", "insideV"]
            .iter()
            .map(|side| {
                format!(r#"<w:{side} w:val="single" w:sz="4" w:space="0" w:color="auto"/>"#)
            })
            .collect();
        let grid: String = widths
            .iter()
            .map(|w| format!(r#"<w:gridCol w:w="{}"/>"#, twips(*w)))
            .collect();
        let whole: i64 = widths.iter().map(|w| twips(*w)).sum();
        let indent = if ctx.indent > 0 {
            format!(r#"<w:tblInd w:w="{}" w:type="dxa"/>"#, ctx.indent)
        } else {
            String::new()
        };
        let _ = write!(
            out,
            r#"<w:tbl><w:tblPr><w:tblW w:w="{whole}" w:type="dxa"/>{indent}<w:tblBorders>{borders}</w:tblBorders><w:tblLayout w:type="fixed"/></w:tblPr><w:tblGrid>{grid}</w:tblGrid>"#
        );
        for (r, row) in rows.iter().enumerate() {
            let header = r < table.header_rows;
            out.push_str("<w:tr>");
            if header {
                out.push_str("<w:trPr><w:tblHeader/></w:trPr>");
            }
            let mut column = 0;
            for placed in row {
                let span = placed.span();
                let width: i64 = widths[column..(column + span).min(widths.len())]
                    .iter()
                    .map(|w| twips(*w))
                    .sum();
                let merge = match placed {
                    Placed::Cell(c) if c.down > 1 => r#"<w:vMerge w:val="restart"/>"#,
                    Placed::Continued(_) => "<w:vMerge/>",
                    _ => "",
                };
                let grid_span = if span > 1 {
                    format!(r#"<w:gridSpan w:val="{span}"/>"#)
                } else {
                    String::new()
                };
                let fill = match placed {
                    Placed::Cell(c) => c.fill.map(hex),
                    _ => None,
                }
                .or(header.then(|| GREY.to_string()));
                let shading = fill
                    .map(|f| format!(r#"<w:shd w:val="clear" w:color="auto" w:fill="{f}"/>"#))
                    .unwrap_or_default();
                let _ = write!(
                    out,
                    r#"<w:tc><w:tcPr><w:tcW w:w="{width}" w:type="dxa"/>{grid_span}{merge}{shading}</w:tcPr>"#
                );
                let inside = Ctx {
                    indent: 0,
                    bold: header,
                    depth: 0,
                };
                let saved =
                    std::mem::replace(&mut self.avail, (width as f32 / TWIPS - 12.0).max(24.0));
                match placed {
                    Placed::Cell(cell) => {
                        self.blocks(&cell.blocks, inside, out);
                        if cell.blocks.is_empty()
                            || matches!(cell.blocks.last(), Some(Block::Table(_)))
                        {
                            out.push_str("<w:p/>");
                        }
                    }
                    _ => out.push_str("<w:p/>"),
                }
                self.avail = saved;
                out.push_str("</w:tc>");
                column += span;
            }
            out.push_str("</w:tr>");
        }
        out.push_str("</w:tbl><w:p/>");
    }

    // ── Runs ──

    fn inlines(&mut self, inlines: &[Inline], bold: bool, rtl: bool) -> String {
        let mut out = String::new();
        let mut i = 0;
        while i < inlines.len() {
            let link = match &inlines[i] {
                Inline::Text {
                    link: Some(url), ..
                } if link_goes_somewhere(url) => Some(url.clone()),
                _ => None,
            };
            let Some(url) = link else {
                self.inline(&inlines[i], None, bold, rtl, &mut out);
                i += 1;
                continue;
            };
            let id = match url.strip_prefix('#') {
                Some(_) => None,
                None => Some(self.rel("hyperlink", url.clone(), true)),
            };
            match (&id, url.strip_prefix('#')) {
                (Some(id), _) => {
                    let _ = write!(out, r#"<w:hyperlink r:id="{id}" w:history="1">"#);
                }
                (None, anchor) => {
                    let _ = write!(
                        out,
                        r#"<w:hyperlink w:anchor="{}" w:history="1">"#,
                        attr(anchor.unwrap_or_default())
                    );
                }
            }
            while i < inlines.len() {
                match &inlines[i] {
                    Inline::Text { link: Some(l), .. } if *l == url => {
                        self.inline(&inlines[i], Some("Hyperlink"), bold, rtl, &mut out);
                        i += 1;
                    }
                    _ => break,
                }
            }
            out.push_str("</w:hyperlink>");
        }
        out
    }

    fn inline(
        &mut self,
        inline: &Inline,
        char_style: Option<&str>,
        bold: bool,
        rtl: bool,
        out: &mut String,
    ) {
        match inline {
            Inline::Text { text, style, .. } => {
                let props = run_props(style, char_style, bold, rtl);
                let _ = write!(out, "<w:r>{props}{}</w:r>", run_text(text));
            }
            Inline::Break => out.push_str("<w:r><w:br/></w:r>"),
            Inline::Maths(text) => {
                let props = run_props(&Style::default(), None, bold, rtl);
                let _ = write!(out, "<w:r>{props}{}</w:r>", run_text(text));
            }
            Inline::Note(at) => {
                if self.in_note || *at >= self.doc.notes.len() {
                    let marker = format!("[{}]", at + 1);
                    let _ = write!(out, "<w:r>{}</w:r>", run_text(&marker));
                    return;
                }
                self.footnotes.push(*at);
                let _ = write!(
                    out,
                    r#"<w:r><w:rPr><w:rStyle w:val="FootnoteReference"/></w:rPr><w:footnoteReference w:id="{}"/></w:r>"#,
                    self.footnotes.len()
                );
            }
            Inline::Picture(at) => self.picture(*at, out),
        }
    }

    fn picture(&mut self, at: usize, out: &mut String) {
        let Some(picture) = self.doc.pictures.get(at) else {
            return;
        };
        if picture.bytes.is_empty() || !embeds(&picture.id) {
            self.dropped.push(describe(picture));
            if !picture.alt.is_empty() {
                let _ = write!(out, "<w:r>{}</w:r>", run_text(&picture.alt));
            }
            return;
        }
        let name = format!(
            "image{}.{}",
            self.media.len() + 1,
            pictures::extension(&picture.id)
        );
        let [width, height] = picture_size(picture, self.avail);
        self.media.push(Media {
            name: name.clone(),
            bytes: picture.bytes.clone(),
        });
        let id = self.rel("image", format!("media/{name}"), false);
        self.drawings += 1;
        let n = self.drawings;
        let (cx, cy) = ((width * EMU).round() as i64, (height * EMU).round() as i64);
        let alt = attr(&picture.alt);
        let _ = write!(
            out,
            r#"<w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="{cx}" cy="{cy}"/><wp:docPr id="{n}" name="Picture {n}" descr="{alt}"/><wp:cNvGraphicFramePr><a:graphicFrameLocks noChangeAspect="1"/></wp:cNvGraphicFramePr><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="{n}" name="{name}" descr="{alt}"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="{id}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"#
        );
    }
}

fn describe(picture: &Picture) -> String {
    if picture.alt.trim().is_empty() {
        format!("{} picture", picture.id)
    } else {
        picture.alt.trim().to_string()
    }
}

/// How large a picture is set: the size it came with, or its pixels, kept
/// inside the page and in proportion.
fn picture_size(picture: &Picture, most_width: f32) -> [f32; 2] {
    let [mut width, mut height] = picture
        .size
        .or_else(|| pictures::pixels(&picture.bytes, &picture.id).map(pictures::points))
        .unwrap_or([200.0, 150.0]);
    if width > most_width {
        height *= most_width / width;
        width = most_width;
    }
    [width.max(1.0), height.max(1.0)]
}

/// A task item's box, set in front of its text.
fn with_box(para: &Para, mark: Option<bool>) -> Para {
    let Some(ticked) = mark else {
        return para.clone();
    };
    let mut para = para.clone();
    let symbol = if ticked { "\u{2612} " } else { "\u{2610} " };
    para.inlines.insert(
        0,
        Inline::Text {
            text: symbol.to_string(),
            style: Style::default(),
            link: None,
        },
    );
    para
}

fn run_text(text: &str) -> String {
    let mut out = String::new();
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push_str("<w:br/>");
        }
        for (j, part) in line.split('\t').enumerate() {
            if j > 0 {
                out.push_str("<w:tab/>");
            }
            if !part.is_empty() {
                let _ = write!(out, r#"<w:t xml:space="preserve">{}</w:t>"#, safe(part));
            }
        }
    }
    out
}

fn run_props(style: &Style, char_style: Option<&str>, bold: bool, rtl: bool) -> String {
    let mut p = String::new();
    if let Some(s) = char_style {
        let _ = write!(p, r#"<w:rStyle w:val="{s}"/>"#);
    }
    let font = style.font.as_deref().map(attr);
    if style.code && font.is_none() {
        p.push_str(MONO);
    } else if let Some(f) = &font {
        let _ = write!(
            p,
            r#"<w:rFonts w:ascii="{f}" w:eastAsia="{f}" w:hAnsi="{f}" w:cs="{f}"/>"#
        );
    }
    if style.bold || bold {
        p.push_str(if rtl { "<w:b/><w:bCs/>" } else { "<w:b/>" });
    }
    if style.italic {
        p.push_str(if rtl { "<w:i/><w:iCs/>" } else { "<w:i/>" });
    }
    if style.strike {
        p.push_str("<w:strike/>");
    }
    if let Some(c) = style.colour {
        let _ = write!(p, r#"<w:color w:val="{}"/>"#, hex(c));
    }
    let size = style.size.map(half_points).or(style.code.then_some(20));
    if let Some(size) = size {
        let _ = write!(p, r#"<w:sz w:val="{size}"/><w:szCs w:val="{size}"/>"#);
    }
    if style.mark {
        p.push_str(r#"<w:highlight w:val="yellow"/>"#);
    }
    if style.underline {
        p.push_str(r#"<w:u w:val="single"/>"#);
    }
    if style.code {
        let _ = write!(
            p,
            r#"<w:shd w:val="clear" w:color="auto" w:fill="{GREY}"/>"#
        );
    }
    match style.shift {
        Shift::Super => p.push_str(r#"<w:vertAlign w:val="superscript"/>"#),
        Shift::Sub => p.push_str(r#"<w:vertAlign w:val="subscript"/>"#),
        Shift::None => {}
    }
    if rtl {
        p.push_str("<w:rtl/>");
    }
    if p.is_empty() {
        String::new()
    } else {
        format!("<w:rPr>{p}</w:rPr>")
    }
}

// ── The grid ────────────────────────────────────────────

enum Placed<'t> {
    Cell(&'t Cell),
    /// The place a cell above reaches down into, `n` columns wide.
    Continued(usize),
    /// A place the row leaves empty, `n` columns wide.
    Blank(usize),
}

impl Placed<'_> {
    fn span(&self) -> usize {
        match self {
            Placed::Cell(c) => c.across.max(1) as usize,
            Placed::Continued(n) | Placed::Blank(n) => *n,
        }
    }
}

/// Every row as the cells that sit in it, the ones a merged cell reaches
/// down into included, and short rows made as wide as the table.
fn place(table: &Table) -> Vec<Vec<Placed<'_>>> {
    // For each column where a merged cell starts: rows it still reaches into,
    // and how many columns wide it is.
    let mut reaching: Vec<Option<(u32, usize)>> = Vec::new();
    let mut rows: Vec<Vec<Placed>> = Vec::new();
    for row in &table.rows {
        let mut placed = Vec::new();
        let mut column = 0;
        let mut cells = row.iter();
        loop {
            if reaching.len() <= column {
                reaching.resize(column + 1, None);
            }
            if let Some((left, span)) = reaching[column] {
                placed.push(Placed::Continued(span));
                reaching[column] = (left > 1).then_some((left - 1, span));
                column += span;
                continue;
            }
            match cells.next() {
                Some(cell) => {
                    let span = cell.across.max(1) as usize;
                    if cell.down > 1 {
                        reaching[column] = Some((cell.down - 1, span));
                    }
                    placed.push(Placed::Cell(cell));
                    column += span;
                }
                None => {
                    let next = (column..reaching.len()).find(|c| reaching[*c].is_some());
                    match next {
                        Some(next) => {
                            placed.push(Placed::Blank(next - column));
                            column = next;
                        }
                        None => break,
                    }
                }
            }
        }
        rows.push(placed);
    }
    let cols = rows
        .iter()
        .map(|r| r.iter().map(Placed::span).sum::<usize>())
        .max()
        .unwrap_or(0);
    for row in &mut rows {
        let have: usize = row.iter().map(Placed::span).sum();
        if have < cols {
            row.push(Placed::Blank(cols - have));
        }
    }
    rows
}

/// The columns' widths in points: the table's own, or what the words in
/// them call for.
fn column_widths(table: &Table, cols: usize, total: f32) -> Vec<f32> {
    if table.widths.len() == cols && table.widths.iter().all(|w| *w > 0.0) {
        return table.widths.clone();
    }
    const CHARACTER: f32 = 5.6;
    const PADDING: f32 = 14.0;
    let mut longest_word = vec![0usize; cols];
    let mut longest_text = vec![0usize; cols];
    for row in place(table) {
        let mut column = 0;
        for placed in row {
            if let Placed::Cell(cell) = placed
                && cell.across <= 1
                && column < cols
            {
                let text = cell_text(&cell.blocks);
                let word = text
                    .split_whitespace()
                    .map(|w| w.chars().count())
                    .max()
                    .unwrap_or(0);
                longest_word[column] = longest_word[column].max(word.min(30));
                longest_text[column] = longest_text[column].max(text.chars().count().min(60));
            }
            column += placed.span();
        }
    }
    let least: Vec<f32> = longest_word
        .iter()
        .map(|n| *n as f32 * CHARACTER + PADDING)
        .collect();
    let wanted: Vec<f32> = longest_text
        .iter()
        .zip(&least)
        .map(|(n, least)| (*n as f32 * CHARACTER + PADDING).max(*least))
        .collect();
    let (least_sum, wanted_sum): (f32, f32) = (least.iter().sum(), wanted.iter().sum());
    if wanted_sum <= total {
        return wanted.iter().map(|w| w * total / wanted_sum).collect();
    }
    if least_sum >= total {
        return least.iter().map(|w| w * total / least_sum).collect();
    }
    let spare = total - least_sum;
    let extra: f32 = wanted.iter().zip(&least).map(|(w, l)| w - l).sum();
    least
        .iter()
        .zip(&wanted)
        .map(|(l, w)| l + (w - l) * spare / extra)
        .collect()
}

fn cell_text(blocks: &[Block]) -> String {
    blocks
        .iter()
        .map(|b| match b {
            Block::Heading { para, .. } | Block::Para(para) => plain_text(&para.inlines),
            Block::Code { text, .. } => text.clone(),
            Block::Quote(inner) => cell_text(inner),
            Block::List(list) => list
                .items
                .iter()
                .map(|i| cell_text(i))
                .collect::<Vec<_>>()
                .join(" "),
            _ => String::new(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

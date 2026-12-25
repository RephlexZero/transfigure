//! HTML writing: one self-contained file, with its pictures inside it.

use std::fmt::Write as _;

use formats::{Code, Note, Report};

use super::assemble::{plain_text, script_text, starts_right_to_left, title_of};
use super::model::{
    Align, Block, Cell, Dir, Doc, Inline, List, Marks, Para, Picture, Shift, Style, Table,
};
use super::pictures;
use super::safe::link_goes_somewhere;

struct Writer<'a> {
    doc: &'a Doc,
    /// How often each note has been referred to so far.
    referred: Vec<usize>,
    dropped: Vec<String>,
}

pub fn write(doc: &Doc, report: &mut Report) -> String {
    let mut w = Writer {
        doc,
        referred: vec![0; doc.notes.len()],
        dropped: Vec::new(),
    };
    let mut body = String::new();
    w.blocks(&doc.blocks, &mut body);
    w.notes(&mut body);
    if !w.dropped.is_empty() {
        report.note(Note::of(
            Code::PicturesDropped,
            w.dropped.len(),
            w.dropped.iter().cloned(),
        ));
    }
    let title = title_of(doc);
    page(title.as_deref(), doc.language.as_deref(), &body)
}

/// Wrap body markup in a standalone, readable page. The charset
/// declaration matters: without it, a local file with accents renders as
/// mojibake in most browsers.
pub fn page(title: Option<&str>, language: Option<&str>, body: &str) -> String {
    let title = escape(title.unwrap_or("Document"));
    let lang = language
        .filter(|l| l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
        .map(|l| format!(" lang=\"{l}\""))
        .unwrap_or_default();
    format!(
        r#"<!DOCTYPE html>
<html{lang}>
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<style>
  body {{ max-width: 46rem; margin: 2.5rem auto; padding: 0 1.25rem; font: 16px/1.6 system-ui, -apple-system, "Segoe UI", Roboto, sans-serif; color: #1c1917; }}
  h1, h2, h3, h4 {{ line-height: 1.25; margin: 1.6em 0 0.5em; }}
  pre, code {{ font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; font-size: 0.9em; }}
  pre {{ background: #f5f4f1; padding: 0.9rem 1rem; border-radius: 6px; overflow-x: auto; }}
  :not(pre) > code {{ background: #f5f4f1; padding: 0.1em 0.3em; border-radius: 4px; }}
  blockquote {{ margin: 1em 0; padding-left: 1em; border-left: 3px solid #d6d3d1; color: #57534e; }}
  table {{ border-collapse: collapse; margin: 1em 0; }}
  th, td {{ border: 1px solid #d6d3d1; padding: 0.35em 0.7em; text-align: left; vertical-align: top; }}
  th {{ background: #f5f4f1; }}
  img {{ max-width: 100%; height: auto; }}
  hr {{ border: 0; border-top: 1px solid #d6d3d1; margin: 2em 0; }}
  .footnotes {{ font-size: 0.9em; color: #57534e; }}
  .footnotes p {{ margin: 0.2em 0; }}
</style>
</head>
<body>
{body}</body>
</html>
"#
    )
}

pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c if c < ' ' && !matches!(c, '\n' | '\t') => {}
            c => out.push(c),
        }
    }
    out
}

fn escape_attr(s: &str) -> String {
    escape(s).replace('"', "&quot;")
}

fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

fn font_family(name: &str) -> Option<String> {
    let clean: String = name
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'))
        .collect();
    let clean = clean.trim();
    (!clean.is_empty()).then(|| format!("'{clean}'"))
}

/// Whether text begins in a script that is written from right to left.
fn right_to_left(para: &Para) -> Option<&'static str> {
    match para.dir {
        Dir::Rtl => Some("rtl"),
        Dir::Ltr => Some("ltr"),
        Dir::Auto => {
            let first = para.inlines.iter().find_map(|i| match i {
                Inline::Text { text, .. } if text.chars().any(char::is_alphabetic) => {
                    Some(text.as_str())
                }
                _ => None,
            });
            first.filter(|t| starts_right_to_left(t)).map(|_| "rtl")
        }
    }
}

/// The attributes a paragraph's looks come out as.
fn para_attrs(para: &Para) -> String {
    let mut attrs = String::new();
    if let Some(dir) = right_to_left(para) {
        let _ = write!(attrs, " dir=\"{dir}\"");
    }
    let mut css = String::new();
    match para.align {
        Align::Start => {}
        Align::Centre => css.push_str("text-align:center;"),
        Align::End => css.push_str("text-align:end;"),
        Align::Justify => css.push_str("text-align:justify;"),
    }
    if para.indent > 0.0 {
        let _ = write!(css, "margin-inline-start:{:.1}pt;", para.indent);
    }
    if let Some([before, after]) = para.space {
        for (side, space) in [("top", before), ("bottom", after)] {
            if space > 0.0 {
                let _ = write!(css, "margin-{side}:{space:.1}pt;");
            }
        }
    }
    if let Some(line) = para.line {
        let _ = write!(css, "line-height:{line:.2};");
    }
    if !css.is_empty() {
        let _ = write!(attrs, " style=\"{css}\"");
    }
    attrs
}

impl Writer<'_> {
    fn blocks(&mut self, blocks: &[Block], out: &mut String) {
        for block in blocks {
            self.block(block, out);
        }
    }

    fn block(&mut self, block: &Block, out: &mut String) {
        match block {
            Block::Heading { level, para } => {
                let l = (*level).clamp(1, 6);
                let _ = writeln!(
                    out,
                    "<h{l}{}>{}</h{l}>",
                    para_attrs(para),
                    self.inlines(&para.inlines)
                );
            }
            Block::Para(para) => {
                let _ = writeln!(
                    out,
                    "<p{}>{}</p>",
                    para_attrs(para),
                    self.inlines(&para.inlines)
                );
            }
            Block::List(list) => self.list(list, out),
            Block::Quote(inner) => {
                out.push_str("<blockquote>\n");
                self.blocks(inner, out);
                out.push_str("</blockquote>\n");
            }
            Block::Code { language, text } => {
                let class = language
                    .as_deref()
                    .filter(|l| {
                        l.chars().all(|c| {
                            c.is_alphanumeric() || matches!(c, '-' | '_' | '+' | '#' | '.')
                        })
                    })
                    .map(|l| format!(" class=\"language-{l}\""))
                    .unwrap_or_default();
                let _ = writeln!(out, "<pre><code{class}>{}</code></pre>", escape(text));
            }
            Block::Table(table) => self.table(table, out),
            Block::Rule => out.push_str("<hr>\n"),
            Block::PageBreak => {
                out.push_str("<div style=\"break-after:page;page-break-after:always\"></div>\n")
            }
        }
    }

    fn list(&mut self, list: &List, out: &mut String) {
        let (tag, kind) = match list.marks {
            Marks::Bullet => ("ul", ""),
            Marks::Decimal => ("ol", ""),
            Marks::LowerLetter => ("ol", " type=\"a\""),
            Marks::UpperLetter => ("ol", " type=\"A\""),
            Marks::LowerRoman => ("ol", " type=\"i\""),
            Marks::UpperRoman => ("ol", " type=\"I\""),
        };
        let start = if tag == "ol" && list.start != 1 {
            format!(" start=\"{}\"", list.start)
        } else {
            String::new()
        };
        let _ = writeln!(out, "<{tag}{kind}{start}>");
        for (i, item) in list.items.iter().enumerate() {
            let check = match list.checks.get(i).copied().flatten() {
                Some(true) => "<input type=\"checkbox\" checked disabled> ",
                Some(false) => "<input type=\"checkbox\" disabled> ",
                None => "",
            };
            match item.as_slice() {
                [Block::Para(para)] if para_attrs(para).is_empty() => {
                    let _ = writeln!(out, "<li>{check}{}</li>", self.inlines(&para.inlines));
                }
                _ => {
                    let mut inner = String::new();
                    self.blocks(item, &mut inner);
                    let _ = writeln!(out, "<li>{check}{}</li>", inner.trim_end());
                }
            }
        }
        let _ = writeln!(out, "</{tag}>");
    }

    fn table(&mut self, table: &Table, out: &mut String) {
        out.push_str("<table>\n");
        if !table.widths.is_empty() {
            out.push_str("<colgroup>");
            for width in &table.widths {
                let _ = write!(out, "<col style=\"width:{width:.1}pt\">");
            }
            out.push_str("</colgroup>\n");
        }
        for (r, row) in table.rows.iter().enumerate() {
            let header = r < table.header_rows;
            if header && r == 0 {
                out.push_str("<thead>\n");
            }
            if !header && r == table.header_rows && table.header_rows > 0 {
                out.push_str("<tbody>\n");
            }
            out.push_str("<tr>");
            for cell in row {
                self.cell(cell, header, out);
            }
            out.push_str("</tr>\n");
            if header && r + 1 == table.header_rows {
                out.push_str("</thead>\n");
            }
        }
        if table.header_rows > 0 && table.header_rows < table.rows.len() {
            out.push_str("</tbody>\n");
        }
        out.push_str("</table>\n");
    }

    fn cell(&mut self, cell: &Cell, header: bool, out: &mut String) {
        let tag = if header { "th" } else { "td" };
        let mut attrs = String::new();
        if cell.across > 1 {
            let _ = write!(attrs, " colspan=\"{}\"", cell.across);
        }
        if cell.down > 1 {
            let _ = write!(attrs, " rowspan=\"{}\"", cell.down);
        }
        if let Some(fill) = cell.fill {
            let _ = write!(attrs, " style=\"background-color:{}\"", hex(fill));
        }
        let content = match cell.blocks.as_slice() {
            [Block::Para(para)] if para_attrs(para).is_empty() => self.inlines(&para.inlines),
            blocks => {
                let mut inner = String::new();
                self.blocks(blocks, &mut inner);
                inner.trim_end().to_string()
            }
        };
        let _ = write!(out, "<{tag}{attrs}>{content}</{tag}>");
    }

    // ── Notes ──

    fn notes(&mut self, out: &mut String) {
        if self.doc.notes.is_empty() {
            return;
        }
        out.push_str("<section class=\"footnotes\" role=\"doc-endnotes\">\n<hr>\n<ol>\n");
        let doc = self.doc;
        for (i, note) in doc.notes.iter().enumerate() {
            let n = i + 1;
            let mut inner = String::new();
            self.blocks(note, &mut inner);
            let mut back = String::new();
            for k in 1..=self.referred[i].max(1) {
                let id = if k == 1 {
                    format!("fnref-{n}")
                } else {
                    format!("fnref-{n}-{k}")
                };
                let _ = write!(
                    back,
                    " <a href=\"#{id}\" role=\"doc-backlink\">\u{21a9}{}</a>",
                    if k == 1 { String::new() } else { k.to_string() }
                );
            }
            let inner = inner.trim_end();
            let inner = match inner.rfind("</p>") {
                Some(at) if inner.ends_with("</p>") => {
                    format!("{}{back}{}", &inner[..at], &inner[at..])
                }
                _ => format!("{inner}<p>{}</p>", back.trim_start()),
            };
            let _ = writeln!(out, "<li id=\"fn-{n}\" role=\"doc-endnote\">{inner}</li>");
        }
        out.push_str("</ol>\n</section>\n");
    }

    // ── Inlines ──

    fn inlines(&mut self, inlines: &[Inline]) -> String {
        let mut out = String::new();
        let mut i = 0;
        while i < inlines.len() {
            if let Inline::Text {
                link: Some(url), ..
            } = &inlines[i]
                && link_goes_somewhere(url)
            {
                let url = url.clone();
                let mut label = String::new();
                while let Some(Inline::Text { link: Some(l), .. }) = inlines.get(i) {
                    if *l != url {
                        break;
                    }
                    label.push_str(&self.inline(&inlines[i]));
                    i += 1;
                }
                let _ = write!(out, "<a href=\"{}\">{label}</a>", escape_attr(&url));
                continue;
            }
            out.push_str(&self.inline(&inlines[i]));
            i += 1;
        }
        out
    }

    fn inline(&mut self, inline: &Inline) -> String {
        match inline {
            Inline::Text { text, style, .. } => wrap(&escape(text), style),
            Inline::Break => "<br>\n".into(),
            Inline::Maths(text) => format!("<span class=\"math\">{}</span>", escape(text)),
            Inline::Note(at) => {
                let Some(count) = self.referred.get_mut(*at) else {
                    return String::new();
                };
                *count += 1;
                let n = at + 1;
                let id = if *count == 1 {
                    format!("fnref-{n}")
                } else {
                    format!("fnref-{n}-{count}")
                };
                format!(
                    "<sup class=\"footnote-ref\"><a id=\"{id}\" href=\"#fn-{n}\" role=\"doc-noteref\">{n}</a></sup>"
                )
            }
            Inline::Picture(at) => match self.doc.pictures.get(*at) {
                Some(picture) => self.picture(picture),
                None => String::new(),
            },
        }
    }

    fn picture(&mut self, picture: &Picture) -> String {
        if picture.bytes.is_empty() || !pictures::KINDS.contains(&picture.id.as_str()) {
            self.dropped.push(if picture.alt.is_empty() {
                format!("{} picture", picture.id)
            } else {
                picture.alt.clone()
            });
            return escape(&picture.alt);
        }
        let size = picture
            .size
            .map(|[w, h]| {
                format!(
                    " width=\"{:.0}\" height=\"{:.0}\"",
                    w * 4.0 / 3.0,
                    h * 4.0 / 3.0
                )
            })
            .unwrap_or_default();
        format!(
            "<img src=\"{}\" alt=\"{}\"{size}>",
            pictures::data_url(&picture.id, &picture.bytes),
            escape_attr(&picture.alt)
        )
    }
}

/// Text wrapped in what its style asks for, innermost first.
fn wrap(text: &str, style: &Style) -> String {
    let mut t = text.to_string();
    if style.code {
        t = format!("<code>{t}</code>");
    }
    let mut css = String::new();
    if let Some(family) = style.font.as_deref().and_then(font_family) {
        let _ = write!(css, "font-family:{family};");
    }
    if let Some(size) = style.size {
        let _ = write!(css, "font-size:{size:.1}pt;");
    }
    if let Some(colour) = style.colour {
        let _ = write!(css, "color:{};", hex(colour));
    }
    if !css.is_empty() {
        t = format!("<span style=\"{css}\">{t}</span>");
    }
    if style.mark {
        t = format!("<mark>{t}</mark>");
    }
    if style.underline {
        t = format!("<u>{t}</u>");
    }
    if style.strike {
        t = format!("<s>{t}</s>");
    }
    match style.shift {
        Shift::Super => t = format!("<sup>{t}</sup>"),
        Shift::Sub => t = format!("<sub>{t}</sub>"),
        Shift::None => {}
    }
    if style.italic {
        t = format!("<em>{t}</em>");
    }
    if style.bold {
        t = format!("<strong>{t}</strong>");
    }
    t
}

/// Used to settle plain-text words for a title.
#[allow(dead_code)]
fn title_words(para: &Para) -> String {
    plain_text(&para.inlines)
}

#[allow(dead_code)]
fn scripts(text: &str, raised: bool) -> String {
    script_text(text, raised)
}

//! Plain text: reading it as paragraphs and writing a document as text.

use formats::{Code, Note, Report};

use super::assemble::{script_text, text as run_of, title_unseen};
use super::model::{Block, Doc, Inline, List, Marks, Para, Style, Table};
use super::safe::link_goes_somewhere;

/// Plain text: blank lines separate paragraphs, single newlines are kept as
/// line breaks.
pub fn read(text: &str) -> Doc {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut blocks = Vec::new();
    for para in text.split("\n\n") {
        let lines: Vec<&str> = para.lines().map(str::trim_end).collect();
        let lines: Vec<&str> = lines.iter().copied().skip_while(|l| l.is_empty()).collect();
        if lines.iter().all(|l| l.trim().is_empty()) {
            continue;
        }
        if is_preformatted(&lines) {
            blocks.push(Block::Code {
                language: None,
                text: lines.join("\n"),
            });
            continue;
        }
        let mut inlines = Vec::new();
        for (i, line) in lines.iter().enumerate() {
            if i > 0 {
                inlines.push(Inline::Break);
            }
            inlines.push(run_of(line, &Style::default()));
        }
        blocks.push(Block::Para(Para {
            inlines,
            ..Para::default()
        }));
    }
    Doc {
        blocks,
        ..Doc::default()
    }
}

/// Indented lines, or lines whose words are set in columns with runs of
/// spaces, only mean what they say if the spaces are kept.
fn is_preformatted(lines: &[&str]) -> bool {
    lines.iter().any(|l| l.starts_with([' ', '\t']))
        || lines.iter().filter(|l| has_column_gap(l)).count() >= 2
}

/// Two or more spaces (or a tab) between words, other than the double space
/// some typists put after a full stop.
fn has_column_gap(line: &str) -> bool {
    let line = line.trim_start();
    let gap_after = |i: usize| {
        let before = line[..i].chars().next_back();
        !matches!(before, Some('.' | '?' | '!' | ':' | ';')) && !line[i..].trim_start().is_empty()
    };
    line.match_indices("  ")
        .chain(line.match_indices('\t'))
        .any(|(i, _)| gap_after(i))
}

// ── Writer ──────────────────────────────────────────────

struct Writer<'a> {
    doc: &'a Doc,
    dropped: Vec<String>,
}

pub fn write(doc: &Doc, report: &mut Report) -> String {
    let mut w = Writer {
        doc,
        dropped: Vec::new(),
    };
    let mut s = w.blocks(&doc.blocks);
    if !doc.notes.is_empty() {
        s.push_str("Notes\n-----\n\n");
        let items: Vec<String> = doc.notes.iter().map(|n| w.blocks(n)).collect();
        for (i, item) in items.iter().enumerate() {
            s.push_str(&item_text(&format!("{}. ", i + 1), "", item));
        }
    }
    let trimmed = s.trim_end().len();
    s.truncate(trimmed);
    s.push('\n');
    if !w.dropped.is_empty() {
        report.note(Note::of(
            Code::PicturesDropped,
            w.dropped.len(),
            w.dropped.iter().cloned(),
        ));
    }
    if title_unseen(doc) {
        report.note(Note::about(Code::FormatsDropped, "the document’s title"));
    }
    s
}

/// A list item's text, with its marker (and a check box) on the first line
/// and the rest lined up under the marker.
fn item_text(marker: &str, check: &str, body: &str) -> String {
    let pad = " ".repeat(marker.chars().count());
    let mut s = String::new();
    for (j, line) in body.trim_end().lines().enumerate() {
        if j == 0 {
            s.push_str(marker);
            s.push_str(check);
        } else if !line.is_empty() {
            s.push_str(&pad);
        }
        s.push_str(line);
        s.push('\n');
    }
    if body.trim().is_empty() {
        s.push_str(marker);
        s.push_str(check.trim_end());
        s.push('\n');
    }
    s
}

pub fn marker(marks: Marks, number: usize) -> String {
    match marks {
        Marks::Bullet => "- ".into(),
        Marks::Decimal => format!("{number}. "),
        Marks::LowerLetter => format!("{}. ", letters(number, b'a')),
        Marks::UpperLetter => format!("{}. ", letters(number, b'A')),
        Marks::LowerRoman => format!("{}. ", roman(number).to_lowercase()),
        Marks::UpperRoman => format!("{}. ", roman(number)),
    }
}

fn letters(number: usize, first: u8) -> String {
    let mut n = number.max(1);
    let mut out = Vec::new();
    while n > 0 {
        n -= 1;
        out.push(first + (n % 26) as u8);
        n /= 26;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

fn roman(number: usize) -> String {
    if number == 0 || number > 3999 {
        return number.to_string();
    }
    let mut n = number;
    let mut out = String::new();
    for (value, text) in [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ] {
        while n >= value {
            out.push_str(text);
            n -= value;
        }
    }
    out
}

impl Writer<'_> {
    fn blocks(&mut self, blocks: &[Block]) -> String {
        let mut s = String::new();
        for b in blocks {
            match b {
                Block::Heading { level, para } => {
                    let t = self.inlines(&para.inlines).replace('\n', " ");
                    s.push_str(&t);
                    s.push('\n');
                    match level {
                        1 => s.push_str(&"=".repeat(t.chars().count().max(3))),
                        2 => s.push_str(&"-".repeat(t.chars().count().max(3))),
                        _ => {}
                    }
                    if *level <= 2 {
                        s.push('\n');
                    }
                    s.push('\n');
                }
                Block::Para(para) => {
                    s.push_str(&self.inlines(&para.inlines));
                    s.push_str("\n\n");
                }
                Block::List(list) => {
                    s.push_str(&self.list(list));
                    s.push('\n');
                }
                Block::Quote(inner) => {
                    for line in self.blocks(inner).trim_end().lines() {
                        s.push_str("> ");
                        s.push_str(line);
                        s.push('\n');
                    }
                    s.push('\n');
                }
                Block::Code { text, .. } => {
                    for line in text.lines() {
                        s.push_str("    ");
                        s.push_str(line);
                        s.push('\n');
                    }
                    s.push('\n');
                }
                Block::Table(table) => {
                    s.push_str(&self.table(table));
                    s.push('\n');
                }
                Block::Rule => s.push_str("----------------------------------------\n\n"),
                Block::PageBreak => {}
            }
        }
        s
    }

    fn list(&mut self, list: &List) -> String {
        let mut s = String::new();
        for (i, item) in list.items.iter().enumerate() {
            let marker = marker(list.marks, list.start as usize + i);
            let check = match list.checks.get(i).copied().flatten() {
                Some(true) => "[x] ",
                Some(false) => "[ ] ",
                None => "",
            };
            // A list inside an item follows its words without a gap.
            let mut body = String::new();
            for (k, child) in item.iter().enumerate() {
                body.push_str(self.blocks(std::slice::from_ref(child)).trim_end());
                if let Some(next) = item.get(k + 1) {
                    let tight = matches!(next, Block::List(_)) && matches!(child, Block::Para(_));
                    body.push_str(if tight { "\n" } else { "\n\n" });
                }
            }
            s.push_str(&item_text(&marker, check, &body));
        }
        s
    }

    /// The text of a cell: its paragraphs one after another.
    fn cell_text(&mut self, blocks: &[Block]) -> String {
        let mut parts = Vec::new();
        for block in blocks {
            match block {
                Block::Heading { para, .. } | Block::Para(para) => {
                    parts.push(self.inlines(&para.inlines))
                }
                Block::Code { text, .. } => parts.push(text.clone()),
                Block::Quote(inner) => parts.push(self.cell_text(inner)),
                Block::List(list) => {
                    for (i, item) in list.items.iter().enumerate() {
                        let m = marker(list.marks, list.start as usize + i);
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
                        parts.push(cells.join(" | "));
                    }
                }
                Block::Rule | Block::PageBreak => {}
            }
        }
        parts
            .iter()
            .map(|p| p.replace('\n', " "))
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Columns padded to line up in a monospace view.
    fn table(&mut self, table: &Table) -> String {
        let rows = table.grid();
        let cells: Vec<Vec<String>> = rows
            .iter()
            .map(|row| {
                row.iter()
                    .map(|c| c.map_or_else(String::new, |c| self.cell_text(&c.blocks)))
                    .collect()
            })
            .collect();
        let cols = cells.iter().map(Vec::len).max().unwrap_or(0);
        let widths: Vec<usize> = (0..cols)
            .map(|i| {
                cells
                    .iter()
                    .map(|r| r.get(i).map_or(0, |c| c.chars().count()))
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        let mut s = String::new();
        for (r, row) in cells.iter().enumerate() {
            let line: Vec<String> = (0..cols)
                .map(|i| {
                    let c = row.get(i).map(String::as_str).unwrap_or("");
                    format!("{c}{}", " ".repeat(widths[i] - c.chars().count()))
                })
                .collect();
            s.push_str(line.join("  ").trim_end());
            s.push('\n');
            if r == 0 && cells.len() > 1 {
                let rule: Vec<String> = widths.iter().map(|w| "-".repeat((*w).max(1))).collect();
                s.push_str(&rule.join("  "));
                s.push('\n');
            }
        }
        s
    }

    /// The text of a span, with raised or lowered text written the way
    /// plain text can.
    fn plain(&self, text: &str, style: &Style) -> String {
        match style.shift {
            super::model::Shift::Super => script_text(text, true),
            super::model::Shift::Sub => script_text(text, false),
            super::model::Shift::None => text.to_string(),
        }
    }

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
                while let Some(Inline::Text {
                    text,
                    style,
                    link: Some(l),
                }) = inlines.get(i)
                {
                    if *l != url {
                        break;
                    }
                    label.push_str(&self.plain(text, style));
                    i += 1;
                }
                if label.trim() == url || label.trim().is_empty() {
                    s.push_str(&url);
                } else {
                    s.push_str(&format!("{label} ({url})"));
                }
                continue;
            }
            match &inlines[i] {
                Inline::Text { text, style, .. } => s.push_str(&self.plain(text, style)),
                Inline::Break => s.push('\n'),
                Inline::Maths(text) => s.push_str(text),
                Inline::Note(at) => s.push_str(&format!("[{}]", at + 1)),
                Inline::Picture(at) => {
                    let alt = self
                        .doc
                        .pictures
                        .get(*at)
                        .map(|p| p.alt.trim().to_string())
                        .unwrap_or_default();
                    self.dropped.push(if alt.is_empty() {
                        "picture".to_string()
                    } else {
                        alt.clone()
                    });
                    if alt.is_empty() {
                        s.push_str("[picture]");
                    } else {
                        s.push_str(&format!("[picture: {alt}]"));
                    }
                }
            }
            i += 1;
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::assemble::plain_text;
    use crate::doc::model::{Cell, Table};

    fn para(text: &str) -> Vec<Block> {
        vec![Block::Para(Para {
            inlines: vec![run_of(text, &Style::default())],
            ..Para::default()
        })]
    }

    #[test]
    fn paragraphs_and_line_breaks() {
        let doc = read("One\ntwo\n\n\nThree\r\n");
        assert_eq!(doc.blocks.len(), 2);
        assert_eq!(write(&doc, &mut Report::default()), "One\ntwo\n\nThree\n");
    }

    #[test]
    fn table_columns_align() {
        let cell = |t: &str| Cell {
            blocks: para(t),
            ..Cell::default()
        };
        let doc = Doc {
            blocks: vec![Block::Table(Table {
                header_rows: 1,
                rows: vec![
                    vec![cell("Name"), cell("Value")],
                    vec![cell("alpha"), cell("1")],
                ],
                ..Table::default()
            })],
            ..Doc::default()
        };
        assert_eq!(
            write(&doc, &mut Report::default()),
            "Name   Value\n-----  -----\nalpha  1\n"
        );
    }

    #[test]
    fn plain_text_of_a_paragraph_is_its_words() {
        let doc = read("a b");
        let Block::Para(p) = &doc.blocks[0] else {
            panic!()
        };
        assert_eq!(plain_text(&p.inlines), "a b");
    }
}

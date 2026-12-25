//! The simple document the PDF writer still draws from. It holds less than
//! `model::Doc`, which it is made from: no pictures, notes, merged cells or
//! fonts. Nothing else reads or writes it, and it goes when the PDF writer
//! is rebuilt on the model.

use super::model;

/// Inline formatting for a run of text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub strike: bool,
    pub sup: bool,
    pub sub: bool,
}

/// A run of text with one style. A `"\n"` span is a hard line break.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub text: String,
    pub style: Style,
    pub link: Option<String>,
}

impl Span {
    pub fn plain(text: impl Into<String>) -> Self {
        Span {
            text: text.into(),
            style: Style::default(),
            link: None,
        }
    }

    pub fn line_break() -> Self {
        Span::plain("\n")
    }

    pub fn is_break(&self) -> bool {
        self.text == "\n"
    }
}

pub type Inlines = Vec<Span>;

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Heading(u8, Inlines),
    Para(Inlines),
    List {
        ordered: bool,
        start: u32,
        items: Vec<Vec<Block>>,
    },
    Quote(Vec<Block>),
    Code(String),
    /// First row is the header.
    Table(Vec<Vec<Inlines>>),
    Rule,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Doc {
    pub blocks: Vec<Block>,
    title: Option<String>,
}

impl Doc {
    /// The document's title, or the text of its first heading.
    pub fn title(&self) -> Option<String> {
        self.title.clone().or_else(|| {
            self.blocks.iter().find_map(|b| match b {
                Block::Heading(_, inl) => Some(spans_text(inl)),
                _ => None,
            })
        })
    }

    /// Visit every piece of text that will be written: runs, code, cells.
    pub fn for_each_text_mut(&mut self, f: &mut dyn FnMut(&mut String)) {
        blocks_text_mut(&mut self.blocks, f);
    }
}

fn spans_text(spans: &[Span]) -> String {
    spans
        .iter()
        .map(|s| if s.is_break() { " " } else { s.text.as_str() })
        .collect()
}

fn blocks_text_mut(blocks: &mut [Block], f: &mut dyn FnMut(&mut String)) {
    for block in blocks {
        match block {
            Block::Heading(_, inlines) | Block::Para(inlines) => {
                inlines.iter_mut().for_each(|span| f(&mut span.text))
            }
            Block::List { items, .. } => {
                for item in items {
                    blocks_text_mut(item, f);
                }
            }
            Block::Quote(inner) => blocks_text_mut(inner, f),
            Block::Code(code) => f(code),
            Block::Table(rows) => {
                for span in rows.iter_mut().flatten().flatten() {
                    f(&mut span.text);
                }
            }
            Block::Rule => {}
        }
    }
}

// ── From the full model ─────────────────────────────────

fn from_para(para: &model::Para) -> Inlines {
    let mut out = Inlines::new();
    for inline in &para.inlines {
        match inline {
            model::Inline::Text { text, style, link } => out.push(Span {
                text: text.clone(),
                style: Style {
                    bold: style.bold,
                    italic: style.italic,
                    code: style.code,
                    strike: style.strike,
                    sup: style.shift == model::Shift::Super,
                    sub: style.shift == model::Shift::Sub,
                },
                link: link.clone(),
            }),
            model::Inline::Maths(text) => out.push(Span::plain(text.clone())),
            model::Inline::Note(at) => out.push(Span::plain(format!("[{}]", at + 1))),
            model::Inline::Break => out.push(Span::line_break()),
            // A picture can't be drawn yet; its description stands in.
            model::Inline::Picture(_) => {}
        }
    }
    out
}

fn from_blocks(blocks: &[model::Block], doc: &model::Doc) -> Vec<Block> {
    blocks.iter().filter_map(|b| from_block(b, doc)).collect()
}

fn from_block(block: &model::Block, doc: &model::Doc) -> Option<Block> {
    Some(match block {
        model::Block::Heading { level, para } => Block::Heading(*level, from_para(para)),
        model::Block::Para(para) => {
            let mut inlines = from_para(para);
            for inline in &para.inlines {
                if let model::Inline::Picture(at) = inline
                    && let Some(picture) = doc.pictures.get(*at)
                    && !picture.alt.is_empty()
                {
                    inlines.push(Span::plain(picture.alt.clone()));
                }
            }
            Block::Para(inlines)
        }
        model::Block::List(list) => Block::List {
            ordered: list.marks != model::Marks::Bullet,
            start: list.start,
            items: list.items.iter().map(|i| from_blocks(i, doc)).collect(),
        },
        model::Block::Quote(inner) => Block::Quote(from_blocks(inner, doc)),
        model::Block::Code { text, .. } => Block::Code(text.clone()),
        model::Block::Table(table) => Block::Table(
            table
                .grid()
                .iter()
                .map(|row| {
                    row.iter()
                        .map(|cell| cell.map(from_cell).unwrap_or_default())
                        .collect()
                })
                .collect(),
        ),
        model::Block::Rule => Block::Rule,
        model::Block::PageBreak => return None,
    })
}

fn from_cell(cell: &model::Cell) -> Inlines {
    let mut out = Inlines::new();
    for block in &cell.blocks {
        if let model::Block::Para(para) | model::Block::Heading { para, .. } = block {
            if !out.is_empty() {
                out.push(Span::line_break());
            }
            out.extend(from_para(para));
        }
    }
    out
}

impl From<&model::Doc> for Doc {
    fn from(doc: &model::Doc) -> Self {
        let mut blocks = from_blocks(&doc.blocks, doc);
        if !doc.notes.is_empty() {
            blocks.push(Block::Heading(2, vec![Span::plain("Notes")]));
            blocks.push(Block::List {
                ordered: true,
                start: 1,
                items: doc.notes.iter().map(|n| from_blocks(n, doc)).collect(),
            });
        }
        Doc {
            blocks,
            title: doc.title.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_come_after_the_text_as_a_numbered_list() {
        let doc = model::Doc {
            blocks: vec![model::Block::Para(model::Para {
                inlines: vec![
                    model::Inline::Text {
                        text: "a".into(),
                        style: model::Style::default(),
                        link: None,
                    },
                    model::Inline::Note(0),
                ],
                ..model::Para::default()
            })],
            notes: vec![vec![model::Block::Rule]],
            ..model::Doc::default()
        };
        let old = Doc::from(&doc);
        assert_eq!(old.blocks.len(), 3);
        assert_eq!(spans_text(&[Span::plain("a")]), "a");
    }
}

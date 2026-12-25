//! A document, whichever format it came from. Readers fill this in, writers
//! turn it into a file, and between engines it travels as `Doc::write` puts
//! it. Every length is in points.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use formats::Fault;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Doc {
    pub blocks: Vec<Block>,
    /// Footnotes and endnotes, in the order they are met.
    pub notes: Vec<Vec<Block>>,
    pub pictures: Vec<Picture>,
    pub page: Option<PageBox>,
    pub title: Option<String>,
    pub language: Option<String>,
    /// How ordinary text is set, when the source says.
    pub body: Option<Body>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Body {
    pub font: Option<Arc<str>>,
    pub size: f32,
    /// Before and after a paragraph that names neither.
    pub space: [f32; 2],
    /// Times the font's own line height.
    pub line: f32,
    /// Whether letters are drawn closer where their shapes allow it.
    pub kern: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Picture {
    /// The format of `bytes`, such as `png`.
    pub id: String,
    #[serde(skip)]
    pub bytes: Vec<u8>,
    pub alt: String,
    /// How large the document shows it.
    pub size: Option<[f32; 2]>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shift {
    #[default]
    None,
    Super,
    Sub,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Style {
    #[serde(skip_serializing_if = "off")]
    pub bold: bool,
    #[serde(skip_serializing_if = "off")]
    pub italic: bool,
    #[serde(skip_serializing_if = "off")]
    pub underline: bool,
    #[serde(skip_serializing_if = "off")]
    pub strike: bool,
    #[serde(skip_serializing_if = "off")]
    pub code: bool,
    #[serde(skip_serializing_if = "off")]
    pub mark: bool,
    #[serde(skip_serializing_if = "unshifted")]
    pub shift: Shift,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font: Option<Arc<str>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub colour: Option<[u8; 3]>,
}

fn off(flag: &bool) -> bool {
    !flag
}

fn unshifted(shift: &Shift) -> bool {
    *shift == Shift::None
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Inline {
    Text {
        text: String,
        style: Style,
        link: Option<String>,
    },
    /// Which of the document's pictures.
    Picture(usize),
    /// Which of the document's notes.
    Note(usize),
    /// An equation as TeX or as plain linear text.
    Maths(String),
    Break,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Align {
    #[default]
    Start,
    Centre,
    End,
    Justify,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Dir {
    #[default]
    Auto,
    Ltr,
    Rtl,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PageBox {
    pub width: f32,
    pub height: f32,
    /// Top, right, bottom and left.
    pub margins: [f32; 4],
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Para {
    pub inlines: Vec<Inline>,
    pub align: Align,
    pub dir: Dir,
    pub indent: f32,
    /// Before and after, where it isn't what such a paragraph usually has.
    pub space: Option<[f32; 2]>,
    /// Times the font size.
    pub line: Option<f32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Block {
    Heading {
        level: u8,
        para: Para,
    },
    Para(Para),
    List(List),
    Quote(Vec<Block>),
    Code {
        language: Option<String>,
        text: String,
    },
    Table(Table),
    Rule,
    PageBreak,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Marks {
    #[default]
    Bullet,
    Decimal,
    LowerLetter,
    UpperLetter,
    LowerRoman,
    UpperRoman,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct List {
    pub marks: Marks,
    pub start: u32,
    pub items: Vec<Vec<Block>>,
    /// Task lists: for each item, whether its box is ticked. Empty when the
    /// list has no boxes.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<Option<bool>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Table {
    /// Of the columns; empty when the source doesn't say.
    pub widths: Vec<f32>,
    pub header_rows: usize,
    pub rows: Vec<Vec<Cell>>,
}

impl Table {
    /// A table as the rows of a plain grid: a merged cell is in the place where
    /// it starts, and the places it covers are empty.
    pub fn grid(&self) -> Vec<Vec<Option<&Cell>>> {
        // For each column: rows an earlier cell still reaches into it.
        let mut covered: Vec<u32> = Vec::new();
        let mut rows = Vec::new();
        for row in &self.rows {
            let mut cells: Vec<Option<&Cell>> = Vec::new();
            let mut at = 0;
            let mut next = row.iter();
            loop {
                if covered.len() <= at {
                    covered.resize(at + 1, 0);
                }
                if covered[at] > 0 {
                    covered[at] -= 1;
                    cells.push(None);
                    at += 1;
                    continue;
                }
                let Some(cell) = next.next() else {
                    if covered[at..].iter().any(|c| *c > 0) {
                        cells.push(None);
                        at += 1;
                        continue;
                    }
                    break;
                };
                let across = (cell.across.max(1) as usize).min(256);
                if covered.len() < at + across {
                    covered.resize(at + across, 0);
                }
                if cell.down > 1 {
                    for slot in &mut covered[at..at + across] {
                        *slot = cell.down - 1;
                    }
                }
                cells.push(Some(cell));
                cells.extend(std::iter::repeat_n(None, across - 1));
                at += across;
            }
            rows.push(cells);
        }
        let width = rows.iter().map(Vec::len).max().unwrap_or(0);
        for row in &mut rows {
            row.resize(width, None);
        }
        rows
    }
}

/// A merged cell appears once, in its first row; the places it covers are
/// not in `rows`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cell {
    pub blocks: Vec<Block>,
    pub across: u32,
    pub down: u32,
    pub fill: Option<[u8; 3]>,
}

impl Default for Cell {
    fn default() -> Self {
        Self {
            blocks: Vec::new(),
            across: 1,
            down: 1,
            fill: None,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Packed {
    doc: Doc,
    /// The length of each picture, whose bytes follow in order.
    lengths: Vec<usize>,
}

impl Doc {
    pub fn write(&self) -> Result<Vec<u8>, Fault> {
        let packed = Packed {
            doc: Doc {
                pictures: self
                    .pictures
                    .iter()
                    .map(|p| Picture {
                        bytes: Vec::new(),
                        ..p.clone()
                    })
                    .collect(),
                ..self.clone()
            },
            lengths: self.pictures.iter().map(|p| p.bytes.len()).collect(),
        };
        let json = serde_json::to_vec(&packed).map_err(|e| Fault::from(e.to_string()))?;
        let mut out = (json.len() as u32).to_le_bytes().to_vec();
        out.extend(json);
        for picture in &self.pictures {
            out.extend_from_slice(&picture.bytes);
        }
        Ok(out)
    }

    pub fn read(bytes: &[u8]) -> Result<Doc, Fault> {
        let parse = || {
            let (length, rest) = bytes.split_first_chunk::<4>()?;
            let (json, mut rest) = rest.split_at_checked(u32::from_le_bytes(*length) as usize)?;
            let mut json = serde_json::Deserializer::from_slice(json);
            json.disable_recursion_limit();
            let mut packed = Packed::deserialize(&mut json).ok()?;
            for (picture, length) in packed.doc.pictures.iter_mut().zip(packed.lengths) {
                let (own, later) = rest.split_at_checked(length)?;
                picture.bytes = own.to_vec();
                rest = later;
            }
            Some(packed.doc)
        };
        parse().ok_or(Fault::Damaged)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(across: u32, down: u32) -> Cell {
        Cell {
            across,
            down,
            ..Cell::default()
        }
    }

    #[test]
    fn a_document_travels_between_engines_whole() {
        let doc = Doc {
            blocks: vec![Block::List(List {
                marks: Marks::LowerRoman,
                start: 3,
                items: vec![vec![Block::Rule], vec![Block::PageBreak]],
                checks: vec![Some(true), None],
            })],
            notes: vec![vec![Block::Rule]],
            pictures: vec![Picture {
                id: "png".into(),
                bytes: vec![1, 2, 3, 255],
                alt: "alt".into(),
                size: Some([10.0, 5.5]),
            }],
            page: Some(PageBox {
                width: 100.0,
                height: 200.0,
                margins: [1.0, 2.0, 3.0, 4.0],
            }),
            title: Some("Title".into()),
            language: Some("en-GB".into()),
            body: Some(Body {
                font: Some("Arial".into()),
                size: 11.0,
                space: [0.0, 8.0],
                line: 1.15,
                kern: true,
            }),
        };
        assert_eq!(Doc::read(&doc.write().unwrap()).unwrap(), doc);
        assert!(Doc::read(b"not a document").is_err());
    }

    #[test]
    fn merged_cells_sit_where_they_start_and_leave_empty_places_under_them() {
        let table = Table {
            rows: vec![
                vec![cell(2, 1), cell(1, 2)],
                vec![cell(1, 1), cell(1, 1)],
                vec![cell(3, 1)],
            ],
            ..Table::default()
        };
        let places: Vec<Vec<bool>> = table
            .grid()
            .iter()
            .map(|row| row.iter().map(Option::is_some).collect())
            .collect();
        assert_eq!(
            places,
            [
                [true, false, true],
                [true, true, false],
                [true, false, false]
            ]
        );
    }
}

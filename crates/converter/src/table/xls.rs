//! The parts of an XLS file that calamine keeps to itself: the number format
//! of each cell and the widths of columns. An XLS file is a small file
//! system (a compound file) holding a stream of records.

use std::collections::HashMap;
use std::sync::Arc;

use super::xlsx::Widths;

const MAGIC: [u8; 8] = [0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1];
const END_OF_CHAIN: u32 = 0xffff_fffe;
const FREE: u32 = 0xffff_ffff;

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

struct Compound<'a> {
    data: &'a [u8],
    sector: usize,
    fat: Vec<u32>,
}

impl<'a> Compound<'a> {
    fn open(data: &'a [u8]) -> Option<Self> {
        if data.get(..8)? != MAGIC {
            return None;
        }
        let sector = 1usize << u16_at(data, 30)?;
        let mut file = Compound {
            data,
            sector,
            fat: Vec::new(),
        };
        let mut fat_sectors: Vec<u32> = (0..109)
            .filter_map(|i| u32_at(data, 76 + 4 * i))
            .filter(|s| *s != FREE)
            .collect();
        let mut next = u32_at(data, 68)?;
        let mut guard = 0;
        while next != END_OF_CHAIN && next != FREE && guard < 100_000 {
            let body = file.sector_bytes(next)?;
            let per = sector / 4 - 1;
            fat_sectors.extend(
                (0..per)
                    .filter_map(|i| u32_at(body, 4 * i))
                    .filter(|s| *s != FREE),
            );
            next = u32_at(body, per * 4)?;
            guard += 1;
        }
        for s in fat_sectors {
            let body = file.sector_bytes(s)?;
            file.fat
                .extend((0..sector / 4).filter_map(|i| u32_at(body, 4 * i)));
        }
        Some(file)
    }

    fn sector_bytes(&self, n: u32) -> Option<&'a [u8]> {
        let start = (n as usize + 1).checked_mul(self.sector)?;
        self.data.get(start..start + self.sector)
    }

    fn chain(&self, first: u32, limit: usize) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        let mut at = first;
        while at != END_OF_CHAIN && at != FREE {
            out.extend_from_slice(self.sector_bytes(at)?);
            at = *self.fat.get(at as usize)?;
            if out.len() > limit + self.sector {
                return None;
            }
        }
        Some(out)
    }

    /// The stream with this name from the root of the file.
    fn stream(&self, wanted: &str) -> Option<Vec<u8>> {
        let header = self.data;
        let directory = self.chain(u32_at(header, 48)?, 64 << 20)?;
        let entries: Vec<(String, u8, u32, u64)> = directory
            .as_chunks::<128>()
            .0
            .iter()
            .map(|e| {
                let len = (usize::from(u16_at(&e[..], 64).unwrap_or(0)) / 2).saturating_sub(1);
                let name: Vec<u16> = (0..len).filter_map(|i| u16_at(&e[..], 2 * i)).collect();
                (
                    String::from_utf16_lossy(&name),
                    e[66],
                    u32_at(&e[..], 116).unwrap_or(FREE),
                    u64::from(u32_at(&e[..], 120).unwrap_or(0)),
                )
            })
            .collect();
        let (_, _, first, size) = entries
            .iter()
            .find(|(name, kind, ..)| *kind == 2 && name == wanted)?;
        let size = usize::try_from(*size).ok()?;
        let cutoff = u32_at(header, 56)? as usize;
        if size >= cutoff {
            let mut bytes = self.chain(*first, size)?;
            bytes.truncate(size);
            return Some(bytes);
        }
        let (_, _, root_start, root_size) = entries.iter().find(|e| e.1 == 5)?;
        let mut mini = self.chain(*root_start, usize::try_from(*root_size).ok()?)?;
        mini.truncate(usize::try_from(*root_size).ok()?);
        let mini_fat_bytes = self.chain(u32_at(header, 60)?, 16 << 20)?;
        let mini_fat: Vec<u32> = mini_fat_bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| u32::from_le_bytes(*c))
            .collect();
        let piece = 1usize << u16_at(header, 32)?;
        let mut out = Vec::new();
        let mut at = *first;
        while at != END_OF_CHAIN && at != FREE && out.len() < size {
            let start = at as usize * piece;
            out.extend_from_slice(mini.get(start..start + piece)?);
            at = *mini_fat.get(at as usize)?;
        }
        out.truncate(size);
        Some(out)
    }
}

#[derive(Default)]
pub struct SheetScan {
    pub formats: HashMap<(u32, u32), Arc<str>>,
    pub widths: Widths,
    /// A cell with a value has bold or coloured text, a fill, a border or
    /// an alignment.
    pub dressed: bool,
}

/// How a cell format is made up, apart from how it shows numbers.
struct Xf {
    format: u16,
    font: u16,
    /// Borders, fill, alignment: anything but plain.
    plain: bool,
}

/// A font that is more than the plain black one: bold, italic, struck
/// through, underlined or in a colour.
fn font_is_dressed(body: &[u8]) -> Option<bool> {
    let (flags, colour, weight) = (u16_at(body, 2)?, u16_at(body, 4)?, u16_at(body, 6)?);
    let underline = *body.get(10)?;
    Some(
        weight > 400
            || flags & 0b1010 != 0
            || underline != 0
            || !matches!(colour, 0x7fff | 0x40 | 0x08),
    )
}

fn xf_of(body: &[u8]) -> Option<Xf> {
    let alignment = *body.get(6)?;
    let borders = u16_at(body, 10)?;
    let fill = u32_at(body, 14)? >> 26;
    let plain = alignment & 0b0000_1111 == 0
        && (alignment >> 4) & 7 == 2
        && *body.get(7)? == 0
        && *body.get(8)? & 0b0001_1111 == 0
        && borders == 0
        && fill == 0;
    Some(Xf {
        format: u16_at(body, 2)?,
        font: u16_at(body, 0)?,
        plain,
    })
}

pub type Scan = HashMap<String, SheetScan>;

/// What Excel 97 and later call the formats that have an id of their own.
fn built_in(id: u16) -> Option<&'static str> {
    Some(match id {
        1 => "0",
        2 => "0.00",
        3 => "#,##0",
        4 => "#,##0.00",
        9 => "0%",
        10 => "0.00%",
        11 => "0.00E+00",
        12 => "# ?/?",
        13 => "# ??/??",
        14 => "mm-dd-yy",
        15 => "d-mmm-yy",
        16 => "d-mmm",
        17 => "mmm-yy",
        18 => "h:mm AM/PM",
        19 => "h:mm:ss AM/PM",
        20 => "h:mm",
        21 => "h:mm:ss",
        22 => "m/d/yy h:mm",
        37 => "#,##0 ;(#,##0)",
        38 => "#,##0 ;[Red](#,##0)",
        39 => "#,##0.00;(#,##0.00)",
        40 => "#,##0.00;[Red](#,##0.00)",
        45 => "mm:ss",
        46 => "[h]:mm:ss",
        47 => "mmss.0",
        48 => "##0.0E+0",
        49 => "@",
        _ => return None,
    })
}

/// A string in a BIFF record: length, flags, then 8 or 16 bits a letter.
fn string(data: &[u8], at: usize, wide_length: bool) -> Option<String> {
    let (length, flags_at) = if wide_length {
        (usize::from(u16_at(data, at)?), at + 2)
    } else {
        (usize::from(*data.get(at)?), at + 1)
    };
    let flags = *data.get(flags_at)?;
    let mut text_at = flags_at + 1;
    if flags & 0x08 != 0 {
        text_at += 2;
    }
    if flags & 0x04 != 0 {
        text_at += 4;
    }
    if flags & 1 == 0 {
        let bytes = data.get(text_at..text_at + length)?;
        Some(bytes.iter().map(|b| char::from(*b)).collect())
    } else {
        let bytes = data.get(text_at..text_at + 2 * length)?;
        let units: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        Some(String::from_utf16_lossy(&units))
    }
}

struct Records<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Iterator for Records<'a> {
    type Item = (u16, &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        let id = u16_at(self.data, self.at)?;
        let len = usize::from(u16_at(self.data, self.at + 2)?);
        let body = self.data.get(self.at + 4..self.at + 4 + len)?;
        self.at += 4 + len;
        Some((id, body))
    }
}

/// None for a file this cannot read: older than Excel 97, or damaged.
pub fn scan(input: &[u8]) -> Option<Scan> {
    let file = Compound::open(input)?;
    let book = file.stream("Workbook")?;
    let mut formats: HashMap<u16, String> = HashMap::new();
    let mut xfs: Vec<Xf> = Vec::new();
    let mut fonts: Vec<bool> = Vec::new();
    let mut sheets: Vec<(String, usize)> = Vec::new();
    for (id, body) in (Records { data: &book, at: 0 }) {
        match id {
            0x0809 if u16_at(body, 0)? != 0x0600 => return None,
            0x041e => {
                formats.insert(u16_at(body, 0)?, string(body, 2, true)?);
            }
            0x0031 => fonts.push(font_is_dressed(body)?),
            0x00e0 => xfs.push(xf_of(body)?),
            0x0085 => sheets.push((string(body, 6, false)?, u32_at(body, 0)? as usize)),
            0x000a => break,
            _ => {}
        }
    }
    let mut interned: HashMap<u16, Option<Arc<str>>> = HashMap::new();
    // Font number 4 does not exist, so the ones after it are a step ahead.
    let font_dressed = |font: u16| {
        let at = if font > 4 { font - 1 } else { font };
        fonts.get(usize::from(at)).copied().unwrap_or(false)
    };
    let dressed = |xf: u16| {
        xfs.get(usize::from(xf))
            .is_some_and(|x| !x.plain || font_dressed(x.font))
    };
    let mut code_of_xf = |xf: u16| -> Option<Arc<str>> {
        let id = xfs.get(usize::from(xf))?.format;
        interned
            .entry(id)
            .or_insert_with(|| {
                let code = formats
                    .get(&id)
                    .map(String::as_str)
                    .or_else(|| built_in(id));
                code.filter(|c| *c != "General").map(Arc::from)
            })
            .clone()
    };
    let mut scan = Scan::new();
    for (name, start) in sheets {
        let mut sheet = SheetScan::default();
        let mut depth = 0;
        for (id, body) in (Records {
            data: &book,
            at: start,
        }) {
            let mut cell = |sheet: &mut SheetScan, row: u16, col: u16, xf: u16| {
                sheet.dressed |= dressed(xf);
                if let Some(code) = code_of_xf(xf) {
                    sheet.formats.insert((u32::from(row), u32::from(col)), code);
                }
            };
            match id {
                0x0809 => depth += 1,
                0x000a => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                0x0203 | 0x027e | 0x0006 if depth == 1 => {
                    cell(
                        &mut sheet,
                        u16_at(body, 0)?,
                        u16_at(body, 2)?,
                        u16_at(body, 4)?,
                    );
                }
                // Text, truth values and errors have no number format to keep, but
                // may be dressed.
                0x00fd | 0x0204 | 0x00d6 | 0x0205 if depth == 1 => {
                    sheet.dressed |= dressed(u16_at(body, 4)?);
                }
                0x00bd if depth == 1 => {
                    let (row, first) = (u16_at(body, 0)?, u16_at(body, 2)?);
                    let count = (body.len().checked_sub(6)?) / 6;
                    for i in 0..count {
                        let xf = u16_at(body, 4 + 6 * i)?;
                        cell(&mut sheet, row, first + i as u16, xf);
                    }
                }
                0x007d if depth == 1 => {
                    let (first, last, width) =
                        (u16_at(body, 0)?, u16_at(body, 2)?, u16_at(body, 4)?);
                    if width > 0 {
                        sheet.widths.push((
                            u32::from(first),
                            u32::from(last),
                            f32::from(width) / 256.0,
                        ));
                    }
                }
                _ => {}
            }
        }
        scan.insert(name, sheet);
    }
    Some(scan)
}

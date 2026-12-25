//! How a picture travels between engines: its pixels as they were decoded,
//! and what its numbers mean.

use std::borrow::Cow;
use std::io;

use crate::Fault;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    Eight,
    /// Little-endian.
    Sixteen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Colour<'a> {
    Srgb,
    Icc(&'a [u8]),
    /// Code points from ITU-T H.273.
    Cicp {
        primaries: u8,
        transfer: u8,
        matrix: u8,
        full: bool,
    },
}

/// One whole picture of an animation, already composed.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame<'a> {
    pub millis: u32,
    /// Red, green, blue and straight alpha, row by row.
    pub pixels: Cow<'a, [u8]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Raw<'a> {
    pub width: u32,
    pub height: u32,
    pub depth: Depth,
    pub colour: Colour<'a>,
    pub exif: Cow<'a, [u8]>,
    /// From a format that already gave up exact pixels to stay small.
    pub approximate: bool,
    /// How often an animation plays; 0 for ever.
    pub loops: u32,
    pub frames: Vec<Frame<'a>>,
}

const MAGIC: &[u8; 8] = b"TFRAW\0\0\x01";
const HEAD: usize = 44;
/// More than this doesn't fit in a browser tab beside its copy.
const MOST_PIXEL_BYTES: u64 = 1 << 30;

impl Raw<'_> {
    pub fn write(&self, out: &mut dyn io::Write) -> io::Result<()> {
        let mut head = Vec::with_capacity(HEAD);
        head.extend_from_slice(MAGIC);
        head.extend(self.width.to_le_bytes());
        head.extend(self.height.to_le_bytes());
        let (kind, points, icc): (u8, [u8; 4], &[u8]) = match self.colour {
            Colour::Srgb => (0, [0; 4], &[]),
            Colour::Icc(icc) => (1, [0; 4], icc),
            Colour::Cicp {
                primaries,
                transfer,
                matrix,
                full,
            } => (2, [primaries, transfer, matrix, full as u8], &[]),
        };
        let depth = if self.depth == Depth::Eight { 8 } else { 16 };
        head.extend([depth, kind, self.approximate as u8, 0]);
        head.extend(points);
        head.extend((icc.len() as u32).to_le_bytes());
        head.extend((self.exif.len() as u32).to_le_bytes());
        head.extend(self.loops.to_le_bytes());
        head.extend((self.frames.len() as u32).to_le_bytes());
        head.resize(HEAD, 0);
        out.write_all(&head)?;
        out.write_all(icc)?;
        out.write_all(&self.exif)?;
        for frame in &self.frames {
            out.write_all(&frame.millis.to_le_bytes())?;
            out.write_all(&frame.pixels)?;
        }
        Ok(())
    }

    pub fn read(bytes: &[u8]) -> Result<Raw<'_>, Fault> {
        parse(bytes).ok_or(Fault::Damaged)
    }
}

fn take<'a>(rest: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    let (now, later) = rest.split_at_checked(n)?;
    *rest = later;
    Some(now)
}

fn number(rest: &mut &[u8]) -> Option<u32> {
    take(rest, 4)?.try_into().ok().map(u32::from_le_bytes)
}

fn parse(bytes: &[u8]) -> Option<Raw<'_>> {
    let (mut head, mut rest) = bytes.split_at_checked(HEAD)?;
    if take(&mut head, 8)? != MAGIC {
        return None;
    }
    let (width, height) = (number(&mut head)?, number(&mut head)?);
    let [depth, kind, approximate, _] = take(&mut head, 4)?.try_into().ok()?;
    let [primaries, transfer, matrix, full]: [u8; 4] = take(&mut head, 4)?.try_into().ok()?;
    let (icc, exif) = (number(&mut head)? as usize, number(&mut head)? as usize);
    let (loops, frames) = (number(&mut head)?, number(&mut head)?);

    let icc = take(&mut rest, icc)?;
    let exif = take(&mut rest, exif)?;
    let (depth, wide) = match depth {
        8 => (Depth::Eight, 4),
        16 => (Depth::Sixteen, 8),
        _ => return None,
    };
    let size = width as u64 * height as u64 * wide;
    if size == 0 || size > MOST_PIXEL_BYTES {
        return None;
    }
    let mut pictures = Vec::new();
    for _ in 0..frames {
        pictures.push(Frame {
            millis: number(&mut rest)?,
            pixels: Cow::Borrowed(take(&mut rest, size as usize)?),
        });
    }
    if pictures.is_empty() {
        return None;
    }
    Some(Raw {
        width,
        height,
        depth,
        colour: match kind {
            0 => Colour::Srgb,
            1 => Colour::Icc(icc),
            2 => Colour::Cicp {
                primaries,
                transfer,
                matrix,
                full: full != 0,
            },
            _ => return None,
        },
        exif: Cow::Borrowed(exif),
        approximate: approximate != 0,
        loops,
        frames: pictures,
    })
}

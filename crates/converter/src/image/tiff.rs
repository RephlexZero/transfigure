//! TIFFs: the kinds that the usual reader refuses, and a writer that marks
//! transparency, compresses, and keeps photo details.

use std::io::{Cursor, Write};

use formats::Fault;
use image::{DynamicImage, GrayAlphaImage, ImageBuffer, RgbImage, RgbaImage};
use tiff::{
    decoder::{Decoder, DecodingResult, Limits},
    tags::Tag,
};

use super::photo::{self, Entry};
use super::picture::srgb_curve;

pub enum Read {
    Picture(DynamicImage),
    /// Amounts of four inks, 0 for none.
    Ink(u32, u32, Vec<u8>),
}

const GREY_FROM_WHITE: u16 = 0;
const GREY: u16 = 1;
const RGB: u16 = 2;
const PALETTE: u16 = 3;
const INK: u16 = 5;
const LAB: u16 = 8;
const ICC_LAB: u16 = 9;

struct Samples {
    data: Vec<u16>,
    /// 255 or 65535.
    top: u16,
    each: usize,
    /// Samples of one kind follow each other, not those of one pixel.
    planar: bool,
    count: usize,
}

impl Samples {
    fn at(&self, pixel: usize, sample: usize) -> u16 {
        if self.planar {
            self.data[sample * self.count + pixel]
        } else {
            self.data[pixel * self.each + sample]
        }
    }

    fn eight(&self, pixel: usize, sample: usize) -> u8 {
        let v = self.at(pixel, sample);
        if self.top == 255 {
            v as u8
        } else {
            ((v as u32 * 255 + 32_767) / 65_535) as u8
        }
    }
}

/// `None` for the kinds that the usual reader handles.
pub fn read_unusual(input: &[u8]) -> Result<Option<Read>, Fault> {
    let number = |tag: u16| photo::tiff_number(input, tag);
    let Some(kind) = number(262) else {
        return Ok(None);
    };
    let kind = kind as u16;
    let samples = number(277).unwrap_or(1) as usize;
    let planar = number(284) == Some(2) && samples > 1;
    let unusual = match kind {
        PALETTE | LAB | ICC_LAB | INK => true,
        GREY_FROM_WHITE | GREY => samples > 1,
        RGB => planar,
        _ => false,
    };
    if !unusual {
        return Ok(None);
    }
    let mut data = input.to_vec();
    // The reader gives back the samples of kinds it knows, so ask for those.
    let known = match kind {
        PALETTE | GREY_FROM_WHITE => GREY,
        LAB | ICC_LAB => RGB,
        other => other,
    };
    photo::set_tiff_number(&mut data, 262, known);

    let refused = |e: tiff::TiffError| Fault::from(reason(&e));
    let mut decoder = Decoder::new(Cursor::new(&data))
        .map_err(refused)?
        .with_limits(Limits::unlimited());
    let (w, h) = decoder.dimensions().map_err(refused)?;
    let count = w as usize * h as usize;
    if count as u64 * samples as u64 > 1 << 30 {
        return Err(Fault::TooBig);
    }
    let bits = decoder.colortype().map_err(refused)?.bit_depth();
    let extra = decoder
        .find_tag_unsigned_vec::<u16>(Tag::ExtraSamples)
        .ok()
        .flatten()
        .unwrap_or_default();
    let mut result = DecodingResult::U8(Vec::new());
    decoder.read_image_to_buffer(&mut result).map_err(refused)?;
    let (values, top) = match result {
        DecodingResult::U8(v) if bits == 8 => (v.into_iter().map(u16::from).collect(), 255),
        DecodingResult::U8(v) if bits < 8 => (unpack(&v, bits, w as usize * samples, h), 255),
        DecodingResult::U16(v) => (v, u16::MAX),
        _ => return Err(Fault::refused("an unusual kind of TIFF")),
    };
    let s = Samples {
        data: values,
        top,
        each: samples,
        planar,
        count,
    };
    if s.data.len() < count * samples {
        return Err(Fault::Truncated { kept: 0.0 });
    }
    if kind == INK {
        let ink = (0..count)
            .flat_map(|i| [0, 1, 2, 3].map(|c| s.eight(i, c)))
            .collect();
        return Ok(Some(Read::Ink(w, h, ink)));
    }

    let colours = if matches!(kind, PALETTE | GREY | GREY_FROM_WHITE) {
        1
    } else {
        3
    };
    let alpha = (samples > colours && matches!(extra.first(), Some(1 | 2))).then_some(colours);
    let see = |i: usize| alpha.map_or(255, |a| s.eight(i, a));
    let table: Vec<u16>;
    let s = &s;
    let shade: Box<dyn Fn(usize) -> [u8; 3]> = match kind {
        PALETTE => {
            table = decoder
                .get_tag_u16_vec(Tag::ColorMap)
                .map_err(|_| Fault::Damaged)?;
            let size = table.len() / 3;
            // Some old programs wrote 8-bit colours into the 16-bit table.
            let wide = table.iter().any(|v| *v > 255);
            let table = &table;
            Box::new(move |i| {
                let at = s.at(i, 0) as usize;
                [0, 1, 2].map(|c| match table.get(c * size + at) {
                    Some(v) if at < size && wide => (v / 257) as u8,
                    Some(v) if at < size => *v as u8,
                    _ => 0,
                })
            })
        }
        LAB | ICC_LAB => Box::new(|i| {
            let scale = if s.top == 255 { 255.0 } else { 65_280.0 };
            let l = s.at(i, 0) as f32 / if kind == LAB { s.top as f32 } else { scale } * 100.0;
            let unit = if s.top == 255 { 1.0 } else { 256.0 };
            let [a, b] = [s.at(i, 1), s.at(i, 2)].map(|v| match (kind, s.top) {
                (LAB, 255) => v as u8 as i8 as f32,
                (LAB, _) => v as i16 as f32 / unit,
                _ => v as f32 / unit - 128.0,
            });
            lab_to_srgb(l, a, b)
        }),
        GREY | GREY_FROM_WHITE => Box::new(|i| {
            let v = s.eight(i, 0);
            [if kind == GREY { v } else { 255 - v }; 3]
        }),
        _ if s.top == u16::MAX => {
            let deep = |i: usize| {
                let v = [0, 1, 2].map(|c| s.at(i, c));
                [v[0], v[1], v[2], alpha.map_or(u16::MAX, |a| s.at(i, a))]
            };
            let pixels = (0..count).flat_map(deep).collect();
            return Ok(ImageBuffer::from_raw(w, h, pixels)
                .map(|img| Read::Picture(DynamicImage::ImageRgba16(img))));
        }
        _ => Box::new(|i| [0, 1, 2].map(|c| s.eight(i, c))),
    };
    // 1 stands for colours that are already multiplied by the transparency.
    let multiplied = extra.first() == Some(&1);
    let pixel = |i: usize| {
        let (rgb, a) = (shade(i), see(i));
        match a {
            1..=254 if multiplied => rgb.map(|v| (v as u32 * 255 / a as u32).min(255) as u8),
            _ => rgb,
        }
    };
    let picture = match (colours, alpha.is_some()) {
        (1, true) if kind != PALETTE => {
            let pixels = (0..count).flat_map(|i| [pixel(i)[0], see(i)]).collect();
            GrayAlphaImage::from_raw(w, h, pixels).map(DynamicImage::ImageLumaA8)
        }
        (_, true) => {
            let pixels = (0..count)
                .flat_map(|i| {
                    let [r, g, b] = pixel(i);
                    [r, g, b, see(i)]
                })
                .collect();
            RgbaImage::from_raw(w, h, pixels).map(DynamicImage::ImageRgba8)
        }
        _ => RgbImage::from_raw(w, h, (0..count).flat_map(pixel).collect())
            .map(DynamicImage::ImageRgb8),
    };
    picture
        .map(|p| Some(Read::Picture(p)))
        .ok_or(Fault::Damaged)
}

/// Samples of less than a byte, in rows that start on a whole one.
fn unpack(packed: &[u8], bits: u8, across: usize, rows: u32) -> Vec<u16> {
    let bits = bits as usize;
    let stride = (across * bits).div_ceil(8);
    let mask = (1u8 << bits) - 1;
    let mut out = Vec::with_capacity(across * rows as usize);
    for row in packed.chunks(stride.max(1)).take(rows as usize) {
        out.extend((0..across).map_while(|i| {
            let byte = row.get(i * bits / 8)?;
            Some((byte >> (8 - bits - i * bits % 8) & mask) as u16)
        }));
    }
    out
}

/// Lab under D50, as TIFF and Photoshop have it.
fn lab_to_srgb(l: f32, a: f32, b: f32) -> [u8; 3] {
    let fy = (l + 16.0) / 116.0;
    let curve = |t: f32| {
        if t > 6.0 / 29.0 {
            t * t * t
        } else {
            (t - 16.0 / 116.0) / 7.787
        }
    };
    let x = 0.964_22 * curve(fy + a / 500.0);
    let y = curve(fy);
    let z = 0.825_21 * curve(fy - b / 200.0);
    [
        3.133_856 * x - 1.616_867 * y - 0.490_615 * z,
        -0.978_768 * x + 1.916_142 * y + 0.033_454 * z,
        0.071_945 * x - 0.228_991 * y + 1.405_243 * z,
    ]
    .map(|v| (srgb_curve(v.clamp(0.0, 1.0)) * 255.0).round() as u8)
}

/// What a TIFF is that can't be read, in words.
pub fn reason(e: &tiff::TiffError) -> String {
    super::decode::plain_words("tiff", &e.to_string(), true)
}

const ROWS: usize = 64;

/// Compressed, with the difference to the left neighbour stored (predictor
/// 2), which suits photos and artwork alike.
pub fn write(img: &DynamicImage, details: Option<&[u8]>) -> Result<Vec<u8>, Fault> {
    let (w, h) = (img.width(), img.height());
    let deep = super::picture::is_16bit(img);
    let each = img.color().channel_count() as usize;
    let step = if deep { each * 2 } else { each };
    let across = w as usize * step;
    let mut out = b"II*\0\0\0\0\0".to_vec();
    let (mut starts, mut sizes) = (Vec::new(), Vec::new());
    for strip in img.as_bytes().chunks(across * ROWS) {
        let mut zip = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        let mut line = vec![0; across];
        for row in strip.chunks(across) {
            line[..step].copy_from_slice(&row[..step]);
            for i in (step..across).step_by(if deep { 2 } else { 1 }) {
                if deep {
                    let v = u16::from_ne_bytes([row[i], row[i + 1]]);
                    let left = u16::from_ne_bytes([row[i - step], row[i - step + 1]]);
                    line[i..i + 2].copy_from_slice(&v.wrapping_sub(left).to_ne_bytes());
                } else {
                    line[i] = row[i].wrapping_sub(row[i - step]);
                }
            }
            zip.write_all(&line).map_err(crate::io::unreadable)?;
        }
        let strip = zip.finish().map_err(crate::io::unreadable)?;
        starts.push(out.len() as u32);
        sizes.push(strip.len() as u32);
        out.extend(&strip);
        if out.len() % 2 == 1 {
            out.push(0);
        }
    }
    if out.len() > u32::MAX as usize - (1 << 20) {
        return Err(Fault::TooBig);
    }

    let kind = if each <= 2 { GREY } else { RGB };
    let bits = vec![if deep { 16 } else { 8 }; each];
    let mut entries = vec![
        Entry::longs(256, &[w]),
        Entry::longs(257, &[h]),
        Entry::shorts(258, &bits),
        Entry::shorts(259, &[8]),
        Entry::shorts(262, &[kind]),
        Entry::longs(273, &starts),
        Entry::shorts(277, &[each as u16]),
        Entry::longs(278, &[ROWS as u32]),
        Entry::longs(279, &sizes),
        Entry::shorts(317, &[2]),
    ];
    if each.is_multiple_of(2) {
        // Transparency that isn't multiplied into the colours.
        entries.push(Entry::shorts(338, &[2]));
    }
    let at = out.len() as u32;
    out[4..8].copy_from_slice(&at.to_le_bytes());
    photo::write_with_details(&mut out, entries, details);
    Ok(out)
}

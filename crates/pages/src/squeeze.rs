//! Pictures no finer than the paper shows them. Everything else in the
//! document stays as it is.

use std::collections::{HashMap, HashSet};
use std::io::Cursor;

use image::{DynamicImage, GrayImage, ImageFormat, ImageReader, Limits, RgbImage, imageops};
use jpeg_encoder::{ColorType, Encoder};
use lopdf::content::Content;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};

use crate::open::{dict, list, value, whole};

/// Smaller than this, and a picture is a line or a bullet.
const LEAST_PIXELS: u32 = 4096;
const DEEPEST_FORM: u8 = 8;
/// More, and decoding it would take more memory than there is.
const MOST_BYTES: u64 = 512 << 20;
/// A drawing or a screenshot with this few colours packs better as it is, and
/// a JPEG would leave smudges around its letters.
const FEW_COLOURS: usize = 256;

type Matrix = [f64; 6];

fn times(a: Matrix, b: Matrix) -> Matrix {
    [
        a[0] * b[0] + a[1] * b[2],
        a[0] * b[1] + a[1] * b[3],
        a[2] * b[0] + a[3] * b[2],
        a[2] * b[1] + a[3] * b[3],
        a[4] * b[0] + a[5] * b[2] + b[4],
        a[4] * b[1] + a[5] * b[3] + b[5],
    ]
}

fn matrix(of: &[Object]) -> Option<Matrix> {
    let all: Vec<f64> = of.iter().filter_map(|o| o.as_float_f64().ok()).collect();
    all.try_into().ok()
}

#[derive(Default)]
struct Shown {
    /// The largest size each picture is drawn at, in points.
    sizes: HashMap<ObjectId, (f64, f64)>,
    /// Drawings within drawings that were followed.
    followed: HashSet<ObjectId>,
}

impl Shown {
    fn look(&mut self, doc: &Document, data: &[u8], resources: &Dictionary, at: Matrix, depth: u8) {
        let Ok(content) = Content::decode(data) else {
            return;
        };
        let Some(objects) = dict(doc, resources, b"XObject") else {
            return;
        };
        let mut now = at;
        let mut kept = Vec::new();
        for op in &content.operations {
            match op.operator.as_str() {
                "q" => kept.push(now),
                "Q" => now = kept.pop().unwrap_or(now),
                "cm" => now = matrix(&op.operands).map_or(now, |m| times(m, now)),
                "Do" => {
                    let name = op.operands.first().and_then(|n| n.as_name().ok());
                    let id = name.and_then(|n| objects.get(n).ok()?.as_reference().ok());
                    let Some(id) = id else { continue };
                    let Ok(stream) = doc.get_object(id).and_then(Object::as_stream) else {
                        continue;
                    };
                    match stream.dict.get(b"Subtype").and_then(Object::as_name) {
                        Ok(b"Image") => {
                            let size = self.sizes.entry(id).or_default();
                            size.0 = size.0.max(now[0].hypot(now[1]));
                            size.1 = size.1.max(now[2].hypot(now[3]));
                        }
                        Ok(b"Form") if depth < DEEPEST_FORM => {
                            self.followed.insert(id);
                            let own = list(doc, &stream.dict, b"Matrix").and_then(|m| matrix(m));
                            let at = own.map_or(now, |m| times(m, now));
                            let inside = dict(doc, &stream.dict, b"Resources").unwrap_or(resources);
                            if let Ok(data) = stream.get_plain_content() {
                                self.look(doc, &data, inside, at, depth + 1);
                            }
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }
}

/// Pictures that are drawn where nobody looked: in patterns, in letters and in
/// what forms show. How large they come out isn't known.
fn elsewhere(doc: &Document, shown: &Shown) -> HashSet<ObjectId> {
    let mut found = HashSet::new();
    for (id, object) in &doc.objects {
        let of = match object {
            Object::Stream(s) => &s.dict,
            Object::Dictionary(d) => d,
            _ => continue,
        };
        let kind = of.get(b"Subtype").and_then(Object::as_name).ok();
        let looked = shown.followed.contains(id) || of.get_type().is_ok_and(|t| t == b"Page");
        let draws = kind == Some(b"Form") || kind == Some(b"Type3") || of.has(b"PatternType");
        if looked || !draws {
            continue;
        }
        let objects = dict(doc, of, b"Resources").and_then(|r| dict(doc, r, b"XObject"));
        let ids = objects.into_iter().flat_map(|o| o.iter());
        found.extend(ids.filter_map(|(_, o)| o.as_reference().ok()));
    }
    found
}

/// How many numbers a dot has, for the kinds of colour that a JPEG can hold as
/// they are.
fn channels(doc: &Document, of: &Dictionary) -> Option<u8> {
    match value(doc, of, b"ColorSpace")? {
        Object::Name(name) => match &name[..] {
            b"DeviceRGB" => Some(3),
            b"DeviceGray" => Some(1),
            _ => None,
        },
        Object::Array(all) => {
            if all.first()?.as_name().ok()? != b"ICCBased" {
                return None;
            }
            let profile = doc.dereference(all.get(1)?).ok()?.1.as_stream().ok()?;
            match value(doc, &profile.dict, b"N")?.as_i64().ok()? {
                3 => Some(3),
                1 => Some(1),
                _ => None,
            }
        }
        _ => None,
    }
}

fn few_colours(pixels: &[u8], channels: u8) -> bool {
    let mut seen = HashSet::new();
    let mut dots = pixels.chunks_exact(usize::from(channels));
    dots.all(|dot| seen.contains(dot) || (seen.len() < FEW_COLOURS && seen.insert(dot)))
}

fn decoded(doc: &Document, picture: &Stream) -> Option<(DynamicImage, u8)> {
    let of = &picture.dict;
    let number = |key: &[u8]| u32::try_from(value(doc, of, key)?.as_i64().ok()?).ok();
    let (w, h) = (number(b"Width")?, number(b"Height")?);
    let masked = value(doc, of, b"SMask").and_then(|m| m.as_stream().ok());
    if number(b"BitsPerComponent")? != 8
        || w.checked_mul(h)? < LEAST_PIXELS
        || [&b"Decode"[..], b"Mask", b"Alternates"]
            .iter()
            .any(|k| of.has(k))
        || masked.is_some_and(|m| m.dict.has(b"Matte"))
    {
        return None;
    }
    let channels = channels(doc, of)?;
    let picture = match picture.filters().ok()?[..] {
        [b"DCTDecode"] => {
            let mut reader = ImageReader::new(Cursor::new(&picture.content));
            reader.set_format(ImageFormat::Jpeg);
            let mut limits = Limits::default();
            limits.max_alloc = Some(MOST_BYTES);
            reader.limits(limits);
            let made = reader.decode().ok()?;
            let same = made.color().channel_count() == channels;
            Some(made).filter(|m| same && (m.width(), m.height()) == (w, h))?
        }
        [b"FlateDecode"] => {
            let size = usize::try_from(u64::from(w) * u64::from(h) * u64::from(channels)).ok()?;
            let mut pixels = picture.get_plain_content_with_limit(size + 64).ok()?;
            pixels.truncate(size);
            if few_colours(&pixels, channels) {
                return None;
            }
            match channels {
                3 => RgbImage::from_raw(w, h, pixels)?.into(),
                _ => GrayImage::from_raw(w, h, pixels)?.into(),
            }
        }
        _ => return None,
    };
    Some((picture, channels))
}

/// The picture again, if that saves a tenth of it or more.
fn smaller(
    doc: &Document,
    picture: &Stream,
    shown: (f64, f64),
    dpi: f64,
    quality: u8,
) -> Option<(Vec<u8>, u16, u16)> {
    let (pixels, channels) = decoded(doc, picture)?;
    let (w, h) = (f64::from(pixels.width()), f64::from(pixels.height()));
    let share = (shown.0 / 72.0 * dpi / w).max(shown.1 / 72.0 * dpi / h);
    let to = |side: f64| ((side * share).ceil() as u32).max(1);
    let pixels = match share < 0.85 {
        true => pixels.resize_exact(to(w), to(h), imageops::FilterType::CatmullRom),
        false => pixels,
    };
    let sides = (
        pixels.width().try_into().ok()?,
        pixels.height().try_into().ok()?,
    );
    let mut made = Vec::new();
    let mut encoder = Encoder::new(&mut made, quality);
    encoder.set_progressive(true);
    encoder.set_optimized_huffman_tables(true);
    match channels {
        3 => encoder.encode(pixels.to_rgb8().as_raw(), sides.0, sides.1, ColorType::Rgb),
        _ => encoder.encode(
            pixels.to_luma8().as_raw(),
            sides.0,
            sides.1,
            ColorType::Luma,
        ),
    }
    .ok()?;
    (made.len() * 10 < picture.content.len() * 9).then_some((made, sides.0, sides.1))
}

pub fn squeeze(doc: &mut Document, dpi: f64, quality: u8) {
    let mut shown = Shown::default();
    let pages: Vec<ObjectId> = doc.page_iter().collect();
    for page in pages {
        let Ok(whole) = whole(doc, page) else {
            continue;
        };
        let Some(resources) = dict(doc, &whole, b"Resources") else {
            continue;
        };
        let unit = value(doc, &whole, b"UserUnit").and_then(|u| u.as_float_f64().ok());
        let unit = unit.unwrap_or(1.0);
        let data = doc.get_page_content(page);
        let at = [unit, 0.0, 0.0, unit, 0.0, 0.0];
        shown.look(doc, &data, resources, at, 0);
    }
    let elsewhere = elsewhere(doc, &shown);
    let mut sizes: Vec<_> = shown.sizes.into_iter().collect();
    sizes.sort_unstable_by_key(|(id, _)| *id);
    for (id, size) in sizes {
        if elsewhere.contains(&id) {
            continue;
        }
        let picture = doc.get_object(id).and_then(Object::as_stream).ok();
        let Some((made, w, h)) = picture.and_then(|p| smaller(doc, p, size, dpi, quality)) else {
            continue;
        };
        if let Ok(picture) = doc.get_object_mut(id).and_then(Object::as_stream_mut) {
            picture.dict.set("Width", i64::from(w));
            picture.dict.set("Height", i64::from(h));
            picture.dict.set("Filter", "DCTDecode");
            picture.dict.remove(b"DecodeParms");
            picture.set_content(made);
            picture.allows_compression = false;
        }
    }
}

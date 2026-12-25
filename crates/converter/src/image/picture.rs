//! A picture on its way through: upright, in sRGB, with what is known about
//! it.

use std::borrow::Cow;
use std::io;

use formats::{Code, Colour, Depth, Details, Fault, Frame, Note, Raw};
use image::{DynamicImage, ImageBuffer, RgbImage, RgbaImage, metadata::Orientation};

use super::hdr::{self, Curve};
use super::{colour, photo};

/// The pixels of an animation may take this much memory.
pub const MOST_MOVING_BYTES: u64 = 512 << 20;

pub struct Moment {
    pub millis: u32,
    pub image: RgbaImage,
}

pub struct Picture {
    /// Upright and in sRGB.
    pub image: DynamicImage,
    /// How long it stays, when more follows.
    pub millis: u32,
    /// The rest of an animation.
    pub rest: Vec<Moment>,
    /// How often an animation plays; 0 for ever.
    pub plays: u32,
    /// What was done to the stored pixels to make them upright.
    pub turned: Option<Orientation>,
    /// True when the pixels were scaled down, so that they no longer match
    /// the original data.
    pub resized: bool,
    /// The photo details that outputs may hold.
    pub details: Option<Vec<u8>>,
    /// The profile the pixels were converted from, for uses that take the
    /// original data instead.
    pub icc: Option<Vec<u8>>,
    /// The source had already given up exact pixels.
    pub approximate: bool,
    pub notes: Vec<Note>,
}

impl From<DynamicImage> for Picture {
    fn from(image: DynamicImage) -> Self {
        Self {
            image: drop_opaque_alpha(image),
            millis: 0,
            rest: Vec::new(),
            plays: 1,
            turned: None,
            resized: false,
            details: None,
            icc: None,
            approximate: false,
            notes: Vec::new(),
        }
    }
}

impl Picture {
    /// Pixels another engine decoded, with their colours still to be sorted
    /// out.
    pub fn from_raw(mut data: Vec<u8>, details: Details) -> Result<Self, Fault> {
        let raw = Raw::read(&data)?;
        let (w, h, deep) = (raw.width, raw.height, raw.depth == Depth::Sixteen);
        let (approximate, plays) = (raw.approximate, raw.loops);
        let exif = raw.exif.to_vec();
        let (icc, points) = match raw.colour {
            Colour::Srgb => (None, None),
            Colour::Icc(icc) => (Some(icc.to_vec()), None),
            Colour::Cicp {
                primaries,
                transfer,
                ..
            } => (None, Some((primaries, transfer))),
        };
        let times: Vec<u32> = raw.frames.iter().map(|f| f.millis).collect();
        let size = raw.frames[0].pixels.len();
        let mut rest = Vec::new();
        for frame in &raw.frames[1..] {
            let pixels = match raw.depth {
                Depth::Eight => frame.pixels.to_vec(),
                Depth::Sixteen => return Err(Fault::Damaged),
            };
            let image = RgbaImage::from_raw(w, h, pixels).ok_or(Fault::Damaged)?;
            rest.push(Moment {
                millis: frame.millis,
                image,
            });
        }
        // The first frame's pixels stay where they are in memory.
        let start = data.len() - times.len() * (size + 4) + 4;
        data.truncate(start + size);
        data.drain(..start);
        let image = if deep {
            let (pairs, _) = data.as_chunks::<2>();
            let samples = pairs.iter().map(|p| u16::from_le_bytes(*p)).collect();
            drop(data);
            ImageBuffer::from_raw(w, h, samples).map(DynamicImage::ImageRgba16)
        } else {
            RgbaImage::from_raw(w, h, data).map(DynamicImage::ImageRgba8)
        };
        let mut picture = Self::from(image.ok_or(Fault::Damaged)?);
        picture.millis = times[0];
        picture.rest = rest;
        picture.plays = plays;
        picture.approximate = approximate;
        match points {
            Some((primaries, transfer)) => picture.manage_code_points(primaries, transfer),
            None => picture.manage_colour(colour::from_icc(icc)),
        }
        if !exif.is_empty() {
            picture.keep_details(&exif, details);
        }
        Ok(picture)
    }

    /// Upright sRGB pixels, for an encoder in another engine.
    pub fn write_raw(&self, out: &mut dyn io::Write) -> io::Result<()> {
        let mut frames = Vec::with_capacity(self.rest.len() + 1);
        let (depth, pixels) = if is_16bit(&self.image) {
            let samples = self.image.to_rgba16().into_raw();
            let bytes = samples.into_iter().flat_map(u16::to_le_bytes).collect();
            (Depth::Sixteen, Cow::Owned(bytes))
        } else {
            let pixels = match &self.image {
                DynamicImage::ImageRgba8(p) => Cow::Borrowed(&p.as_raw()[..]),
                other => Cow::Owned(to_8bit(other).into_rgba8().into_raw()),
            };
            (Depth::Eight, pixels)
        };
        frames.push(Frame {
            millis: self.millis,
            pixels,
        });
        frames.extend(self.rest.iter().map(|m| Frame {
            millis: m.millis,
            pixels: Cow::Borrowed(&m.image.as_raw()[..]),
        }));
        Raw {
            width: self.image.width(),
            height: self.image.height(),
            depth,
            colour: Colour::Srgb,
            exif: Cow::Borrowed(self.details.as_deref().unwrap_or_default()),
            approximate: self.approximate,
            loops: self.plays,
            frames,
        }
        .write(out)
    }

    pub fn keep_details(&mut self, exif: &[u8], how: Details) {
        self.details = match how {
            Details::Useful => photo::kept_details(exif),
            Details::All => photo::all_details(exif),
            Details::None => None,
        };
        if how != Details::Useful {
            return;
        }
        let private = photo::private(exif);
        if !private.is_empty() {
            self.notes
                .push(Note::of(Code::PlaceRemoved, private.len(), private));
        }
        if photo::has_credit(exif) {
            self.notes.push(Note::about(
                Code::DetailsRemoved,
                "the author and copyright",
            ));
        }
    }

    /// Colours named by code points from ITU-T H.273.
    pub fn manage_code_points(&mut self, primaries: u8, transfer: u8) {
        match Curve::named(transfer) {
            Some(curve) => {
                let image = hdr::to_ordinary(&self.image, curve, primaries);
                self.image = drop_opaque_alpha(image);
                self.notes.push(Note::new(Code::ToneMapped));
            }
            None => self.manage_colour(Ok(colour::from_primaries(primaries as u16))),
        }
    }

    pub fn manage_colour(&mut self, profile: Result<Option<colour::Profile>, ()>) {
        if is_float(&self.image) {
            return;
        }
        let converted = match &profile {
            Ok(None) => return,
            Ok(Some(p)) => p.apply(&self.image),
            Err(()) => None,
        };
        match (converted, profile) {
            (Some(image), Ok(Some(profile))) => {
                self.image = image;
                for moment in &mut self.rest {
                    let frame = std::mem::take(&mut moment.image);
                    let frame = DynamicImage::ImageRgba8(frame);
                    moment.image = profile.apply(&frame).unwrap_or(frame).into_rgba8();
                }
                self.icc = Some(profile.icc);
            }
            _ if self.image.color().has_color() => {
                self.notes.push(Note::new(Code::ColoursUncertain));
            }
            _ => {}
        }
    }

    pub fn turn(&mut self, how: Orientation) {
        self.image.apply_orientation(how);
        self.turned = Some(how);
    }

    /// No larger than this on its longer side.
    pub fn shrink(&mut self, edge: u32) {
        if self.image.width().max(self.image.height()) <= edge {
            return;
        }
        self.image = shrink(&self.image, edge);
        for moment in &mut self.rest {
            let frame = DynamicImage::ImageRgba8(std::mem::take(&mut moment.image));
            moment.image = shrink(&frame, edge).into_rgba8();
        }
        self.resized = true;
    }

    /// A smaller copy of the pixels alone.
    pub fn at_most(&self, edge: u32) -> Self {
        let mut copy = Self::from(shrink(&self.image, edge));
        copy.millis = self.millis;
        copy.plays = self.plays;
        copy.details = self.details.clone();
        copy.approximate = self.approximate;
        copy.rest = self
            .rest
            .iter()
            .map(|m| Moment {
                millis: m.millis,
                image: shrink(&DynamicImage::ImageRgba8(m.image.clone()), edge).into_rgba8(),
            })
            .collect();
        copy
    }
}

/// Scale down so the longest side is `edge` pixels, keeping proportions.
pub fn shrink(img: &DynamicImage, edge: u32) -> DynamicImage {
    let filter = image::imageops::FilterType::Lanczos3;
    if !has_alpha(img) {
        return img.resize(edge, edge, filter);
    }
    // Weight colour by alpha while filtering, or the hidden colour of fully
    // transparent pixels bleeds into the edges of the artwork. Working at half
    // scale leaves room for the filter to overshoot without being cut off,
    // which would tint those edges.
    let mut rgba = img.to_rgba32f();
    for p in rgba.pixels_mut() {
        p[3] *= 0.5;
        for c in 0..3 {
            p[c] *= p[3];
        }
    }
    let mut small = DynamicImage::ImageRgba32F(rgba)
        .resize(edge, edge, filter)
        .to_rgba32f();
    for p in small.pixels_mut() {
        if p[3] > 0.0 {
            for c in 0..3 {
                p[c] /= p[3];
            }
        }
        p[3] = (p[3] * 2.0).min(1.0);
    }
    let small = DynamicImage::ImageRgba32F(small);
    // Back to the source depth: float pixels would be tone mapped as HDR.
    if is_float(img) {
        small
    } else if is_16bit(img) {
        DynamicImage::ImageRgba16(small.to_rgba16())
    } else {
        DynamicImage::ImageRgba8(small.to_rgba8())
    }
}

/// An alpha channel that is fully opaque carries no information; dropping it
/// keeps outputs smaller and lets JPEG sources pass into PDFs untouched.
pub fn drop_opaque_alpha(img: DynamicImage) -> DynamicImage {
    match &img {
        DynamicImage::ImageRgba8(buf) if buf.pixels().all(|p| p[3] == 255) => {
            DynamicImage::ImageRgb8(img.to_rgb8())
        }
        DynamicImage::ImageLumaA8(buf) if buf.pixels().all(|p| p[1] == 255) => {
            DynamicImage::ImageLuma8(img.to_luma8())
        }
        DynamicImage::ImageRgba16(buf) if buf.pixels().all(|p| p[3] == u16::MAX) => {
            DynamicImage::ImageRgb16(img.to_rgb16())
        }
        _ => img,
    }
}

pub fn has_alpha(img: &DynamicImage) -> bool {
    img.color().has_alpha()
}

pub fn is_float(img: &DynamicImage) -> bool {
    matches!(
        img,
        DynamicImage::ImageRgb32F(_) | DynamicImage::ImageRgba32F(_)
    )
}

pub fn is_16bit(img: &DynamicImage) -> bool {
    matches!(
        img,
        DynamicImage::ImageLuma16(_)
            | DynamicImage::ImageLumaA16(_)
            | DynamicImage::ImageRgb16(_)
            | DynamicImage::ImageRgba16(_)
    )
}

/// Light, from 0 to 1, as sRGB numbers in the same range.
pub fn srgb_curve(linear: f32) -> f32 {
    if linear <= 0.003_130_8 {
        12.92 * linear
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    }
}

pub fn srgb_encode(linear: f32) -> u8 {
    (srgb_curve(linear.clamp(0.0, 1.0)) * 255.0).round() as u8
}

/// HDR/EXR pixels are linear light; encode them as sRGB rather than clipping
/// the raw values, which would look far too dark.
pub fn tonemap(img: &DynamicImage) -> DynamicImage {
    let rgba = img.to_rgba32f();
    let (w, h) = rgba.dimensions();
    let mut out = RgbaImage::new(w, h);
    for (o, i) in out.pixels_mut().zip(rgba.pixels()) {
        *o = image::Rgba([
            srgb_encode(i[0]),
            srgb_encode(i[1]),
            srgb_encode(i[2]),
            (i[3].clamp(0.0, 1.0) * 255.0).round() as u8,
        ]);
    }
    drop_opaque_alpha(DynamicImage::ImageRgba8(out))
}

/// 8-bit RGB(A) — the common denominator most encoders accept.
pub fn to_8bit(img: &DynamicImage) -> DynamicImage {
    if is_float(img) {
        return tonemap(img);
    }
    if has_alpha(img) {
        DynamicImage::ImageRgba8(img.to_rgba8())
    } else {
        DynamicImage::ImageRgb8(img.to_rgb8())
    }
}

/// Composite onto white for formats without transparency.
pub fn flatten_white(img: &DynamicImage) -> RgbImage {
    let img = to_8bit(img);
    if !has_alpha(&img) {
        return img.to_rgb8();
    }
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let mut out = RgbImage::new(w, h);
    for (o, p) in out.pixels_mut().zip(rgba.pixels()) {
        let a = p[3] as u32;
        let mix = |c: u8| ((c as u32 * a + 255 * (255 - a) + 127) / 255) as u8;
        *o = image::Rgb([mix(p[0]), mix(p[1]), mix(p[2])]);
    }
    out
}

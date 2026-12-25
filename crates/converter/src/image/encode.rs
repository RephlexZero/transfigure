//! Writing pictures.

use std::io::Cursor;

use formats::{Code, Fault, Note};
use image::codecs::png;
use image::{DynamicImage, ImageEncoder, RgbaImage};

use super::picture::{
    Picture, flatten_white, has_alpha, is_16bit, is_float, shrink, to_8bit, tonemap,
};
use super::{moving, tiff};

pub fn encode(picture: &Picture, to: &str, quality: u8) -> Result<Vec<u8>, Fault> {
    let img = &picture.image;
    match to {
        "jpg" => jpg(img, quality, picture.details.as_deref()),
        "png" => png(&exact(img), picture.details.as_deref()),
        "tiff" => tiff::write(&exact(img), picture.details.as_deref()),
        "gif" => moving::write_gif(picture),
        "tga" => Ok(encode_tga(&to_8bit(img))),
        "ico" => Ok(encode_ico(img)?),
        "bmp" | "qoi" => {
            let mut output = Vec::new();
            to_8bit(img)
                .write_to(
                    &mut Cursor::new(&mut output),
                    super::decode::parse_format(to)?,
                )
                .map_err(|e| unwritten(to, e))?;
            Ok(output)
        }
        _ => Err(format!("Unsupported output image format: {to}").into()),
    }
}

/// What the new format can't hold.
pub fn losses(picture: &Picture, to: &str) -> Option<Note> {
    (to == "jpg" && has_alpha(&picture.image)).then(|| Note::new(Code::AlphaFlattened))
}

fn unwritten(to: &str, e: impl std::fmt::Display) -> Fault {
    format!("The {} couldn’t be written: {e}", to.to_uppercase()).into()
}

pub fn jpg(img: &DynamicImage, quality: u8, details: Option<&[u8]>) -> Result<Vec<u8>, Fault> {
    use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
    let (Ok(w), Ok(h)) = (u16::try_from(img.width()), u16::try_from(img.height())) else {
        return Err("A JPG can be at most 65,535 pixels on a side. Choose a smaller size.".into());
    };
    let mut output = Vec::new();
    let mut encoder = Encoder::new(&mut output, quality.clamp(1, 100));
    encoder.set_sampling_factor(if quality < 90 {
        SamplingFactor::F_2_2
    } else {
        SamplingFactor::F_1_1
    });
    if let Some(details) = details {
        // A block too large for a JPG is left out rather than cut.
        let _ = encoder.add_exif_metadata(details);
    }
    let rgb = flatten_white(img);
    if img.color().channel_count() <= 2 && !is_float(img) {
        let grey = DynamicImage::ImageRgb8(rgb).into_luma8();
        encoder.encode(&grey, w, h, ColorType::Luma)
    } else {
        encoder.encode(&rgb, w, h, ColorType::Rgb)
    }
    .map_err(|e| unwritten("jpg", e))?;
    Ok(super::huffman::fitted(output))
}

fn png(img: &DynamicImage, details: Option<&[u8]>) -> Result<Vec<u8>, Fault> {
    let mut output = Vec::new();
    let mut encoder = png::PngEncoder::new(&mut output);
    if let Some(details) = details {
        let _ = encoder.set_exif_metadata(details.to_vec());
    }
    img.write_with_encoder(encoder)
        .map_err(|e| unwritten("png", e))?;
    Ok(output)
}

/// In a layout that PNG and TIFF both have, with nothing rounded.
fn exact(img: &DynamicImage) -> DynamicImage {
    if is_float(img) {
        return tonemap(img);
    }
    match img {
        DynamicImage::ImageLuma8(_)
        | DynamicImage::ImageLumaA8(_)
        | DynamicImage::ImageRgb8(_)
        | DynamicImage::ImageRgba8(_)
        | DynamicImage::ImageLuma16(_)
        | DynamicImage::ImageLumaA16(_)
        | DynamicImage::ImageRgb16(_)
        | DynamicImage::ImageRgba16(_) => img.clone(),
        _ if is_16bit(img) => DynamicImage::ImageRgba16(img.to_rgba16()),
        _ => to_8bit(img),
    }
}

/// Run-length encoded TGA with packets confined to one scanline, as the TGA
/// 2.0 spec requires; some readers reject packets that wrap across rows.
fn encode_tga(img: &DynamicImage) -> Vec<u8> {
    let alpha = has_alpha(img);
    let bpp = if alpha { 4 } else { 3 };
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let mut out = vec![0u8; 18];
    out[2] = 10; // RLE true-colour
    out[12..14].copy_from_slice(&(w as u16).to_le_bytes());
    out[14..16].copy_from_slice(&(h as u16).to_le_bytes());
    out[16] = (bpp * 8) as u8;
    // Top-left origin, plus the alpha bit count.
    out[17] = 0x20 | if alpha { 8 } else { 0 };
    let px = |x: u32, y: u32| {
        let p = rgba.get_pixel(x, y);
        [p[2], p[1], p[0], p[3]]
    };
    for y in 0..h {
        let mut x = 0;
        while x < w {
            let first = px(x, y);
            let mut run = 1;
            while x + run < w && run < 128 && px(x + run, y) == first {
                run += 1;
            }
            if run > 1 {
                out.push(0x80 | (run - 1) as u8);
                out.extend_from_slice(&first[..bpp]);
                x += run;
                continue;
            }
            // A raw packet runs until the next repeat (or 128 pixels).
            let start = x;
            let mut n = 0;
            while x < w && n < 128 && !(x + 1 < w && px(x, y) == px(x + 1, y)) {
                x += 1;
                n += 1;
            }
            if n == 0 {
                x += 1;
                n = 1;
            }
            out.push((n - 1) as u8);
            for i in start..start + n {
                out.extend_from_slice(&px(i, y)[..bpp]);
            }
        }
    }
    out
}

/// A multi-resolution icon: the standard sizes up to the source size, each
/// centred on a transparent square.
fn encode_ico(img: &DynamicImage) -> Result<Vec<u8>, String> {
    let rgba = to_8bit(img).to_rgba8();
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 {
        return Err("Cannot encode an empty image as ICO".into());
    }
    let side = w.max(h);
    let mut square = RgbaImage::new(side, side);
    image::imageops::overlay(
        &mut square,
        &rgba,
        ((side - w) / 2) as i64,
        ((side - h) / 2) as i64,
    );

    let mut sizes: Vec<u32> = [16, 24, 32, 48, 64, 128, 256]
        .into_iter()
        .filter(|s| *s <= side)
        .collect();
    if sizes.is_empty() {
        sizes.push(side);
    }
    let square = DynamicImage::ImageRgba8(square);
    // One reduction from the full picture, then small ones from that.
    let base = if side > 512 {
        shrink(&square, 512)
    } else {
        square
    };
    let mut dir = ico::IconDir::new(ico::ResourceType::Icon);
    for s in sizes {
        let scaled = if s == base.width() {
            base.to_rgba8()
        } else {
            shrink(&base, s).to_rgba8()
        };
        let icon = ico::IconImage::from_rgba_data(s, s, scaled.into_raw());
        dir.add_entry(
            ico::IconDirEntry::encode(&icon).map_err(|e| format!("Failed to encode ICO: {e}"))?,
        );
    }
    let mut output = Vec::new();
    dir.write(Cursor::new(&mut output))
        .map_err(|e| format!("Failed to write ICO: {e}"))?;
    Ok(output)
}

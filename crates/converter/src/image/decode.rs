//! Reading pictures.

use std::io::Cursor;

use formats::{Code, Details, Fault, Note, format};
use image::codecs::{gif, png, webp};
use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageFormat, ImageReader, RgbaImage};

use super::picture::{MOST_MOVING_BYTES, Moment, Picture};
use super::{colour, dds, photo, tiff};

/// What the reader needs to know about the result.
#[derive(Clone, Copy)]
pub struct Wanted {
    /// It can hold an animation.
    pub moving: bool,
    pub details: Details,
    /// The top of a picture that was cut short will do.
    pub partial: bool,
}

pub fn decode(input: Vec<u8>, from: &str, wanted: Wanted) -> Result<Picture, Fault> {
    if from == "raw" {
        let mut picture = Picture::from_raw(input, wanted.details)?;
        if !wanted.moving {
            stop(&mut picture);
        }
        return Ok(picture);
    }
    look(&input, from, wanted)
}

/// The same from borrowed bytes, which every kind but `raw` can do.
pub fn look(input: &[u8], from: &str, wanted: Wanted) -> Result<Picture, Fault> {
    let mut picture = match from {
        "ico" => decode_ico(input)?.into(),
        "dds" => dds::decode(input)?.into(),
        _ => decode_common(input, from, wanted)?,
    };
    picture.approximate |= format(from).is_some_and(|f| f.lossy && from != "webp");
    Ok(picture)
}

fn stop(picture: &mut Picture) {
    if !picture.rest.is_empty() {
        picture.rest.clear();
        picture.notes.push(Note::new(Code::FirstFrameOnly));
    }
}

fn decode_common(input: &[u8], from: &str, wanted: Wanted) -> Result<Picture, Fault> {
    let format = parse_format(from)?;
    if format == ImageFormat::Tiff
        && let Some(read) = tiff::read_unusual(input)?
    {
        let icc = photo::tiff_profile(input);
        let mut picture = match read {
            tiff::Read::Picture(image) => {
                let mut picture = Picture::from(image);
                picture.manage_colour(colour::from_icc(icc));
                picture
            }
            tiff::Read::Ink(w, h, ink) => print_picture(w, h, &ink, icc.as_deref())?,
        };
        if let Some(how) = photo::tiff_number(input, 0x0112)
            .and_then(|v| image::metadata::Orientation::from_exif(v as u8))
            .filter(|o| *o != image::metadata::Orientation::NoTransforms)
        {
            picture.turn(how);
        }
        picture.keep_details(input, wanted.details);
        return Ok(picture);
    }

    let unreadable = |e: image::ImageError| plain_reason(from, &e);
    let mut decoder = ImageReader::with_format(Cursor::new(input), format)
        .into_decoder()
        .map_err(unreadable)?;
    let icc = match format {
        ImageFormat::Tiff => photo::tiff_profile(input),
        _ => decoder.icc_profile().ok().flatten(),
    };
    let exif = decoder.exif_metadata().ok().flatten();
    // Phone photos store rotation as EXIF metadata; apply it so the converted
    // file isn't sideways.
    let orientation = decoder
        .orientation()
        .ok()
        .filter(|o| *o != image::metadata::Orientation::NoTransforms);

    let shape = (format == ImageFormat::Jpeg)
        .then(|| photo::jpeg_shape(input))
        .flatten();
    if shape.as_ref().is_some_and(|s| s.colours_apart) {
        return Err(
            "This JPG stores each colour separately, a layout this converter can't read yet. Save \
             it again from any photo app, then convert that copy."
                .into(),
        );
    }
    let moves = moves(input, format);
    let mut picture = if let Some(shape) = shape.as_ref().filter(|s| s.components == 4) {
        let (w, h, ink) = jpeg_ink(input, shape.adobe)?;
        print_picture(w, h, &ink, icc.as_deref())?
    } else {
        let mut picture = if moves && wanted.moving {
            animation(input, format)?
        } else {
            Picture::from(DynamicImage::from_decoder(decoder).map_err(unreadable)?)
        };
        match png_code_points(input) {
            Some([primaries, transfer]) if format == ImageFormat::Png => {
                picture.manage_code_points(primaries, transfer);
            }
            _ => picture.manage_colour(colour::from_icc(icc)),
        }
        picture
    };
    let rows = picture.image.height();
    if shape.is_some_and(|s| s.open_ended)
        && let Some(kept) = rows_before_blank(&picture.image)
    {
        if !wanted.partial || kept == 0 {
            let kept = kept as f32 / rows as f32;
            return Err(Fault::Truncated { kept });
        }
        picture.image = picture.image.crop_imm(0, 0, picture.image.width(), kept);
        picture.notes.push(Note::new(Code::RowsMissing));
    }
    if moves && !wanted.moving {
        picture.notes.push(Note::new(Code::FirstFrameOnly));
    }
    if let Some(how) = orientation {
        picture.turn(how);
    }
    match exif {
        Some(exif) => picture.keep_details(&exif, wanted.details),
        // A TIFF is itself laid out as a block of photo details.
        None if format == ImageFormat::Tiff => picture.keep_details(input, wanted.details),
        None => {}
    }
    Ok(picture)
}

/// Just the width and height, where that is quicker than all of it.
pub fn size(input: &[u8], from: &str) -> Option<[u32; 2]> {
    let format = parse_format(from).ok()?;
    let mut decoder = ImageReader::with_format(Cursor::new(input), format)
        .into_decoder()
        .ok()?;
    let (w, h) = decoder.dimensions();
    let turned = decoder
        .orientation()
        .is_ok_and(|o| o.to_exif() >= 5 && format != ImageFormat::Gif);
    Some(if turned { [h, w] } else { [w, h] })
}

/// Colours of an HDR picture, which PNG names in a chunk of its own.
fn png_code_points(input: &[u8]) -> Option<[u8; 2]> {
    let mut at = 8;
    loop {
        let length = u32::from_be_bytes(input.get(at..at + 4)?.try_into().ok()?) as usize;
        match input.get(at + 4..at + 8)? {
            b"cICP" => return input.get(at + 8..at + 10)?.try_into().ok(),
            b"IDAT" | b"IEND" => return None,
            _ => at = at.checked_add(length)?.checked_add(12)?,
        }
    }
}

fn plain_reason(from: &str, e: &image::ImageError) -> String {
    let unknown = matches!(e, image::ImageError::Unsupported(_));
    plain_words(from, &e.to_string(), unknown)
}

pub fn plain_words(from: &str, detail: &str, unknown: bool) -> String {
    let name = from.to_uppercase();
    if unknown {
        let kinds = [("ZSTD", "ZSTD compression")];
        return match kinds.iter().find(|(word, _)| detail.contains(word)) {
            Some((_, kind)) => {
                format!("This {name} uses {kind}, which Transfigure can’t read yet.")
            }
            None => format!("This kind of {name} can’t be read yet: {detail}"),
        };
    }
    if detail.contains("end of file") || detail.contains("fill whole buffer") {
        return format!("This {name} is incomplete: the file ends too early.");
    }
    format!("This {name} is damaged or isn’t really a {name}: {detail}")
}

/// Ink on paper. The usual readers would flatten it to RGB without looking
/// at its profile.
fn print_picture(w: u32, h: u32, ink: &[u8], icc: Option<&[u8]>) -> Result<Picture, Fault> {
    let (rgb, managed) = colour::cmyk_to_rgb(w, h, ink, icc).ok_or(Fault::Damaged)?;
    let mut picture = Picture::from(DynamicImage::ImageRgb8(rgb));
    if !managed {
        picture.notes.push(Note::about(
            Code::ColoursUncertain,
            "this is a print (CMYK) picture without a colour profile",
        ));
    }
    Ok(picture)
}

/// Ink amounts of a four-colour JPEG, 0 for none.
fn jpeg_ink(input: &[u8], inverted: bool) -> Result<(u32, u32, Vec<u8>), String> {
    use zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};
    let unreadable = |e| format!("Failed to decode JPG image: {e}");
    let options = DecoderOptions::default()
        .set_strict_mode(false)
        .set_max_width(usize::MAX)
        .set_max_height(usize::MAX);
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(input), options);
    decoder.decode_headers().map_err(unreadable)?;
    let stored = decoder.input_colorspace().unwrap_or(ColorSpace::CMYK);
    decoder.set_options(options.jpeg_set_out_colorspace(stored));
    let mut ink = decoder.decode().map_err(unreadable)?;
    if stored == ColorSpace::YCCK {
        for p in ink.as_chunks_mut::<4>().0 {
            let (y, cb, cr) = (p[0] as f32, p[1] as f32 - 128.0, p[2] as f32 - 128.0);
            p[0] = 255 - (y + 1.402 * cr).round().clamp(0.0, 255.0) as u8;
            p[1] = 255
                - (y - 0.344_136 * cb - 0.714_136 * cr)
                    .round()
                    .clamp(0.0, 255.0) as u8;
            p[2] = 255 - (y + 1.772 * cb).round().clamp(0.0, 255.0) as u8;
        }
    }
    if inverted {
        ink.iter_mut().for_each(|v| *v = 255 - *v);
    }
    let (w, h) = decoder.dimensions().ok_or("The JPG has no size")?;
    Ok((w as u32, h as u32, ink))
}

/// Where the plain grey begins that the decoder leaves when the data runs out.
/// The last row of blocks before it can be half made, so it isn't counted.
fn rows_before_blank(img: &DynamicImage) -> Option<u32> {
    let rgb = img.to_rgb8();
    let h = rgb.height();
    let blank = rgb
        .rows()
        .rev()
        .take_while(|row| row.clone().all(|p| p.0 == [128; 3]))
        .count() as u32;
    (blank >= 4).then(|| (h - blank) / 16 * 16)
}

fn moves(input: &[u8], format: ImageFormat) -> bool {
    let input = Cursor::new(input);
    match format {
        ImageFormat::Gif => {
            gif::GifDecoder::new(input).is_ok_and(|d| d.into_frames().take(2).count() > 1)
        }
        ImageFormat::WebP => webp::WebPDecoder::new(input).is_ok_and(|d| d.has_animation()),
        ImageFormat::Png => png::PngDecoder::new(input).is_ok_and(|d| d.is_apng().unwrap_or(false)),
        _ => false,
    }
}

/// Every frame as it looks once it is drawn over those before it.
fn animation(input: &[u8], format: ImageFormat) -> Result<Picture, Fault> {
    let unreadable = |e: image::ImageError| plain_reason("animation", &e);
    let data = Cursor::new(input);
    let (frames, plays) = match format {
        ImageFormat::Gif => (
            gif::GifDecoder::new(data)
                .map_err(unreadable)?
                .into_frames(),
            gif_plays(input),
        ),
        ImageFormat::WebP => {
            let mut decoder = webp::WebPDecoder::new(data).map_err(unreadable)?;
            // Browsers leave the space behind an animation see-through too.
            decoder
                .set_background_color(image::Rgba([0; 4]))
                .map_err(unreadable)?;
            let plays = plays(decoder.loop_count());
            (decoder.into_frames(), plays)
        }
        _ => {
            let decoder = png::PngDecoder::new(data)
                .and_then(|d| d.apng())
                .map_err(unreadable)?;
            let plays = plays(decoder.loop_count());
            (decoder.into_frames(), plays)
        }
    };
    let mut moments = Vec::new();
    let mut held = 0;
    for frame in frames {
        let frame = match frame {
            Ok(frame) => frame,
            // What came before the damage is worth keeping.
            Err(_) if moments.len() > 1 => break,
            Err(e) => return Err(unreadable(e).into()),
        };
        let (part, whole) = frame.delay().numer_denom_ms();
        let image = frame.into_buffer();
        held += image.as_raw().len() as u64;
        if held > MOST_MOVING_BYTES {
            return Err(Fault::TooBig);
        }
        moments.push(Moment {
            millis: (part + whole / 2) / whole.max(1),
            image,
        });
    }
    let mut moments = moments.into_iter();
    let first = moments.next().ok_or(Fault::Damaged)?;
    // Transparency can begin in any frame, so it isn't dropped here.
    let mut picture = Picture::from(DynamicImage::ImageRgba8(first.image));
    picture.millis = first.millis;
    picture.rest = moments.collect();
    picture.plays = plays;
    Ok(picture)
}

fn plays(count: image::metadata::LoopCount) -> u32 {
    match count {
        image::metadata::LoopCount::Infinite => 0,
        image::metadata::LoopCount::Finite(n) => n.get(),
    }
}

/// A GIF says how often it starts again after the first time.
fn gif_plays(input: &[u8]) -> u32 {
    let mut options = ::gif::DecodeOptions::new();
    options.skip_frame_decoding(true);
    let Ok(mut decoder) = options.read_info(input) else {
        return 0;
    };
    let _ = decoder.next_frame_info();
    match decoder.repeat() {
        ::gif::Repeat::Infinite => 0,
        ::gif::Repeat::Finite(n) => n as u32 + 1,
    }
}

/// Decode an ICO file and return its largest image.
fn decode_ico(input: &[u8]) -> Result<DynamicImage, String> {
    let icon_dir =
        ico::IconDir::read(Cursor::new(input)).map_err(|e| format!("Failed to read ICO: {e}"))?;
    let entry = icon_dir
        .entries()
        .iter()
        .max_by_key(|e| e.width() * e.height())
        .ok_or_else(|| "ICO file contains no images".to_string())?;
    let image = entry
        .decode()
        .map_err(|e| format!("Failed to decode ICO entry: {e}"))?;
    RgbaImage::from_raw(image.width(), image.height(), image.rgba_data().to_vec())
        .map(DynamicImage::ImageRgba8)
        .ok_or_else(|| "Failed to construct image from ICO data".to_string())
}

pub fn parse_format(fmt: &str) -> Result<ImageFormat, String> {
    match fmt {
        "png" => Ok(ImageFormat::Png),
        "jpg" | "jpeg" => Ok(ImageFormat::Jpeg),
        "gif" => Ok(ImageFormat::Gif),
        "bmp" => Ok(ImageFormat::Bmp),
        "webp" => Ok(ImageFormat::WebP),
        "tiff" | "tif" => Ok(ImageFormat::Tiff),
        "qoi" => Ok(ImageFormat::Qoi),
        "tga" => Ok(ImageFormat::Tga),
        "hdr" => Ok(ImageFormat::Hdr),
        "dds" => Ok(ImageFormat::Dds),
        "exr" => Ok(ImageFormat::OpenExr),
        _ => Err(format!("Unsupported image format: {fmt}")),
    }
}

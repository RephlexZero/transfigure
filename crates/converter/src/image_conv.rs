use image::codecs::{gif, jpeg, png, webp};
use image::{
    AnimationDecoder, DynamicImage, ImageDecoder, ImageEncoder, ImageFormat, ImageReader, RgbImage,
    RgbaImage,
};
use std::io::Cursor;

use crate::{ConvertConfig, Output, Part, colour, pdf, photo};

pub fn convert_image(
    input: &[u8],
    from: &str,
    to: &str,
    config: &ConvertConfig,
) -> Result<Output, String> {
    let pages = match from {
        "tif" | "tiff" => photo::tiff_pages(input),
        _ => Vec::new(),
    };
    if pages.len() < 2 {
        let decoded = open(input, from, config)?;
        let mut out = Output::from(if to == "pdf" {
            let mut pdf = pdf::ImagePages::new();
            add_to_pdf(&mut pdf, input, from, &decoded);
            pdf.finish()
        } else {
            encode(&decoded, from, to, config.quality)?
        });
        out.notes = decoded.notes;
        return Ok(out);
    }

    let mut input = input.to_vec();
    let mut pdf = pdf::ImagePages::new();
    let mut files = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    for (i, page) in pages.into_iter().enumerate() {
        photo::turn_to_page(&mut input, page);
        let on_page = |e| format!("Page {}: {e}", i + 1);
        let decoded = open(&input, from, config).map_err(on_page)?;
        if to == "pdf" {
            add_to_pdf(&mut pdf, &input, from, &decoded);
        } else {
            files.push(Part {
                label: format!("page {}", i + 1),
                data: encode(&decoded, from, to, config.quality).map_err(on_page)?,
            });
        }
        for note in decoded.notes {
            if !notes.contains(&note) {
                notes.push(note);
            }
        }
    }
    if to == "pdf" {
        files.push(Part {
            label: String::new(),
            data: pdf.finish(),
        });
    }
    Ok(Output { files, notes })
}

/// Decode, and make smaller when asked.
fn open(input: &[u8], from: &str, config: &ConvertConfig) -> Result<Decoded, String> {
    let mut decoded = match config.pixels {
        Some((w, h)) => Decoded::from_image(
            RgbaImage::from_raw(w, h, input.to_vec())
                .map(DynamicImage::ImageRgba8)
                .ok_or_else(|| "The drawn picture has the wrong size".to_string())?,
        ),
        None => decode(input, from)?,
    };
    if let Some(edge) = config.max_edge.filter(|e| *e > 0)
        && decoded.image.width().max(decoded.image.height()) > edge
    {
        decoded.image = shrink(&decoded.image, edge);
        decoded.resized = true;
    }
    Ok(decoded)
}

struct Decoded {
    /// Upright and in sRGB.
    image: DynamicImage,
    /// True when EXIF orientation rotated or flipped the pixels, so the
    /// original JPEG bytes no longer match what the viewer should see.
    reoriented: bool,
    /// True when the pixels were scaled down, with the same consequence.
    resized: bool,
    /// The photo details that outputs may hold.
    details: Option<Vec<u8>>,
    /// The profile the pixels were converted from, for uses that take the
    /// original data instead.
    icc: Option<Vec<u8>>,
    notes: Vec<String>,
}

impl Decoded {
    fn from_image(image: DynamicImage) -> Self {
        Self {
            image: drop_opaque_alpha(image),
            reoriented: false,
            resized: false,
            details: None,
            icc: None,
            notes: Vec::new(),
        }
    }

    fn keep_details(&mut self, exif: &[u8]) {
        self.details = photo::kept_details(exif);
        if photo::has_credit(exif) {
            self.notes.push(
                "The author and copyright written in the photo’s details were left out.".into(),
            );
        }
    }

    fn manage_colour(&mut self, profile: Result<Option<colour::Profile>, ()>) {
        if is_float(&self.image) {
            return;
        }
        let converted = match &profile {
            Ok(None) => return,
            Ok(Some(p)) => p.apply(&self.image),
            Err(()) => None,
        };
        match converted {
            Some(image) => {
                self.image = image;
                self.icc = profile.ok().flatten().map(|p| p.icc);
            }
            None if self.image.color().has_color() => self.notes.push(
                "The picture’s colour profile can’t be used, so its colours may look a little different."
                    .into(),
            ),
            None => {}
        }
    }
}

/// Scale down so the longest side is `edge` pixels, keeping proportions.
fn shrink(img: &DynamicImage, edge: u32) -> DynamicImage {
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

fn decode(input: &[u8], from: &str) -> Result<Decoded, String> {
    match from {
        "ico" => decode_ico(input).map(Decoded::from_image),
        "svg" => rasterize_svg(input),
        "heic" => decode_heic(input),
        "dds" => crate::dds::decode(input).map(Decoded::from_image),
        _ => decode_common(input, from),
    }
}

fn decode_common(input: &[u8], from: &str) -> Result<Decoded, String> {
    let format = parse_format(from)?;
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
    let mut decoded = match print_picture(input, format, shape.as_ref(), icc.as_deref())? {
        Some((image, managed)) => {
            let mut decoded = Decoded::from_image(image);
            if !managed {
                decoded.notes.push(
                    "This is a print (CMYK) picture without a colour profile, so its colours are approximate."
                        .into(),
                );
            }
            decoded
        }
        None => {
            let mut decoded =
                Decoded::from_image(DynamicImage::from_decoder(decoder).map_err(unreadable)?);
            decoded.manage_colour(colour::from_icc(icc));
            decoded
        }
    };
    if shape.is_some_and(|s| s.open_ended) && ends_blank(&decoded.image) {
        decoded.notes.push(
            "This photo was cut short, so the lower part is missing. The rest was converted."
                .into(),
        );
    }
    if moves(input, format) {
        decoded
            .notes
            .push("This is an animation. Only its first frame was kept.".into());
    }
    if let Some(o) = orientation {
        decoded.image.apply_orientation(o);
        decoded.reoriented = true;
    }
    match exif {
        Some(exif) => decoded.keep_details(&exif),
        // A TIFF is itself laid out as a block of photo details.
        None if format == ImageFormat::Tiff => decoded.keep_details(input),
        None => {}
    }
    Ok(decoded)
}

fn plain_reason(from: &str, e: &image::ImageError) -> String {
    let name = from.to_uppercase();
    let detail = e.to_string();
    if matches!(e, image::ImageError::Unsupported(_)) {
        let kinds = [
            ("RGBPalette", "a colour table"),
            ("CIELab", "Lab colours"),
            ("ZSTD", "ZSTD compression"),
            ("WebP", "WebP compression"),
        ];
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

/// CMYK pictures, taken before the usual readers flatten them to RGB without
/// looking at their profile. The flag says whether a profile was used.
fn print_picture(
    input: &[u8],
    format: ImageFormat,
    shape: Option<&photo::JpegShape>,
    icc: Option<&[u8]>,
) -> Result<Option<(DynamicImage, bool)>, String> {
    let (w, h, ink) = match format {
        ImageFormat::Jpeg if shape.is_some_and(|s| s.components == 4) => {
            jpeg_ink(input, shape.is_some_and(|s| s.adobe))?
        }
        ImageFormat::Tiff => match tiff_ink(input) {
            Some(found) => found,
            None => return Ok(None),
        },
        _ => return Ok(None),
    };
    Ok(colour::cmyk_to_rgb(w, h, &ink, icc)
        .map(|(rgb, managed)| (DynamicImage::ImageRgb8(rgb), managed)))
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

/// Ink amounts of a four-colour TIFF; `None` for any other TIFF.
fn tiff_ink(input: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let mut decoder = tiff::decoder::Decoder::new(Cursor::new(input)).ok()?;
    if decoder.colortype().ok()? != tiff::ColorType::CMYK(8) {
        return None;
    }
    let (w, h) = decoder.dimensions().ok()?;
    match decoder.read_image().ok()? {
        tiff::decoder::DecodingResult::U8(ink) => Some((w, h, ink)),
        _ => None,
    }
}

/// Whether the last rows are one flat colour, as a decoder leaves them when
/// the data runs out.
fn ends_blank(img: &DynamicImage) -> bool {
    let (w, h) = (img.width(), img.height());
    if h < 16 {
        return false;
    }
    let rows = img.crop_imm(0, h - 4, w, 4).to_rgb8();
    let first = rows.get_pixel(0, 0);
    rows.pixels().all(|p| p == first)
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

/// An alpha channel that is fully opaque carries no information; dropping it
/// keeps outputs smaller and lets JPEG sources pass into PDFs untouched.
fn drop_opaque_alpha(img: DynamicImage) -> DynamicImage {
    match &img {
        DynamicImage::ImageRgba8(buf) if buf.pixels().all(|p| p[3] == 255) => {
            DynamicImage::ImageRgb8(img.to_rgb8())
        }
        DynamicImage::ImageLumaA8(buf) if buf.pixels().all(|p| p[1] == 255) => {
            DynamicImage::ImageLuma8(img.to_luma8())
        }
        _ => img,
    }
}

fn decode_heic(input: &[u8]) -> Result<Decoded, String> {
    let out = heic::DecoderConfig::new()
        .decode(input, heic::PixelLayout::Rgba8)
        .map_err(|e| {
            let detail = e.to_string();
            if detail.contains("AV1") {
                "This picture is an AVIF inside a HEIC file, which Transfigure can’t read yet."
                    .into()
            } else if detail.contains("past end of data") {
                "This HEIC is incomplete: the file ends too early.".into()
            } else {
                format!("This HEIC can’t be read: {detail}")
            }
        })?;
    let image = RgbaImage::from_raw(out.width, out.height, out.data)
        .map(DynamicImage::ImageRgba8)
        .ok_or_else(|| "HEIC decoder returned malformed pixels".to_string())?;
    let mut decoded = Decoded::from_image(image);
    let Ok(info) = heic::ImageInfo::from_bytes(input) else {
        return Ok(decoded);
    };
    decoded.manage_colour(match info.icc_profile {
        Some(icc) => colour::from_icc(Some(icc)),
        None => Ok(colour::from_primaries(info.color_primaries)),
    });
    if matches!(info.transfer_characteristics, 16 | 18) {
        decoded.notes.push(
            "This is an HDR photo. Its brightness wasn’t adapted, so it can look pale.".into(),
        );
    }
    if let Some(exif) = info.exif {
        decoded.keep_details(&exif);
    }
    Ok(decoded)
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

/// Vector art has no pixel size of its own. Small icons render at a usable
/// size (longest side 1024 px); larger artwork keeps its declared size.
///
/// The page draws SVGs with the browser; this is for when it can't.
fn rasterize_svg(input: &[u8]) -> Result<Decoded, String> {
    let tree = resvg::usvg::Tree::from_data(input, &resvg::usvg::Options::default())
        .map_err(|e| format!("Failed to parse SVG: {e}"))?;
    let size = tree.size();
    let longest = size.width().max(size.height());
    if longest <= 0.0 {
        return Err("SVG has zero dimensions".into());
    }
    let scale = if longest < 1024.0 {
        1024.0 / longest
    } else {
        1.0
    }
    .min(16384.0 / longest);
    let w = (size.width() * scale).round().max(1.0) as u32;
    let h = (size.height() * scale).round().max(1.0) as u32;
    let mut pixmap =
        resvg::tiny_skia::Pixmap::new(w, h).ok_or_else(|| "SVG is too large".to_string())?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    // tiny-skia stores premultiplied alpha.
    let mut rgba = pixmap.take();
    for px in rgba.as_chunks_mut::<4>().0 {
        let a = px[3] as u32;
        if a != 0 && a != 255 {
            for c in &mut px[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    let image = RgbaImage::from_raw(w, h, rgba)
        .map(DynamicImage::ImageRgba8)
        .ok_or_else(|| "Failed to rasterize SVG".to_string())?;
    let mut decoded = Decoded::from_image(image);
    let missing: Vec<&str> = [
        ("<text", "text"),
        ("<image", "pictures"),
        ("<foreignObject", "embedded web content"),
    ]
    .into_iter()
    .filter(|(tag, _)| input.windows(tag.len()).any(|w| w == tag.as_bytes()))
    .map(|(_, name)| name)
    .collect();
    if !missing.is_empty() {
        decoded.notes.push(format!(
            "This browser couldn’t draw the SVG itself, so it was converted without its {}.",
            missing.join(" and ")
        ));
    }
    Ok(decoded)
}

// ── Encoding ────────────────────────────────────────────

fn has_alpha(img: &DynamicImage) -> bool {
    img.color().has_alpha()
}

fn is_float(img: &DynamicImage) -> bool {
    matches!(
        img,
        DynamicImage::ImageRgb32F(_) | DynamicImage::ImageRgba32F(_)
    )
}

fn is_16bit(img: &DynamicImage) -> bool {
    matches!(
        img,
        DynamicImage::ImageLuma16(_)
            | DynamicImage::ImageLumaA16(_)
            | DynamicImage::ImageRgb16(_)
            | DynamicImage::ImageRgba16(_)
    )
}

pub fn srgb_encode(linear: f32) -> u8 {
    let v = linear.clamp(0.0, 1.0);
    let s = if v <= 0.003_130_8 {
        12.92 * v
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round() as u8
}

/// HDR/EXR pixels are linear light; encode them as sRGB rather than clipping
/// the raw values, which would look far too dark.
fn tonemap(img: &DynamicImage) -> DynamicImage {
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
fn to_8bit(img: &DynamicImage) -> DynamicImage {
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
fn flatten_white(img: &DynamicImage) -> RgbImage {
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

/// Speed trades compression for time, which matters when running on one
/// thread in the browser: bigger pictures get a faster setting.
fn avif_speed(pixels: u64) -> u8 {
    match pixels {
        0..=500_000 => 6,
        500_001..=2_000_000 => 8,
        _ => 10,
    }
}

fn encode(decoded: &Decoded, from: &str, to: &str, quality: Option<u8>) -> Result<Vec<u8>, String> {
    let img = &decoded.image;
    let details = || decoded.details.clone().unwrap_or_default();
    let mut output = Vec::new();
    let mut cursor = Cursor::new(&mut output);
    let fail = |e: image::ImageError| format!("Failed to encode {}: {e}", to.to_uppercase());

    match to {
        "jpg" | "jpeg" => {
            let q = quality.unwrap_or(85).clamp(1, 100);
            let rgb = flatten_white(img);
            let mut encoder = jpeg::JpegEncoder::new_with_quality(&mut cursor, q);
            let _ = encoder.set_exif_metadata(details());
            if img.color().channel_count() <= 2 && !is_float(img) {
                DynamicImage::ImageRgb8(rgb)
                    .to_luma8()
                    .write_with_encoder(encoder)
            } else {
                rgb.write_with_encoder(encoder)
            }
            .map_err(fail)?;
        }
        "avif" => {
            let q = quality.unwrap_or(80).clamp(1, 100);
            let speed = avif_speed(img.width() as u64 * img.height() as u64);
            let mut encoder =
                image::codecs::avif::AvifEncoder::new_with_speed_quality(&mut cursor, speed, q);
            let _ = encoder.set_exif_metadata(details());
            to_8bit(img).write_with_encoder(encoder).map_err(fail)?;
        }
        "ico" => return encode_ico(img),
        "webp" => return encode_webp(decoded, from, quality),
        "png" | "tiff" | "tif" => {
            // Both keep 16 bits per channel.
            let out = if is_float(img) {
                tonemap(img)
            } else if is_16bit(img) {
                if has_alpha(img) {
                    DynamicImage::ImageRgba16(img.to_rgba16())
                } else {
                    DynamicImage::ImageRgb16(img.to_rgb16())
                }
            } else if img.color().channel_count() <= 2 && !has_alpha(img) {
                DynamicImage::ImageLuma8(img.to_luma8())
            } else {
                to_8bit(img)
            };
            if to == "png" {
                let mut encoder = png::PngEncoder::new(&mut cursor);
                let _ = encoder.set_exif_metadata(details());
                out.write_with_encoder(encoder).map_err(fail)?;
            } else {
                out.write_to(&mut cursor, ImageFormat::Tiff).map_err(fail)?;
            }
        }
        "gif" => {
            let ready = gif_ready(img).to_rgba8();
            let (w, h) = ready.dimensions();
            gif::GifEncoder::new_with_speed(&mut cursor, 10)
                .encode(&ready, w, h, image::ExtendedColorType::Rgba8)
                .map_err(fail)?;
        }
        "tga" => return Ok(encode_tga(&to_8bit(img))),
        "bmp" | "qoi" => {
            let format = parse_format(to)?;
            to_8bit(img).write_to(&mut cursor, format).map_err(fail)?;
        }
        _ => return Err(format!("Unsupported output image format: {to}")),
    }
    Ok(output)
}

/// Photos arrive with their fine detail already approximated, so keeping every
/// pixel would only make them several times bigger. Artwork is kept exactly.
fn encode_webp(decoded: &Decoded, from: &str, quality: Option<u8>) -> Result<Vec<u8>, String> {
    let img = to_8bit(&decoded.image);
    let (w, h) = (img.width(), img.height());
    if w.max(h) > 16_383 {
        return Err(format!(
            "WebP pictures can be at most 16,383 pixels on a side, and this one is {w} × {h}. Choose a smaller size."
        ));
    }
    let details = decoded.details.as_deref().unwrap_or_default();
    if !matches!(from, "jpg" | "jpeg" | "heic") {
        let mut out = Vec::new();
        let mut encoder = webp::WebPEncoder::new_lossless(&mut out);
        let _ = encoder.set_exif_metadata(details.to_vec());
        img.write_with_encoder(encoder)
            .map_err(|e| format!("Failed to encode WebP: {e}"))?;
        return Ok(out);
    }
    let config = zenwebp::LossyConfig::new()
        .with_quality(quality.unwrap_or(85).clamp(1, 100) as f32)
        .with_method(2);
    let layout = if has_alpha(&img) {
        zenwebp::PixelLayout::Rgba8
    } else {
        zenwebp::PixelLayout::Rgb8
    };
    let mut request = zenwebp::EncodeRequest::lossy(&config, img.as_bytes(), layout, w, h);
    if !details.is_empty() {
        request = request.with_exif(details);
    }
    request
        .encode()
        .map_err(|e| format!("Failed to encode WebP: {e}"))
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

/// GIF transparency is on/off. Semi-transparent pixels are composited onto
/// white (as they'd appear on a typical page) and only near-invisible ones
/// stay transparent; thresholding alone would leave hard, dark fringes.
fn gif_ready(img: &DynamicImage) -> DynamicImage {
    let img = to_8bit(img);
    if !has_alpha(&img) {
        return img;
    }
    let mut rgba = img.to_rgba8();
    for p in rgba.pixels_mut() {
        let a = p[3] as u32;
        if a < 16 {
            *p = image::Rgba([0, 0, 0, 0]);
        } else if a < 255 {
            let mix = |c: u8| ((c as u32 * a + 255 * (255 - a) + 127) / 255) as u8;
            *p = image::Rgba([mix(p[0]), mix(p[1]), mix(p[2]), 255]);
        }
    }
    DynamicImage::ImageRgba8(rgba)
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

fn add_to_pdf(pdf: &mut pdf::ImagePages, input: &[u8], from: &str, decoded: &Decoded) {
    let img = &decoded.image;
    let (w, h) = (img.width(), img.height());
    // The data of an upright JPG goes in as it is: no generation loss and a
    // smaller file.
    let expected = match img {
        DynamicImage::ImageLuma8(_) => Some(1),
        DynamicImage::ImageRgb8(_) => Some(3),
        _ => None,
    };
    if matches!(from, "jpg" | "jpeg")
        && !decoded.reoriented
        && !decoded.resized
        && let Some(components) = expected
        && photo::jpeg_shape(input).is_some_and(|s| s.components == components)
        && let Some(data) = photo::bare_jpeg(input)
    {
        let icc = decoded.icc.clone();
        pdf.add(
            w,
            h,
            pdf::ImageData::Jpeg {
                data,
                components,
                icc,
            },
        );
        return;
    }
    let img8 = to_8bit(img);
    let alpha = has_alpha(&img8).then(|| img8.to_rgba8().pixels().map(|p| p[3]).collect());
    pdf.add(
        w,
        h,
        pdf::ImageData::Rgb {
            rgb: img8.to_rgb8().into_raw(),
            alpha,
        },
    );
}

fn parse_format(fmt: &str) -> Result<ImageFormat, String> {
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

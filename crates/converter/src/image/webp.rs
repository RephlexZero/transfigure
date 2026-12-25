use formats::{Code, Fault, Hop, Job, Note, Raw, Report, names};
use zenwebp::{
    EncodeRequest, EncoderConfig, LosslessConfig, LossyConfig, PixelLayout,
    decoder::LoopCount,
    mux::{AnimationConfig, AnimationEncoder},
};

use super::{
    fit::{self, CEILING},
    plain_pixels, scaled, size_at,
};
use crate::io::{Input, Sink, all, only};

const LONGEST_SIDE: u32 = 16_383;
const USUAL_QUALITY: u8 = 85;

pub fn run(inputs: Vec<Input>, hop: &Hop, job: &Job, out: &mut dyn Sink) -> Result<Report, Fault> {
    let mut input = only(inputs)?;
    let data = all(&mut *input.data)?;
    let raw = Raw::read(&data)?;
    let size = [raw.width, raw.height];
    let longest = size[0].max(size[1]);
    if longest > LONGEST_SIDE {
        return Err(format!(
            "WebP pictures can be at most 16,383 pixels on a side, and this one is {} × {}. \
             Choose a smaller size.",
            size[0], size[1]
        )
        .into());
    }
    let options = &job.options;
    // Photos arrive with their fine detail already approximated, so keeping
    // every pixel would only make them several times bigger. Artwork is kept
    // exactly unless a quality is asked for.
    let lossy = raw.approximate || options.quality.is_some();
    let write = |quality: Option<u8>, edge: Option<u32>| {
        let size = edge.map_or(size, |edge| size_at(size, edge));
        if raw.frames.len() > 1 {
            animation(&raw, size, quality)
        } else {
            still(&raw, size, quality)
        }
    };
    let mut report = Report {
        size: Some(size),
        ..Report::default()
    };
    let made = match options.max_bytes {
        None => {
            let quality = options.quality.unwrap_or(USUAL_QUALITY).clamp(1, 100);
            write(lossy.then_some(quality), None)?
        }
        Some(limit) => {
            let exact = if lossy {
                None
            } else {
                Some(write(None, None)?)
            };
            match exact.filter(|made| made.len() as u64 <= limit) {
                Some(made) => made,
                None => {
                    let top = options.quality.unwrap_or(CEILING).clamp(1, 100);
                    let fitted = fit::under(limit, top, longest, true, &mut |quality, edge| {
                        write(Some(quality), edge)
                    })?;
                    if let Some(edge) = fitted.edge {
                        let [w, h] = size_at(size, edge);
                        report.size = Some([w, h]);
                        let words = format!("{w} × {h} pixels");
                        report.note(Note::about(Code::Shrunk, words));
                    }
                    fitted.made
                }
            }
        }
    };
    out.file(&names::output(&input.name, &hop.to), &made)?;
    Ok(report)
}

fn config(quality: Option<u8>) -> EncoderConfig {
    match quality {
        Some(quality) => EncoderConfig::Lossy(
            LossyConfig::new()
                .with_quality(quality as f32)
                .with_method(2),
        ),
        None => EncoderConfig::Lossless(LosslessConfig::new()),
    }
}

fn frame(raw: &Raw, at: usize, size: [u32; 2]) -> (Vec<u8>, PixelLayout) {
    let from = [raw.width, raw.height];
    let (pixels, alpha) = plain_pixels(raw, at);
    let pixels = if size == from {
        pixels
    } else {
        scaled(&pixels, from, size, alpha)
    };
    let layout = if alpha {
        PixelLayout::Rgba8
    } else {
        PixelLayout::Rgb8
    };
    (pixels, layout)
}

fn unwritten(e: impl std::fmt::Display) -> Fault {
    format!("The WebP couldn’t be written: {e}").into()
}

fn still(raw: &Raw, size: [u32; 2], quality: Option<u8>) -> Result<Vec<u8>, Fault> {
    let (pixels, layout) = frame(raw, 0, size);
    let config = config(quality);
    let mut request = match &config {
        EncoderConfig::Lossy(photo) => {
            EncodeRequest::lossy(photo, &pixels, layout, size[0], size[1])
        }
        EncoderConfig::Lossless(art) => {
            EncodeRequest::lossless(art, &pixels, layout, size[0], size[1])
        }
    };
    if !raw.exif.is_empty() {
        request = request.with_exif(&raw.exif);
    }
    request.encode().map_err(unwritten)
}

fn animation(raw: &Raw, size: [u32; 2], quality: Option<u8>) -> Result<Vec<u8>, Fault> {
    let loops = u16::try_from(raw.loops)
        .ok()
        .and_then(std::num::NonZeroU16::new)
        .map_or(LoopCount::Forever, LoopCount::Times);
    let settings = AnimationConfig {
        loop_count: loops,
        ..AnimationConfig::default()
    };
    let mut encoder = AnimationEncoder::new(size[0], size[1], settings).map_err(unwritten)?;
    let config = config(quality);
    let mut start = 0;
    for at in 0..raw.frames.len() {
        let (pixels, layout) = frame(raw, at, size);
        encoder
            .add_frame(&pixels, layout, start, &config)
            .map_err(unwritten)?;
        start += raw.frames[at].millis;
    }
    if !raw.exif.is_empty() {
        encoder.exif(raw.exif.to_vec());
    }
    let last = raw.frames.last().map_or(0, |f| f.millis);
    encoder.finalize(last).map_err(unwritten)
}

use formats::{Fault, Hop, Job, Raw, Report, names};

use super::plain_pixels;
use crate::io::{Input, Sink, all, only};

const LONGEST_SIDE: u32 = 16_383;

pub fn run(inputs: Vec<Input>, hop: &Hop, job: &Job, out: &mut dyn Sink) -> Result<Report, Fault> {
    let mut input = only(inputs)?;
    let data = all(&mut *input.data)?;
    let raw = Raw::read(&data)?;
    let (w, h) = (raw.width, raw.height);
    if w.max(h) > LONGEST_SIDE {
        return Err(format!(
            "WebP pictures can be at most 16,383 pixels on a side, and this one is {w} × {h}. \
             Choose a smaller size."
        )
        .into());
    }
    let (pixels, alpha) = plain_pixels(&raw);
    let layout = if alpha {
        zenwebp::PixelLayout::Rgba8
    } else {
        zenwebp::PixelLayout::Rgb8
    };
    // Photos arrive with their fine detail already approximated, so keeping
    // every pixel would only make them several times bigger. Artwork is kept
    // exactly unless a quality is asked for.
    let lossy = raw.approximate || job.options.quality.is_some();
    let quality = job.options.quality.unwrap_or(85).clamp(1, 100) as f32;
    let (photo, art);
    let mut request = if lossy {
        photo = zenwebp::LossyConfig::new()
            .with_quality(quality)
            .with_method(2);
        zenwebp::EncodeRequest::lossy(&photo, &pixels, layout, w, h)
    } else {
        art = zenwebp::LosslessConfig::new();
        zenwebp::EncodeRequest::lossless(&art, &pixels, layout, w, h)
    };
    if !raw.exif.is_empty() {
        request = request.with_exif(&raw.exif);
    }
    let made = request
        .encode()
        .map_err(|e| Fault::from(format!("The WebP couldn’t be written: {e}")))?;
    out.file(&names::output(&input.name, &hop.to), &made)?;
    Ok(Report {
        size: Some([w, h]),
        ..Report::default()
    })
}

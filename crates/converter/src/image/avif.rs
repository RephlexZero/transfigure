use formats::{Fault, Hop, Job, Raw, Report, names};
use image::{ExtendedColorType, ImageEncoder, codecs::avif::AvifEncoder};

use super::plain_pixels;
use crate::io::{Input, Sink, all, only};

pub fn run(inputs: Vec<Input>, hop: &Hop, job: &Job, out: &mut dyn Sink) -> Result<Report, Fault> {
    let mut input = only(inputs)?;
    let data = all(&mut *input.data)?;
    let raw = Raw::read(&data)?;
    let (w, h) = (raw.width, raw.height);
    let (pixels, alpha) = plain_pixels(&raw);
    let kind = if alpha {
        ExtendedColorType::Rgba8
    } else {
        ExtendedColorType::Rgb8
    };
    let quality = job.options.quality.unwrap_or(80).clamp(1, 100);
    let mut made = Vec::new();
    let mut encoder =
        AvifEncoder::new_with_speed_quality(&mut made, speed(w as u64 * h as u64), quality);
    let _ = encoder.set_exif_metadata(raw.exif.to_vec());
    encoder
        .write_image(&pixels, w, h, kind)
        .map_err(|e| Fault::from(format!("The AVIF couldn’t be written: {e}")))?;
    out.file(&names::output(&input.name, &hop.to), &made)?;
    Ok(Report {
        size: Some([w, h]),
        ..Report::default()
    })
}

/// Speed trades compression for time, which matters when running on one
/// thread in the browser: bigger pictures get a faster setting.
fn speed(pixels: u64) -> u8 {
    match pixels {
        0..=500_000 => 6,
        500_001..=2_000_000 => 8,
        _ => 10,
    }
}

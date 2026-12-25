use formats::{Code, Fault, Hop, Job, Note, Raw, Report, names};
use image::{ExtendedColorType, ImageEncoder, codecs::avif::AvifEncoder};

use super::{
    fit::{self, CEILING, FLOOR},
    plain_pixels, scaled, size_at,
};
use crate::io::{Input, Sink, all, only};

const USUAL_QUALITY: u8 = 80;
/// Trying out a quality on a large picture takes too long, so it is tried on
/// a copy with about this many pixels.
const SAMPLE: u64 = 1_000_000;

struct Pixels<'a> {
    data: Vec<u8>,
    alpha: bool,
    size: [u32; 2],
    exif: &'a [u8],
}

impl Pixels<'_> {
    fn write(&self, quality: u8, edge: Option<u32>) -> Result<Vec<u8>, Fault> {
        let [w, h] = edge.map_or(self.size, |edge| size_at(self.size, edge));
        let small;
        let data = if [w, h] == self.size {
            &self.data
        } else {
            small = scaled(&self.data, self.size, [w, h], self.alpha);
            &small
        };
        let kind = if self.alpha {
            ExtendedColorType::Rgba8
        } else {
            ExtendedColorType::Rgb8
        };
        let mut made = Vec::new();
        let speed = speed(w as u64 * h as u64);
        let mut encoder = AvifEncoder::new_with_speed_quality(&mut made, speed, quality);
        let _ = encoder.set_exif_metadata(self.exif.to_vec());
        encoder
            .write_image(data, w, h, kind)
            .map_err(|e| Fault::from(format!("The AVIF couldn’t be written: {e}")))?;
        Ok(made)
    }

    /// Returns the longer side as well, when it had to be made smaller.
    fn under(&self, limit: u64, top: u8) -> Result<(Vec<u8>, Option<u32>), Fault> {
        let pixels = self.size[0] as u64 * self.size[1] as u64;
        let longest = self.size[0].max(self.size[1]);
        if pixels <= SAMPLE * 3 / 2 {
            let fitted = fit::under(limit, top, longest, true, &mut |quality, edge| {
                self.write(quality, edge)
            })?;
            return Ok((fitted.made, fitted.edge));
        }
        let share = SAMPLE as f64 / pixels as f64;
        let sample = (longest as f64 * share.sqrt()) as u32;
        // Small copies have more detail for each pixel than large ones.
        let guess = fit::under(
            (limit as f64 * share * 1.1) as u64,
            top,
            sample,
            true,
            &mut |quality, edge| self.write(quality, Some(edge.unwrap_or(sample))),
        )?;
        let edge = guess
            .edge
            .map(|edge| (edge as f64 / sample as f64 * longest as f64) as u32);
        let mut least = 0;
        for quality in [guess.quality, guess.quality.saturating_sub(12).max(FLOOR)] {
            let made = self.write(quality, edge)?;
            least = made.len() as u64;
            if least <= limit {
                return Ok((made, edge));
            }
        }
        let fitted = fit::smaller(
            limit,
            guess.quality.min(60),
            edge.unwrap_or(longest),
            false,
            least,
            &mut |quality, edge| self.write(quality, edge),
        )?;
        Ok((fitted.made, fitted.edge))
    }
}

pub fn run(inputs: Vec<Input>, hop: &Hop, job: &Job, out: &mut dyn Sink) -> Result<Report, Fault> {
    let mut input = only(inputs)?;
    let data = all(&mut *input.data)?;
    let raw = Raw::read(&data)?;
    let mut report = Report::default();
    if raw.frames.len() > 1 {
        report.note(Note::new(Code::FirstFrameOnly));
    }
    let (pixels, alpha) = plain_pixels(&raw, 0);
    let pixels = Pixels {
        data: pixels,
        alpha,
        size: [raw.width, raw.height],
        exif: &raw.exif,
    };
    let options = &job.options;
    let (made, edge) = match options.max_bytes {
        None => {
            let quality = options.quality.unwrap_or(USUAL_QUALITY).clamp(1, 100);
            (pixels.write(quality, None)?, None)
        }
        Some(limit) => {
            let top = options.quality.unwrap_or(CEILING).clamp(1, 100);
            pixels.under(limit, top)?
        }
    };
    let [w, h] = edge.map_or(pixels.size, |edge| size_at(pixels.size, edge));
    report.size = Some([w, h]);
    if edge.is_some() {
        report.note(Note::about(Code::Shrunk, format!("{w} × {h} pixels")));
    }
    out.file(&names::output(&input.name, &hop.to), &made)?;
    Ok(report)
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

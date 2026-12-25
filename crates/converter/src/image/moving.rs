//! Writing GIFs, still and moving.

use formats::Fault;
use gif::{DisposalMethod, Encoder, Repeat};
use image::RgbaImage;

use super::picture::{Picture, to_8bit};

pub fn write_gif(picture: &Picture) -> Result<Vec<u8>, Fault> {
    let first = ready(to_8bit(&picture.image).into_rgba8());
    let (Ok(w), Ok(h)) = (u16::try_from(first.width()), u16::try_from(first.height())) else {
        return Err("A GIF can be at most 65,535 pixels on a side. Choose a smaller size.".into());
    };
    let unwritten = |e| Fault::from(format!("The GIF couldn’t be written: {e}"));
    let mut output = Vec::new();
    let mut encoder = Encoder::new(&mut output, w, h, &[]).map_err(unwritten)?;
    if picture.rest.is_empty() {
        encoder
            .write_frame(&part(&first, whole(&first)))
            .map_err(unwritten)?;
        drop(encoder);
        return Ok(output);
    }

    match picture.plays {
        0 => encoder.set_repeat(Repeat::Infinite).map_err(unwritten)?,
        1 => {}
        n => {
            let again = u16::try_from(n - 1).unwrap_or(u16::MAX);
            encoder
                .set_repeat(Repeat::Finite(again))
                .map_err(unwritten)?;
        }
    }
    let frames = || {
        let later = picture.rest.iter().map(|m| ready(m.image.clone()));
        std::iter::once(first.clone()).chain(later)
    };
    // Drawing over what is there can't make anything see-through again.
    let mut before: Option<RgbaImage> = None;
    let clears = frames().any(|now| {
        let gone = before.as_ref().is_some_and(|before| {
            let pairs = before.pixels().zip(now.pixels());
            pairs.into_iter().any(|(b, n)| b[3] != 0 && n[3] == 0)
        });
        before = Some(now);
        gone
    });

    let times = std::iter::once(picture.millis).chain(picture.rest.iter().map(|m| m.millis));
    let (mut elapsed, mut told) = (0u64, 0u64);
    let mut before: Option<RgbaImage> = None;
    for (now, millis) in frames().zip(times) {
        let changed = match &before {
            Some(before) if !clears => {
                let mut now = now.clone();
                for (n, b) in now.pixels_mut().zip(before.pixels()) {
                    if n == b {
                        *n = image::Rgba([0; 4]);
                    }
                }
                now
            }
            _ => now.clone(),
        };
        let area = if before.is_none() {
            whole(&changed)
        } else {
            solid(&changed)
        };
        let mut frame = part(&changed, area);
        frame.dispose = if clears {
            DisposalMethod::Background
        } else {
            DisposalMethod::Keep
        };
        // Hundredths of a second, counted from the start so that rounding
        // doesn't add up.
        elapsed += u64::from(millis);
        let until = (elapsed + 5) / 10;
        frame.delay = u16::try_from(until - told).unwrap_or(u16::MAX);
        told = until;
        encoder.write_frame(&frame).map_err(unwritten)?;
        before = Some(now);
    }
    drop(encoder);
    Ok(output)
}

type Area = [u32; 4];

fn whole(img: &RgbaImage) -> Area {
    [0, 0, img.width(), img.height()]
}

/// Around everything that isn't see-through.
fn solid(img: &RgbaImage) -> Area {
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for (x, y, p) in img.enumerate_pixels() {
        if p[3] != 0 {
            (x0, y0) = (x0.min(x), y0.min(y));
            (x1, y1) = (x1.max(x + 1), y1.max(y + 1));
        }
    }
    if x0 == u32::MAX {
        return [0, 0, 1, 1];
    }
    [x0, y0, x1 - x0, y1 - y0]
}

fn part(img: &RgbaImage, [x, y, w, h]: Area) -> gif::Frame<'static> {
    let mut pixels = image::imageops::crop_imm(img, x, y, w, h)
        .to_image()
        .into_raw();
    let mut frame = gif::Frame::from_rgba_speed(w as u16, h as u16, &mut pixels, 10);
    frame.left = x as u16;
    frame.top = y as u16;
    frame
}

/// GIF transparency is on/off. Semi-transparent pixels are composited onto
/// white (as they'd appear on a typical page) and only near-invisible ones
/// stay transparent; thresholding alone would leave hard, dark fringes.
fn ready(mut rgba: RgbaImage) -> RgbaImage {
    for p in rgba.pixels_mut() {
        let a = p[3] as u32;
        if a < 16 {
            *p = image::Rgba([0, 0, 0, 0]);
        } else if a < 255 {
            let mix = |c: u8| ((c as u32 * a + 255 * (255 - a) + 127) / 255) as u8;
            *p = image::Rgba([mix(p[0]), mix(p[1]), mix(p[2]), 255]);
        }
    }
    rgba
}

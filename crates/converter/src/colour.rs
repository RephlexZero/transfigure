//! Colour profiles. Pictures say what their numbers mean with an ICC profile
//! (or, in HEIC, a few code points); every output here is plain sRGB.

use image::{DynamicImage, GrayImage, ImageBuffer, RgbImage};
use moxcms::{ColorProfile, DataColorSpace, Layout, TransformOptions};

/// A profile that changes what the pixels look like, so it can't be ignored.
pub struct Profile {
    profile: ColorProfile,
    /// The profile as it was in the file; empty when there was none.
    pub icc: Vec<u8>,
}

/// `None` for sRGB and its many close copies. `Err` when there is a profile
/// that can't be read.
pub fn from_icc(icc: Option<Vec<u8>>) -> Result<Option<Profile>, ()> {
    let Some(icc) = icc.filter(|p| !p.is_empty()) else {
        return Ok(None);
    };
    let profile = ColorProfile::new_from_slice(&icc).map_err(|_| ())?;
    if profile.color_space == DataColorSpace::Rgb && is_srgb(&profile) {
        return Ok(None);
    }
    Ok(Some(Profile { profile, icc }))
}

/// The colours of a HEIC file that has code points instead of a profile.
pub fn from_primaries(primaries: u16) -> Option<Profile> {
    let profile = match primaries {
        9 => ColorProfile::new_bt2020(),
        11 | 12 => ColorProfile::new_display_p3(),
        _ => return None,
    };
    Some(Profile {
        profile,
        icc: Vec::new(),
    })
}

/// Pushes a grid of colours through the profile and looks for a difference.
fn is_srgb(profile: &ColorProfile) -> bool {
    let steps = [0u8, 64, 128, 192, 255];
    let mut grid = Vec::with_capacity(375);
    for r in steps {
        for g in steps {
            for b in steps {
                grid.extend([r, g, b]);
            }
        }
    }
    let mut out = vec![0u8; grid.len()];
    run8(profile, Layout::Rgb, &grid, &mut out).is_some()
        && grid.iter().zip(&out).all(|(a, b)| a.abs_diff(*b) <= 2)
}

/// `None` when the profile doesn't fit the pixels.
fn run8(from: &ColorProfile, layout: Layout, input: &[u8], out: &mut [u8]) -> Option<()> {
    let to = ColorProfile::new_srgb();
    let to_layout = match layout {
        // CMYK has four channels too, but no transparency to carry over.
        Layout::Rgba if from.color_space == DataColorSpace::Cmyk => Layout::Rgb,
        Layout::Rgba => Layout::Rgba,
        _ => Layout::Rgb,
    };
    from.create_transform_8bit(layout, &to, to_layout, TransformOptions::default())
        .ok()?
        .transform(input, out)
        .ok()
}

fn run16(from: &ColorProfile, layout: Layout, input: &[u16], out: &mut [u16]) -> Option<()> {
    from.create_transform_16bit(
        layout,
        &ColorProfile::new_srgb(),
        layout,
        TransformOptions::default(),
    )
    .ok()?
    .transform(input, out)
    .ok()
}

impl Profile {
    /// The picture in sRGB, or `None` when the profile is for another kind of
    /// picture.
    pub fn apply(&self, img: &DynamicImage) -> Option<DynamicImage> {
        let (w, h) = (img.width(), img.height());
        match (self.profile.color_space, img) {
            (DataColorSpace::Gray, DynamicImage::ImageLuma8(grey)) => {
                let mut out = RgbImage::new(w, h);
                run8(&self.profile, Layout::Gray, grey, &mut out)?;
                let one = out.pixels().map(|p| p[1]).collect();
                GrayImage::from_raw(w, h, one).map(DynamicImage::ImageLuma8)
            }
            (DataColorSpace::Rgb, DynamicImage::ImageLuma8(_)) => {
                let rgb = self.apply(&DynamicImage::ImageRgb8(img.to_rgb8()))?;
                Some(DynamicImage::ImageLuma8(rgb.to_luma8()))
            }
            (DataColorSpace::Rgb, DynamicImage::ImageRgb8(rgb)) => {
                let mut out = RgbImage::new(w, h);
                run8(&self.profile, Layout::Rgb, rgb, &mut out)?;
                Some(DynamicImage::ImageRgb8(out))
            }
            (DataColorSpace::Rgb, DynamicImage::ImageRgba8(_) | DynamicImage::ImageLumaA8(_)) => {
                let rgba = img.to_rgba8();
                let mut out = image::RgbaImage::new(w, h);
                run8(&self.profile, Layout::Rgba, &rgba, &mut out)?;
                Some(DynamicImage::ImageRgba8(out))
            }
            (DataColorSpace::Rgb, DynamicImage::ImageRgb16(rgb)) => {
                let mut out = ImageBuffer::new(w, h);
                run16(&self.profile, Layout::Rgb, rgb, &mut out)?;
                Some(DynamicImage::ImageRgb16(out))
            }
            (DataColorSpace::Rgb, DynamicImage::ImageRgba16(rgba)) => {
                let mut out = ImageBuffer::new(w, h);
                run16(&self.profile, Layout::Rgba, rgba, &mut out)?;
                Some(DynamicImage::ImageRgba16(out))
            }
            _ => None,
        }
    }
}

/// The darkest ink reflects some light, which a screen would show as dark
/// grey. Stretch the levels so that it becomes black, as print software does
/// (black point compensation).
fn screen_black(profile: &ColorProfile) -> [u8; 256] {
    let mut darkest = [0u8; 3];
    let _ = run8(profile, Layout::Rgba, &[255; 4], &mut darkest);
    let linear = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.040_45 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let black =
        0.2126 * linear(darkest[0]) + 0.7152 * linear(darkest[1]) + 0.0722 * linear(darkest[2]);
    std::array::from_fn(|v| {
        crate::image_conv::srgb_encode((linear(v as u8) - black) / (1.0 - black).max(0.01))
    })
}

/// Ink amounts (0 none, 255 full) to sRGB, through the picture's own profile
/// when it has a CMYK one. The flag says whether it did.
pub fn cmyk_to_rgb(w: u32, h: u32, ink: &[u8], icc: Option<&[u8]>) -> Option<(RgbImage, bool)> {
    if ink.len() != w as usize * h as usize * 4 {
        return None;
    }
    let mut out = RgbImage::new(w, h);
    let profile = icc
        .and_then(|p| ColorProfile::new_from_slice(p).ok())
        .filter(|p| p.color_space == DataColorSpace::Cmyk);
    if let Some(profile) = profile
        && run8(&profile, Layout::Rgba, ink, &mut out).is_some()
    {
        let levels = screen_black(&profile);
        out.iter_mut().for_each(|v| *v = levels[*v as usize]);
        return Some((out, true));
    }
    for (p, i) in out.pixels_mut().zip(ink.as_chunks::<4>().0) {
        let paper = 255 - i[3] as u32;
        for c in 0..3 {
            p[c] = (((255 - i[c] as u32) * paper + 127) / 255) as u8;
        }
    }
    Some((out, false))
}

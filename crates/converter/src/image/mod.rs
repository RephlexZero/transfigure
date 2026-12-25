//! Pictures. One engine decodes, sorts out colours and resizes; large codecs
//! have engines of their own, and pixels travel between them as `Raw`.

#[cfg(feature = "avif")]
pub mod avif;
#[cfg(feature = "image")]
mod colour;
#[cfg(feature = "image")]
mod convert;
#[cfg(feature = "image")]
mod dds;
#[cfg(feature = "image")]
mod decode;
#[cfg(feature = "image")]
mod encode;
#[cfg(any(feature = "image", feature = "webp", feature = "avif"))]
mod fit;
#[cfg(feature = "image")]
mod hdr;
#[cfg(feature = "heic")]
pub mod heic;
#[cfg(feature = "image")]
mod huffman;
#[cfg(feature = "image")]
mod moving;
#[cfg(feature = "image")]
mod pages;
#[cfg(feature = "image")]
mod photo;
#[cfg(feature = "image")]
mod picture;
#[cfg(feature = "svg")]
pub mod svg;
#[cfg(feature = "image")]
mod tiff;
#[cfg(feature = "webp")]
pub mod webp;

#[cfg(feature = "image")]
pub use convert::run;

/// One frame in 8 bits, without alpha when it is all opaque.
#[cfg(any(feature = "avif", feature = "webp"))]
fn plain_pixels(raw: &formats::Raw, frame: usize) -> (Vec<u8>, bool) {
    let pixels = &raw.frames[frame].pixels;
    let eight: std::borrow::Cow<[u8]> = match raw.depth {
        formats::Depth::Eight => std::borrow::Cow::Borrowed(pixels),
        formats::Depth::Sixteen => {
            let (pairs, _) = pixels.as_chunks::<2>();
            let sample = |p: &[u8; 2]| (u16::from_le_bytes(*p) as u32 * 255 + 32_767) / 65_535;
            pairs.iter().map(|p| sample(p) as u8).collect()
        }
    };
    let (quads, _) = eight.as_chunks::<4>();
    if quads.iter().any(|p| p[3] != 255) {
        return (eight.into_owned(), true);
    }
    let rgb = quads.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
    (rgb, false)
}

/// The size with this many pixels on the longer side.
#[cfg(any(feature = "avif", feature = "webp"))]
fn size_at([w, h]: [u32; 2], edge: u32) -> [u32; 2] {
    let longest = w.max(h).max(1) as u64;
    [w, h].map(|side| ((side as u64 * edge as u64 + longest / 2) / longest).max(1) as u32)
}

/// Averages the pixels that come together, weighing each by how solid it is.
#[cfg(any(feature = "avif", feature = "webp"))]
fn scaled(pixels: &[u8], from: [u32; 2], to: [u32; 2], alpha: bool) -> Vec<u8> {
    let each = if alpha { 4 } else { 3 };
    // How much of every source row or column belongs to each new one.
    let shares = |from: u32, to: u32| -> Vec<(usize, Vec<f32>)> {
        let step = from as f64 / to as f64;
        (0..to)
            .map(|i| {
                let (start, end) = (i as f64 * step, (i + 1) as f64 * step);
                let (first, last) = (start as usize, (end.ceil() as usize).min(from as usize));
                let part =
                    |at: usize| (end.min(at as f64 + 1.0) - start.max(at as f64)).max(0.0) as f32;
                (first, (first..last).map(part).collect())
            })
            .collect()
    };
    let (across, down) = (shares(from[0], to[0]), shares(from[1], to[1]));
    let mut out = Vec::with_capacity(to[0] as usize * to[1] as usize * each);
    let mut rows = vec![[0f32; 5]; to[0] as usize];
    for (top, tall) in &down {
        rows.fill([0.0; 5]);
        for (dy, share) in tall.iter().enumerate() {
            let line = &pixels[(top + dy) * from[0] as usize * each..];
            for (sum, (left, wide)) in rows.iter_mut().zip(&across) {
                for (dx, part) in wide.iter().enumerate() {
                    let p = &line[(left + dx) * each..][..each];
                    let area = part * share;
                    let weight = if alpha { area * p[3] as f32 } else { area };
                    for c in 0..3 {
                        sum[c] += p[c] as f32 * weight;
                    }
                    sum[3] += weight;
                    sum[4] += area;
                }
            }
        }
        for sum in &rows {
            let shade = |v: f32| (v / sum[3].max(f32::MIN_POSITIVE)).round() as u8;
            out.extend([shade(sum[0]), shade(sum[1]), shade(sum[2])]);
            if alpha {
                out.push((sum[3] / sum[4]).round() as u8);
            }
        }
    }
    out
}

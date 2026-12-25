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
#[cfg(feature = "heic")]
pub mod heic;
#[cfg(feature = "image")]
mod pages;
#[cfg(feature = "image")]
mod photo;
#[cfg(feature = "svg")]
pub mod svg;
#[cfg(feature = "webp")]
pub mod webp;

#[cfg(feature = "image")]
pub use convert::run;

/// The first frame in 8 bits, without alpha when it is all opaque.
#[cfg(any(feature = "avif", feature = "webp"))]
fn plain_pixels(raw: &formats::Raw) -> (Vec<u8>, bool) {
    let pixels = &raw.frames[0].pixels;
    let eight: Vec<u8> = match raw.depth {
        formats::Depth::Eight => pixels.to_vec(),
        formats::Depth::Sixteen => {
            let (pairs, _) = pixels.as_chunks::<2>();
            let sample = |p: &[u8; 2]| (u16::from_le_bytes(*p) as u32 * 255 + 32_767) / 65_535;
            pairs.iter().map(|p| sample(p) as u8).collect()
        }
    };
    let (quads, _) = eight.as_chunks::<4>();
    if quads.iter().any(|p| p[3] != 255) {
        return (eight, true);
    }
    let rgb = quads.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
    (rgb, false)
}

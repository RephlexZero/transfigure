//! Pictures made for screens several times brighter than paper, on ordinary
//! ones. White at 203 nits (ITU-R BT.2408) becomes white; only what is
//! brighter than most of the picture is pressed together.

use image::{DynamicImage, ImageBuffer, Rgba};

use super::picture::srgb_curve;

const WHITE: f32 = 203.0;
/// Shades up to here, as light, stay as they are.
const KNEE: f32 = 0.75;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Curve {
    Pq,
    Hlg,
}

impl Curve {
    pub fn named(transfer: u8) -> Option<Self> {
        match transfer {
            16 => Some(Curve::Pq),
            18 => Some(Curve::Hlg),
            _ => None,
        }
    }

    /// Light, where 1 is white for PQ and the brightest there is for HLG.
    fn light(self, v: f32) -> f32 {
        match self {
            Curve::Pq => {
                let y = v.powf(1.0 / 78.843_75);
                let light = ((y - 0.835_937_5).max(0.0) / (18.851_563 - 18.687_5 * y))
                    .powf(1.0 / 0.159_301_76);
                light * 10_000.0 / WHITE
            }
            Curve::Hlg if v <= 0.5 => v * v / 3.0,
            Curve::Hlg => (((v - 0.559_910_7) / 0.178_832_77).exp() + 0.284_668_92) / 12.0,
        }
    }
}

type Matrix = [[f32; 3]; 3];

const FROM_BT2020: Matrix = [
    [1.660_491, -0.587_641, -0.072_85],
    [-0.124_55, 1.132_9, -0.008_349],
    [-0.018_151, -0.100_579, 1.118_73],
];
const FROM_P3: Matrix = [
    [1.224_94, -0.224_94, 0.0],
    [-0.042_057, 1.042_057, 0.0],
    [-0.019_638, -0.078_636, 1.098_274],
];
const AS_IT_IS: Matrix = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

pub fn to_ordinary(img: &DynamicImage, curve: Curve, primaries: u8) -> DynamicImage {
    let source = img.to_rgba16();
    let light: Vec<f32> = (0..=u16::MAX)
        .map(|v| curve.light(v as f32 / 65_535.0))
        .collect();
    let shown = |p: &Rgba<u16>| {
        let mut rgb = [0, 1, 2].map(|c| light[p[c] as usize]);
        if curve == Curve::Hlg {
            // The system gamma of a 1000 nit screen.
            let luma = 0.2627 * rgb[0] + 0.678 * rgb[1] + 0.0593 * rgb[2];
            let gain = luma.powf(0.2) * 1000.0 / WHITE;
            rgb = rgb.map(|v| v * gain);
        }
        rgb
    };
    let most = |rgb: [f32; 3]| rgb[0].max(rgb[1]).max(rgb[2]);
    let peak = source.pixels().map(|p| most(shown(p))).fold(1.0, f32::max);
    let room = (peak - KNEE) / (1.0 - KNEE);
    let matrix = match primaries {
        9 => FROM_BT2020,
        11 | 12 => FROM_P3,
        _ => AS_IT_IS,
    };
    let steps: Vec<u16> = (0..=4096)
        .map(|i| (srgb_curve(i as f32 / 4096.0) * 65_535.0) as u16)
        .collect();
    let level = |v: f32| {
        let at = v.clamp(0.0, 1.0) * 4096.0;
        let i = (at as usize).min(4095);
        // Near black the curve is too steep for a table.
        if i < 64 {
            return (srgb_curve(at / 4096.0) * 65_535.0).round() as u16;
        }
        let (a, b) = (steps[i] as f32, steps[i + 1] as f32);
        (a + (b - a) * (at - i as f32)).round() as u16
    };
    let mut out = ImageBuffer::<Rgba<u16>, Vec<u16>>::new(source.width(), source.height());
    for (o, p) in out.pixels_mut().zip(source.pixels()) {
        let mut rgb = shown(p);
        let brightest = most(rgb);
        if brightest > KNEE {
            let over = (brightest - KNEE) / (1.0 - KNEE);
            let pressed = over * (1.0 + over / (room * room)) / (1.0 + over);
            let gain = (KNEE + (1.0 - KNEE) * pressed) / brightest;
            rgb = rgb.map(|v| v * gain);
        }
        let row = |r: [f32; 3]| level(r[0] * rgb[0] + r[1] * rgb[1] + r[2] * rgb[2]);
        *o = Rgba([row(matrix[0]), row(matrix[1]), row(matrix[2]), p[3]]);
    }
    DynamicImage::ImageRgba16(out)
}

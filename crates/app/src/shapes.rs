//! Every format has its own outline, with a family resemblance: images are
//! flowers, audio is a level meter, documents are cut pages, spreadsheets
//! are notched grids, data formats are regular polygons.
//!
//! All outlines have the same number of points, starting at the top centre
//! and running clockwise, so CSS can transition `clip-path` between any two.

use std::f32::consts::TAU;

use crate::utils::{Category, category_of};

const POINTS: usize = 120;
type P = (f32, f32);

fn polar(angle: f32, r: f32) -> P {
    (50.0 + r * angle.sin(), 50.0 - r * angle.cos())
}

fn flower(petals: f32, depth: f32) -> Vec<P> {
    (0..POINTS)
        .map(|i| {
            let a = i as f32 / POINTS as f32 * TAU;
            polar(a, 50.0 - depth + depth * (petals * a).cos())
        })
        .collect()
}

/// Five bars side by side, centred on the middle line. Heights in percent.
fn meter(bars: [f32; 5]) -> Vec<P> {
    let edge = |i: usize, side: f32| {
        let (x, y) = (i as f32 * 20.0, 50.0 + side * bars[i] / 2.0);
        [(x, y), (x + 20.0, y)]
    };
    let top = |i| edge(i, -1.0);
    // Top of the middle bar rightwards, back along the bottom, then the rest
    // of the top.
    let mut p = vec![(50.0, top(2)[0].1), top(2)[1]];
    p.extend((3..5).flat_map(top));
    p.extend((0..5).rev().flat_map(|i| {
        let [l, r] = edge(i, 1.0);
        [r, l]
    }));
    p.extend((0..2).flat_map(top));
    p.push(top(2)[0]);
    p
}

/// A portrait page with its corners cut: top right, bottom right, bottom
/// left, top left.
fn page(cuts: [f32; 4]) -> Vec<P> {
    let (l, r) = (10.0, 90.0);
    let [tr, br, bl, tl] = cuts;
    vec![
        (50.0, 0.0),
        (r - tr, 0.0),
        (r, tr),
        (r, 100.0 - br),
        (r - br, 100.0),
        (l + bl, 100.0),
        (l, 100.0 - bl),
        (l, tl),
        (l + tl, 0.0),
    ]
}

/// A square with `n` notches along every side, where grid lines would end.
fn grid(n: usize, depth: f32) -> Vec<P> {
    let (lo, hi, half) = (2.0, 98.0, 3.0);
    let mut side = Vec::new();
    for i in 1..=n {
        let x = lo + (hi - lo) * i as f32 / (n + 1) as f32;
        side.extend([
            (x - half, lo),
            (x - half, lo + depth),
            (x + half, lo + depth),
            (x + half, lo),
        ]);
    }
    let mut p = Vec::new();
    for turn in 0..4 {
        for &(x, y) in std::iter::once(&(lo, lo)).chain(&side) {
            p.push(match turn {
                0 => (x, y),
                1 => (100.0 - y, x),
                2 => (100.0 - x, 100.0 - y),
                _ => (y, 100.0 - x),
            });
        }
    }
    // Start from the point nearest the top centre, like every other shape.
    let start = p
        .iter()
        .position(|&(x, y)| x >= 50.0 && y < 50.0)
        .unwrap_or(0);
    p.rotate_left(start);
    p
}

fn regular(sides: usize) -> Vec<P> {
    (0..sides)
        .map(|i| polar(i as f32 / sides as f32 * TAU, 50.0))
        .collect()
}

fn burst(spikes: usize) -> Vec<P> {
    (0..spikes * 2)
        .map(|i| {
            let r = if i % 2 == 0 { 50.0 } else { 38.0 };
            polar(i as f32 / (spikes * 2) as f32 * TAU, r)
        })
        .collect()
}

fn outline(ext: &str) -> Vec<P> {
    match ext {
        "jpg" => flower(8.0, 5.0),
        "png" => flower(6.0, 6.0),
        "webp" => flower(10.0, 4.0),
        "heic" => flower(5.0, 9.0),
        "avif" => flower(12.0, 4.0),
        "gif" => flower(4.0, 9.0),
        "svg" => flower(3.0, 8.0),
        "bmp" => flower(7.0, 6.0),
        "tiff" => flower(9.0, 5.0),
        "ico" => flower(4.0, 5.0),
        "qoi" => flower(5.0, 5.0),
        "tga" => flower(6.0, 10.0),
        "dds" => flower(7.0, 9.0),
        "hdr" => flower(8.0, 9.0),
        "exr" => flower(10.0, 7.0),
        "mp3" => meter([44.0, 84.0, 60.0, 100.0, 36.0]),
        "wav" => meter([30.0, 64.0, 100.0, 64.0, 30.0]),
        "flac" => meter([100.0, 76.0, 54.0, 76.0, 100.0]),
        "m4a" => meter([60.0, 100.0, 40.0, 80.0, 50.0]),
        "aac" => meter([36.0, 56.0, 76.0, 100.0, 80.0]),
        "ogg" => meter([80.0, 40.0, 100.0, 40.0, 80.0]),
        "aiff" => meter([100.0, 82.0, 64.0, 46.0, 28.0]),
        "caf" => meter([50.0, 100.0, 100.0, 50.0, 70.0]),
        "pdf" => page([30.0, 0.0, 0.0, 0.0]),
        "docx" => page([24.0, 0.0, 24.0, 0.0]),
        "html" => page([24.0, 0.0, 0.0, 24.0]),
        "md" => page([0.0, 30.0, 0.0, 0.0]),
        "txt" => page([0.0; 4]),
        "odt" => page([16.0; 4]),
        "rtf" => page([0.0, 24.0, 24.0, 0.0]),
        "xlsx" => grid(2, 10.0),
        "csv" => grid(3, 8.0),
        "tsv" => grid(1, 14.0),
        "xls" => grid(2, 18.0),
        "ods" => grid(4, 8.0),
        "json" => regular(6),
        "yaml" => regular(5),
        "toml" => regular(8),
        "xml" => regular(4),
        "base64" => burst(12),
        _ => match category_of(ext) {
            Category::Image => flower(8.0, 5.0),
            _ => flower(1.0, 0.0),
        },
    }
}

/// The outline as a CSS `polygon()`.
pub fn polygon(ext: &str) -> String {
    let lower = ext.to_lowercase();
    let mut p = outline(converter::canonical(&lower));
    // Split the longest edge until the count is right: corners stay exact.
    while p.len() < POINTS {
        let next = |i: usize| p[(i + 1) % p.len()];
        let len = |i: usize| {
            let ((ax, ay), (bx, by)) = (p[i], next(i));
            (bx - ax).powi(2) + (by - ay).powi(2)
        };
        let i = (0..p.len())
            .max_by(|&a, &b| len(a).total_cmp(&len(b)))
            .unwrap_or(0);
        let ((ax, ay), (bx, by)) = (p[i], next(i));
        p.insert(i + 1, ((ax + bx) / 2.0, (ay + by) / 2.0));
    }
    let points: Vec<String> = p.iter().map(|(x, y)| format!("{x:.1}% {y:.1}%")).collect();
    format!("polygon({})", points.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_outline_can_morph_into_every_other() {
        for ext in converter::ALL_INPUT_FORMATS
            .iter()
            .copied()
            .chain(crate::utils::all_outputs())
            .chain(["", "zzz"])
        {
            let p = polygon(ext);
            assert_eq!(p.matches(',').count(), POINTS - 1, "{ext}");
        }
    }

    #[test]
    fn outlines_stay_in_the_box() {
        for ext in converter::ALL_INPUT_FORMATS {
            for (x, y) in outline(converter::canonical(ext)) {
                assert!((-0.1..=100.1).contains(&x), "{ext} {x}");
                assert!((-0.1..=100.1).contains(&y), "{ext} {y}");
            }
        }
    }
}

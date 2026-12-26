//! Frames at a new size, in the colours that video players expect. Browsers
//! that do this themselves shift the colours or label them wrongly.

use wasm_bindgen::prelude::*;

const ONE: i32 = 1 << 12;

/// For every new pixel, where to start in the old row and how much of each.
type Shares = Vec<(usize, Vec<i32>)>;

/// The Catmull-Rom curve, widened when shrinking so that detail can't alias.
fn shares(from: usize, to: usize) -> Shares {
    let ratio = from as f32 / to as f32;
    let wide = ratio.max(1.0);
    let curve = |x: f32| match x.abs() {
        x if x < 1.0 => (1.5 * x - 2.5) * x * x + 1.0,
        x if x < 2.0 => ((-0.5 * x + 2.5) * x - 4.0) * x + 2.0,
        _ => 0.0,
    };
    let one = |i: usize| {
        let middle = (i as f32 + 0.5) * ratio - 0.5;
        let first = (middle - 2.0 * wide).ceil().max(0.0) as usize;
        let last = ((middle + 2.0 * wide).floor() as usize).min(from - 1);
        let parts: Vec<f32> = (first..=last)
            .map(|k| curve((k as f32 - middle) / wide))
            .collect();
        let sum: f32 = parts.iter().sum();
        let mut whole: Vec<i32> = parts
            .iter()
            .map(|p| (p / sum * ONE as f32).round() as i32)
            .collect();
        let most = (0..whole.len()).max_by_key(|k| whole[*k]).unwrap_or(0);
        whole[most] += ONE - whole.iter().sum::<i32>();
        (first, whole)
    };
    (0..to).map(one).collect()
}

/// One channel of a picture whose samples are `step` bytes apart.
struct Plane<'a> {
    bytes: &'a [u8],
    step: usize,
    stride: usize,
    size: (usize, usize),
}

impl Plane<'_> {
    fn scale(&self, out: &mut [u8], (width, height): (usize, usize)) {
        let (across, down) = (shares(self.size.0, width), shares(self.size.1, height));
        let mut row = vec![0i32; self.stride];
        for (out, (first, parts)) in out.chunks_exact_mut(width).zip(&down) {
            row.fill(0);
            for (k, part) in parts.iter().enumerate() {
                let line = &self.bytes[(first + k) * self.stride..];
                for (sum, byte) in row.iter_mut().zip(line) {
                    *sum += i32::from(*byte) * part;
                }
            }
            for (out, (first, parts)) in out.iter_mut().zip(&across) {
                let taken = row[first * self.step..].iter().step_by(self.step);
                let sum: i64 = taken
                    .zip(parts)
                    .map(|(v, p)| i64::from(*v) * i64::from(*p))
                    .sum();
                *out = ((sum + (1 << 23)) >> 24).clamp(0, 255) as u8;
            }
        }
    }
}

fn enough(bytes: &[u8], needed: usize, sides: [usize; 4]) -> Result<(), String> {
    let even = sides[2].is_multiple_of(2) && sides[3].is_multiple_of(2);
    match bytes.len() >= needed && even && !sides.contains(&0) {
        true => Ok(()),
        false => Err("a frame isn't the size it says".into()),
    }
}

/// A frame that already is Y, U and V, with its colours left as they are.
/// Takes I420, or NV12 where U and V take turns. Gives I420.
#[wasm_bindgen]
pub fn scale_yuv(
    bytes: &[u8],
    turns: bool,
    width: usize,
    height: usize,
    to_width: usize,
    to_height: usize,
) -> Result<Vec<u8>, String> {
    let half = (width.div_ceil(2), height.div_ceil(2));
    let to_half = (to_width / 2, to_height / 2);
    let (light, colour) = (width * height, half.0 * half.1);
    enough(
        bytes,
        light + 2 * colour,
        [width, height, to_width, to_height],
    )?;
    let mut out = vec![0; to_width * to_height + 2 * to_half.0 * to_half.1];
    let (y, uv) = out.split_at_mut(to_width * to_height);
    let (u, v) = uv.split_at_mut(to_half.0 * to_half.1);
    let plane = |from: usize, step: usize, size: (usize, usize)| Plane {
        bytes: &bytes[from..],
        step,
        stride: size.0 * step,
        size,
    };
    plane(0, 1, (width, height)).scale(y, (to_width, to_height));
    let (step, second) = if turns { (2, 1) } else { (1, colour) };
    plane(light, step, half).scale(u, to_half);
    plane(light + second, step, half).scale(v, to_half);
    Ok(out)
}

/// A frame in red, green and blue with a fourth byte unused, as I420 in the
/// colours of BT.709 with room above white and below black.
#[wasm_bindgen]
pub fn scale_rgb(
    bytes: &[u8],
    blue_first: bool,
    width: usize,
    height: usize,
    to_width: usize,
    to_height: usize,
) -> Result<Vec<u8>, String> {
    enough(
        bytes,
        width * height * 4,
        [width, height, to_width, to_height],
    )?;
    let count = to_width * to_height;
    let mut colours = vec![0; count * 3];
    for (c, out) in colours.chunks_exact_mut(count).enumerate() {
        let from = &bytes[if blue_first { 2 - c } else { c }..];
        if (width, height) == (to_width, to_height) {
            for (out, byte) in out.iter_mut().zip(from.iter().step_by(4)) {
                *out = *byte;
            }
        } else {
            let plane = Plane {
                bytes: from,
                step: 4,
                stride: width * 4,
                size: (width, height),
            };
            plane.scale(out, (to_width, to_height));
        }
    }
    let (r, rest) = colours.split_at(count);
    let (g, b) = rest.split_at(count);
    let (half, down) = (to_width / 2, to_height / 2);
    let mut out = vec![0; count + 2 * half * down];
    let (y, uv) = out.split_at_mut(count);
    let int = |v: &u8| i32::from(*v);
    for (((y, r), g), b) in y.iter_mut().zip(r).zip(g).zip(b) {
        let sum = 11_966 * int(r) + 40_254 * int(g) + 4_064 * int(b);
        *y = ((sum + (16 << 16) + (1 << 15)) >> 16) as u8;
    }
    let (u, v) = uv.split_at_mut(half * down);
    for at in 0..half * down {
        let corner = 2 * (at / half) * to_width + 2 * (at % half);
        let four = [corner, corner + 1, corner + to_width, corner + to_width + 1];
        let [r, g, b] = [r, g, b].map(|c| four.iter().map(|k| int(&c[*k])).sum::<i32>());
        let middle = (128 << 18) + (1 << 17);
        u[at] = ((-6_596 * r - 22_189 * g + 28_784 * b + middle) >> 18).clamp(0, 255) as u8;
        v[at] = ((28_784 * r - 26_145 * g - 2_639 * b + middle) >> 18).clamp(0, 255) as u8;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a player makes of one pixel of BT.709.
    fn shown(y: u8, u: u8, v: u8) -> [i32; 3] {
        let (y, u, v) = (
            1.164_38 * (f64::from(y) - 16.0),
            f64::from(u) - 128.0,
            f64::from(v) - 128.0,
        );
        let rgb = [
            y + 1.792_74 * v,
            y - 0.213_25 * u - 0.532_91 * v,
            y + 2.112_4 * u,
        ];
        rgb.map(|c| c.round() as i32)
    }

    #[test]
    fn flat_colours_come_back_within_two_steps() {
        for colour in [[255, 255, 255], [0, 0, 0], [200, 30, 40], [10, 90, 220]] {
            for blue_first in [false, true] {
                let [r, g, b] = colour;
                let pixel = if blue_first {
                    [b, g, r, 9]
                } else {
                    [r, g, b, 9]
                };
                let frame = pixel.repeat(30 * 20);
                for to in [(30, 20), (16, 12), (60, 44)] {
                    let out = scale_rgb(&frame, blue_first, 30, 20, to.0, to.1).unwrap();
                    let light = to.0 * to.1;
                    let back = shown(out[0], out[light], out[light + light / 4]);
                    let off = back
                        .iter()
                        .zip(colour)
                        .map(|(a, b)| (a - i32::from(b)).abs());
                    assert!(off.max() <= Some(2), "{colour:?} came back as {back:?}");
                }
            }
        }
    }

    #[test]
    fn both_layouts_of_a_frame_scale_alike() {
        let (w, h) = (31, 17);
        let light: Vec<u8> = (0..w * h).map(|i| (i * 7 % 251) as u8).collect();
        let u: Vec<u8> = (0..16 * 9).map(|i| (i % 200) as u8).collect();
        let v: Vec<u8> = (0..16 * 9).map(|i| (255 - i % 200) as u8).collect();
        let apart = [&light[..], &u, &v].concat();
        let turns: Vec<u8> = u.iter().zip(&v).flat_map(|(u, v)| [*u, *v]).collect();
        let turns = [&light[..], &turns].concat();
        let a = scale_yuv(&apart, false, w, h, 20, 10).unwrap();
        assert_eq!(a, scale_yuv(&turns, true, w, h, 20, 10).unwrap());
        assert_eq!(a.len(), 20 * 10 * 3 / 2);
    }

    #[test]
    fn a_frame_that_is_too_short_is_an_error() {
        assert!(scale_yuv(&[0; 100], false, 16, 16, 8, 8).is_err());
        assert!(scale_rgb(&[0; 100], false, 16, 16, 8, 8).is_err());
        assert!(scale_rgb(&[0; 1024], false, 16, 16, 7, 8).is_err());
        assert!(scale_rgb(&[], false, 0, 0, 8, 8).is_err());
    }
}

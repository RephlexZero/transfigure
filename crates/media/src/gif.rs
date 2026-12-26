//! Moving GIFs. One is written with a single set of colours for all of its
//! frames, and only what changed, so a still background costs almost nothing.

use std::io::Cursor;

use gif::{ColorOutput, DecodeOptions, Decoder, DisposalMethod, Encoder, Frame, Repeat};
use wasm_bindgen::prelude::*;

/// The place in the colour table for what stays as it was.
const SAME: u8 = 255;
const STEPS: usize = 1 << 15;
const ROUNDS: usize = 4;
/// A pixel this close to what is there already isn't written again.
const TOLERANCE: i32 = 6;

type Colour = [f32; 3];
/// A colour and how much it counts.
type Point = (Colour, f32);

#[wasm_bindgen]
pub struct Gif {
    encoder: Option<Encoder<Vec<u8>>>,
    size: [usize; 2],
    /// Sums of red, green and blue, and how many, for each rough colour.
    seen: Vec<[u64; 4]>,
    /// The nearest of our colours for each rough colour.
    nearest: Vec<u8>,
    now: Vec<u8>,
}

fn rough(p: &[u8]) -> usize {
    (p[0] as usize >> 3) << 10 | (p[1] as usize >> 3) << 5 | p[2] as usize >> 3
}

fn nearest(colours: &[Colour], p: &Colour) -> usize {
    let far = |c: &Colour| {
        let [r, g, b] = [0, 1, 2].map(|i| (p[i] - c[i]).powi(2));
        r * 0.3 + g * 0.59 + b * 0.11
    };
    let all = colours.iter().map(far).enumerate();
    all.min_by(|a, b| a.1.total_cmp(&b.1)).map_or(0, |(i, _)| i)
}

fn mean(points: &[Point]) -> Colour {
    let all: f32 = points.iter().map(|p| p.1).sum();
    std::array::from_fn(|c| points.iter().map(|p| p.0[c] * p.1).sum::<f32>() / all)
}

/// The channel in which a group of colours differs most, and how much.
fn spread(points: &[Point]) -> (usize, f32) {
    if points.len() < 2 {
        return (0, 0.0);
    }
    let middle = mean(points);
    let one = |c: usize| {
        let sum = points.iter().map(|p| (p.0[c] - middle[c]).powi(2) * p.1);
        (c, sum.sum::<f32>())
    };
    (0..3)
        .map(one)
        .fold((0, 0.0), |a, b| if b.1 > a.1 { b } else { a })
}

/// Splits the most varied group in two until there are enough, then lets
/// every colour move to the middle of those nearest to it.
fn choose(mut points: Vec<Point>) -> Vec<Colour> {
    let mut groups = vec![(0, points.len(), spread(&points))];
    while groups.len() < SAME as usize {
        let most = (0..groups.len()).max_by(|a, b| groups[*a].2.1.total_cmp(&groups[*b].2.1));
        let Some(at) = most.filter(|at| groups[*at].2.1 > 0.0) else {
            break;
        };
        let (from, to, (c, _)) = groups.swap_remove(at);
        let group = &mut points[from..to];
        let middle = mean(group)[c];
        group.sort_unstable_by(|a, b| a.0[c].total_cmp(&b.0[c]));
        let cut = group.partition_point(|p| p.0[c] <= middle);
        let cut = cut.clamp(1, group.len() - 1);
        let (low, high) = group.split_at(cut);
        let (low, high) = (spread(low), spread(high));
        groups.push((from, from + cut, low));
        groups.push((from + cut, to, high));
    }
    let mut colours: Vec<Colour> = groups.iter().map(|g| mean(&points[g.0..g.1])).collect();
    for _ in 0..ROUNDS {
        let mut near: Vec<Vec<Point>> = vec![Vec::new(); colours.len()];
        for p in &points {
            near[nearest(&colours, &p.0)].push(*p);
        }
        for (colour, near) in colours.iter_mut().zip(near) {
            if !near.is_empty() {
                *colour = mean(&near);
            }
        }
    }
    colours
}

#[wasm_bindgen]
impl Gif {
    #[wasm_bindgen(constructor)]
    pub fn new(width: u16, height: u16) -> Self {
        Self {
            encoder: None,
            size: [width.into(), height.into()],
            seen: vec![[0; 4]; STEPS],
            nearest: Vec::new(),
            now: Vec::new(),
        }
    }

    /// Shows a frame whose colours are to be among ours.
    pub fn sample(&mut self, frame: &[u8]) {
        for p in frame.as_chunks::<4>().0 {
            let sums = &mut self.seen[rough(p)];
            for (sum, v) in sums.iter_mut().zip([p[0], p[1], p[2], 1]) {
                *sum += u64::from(v);
            }
        }
    }

    fn begin(&mut self, frame: &[u8]) -> Result<Encoder<Vec<u8>>, String> {
        self.sample(frame);
        let point = |sums: &[u64; 4]| {
            let count = sums[3] as f32;
            let colour = [0, 1, 2].map(|c| sums[c] as f32 / count);
            (colour, count.sqrt())
        };
        let colours = choose(self.seen.iter().filter(|s| s[3] > 0).map(point).collect());
        let middle = |i: usize, shift: usize| ((i >> shift & 31) * 8 + 4) as f32;
        self.nearest = (0..STEPS)
            .map(|i| nearest(&colours, &[middle(i, 10), middle(i, 5), middle(i, 0)]) as u8)
            .collect();
        let mut table: Vec<u8> = colours.iter().flatten().map(|c| c.round() as u8).collect();
        table.resize(256 * 3, 0);
        let [width, height] = self.size.map(|n| n as u16);
        let mut encoder =
            Encoder::new(Vec::new(), width, height, &table).map_err(|e| e.to_string())?;
        encoder
            .set_repeat(Repeat::Infinite)
            .map_err(|e| e.to_string())?;
        Ok(encoder)
    }

    /// Adds a frame that stays for so many hundredths of a second.
    pub fn add(&mut self, frame: &[u8], stays: u16) -> Result<(), String> {
        let [width, height] = self.size;
        if frame.len() != width * height * 4 || frame.is_empty() {
            return Err("a frame isn't the size it says".into());
        }
        let first = self.encoder.is_none();
        let mut encoder = match self.encoder.take() {
            Some(encoder) => encoder,
            None => {
                self.now = frame.to_vec();
                self.begin(frame)?
            }
        };
        let mut places = vec![SAME; width * height];
        let (mut left, mut top, mut right, mut bottom) = (width, height, 0, 0);
        let (new, old) = (frame.as_chunks::<4>().0, self.now.as_chunks_mut::<4>().0);
        let pixels = new.iter().zip(old);
        for (at, ((p, now), place)) in pixels.zip(&mut places).enumerate() {
            let near = |c: usize| (i32::from(p[c]) - i32::from(now[c])).abs() <= TOLERANCE;
            if !first && (0..3).all(near) {
                continue;
            }
            // Compared with what was last written, so slow fades still show.
            *now = *p;
            *place = self.nearest[rough(p)];
            let (x, y) = (at % width, at / width);
            (left, right) = (left.min(x), right.max(x + 1));
            (top, bottom) = (top.min(y), bottom.max(y + 1));
        }
        if right == 0 {
            (left, top, right, bottom) = (0, 0, 1, 1);
        }
        let rows = places.chunks_exact(width).take(bottom).skip(top);
        let part: Vec<u8> = rows.flat_map(|row| &row[left..right]).copied().collect();
        let written = encoder.write_frame(&Frame {
            left: left as u16,
            top: top as u16,
            width: (right - left) as u16,
            height: (bottom - top) as u16,
            delay: stays,
            dispose: DisposalMethod::Keep,
            transparent: Some(SAME),
            buffer: part.into(),
            ..Frame::default()
        });
        self.encoder = Some(encoder);
        written.map_err(|e| e.to_string())
    }

    pub fn finish(&mut self) -> Result<Vec<u8>, String> {
        let encoder = self.encoder.take().ok_or("there are no frames")?;
        encoder.into_inner().map_err(|e| e.to_string())
    }
}

/// The frames of a GIF, one after another, as they show on white.
#[wasm_bindgen]
pub struct Moving {
    decoder: Decoder<Cursor<Vec<u8>>>,
    now: Vec<u8>,
    clear: bool,
}

/// Players show frames that ask for no time at all for a tenth of a second.
const USUAL: u16 = 10;

#[wasm_bindgen]
impl Moving {
    #[wasm_bindgen(constructor)]
    pub fn new(bytes: Vec<u8>) -> Result<Self, String> {
        let mut options = DecodeOptions::new();
        options.set_color_output(ColorOutput::RGBA);
        let decoder = options
            .read_info(Cursor::new(bytes))
            .map_err(|e| e.to_string())?;
        let count = usize::from(decoder.width()) * usize::from(decoder.height());
        Ok(Self {
            decoder,
            now: vec![0; count * 4],
            clear: false,
        })
    }

    #[wasm_bindgen(getter)]
    pub fn width(&self) -> u16 {
        self.decoder.width()
    }

    #[wasm_bindgen(getter)]
    pub fn height(&self) -> u16 {
        self.decoder.height()
    }

    /// Whether any part so far was see-through down to the page.
    #[wasm_bindgen(getter)]
    pub fn clear(&self) -> bool {
        self.clear
    }

    /// Draws the next frame into `out`. Gives how many hundredths of a second
    /// it stays, or nothing after the last. A file that was cut short ends
    /// with its last whole frame.
    pub fn draw(&mut self, out: &mut [u8]) -> Option<u16> {
        let (width, height) = (usize::from(self.width()), usize::from(self.height()));
        let frame = self.decoder.read_next_frame().ok()??;
        let before = (frame.dispose == DisposalMethod::Previous).then(|| self.now.clone());
        let across = usize::from(frame.width).max(1);
        let place = |i: usize| {
            let (x, y) = (i % across, i / across);
            let (x, y) = (x + usize::from(frame.left), y + usize::from(frame.top));
            (x < width && y < height).then_some(y * width + x)
        };
        let now = self.now.as_chunks_mut::<4>().0;
        let new = frame.buffer.as_chunks::<4>().0;
        for (i, pixel) in new.iter().enumerate().filter(|(_, p)| p[3] > 0) {
            if let Some(at) = place(i) {
                now[at] = *pixel;
            }
        }
        for (out, pixel) in out.as_chunks_mut::<4>().0.iter_mut().zip(&*now) {
            self.clear |= pixel[3] == 0;
            *out = if pixel[3] == 0 { [255; 4] } else { *pixel };
        }
        if frame.dispose == DisposalMethod::Background {
            for at in (0..new.len()).filter_map(place) {
                now[at] = [0; 4];
            }
        }
        if let Some(before) = before {
            self.now = before;
        }
        Some(match frame.delay {
            0 | 1 => USUAL,
            stays => stays,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(at: usize) -> Vec<u8> {
        let one = |i: usize| match (i % 40 / 8 == at, i / 40 < 10) {
            (true, _) => [230, 20, 30, 255],
            (_, true) => [20, 30, 200, 255],
            _ => [250, 250, 240, 255],
        };
        (0..40 * 20).flat_map(one).collect()
    }

    #[test]
    fn frames_read_back_as_they_were() {
        let mut gif = Gif::new(40, 20);
        for at in 0..4 {
            gif.add(&frame(at), 8).unwrap();
        }
        let mut moving = Moving::new(gif.finish().unwrap()).unwrap();
        assert_eq!((moving.width(), moving.height()), (40, 20));
        let mut now = frame(0);
        for at in 0..4 {
            assert_eq!(moving.draw(&mut now), Some(8));
            let off = now.iter().zip(frame(at)).map(|(a, b)| a.abs_diff(b)).max();
            assert!(off <= Some(TOLERANCE as u8), "frame {at} is off by {off:?}");
        }
        assert_eq!(moving.draw(&mut now), None);
        assert!(!moving.clear());
    }

    /// Two red squares that come and go in different ways on nothing at all.
    #[test]
    fn frames_are_cleared_as_they_ask() {
        for (dispose, left) in [
            (DisposalMethod::Keep, true),
            (DisposalMethod::Background, false),
            (DisposalMethod::Previous, false),
        ] {
            let mut encoder = Encoder::new(Vec::new(), 4, 1, &[200, 0, 0]).unwrap();
            for at in [0, 2] {
                let square = Frame {
                    left: at,
                    width: 2,
                    height: 1,
                    dispose,
                    buffer: vec![0, 0].into(),
                    ..Frame::default()
                };
                encoder.write_frame(&square).unwrap();
            }
            let mut moving = Moving::new(encoder.into_inner().unwrap()).unwrap();
            let mut now = [0; 16];
            assert_eq!(moving.draw(&mut now), Some(USUAL));
            assert_eq!(
                now[..12],
                [200, 0, 0, 255, 200, 0, 0, 255, 255, 255, 255, 255]
            );
            assert!(moving.draw(&mut now).is_some());
            assert_eq!(now[0..2] == [200, 0], left, "{dispose:?}");
            assert_eq!(now[8..10], [200, 0]);
            assert!(moving.clear());
        }
    }

    #[test]
    fn a_still_background_costs_little() {
        let size = |frames: usize| {
            let mut gif = Gif::new(40, 20);
            for _ in 0..frames {
                gif.add(&frame(1), 8).unwrap();
            }
            gif.finish().unwrap().len()
        };
        assert!(size(11) - size(1) < 10 * 30);
    }

    #[test]
    fn no_frames_or_odd_ones_are_errors() {
        assert!(Gif::new(4, 4).finish().is_err());
        assert!(Gif::new(4, 4).add(&[0; 5], 1).is_err());
    }
}

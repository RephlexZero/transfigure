//! A FLAC writer that takes sound as it arrives. It covers what the format
//! allows and off-the-shelf pure Rust encoders refuse or blow up on: any rate
//! up to 655,350 Hz, and 24-bit sound, which needs wide Rice parameters and a
//! stored fallback for blocks that don't compress.

use md5::{Digest, Md5};

const BLOCK: usize = 4096;
const MAX_ORDER: usize = 8;
/// Where the facts about the whole stream go.
pub const INFO_AT: u64 = 8;

pub struct FlacWriter {
    /// Finished frames, until someone takes them.
    pub out: Vec<u8>,
    channels: usize,
    bits: u32,
    rate: u32,
    /// Interleaved samples waiting for a full block.
    waiting: Vec<i32>,
    frame: u64,
    samples: u64,
    frame_sizes: Option<(usize, usize)>,
    md5: Md5,
}

impl FlacWriter {
    pub fn new(channels: usize, rate: u32, bits: u32) -> Result<Self, String> {
        if !(1..=8).contains(&channels) {
            return Err(format!(
                "FLAC holds at most 8 channels, and this file has {channels}."
            ));
        }
        if !(1..=655_350).contains(&rate) {
            return Err(format!("FLAC can’t hold a sample rate of {rate} Hz."));
        }
        let mut out = b"fLaC\x80\0\0\x22".to_vec();
        out.resize(42, 0);
        Ok(Self {
            out,
            channels,
            bits,
            rate,
            waiting: Vec::with_capacity(BLOCK * channels),
            frame: 0,
            samples: 0,
            frame_sizes: None,
            md5: Md5::new(),
        })
    }

    /// Metadata blocks that follow STREAMINFO, as `tagwrite` makes them.
    pub fn add_blocks(&mut self, blocks: &[u8]) {
        if !blocks.is_empty() {
            self.out[4] &= 0x7f;
            self.out.extend_from_slice(blocks);
        }
    }

    pub fn push(&mut self, samples: impl Iterator<Item = i32>) {
        for s in samples {
            self.waiting.push(s);
            if self.waiting.len() == BLOCK * self.channels {
                self.write_block();
            }
        }
    }

    /// Writes what is left, and returns what belongs at `INFO_AT` now that
    /// the whole length is known.
    pub fn finish(&mut self) -> Vec<u8> {
        self.write_block();
        let (small, large) = self.frame_sizes.unwrap_or((0, 0));
        let mut info = Bits::default();
        info.put(BLOCK as u64, 16);
        info.put(BLOCK as u64, 16);
        info.put(small as u64, 24);
        info.put(large as u64, 24);
        info.put(self.rate as u64, 20);
        info.put(self.channels as u64 - 1, 3);
        info.put(self.bits as u64 - 1, 5);
        // A count that doesn't fit is written as "unknown".
        info.put(
            if self.samples >> 36 == 0 {
                self.samples
            } else {
                0
            },
            36,
        );
        let mut head = info.bytes();
        head.extend_from_slice(&std::mem::take(&mut self.md5).finalize());
        head
    }

    fn write_block(&mut self) {
        let waiting = std::mem::take(&mut self.waiting);
        let n = waiting.len() / self.channels;
        if n == 0 {
            return;
        }
        let width = self.bits as usize / 8;
        let mut raw = Vec::with_capacity(waiting.len() * width);
        for s in &waiting {
            raw.extend_from_slice(&s.to_le_bytes()[..width]);
        }
        self.md5.update(&raw);

        let signals: Vec<Vec<i32>> = (0..self.channels)
            .map(|c| {
                waiting
                    .iter()
                    .skip(c)
                    .step_by(self.channels)
                    .copied()
                    .collect()
            })
            .collect();
        let (assignment, subframes) = self.arrange(signals);

        let mut bits = Bits::default();
        bits.put(0xfff8, 16);
        let short = n != BLOCK;
        bits.put(if short { 0b0111 } else { 0b1100 }, 4);
        bits.put(rate_code(self.rate), 4);
        bits.put(assignment, 4);
        bits.put(if self.bits == 24 { 0b110 } else { 0b100 }, 3);
        bits.put(0, 1);
        put_utf8(&mut bits, self.frame);
        if short {
            bits.put(n as u64 - 1, 16);
        }
        bits.put(crc8(&bits.done) as u64, 8);
        for (signal, depth) in &subframes {
            write_subframe(&mut bits, signal, *depth);
        }
        let mut frame = bits.bytes();
        let crc = crc16(&frame);
        frame.extend(crc.to_be_bytes());

        self.frame_sizes = Some(match self.frame_sizes {
            None => (frame.len(), frame.len()),
            Some((small, large)) => (small.min(frame.len()), large.max(frame.len())),
        });
        self.out.extend(frame);
        self.frame += 1;
        self.samples += n as u64;
        self.waiting = waiting;
        self.waiting.clear();
    }

    /// Stereo is often smaller as one side and the difference between them.
    fn arrange(&self, mut signals: Vec<Vec<i32>>) -> (u64, Vec<(Vec<i32>, u32)>) {
        let bits = self.bits;
        if self.channels != 2 {
            let code = self.channels as u64 - 1;
            return (code, signals.into_iter().map(|s| (s, bits)).collect());
        }
        let right = signals.pop().unwrap_or_default();
        let left = signals.pop().unwrap_or_default();
        let side: Vec<i32> = left.iter().zip(&right).map(|(l, r)| l - r).collect();
        let mid: Vec<i32> = left.iter().zip(&right).map(|(l, r)| (l + r) >> 1).collect();
        let [l, r, m] = [&left, &right, &mid].map(|x| rough_cost(x, bits));
        let s = rough_cost(&side, bits + 1);
        let best = [(1u64, l + r), (8, l + s), (9, s + r), (10, m + s)]
            .into_iter()
            .min_by(|(_, a), (_, b)| a.total_cmp(b))
            .map_or(1, |(code, _)| code);
        let pair = match best {
            8 => [(left, bits), (side, bits + 1)],
            9 => [(side, bits + 1), (right, bits)],
            10 => [(mid, bits), (side, bits + 1)],
            _ => [(left, bits), (right, bits)],
        };
        (best, pair.into())
    }
}

/// How many bits a sample takes, near enough to compare two signals. Stored
/// samples are the ceiling, which noise reaches.
fn rough_cost(x: &[i32], bits: u32) -> f64 {
    let sum: u64 = x
        .windows(3)
        .map(|w| (w[2] as i64 - 2 * w[1] as i64 + w[0] as i64).unsigned_abs())
        .sum();
    let mean = sum as f64 / x.len().max(1) as f64;
    (2.0 * mean + 1.0).log2().min(bits as f64)
}

fn rate_code(rate: u32) -> u64 {
    match rate {
        88_200 => 1,
        176_400 => 2,
        192_000 => 3,
        8_000 => 4,
        16_000 => 5,
        22_050 => 6,
        24_000 => 7,
        32_000 => 8,
        44_100 => 9,
        48_000 => 10,
        96_000 => 11,
        // "As the stream header says."
        _ => 0,
    }
}

// ── One channel of one block ────────────────────────────

struct Plan {
    /// Coefficients in the order the format wants, with their shift. Empty
    /// for the fixed predictors.
    coefs: Vec<i32>,
    shift: u32,
    order: usize,
    residual: Vec<i32>,
    rice: Rice,
}

fn write_subframe(out: &mut Bits, x: &[i32], bits: u32) {
    if x.iter().all(|s| *s == x[0]) {
        out.put(0, 8);
        out.put_signed(x[0], bits);
        return;
    }
    let stored = x.len() as u64 * bits as u64;
    let mut best: Option<(u64, Plan)> = None;
    let mut consider = |plan: Option<Plan>| {
        if let Some(plan) = plan {
            let mut cost = plan.order as u64 * bits as u64 + plan.rice.cost;
            if !plan.coefs.is_empty() {
                cost += 9 + plan.order as u64 * PRECISION as u64;
            }
            if cost < stored && best.as_ref().is_none_or(|(c, _)| cost < *c) {
                best = Some((cost, plan));
            }
        }
    };
    consider(fixed_plan(x));
    for plan in linear_plans(x) {
        consider(Some(plan));
    }

    let Some((_, plan)) = best else {
        out.put(0b0000_0010, 8);
        x.iter().for_each(|s| out.put_signed(*s, bits));
        return;
    };
    let kind = if plan.coefs.is_empty() {
        0b001_000 | plan.order as u64
    } else {
        0b100_000 | (plan.order as u64 - 1)
    };
    out.put(kind << 1, 8);
    x[..plan.order]
        .iter()
        .for_each(|s| out.put_signed(*s, bits));
    if !plan.coefs.is_empty() {
        out.put(PRECISION as u64 - 1, 4);
        out.put(plan.shift as u64, 5);
        plan.coefs
            .iter()
            .for_each(|c| out.put_signed(*c, PRECISION));
    }
    plan.rice.write(out, &plan.residual, x.len(), plan.order);
}

/// The best of the format's five built-in predictors.
fn fixed_plan(x: &[i32]) -> Option<Plan> {
    let mut difference: Vec<i64> = x.iter().map(|s| *s as i64).collect();
    let mut best: Option<(u64, usize, Vec<i32>)> = None;
    for order in 0..=4.min(x.len() - 1) {
        if order > 0 {
            difference = difference.windows(2).map(|w| w[1] - w[0]).collect();
        }
        let sum = difference.iter().map(|d| d.unsigned_abs()).sum();
        if best.as_ref().is_none_or(|(s, ..)| sum < *s)
            && let Some(residual) = narrow(&difference)
        {
            best = Some((sum, order, residual));
        }
    }
    best.map(|(_, order, residual)| Plan {
        coefs: Vec::new(),
        shift: 0,
        order,
        rice: Rice::fit(&residual, x.len(), order),
        residual,
    })
}

/// Decoders keep residuals in 32 bits, and the lowest value is reserved.
fn narrow(wide: &[i64]) -> Option<Vec<i32>> {
    wide.iter()
        .map(|v| i32::try_from(*v).ok().filter(|v| *v > i32::MIN))
        .collect()
}

const PRECISION: u32 = 14;

/// Predictors fitted to this block, at a middling and a high order.
fn linear_plans(x: &[i32]) -> Vec<Plan> {
    if x.len() < 64 {
        return Vec::new();
    }
    let n = x.len() as f64;
    let shaped: Vec<f64> = x
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let t = 2.0 * i as f64 / (n - 1.0) - 1.0;
            *s as f64 * (1.0 - t * t)
        })
        .collect();
    let auto: Vec<f64> = (0..=MAX_ORDER)
        .map(|lag| shaped[lag..].iter().zip(&shaped).map(|(a, b)| a * b).sum())
        .collect();
    if auto[0] <= 0.0 {
        return Vec::new();
    }
    let mut a = [0.0f64; MAX_ORDER];
    let mut error = auto[0];
    let mut plans = Vec::new();
    for i in 0..MAX_ORDER {
        let mut k = auto[i + 1];
        for j in 0..i {
            k -= a[j] * auto[i - j];
        }
        k /= error;
        let before = a;
        a[i] = k;
        for j in 0..i {
            a[j] = before[j] - k * before[i - 1 - j];
        }
        error *= 1.0 - k * k;
        if error.is_nan() || error <= 0.0 {
            break;
        }
        if matches!(i + 1, 4 | MAX_ORDER) {
            plans.extend(linear_plan(x, &a[..=i]));
        }
    }
    plans
}

fn linear_plan(x: &[i32], a: &[f64]) -> Option<Plan> {
    let order = a.len();
    let largest = a.iter().fold(0.0f64, |m, c| m.max(c.abs()));
    let top = (1i32 << (PRECISION - 1)) - 1;
    let shift = (0..=15u32)
        .rev()
        .find(|s| largest * (1u32 << s) as f64 <= top as f64)?;
    let mut carry = 0.0;
    let coefs: Vec<i32> = a
        .iter()
        .map(|c| {
            carry += c * (1u32 << shift) as f64;
            let q = carry.round().clamp(-top as f64 - 1.0, top as f64);
            carry -= q;
            q as i32
        })
        .collect();
    let wide: Vec<i64> = (order..x.len())
        .map(|i| {
            let guess: i64 = coefs
                .iter()
                .enumerate()
                .map(|(j, c)| *c as i64 * x[i - 1 - j] as i64)
                .sum();
            x[i] as i64 - (guess >> shift)
        })
        .collect();
    let residual = narrow(&wide)?;
    Some(Plan {
        rice: Rice::fit(&residual, x.len(), order),
        coefs,
        shift,
        order,
        residual,
    })
}

// ── Rice coding ─────────────────────────────────────────

struct Rice {
    split: u32,
    parameters: Vec<u32>,
    cost: u64,
}

fn fold(v: i32) -> u64 {
    ((v as i64) << 1 ^ (v as i64) >> 63) as u64
}

impl Rice {
    /// Splits the block into 2^split parts, each with its own parameter.
    fn fit(residual: &[i32], block: usize, order: usize) -> Self {
        let most = (0..=8u32)
            .rev()
            .find(|s| block.is_multiple_of(1 << s) && block >> s > order)
            .unwrap_or(0);
        let part = block >> most;
        let mut sums: Vec<(u64, u64)> = (0..1usize << most)
            .map(|i| {
                let from = (i * part).saturating_sub(order);
                let to = (i + 1) * part - order;
                let sum = residual[from..to].iter().map(|v| fold(*v)).sum();
                (sum, (to - from) as u64)
            })
            .collect();
        let mut best: Option<Rice> = None;
        for split in (0..=most).rev() {
            let mut cost = 6;
            let mut parameters = Vec::with_capacity(sums.len());
            for (sum, n) in &sums {
                let size = |k: u32| n * (k as u64 + 1) + (sum >> k);
                let near = (sum / n.max(&1)).checked_ilog2().unwrap_or(0);
                let k = (near.saturating_sub(1)..=(near + 1).min(30))
                    .min_by_key(|k| size(*k))
                    .unwrap_or(0);
                cost += 5 + size(k);
                parameters.push(k);
            }
            if best.as_ref().is_none_or(|b| cost < b.cost) {
                best = Some(Rice {
                    split,
                    parameters,
                    cost,
                });
            }
            sums = sums
                .chunks(2)
                .map(|p| (p.iter().map(|s| s.0).sum(), p.iter().map(|s| s.1).sum()))
                .collect();
        }
        best.unwrap_or(Rice {
            split: 0,
            parameters: vec![0],
            cost: u64::MAX,
        })
    }

    fn write(&self, out: &mut Bits, residual: &[i32], block: usize, order: usize) {
        let wide = self.parameters.iter().any(|k| *k > 14);
        out.put(wide as u64, 2);
        out.put(self.split as u64, 4);
        let part = block >> self.split;
        let mut from = 0;
        for (i, k) in self.parameters.iter().enumerate() {
            let to = (i + 1) * part - order;
            out.put(*k as u64, if wide { 5 } else { 4 });
            for v in &residual[from..to] {
                let v = fold(*v);
                out.zeros(v >> k);
                out.put(1 << k | (v & ((1 << k) - 1)), k + 1);
            }
            from = to;
        }
    }
}

// ── Bits ────────────────────────────────────────────────

#[derive(Default)]
struct Bits {
    done: Vec<u8>,
    held: u64,
    count: u32,
}

impl Bits {
    /// `width` up to 36.
    fn put(&mut self, value: u64, width: u32) {
        self.held = self.held << width | value;
        self.count += width;
        while self.count >= 8 {
            self.count -= 8;
            self.done.push((self.held >> self.count) as u8);
        }
        self.held &= (1 << self.count) - 1;
    }

    fn put_signed(&mut self, value: i32, width: u32) {
        self.put(value as i64 as u64 & ((1 << width) - 1), width);
    }

    fn zeros(&mut self, mut count: u64) {
        while count > 0 {
            let some = count.min(32) as u32;
            self.put(0, some);
            count -= some as u64;
        }
    }

    fn bytes(mut self) -> Vec<u8> {
        if self.count > 0 {
            self.put(0, 8 - self.count);
        }
        self.done
    }
}

/// The frame number, in the way UTF-8 would write it (and further).
fn put_utf8(out: &mut Bits, value: u64) {
    if value < 0x80 {
        out.put(value, 8);
        return;
    }
    let more = (1..=6).find(|m| value < 1 << (6 * m + 6 - m)).unwrap_or(6);
    let lead = 0xff00u64 >> (more + 1) & 0xff;
    out.put(lead | value >> (6 * more), 8);
    for i in (0..more).rev() {
        out.put(0x80 | (value >> (6 * i) & 0x3f), 8);
    }
}

fn crc8(data: &[u8]) -> u8 {
    data.iter().fold(0, |crc, b| {
        (0..8).fold(
            crc ^ b,
            |c, _| {
                if c & 0x80 != 0 { c << 1 ^ 0x07 } else { c << 1 }
            },
        )
    })
}

fn crc16(data: &[u8]) -> u16 {
    const TABLE: [u16; 256] = {
        let mut table = [0u16; 256];
        let mut i = 0;
        while i < 256 {
            let mut c = (i as u16) << 8;
            let mut bit = 0;
            while bit < 8 {
                c = if c & 0x8000 != 0 {
                    c << 1 ^ 0x8005
                } else {
                    c << 1
                };
                bit += 1;
            }
            table[i] = c;
            i += 1;
        }
        table
    };
    data.iter().fold(0, |crc, b| {
        crc << 8 ^ TABLE[(crc >> 8) as usize ^ *b as usize]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_numbers_are_written_like_utf8() {
        for value in [0u64, 0x7f, 0x80, 0x7ff, 0x800, 0xffff, 0x1_0000, 0x10_ffff] {
            let mut bits = Bits::default();
            put_utf8(&mut bits, value);
            if let Some(c) = char::from_u32(value as u32) {
                assert_eq!(bits.bytes(), c.to_string().as_bytes());
            }
        }
    }

    #[test]
    fn checksums_match_the_published_ones() {
        assert_eq!(crc8(b"123456789"), 0xf4);
        assert_eq!(crc16(b"123456789"), 0xfee8);
    }
}

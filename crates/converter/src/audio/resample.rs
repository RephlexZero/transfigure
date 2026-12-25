//! Changes the sample rate as sound arrives, with a filter long enough that
//! nothing above the new limit folds back into what can be heard.

/// Filter positions between two input samples; those in between are mixed.
const PHASES: usize = 512;
/// Zero crossings on each side, at the lower of the two rates.
const REACH: f64 = 32.0;

pub struct Resampler {
    channels: usize,
    from: u64,
    to: u64,
    /// Input frames on each side of an output frame.
    half: usize,
    table: Vec<f32>,
    /// Input still needed, starting `half` frames before the first one.
    held: Vec<f32>,
    /// The input frame at the start of `held`.
    first: u64,
    taken: u64,
    made: u64,
}

impl Resampler {
    pub fn new(channels: usize, from: u32, to: u32) -> Self {
        let ratio = (to as f64 / from as f64).min(1.0);
        let half = (REACH / ratio).ceil() as usize;
        let cutoff = ratio * 0.91;
        let taps = half * 2;
        let mut table = Vec::with_capacity((PHASES + 1) * taps);
        for phase in 0..=PHASES {
            let offset = phase as f64 / PHASES as f64;
            let row: Vec<f64> = (0..taps)
                .map(|i| {
                    let t = offset + half as f64 - 1.0 - i as f64;
                    let x = std::f64::consts::PI * t * cutoff;
                    let sinc = if x.abs() < 1e-9 { 1.0 } else { x.sin() / x };
                    sinc * kaiser(t / half as f64)
                })
                .collect();
            let sum: f64 = row.iter().sum();
            table.extend(row.iter().map(|w| (w / sum) as f32));
        }
        Self {
            channels,
            from: from as u64,
            to: to as u64,
            half,
            table,
            held: vec![0.0; half * channels],
            first: 0,
            taken: 0,
            made: 0,
        }
    }

    pub fn push(&mut self, samples: &[f32]) -> Vec<f32> {
        self.held.extend_from_slice(samples);
        self.taken += (samples.len() / self.channels) as u64;
        self.make(self.taken.saturating_sub(self.half as u64))
    }

    /// What is left once the input has ended.
    pub fn finish(&mut self) -> Vec<f32> {
        self.held
            .resize(self.held.len() + self.half * self.channels, 0.0);
        self.make(self.taken)
    }

    /// Every output frame whose place in the input is before `limit`.
    fn make(&mut self, limit: u64) -> Vec<f32> {
        let mut out = Vec::new();
        let taps = self.half * 2;
        loop {
            let at = self.made * self.from;
            let (whole, rest) = (at / self.to, at % self.to);
            if whole >= limit {
                break;
            }
            let place = rest as f64 / self.to as f64 * PHASES as f64;
            let (row, mix) = (place as usize, place.fract() as f32);
            let near = &self.table[row * taps..(row + 1) * taps];
            let next = &self.table[(row + 1) * taps..(row + 2) * taps];
            // `held` starts `half` frames early, and the filter one later.
            let start = (whole - self.first) as usize + 1;
            for c in 0..self.channels {
                let sum: f32 = self.held[start * self.channels + c..]
                    .iter()
                    .step_by(self.channels)
                    .zip(near.iter().zip(next))
                    .map(|(s, (a, b))| s * (a + (b - a) * mix))
                    .sum();
                out.push(sum);
            }
            self.made += 1;
        }
        let needed = self.made * self.from / self.to;
        let spent = (needed - self.first).min((self.held.len() / self.channels) as u64);
        self.held.drain(..spent as usize * self.channels);
        self.first += spent;
        out
    }
}

/// Kaiser window, about 90 dB down outside the pass band.
fn kaiser(t: f64) -> f64 {
    let bessel = |x: f64| {
        let (mut sum, mut term) = (1.0, 1.0);
        for k in 1..32 {
            term *= (x / 2.0 / k as f64).powi(2);
            sum += term;
        }
        sum
    };
    let beta = 9.0;
    bessel(beta * (1.0 - t * t).max(0.0).sqrt()) / bessel(beta)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn length_and_level_survive_in_any_block_size() {
        let input: Vec<f32> = (0..9600).map(|i| (i as f32 * 0.01).sin()).collect();
        let mut whole = Resampler::new(1, 96_000, 48_000);
        let mut out = whole.push(&input);
        out.extend(whole.finish());
        assert_eq!(out.len(), 4800);
        assert!((out[1000] - input[2000]).abs() < 1e-4);

        let mut pieces = Resampler::new(1, 96_000, 48_000);
        let mut again: Vec<f32> = input.chunks(7).flat_map(|c| pieces.push(c)).collect();
        again.extend(pieces.finish());
        assert_eq!(out, again);
    }
}

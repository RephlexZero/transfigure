//! Sound that used to come out garbled, shortened, relabelled or not at all.
//! The files come from ffmpeg (see `fixtures/generate.py audio-edge`) or are
//! made here.

use std::io::Cursor;
use std::path::Path;

use check::Output;

fn fixture(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/audio")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn try_convert(data: &[u8], from: &str, to: &str, quality: u8) -> Result<Output, String> {
    check::convert_file(
        data,
        &serde_json::json!({ "from": from, "to": to, "quality": quality }).to_string(),
    )
}

#[track_caller]
fn convert(data: &[u8], from: &str, to: &str) -> Vec<u8> {
    let mut out = try_convert(data, from, to, 85).unwrap_or_else(|e| panic!("{from} to {to}: {e}"));
    out.files.remove(0).data
}

struct Sound {
    channels: usize,
    rate: u32,
    bits: u16,
    /// Interleaved, as stored.
    samples: Vec<i32>,
}

impl Sound {
    fn read(wav: &[u8]) -> Self {
        let mut r = hound::WavReader::new(Cursor::new(wav)).expect("a readable WAV");
        let spec = r.spec();
        Sound {
            channels: spec.channels as usize,
            rate: spec.sample_rate,
            bits: spec.bits_per_sample,
            samples: r.samples::<i32>().map(Result::unwrap).collect(),
        }
    }

    fn frames(&self) -> usize {
        self.samples.len() / self.channels
    }

    fn channel(&self, c: usize) -> Vec<f64> {
        let full = (1i64 << (self.bits - 1)) as f64;
        self.samples
            .iter()
            .skip(c)
            .step_by(self.channels)
            .map(|s| *s as f64 / full)
            .collect()
    }

    /// How loud one tone is in one channel, in the steady middle.
    fn tone(&self, c: usize, hz: f64) -> f64 {
        let all = self.channel(c);
        let mid = &all[all.len() / 4..all.len() * 3 / 4];
        let (mut re, mut im) = (0.0, 0.0);
        for (i, s) in mid.iter().enumerate() {
            let a = std::f64::consts::TAU * hz * i as f64 / self.rate as f64;
            re += s * a.cos();
            im += s * a.sin();
        }
        2.0 * (re * re + im * im).sqrt() / mid.len() as f64
    }
}

fn wav(channels: u16, rate: u32, bits: u16, samples: &[i32]) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    let mut w = hound::WavWriter::new(
        &mut out,
        hound::WavSpec {
            channels,
            sample_rate: rate,
            bits_per_sample: bits,
            sample_format: hound::SampleFormat::Int,
        },
    )
    .unwrap();
    samples.iter().for_each(|s| w.write_sample(*s).unwrap());
    w.finalize().unwrap();
    out.into_inner()
}

/// Repeatable noise in [-1, 1).
fn noise(count: usize) -> Vec<f64> {
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    (0..count)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 52) as f64 - 1.0
        })
        .collect()
}

/// Something like speech: a few swelling harmonics over a little noise.
fn voice(rate: u32, channels: usize, seconds: usize) -> Vec<i32> {
    let hiss = noise(rate as usize * seconds);
    let mut out = Vec::new();
    for (i, n) in hiss.iter().enumerate() {
        let t = i as f64 / rate as f64;
        let swell = 0.6 + 0.4 * (std::f64::consts::TAU * 3.0 * t).sin();
        let tone = |hz: f64| (std::f64::consts::TAU * hz * t).sin();
        let s = swell * (0.45 * tone(180.0) + 0.25 * tone(540.0) + 0.12 * tone(1460.0)) + 0.01 * n;
        for c in 0..channels {
            out.push((s * (1.0 - 0.3 * c as f64) * 32767.0) as i32);
        }
    }
    out
}

/// Signal to noise in dB of `got` against `want`, at the best alignment.
fn snr(want: &[f64], got: &[f64]) -> f64 {
    let start = want.len() / 4;
    let window = 8000.min(want.len() / 2);
    let error = |shift: i64, n: usize| -> f64 {
        (0..n)
            .map(|i| {
                let at = start as i64 + i as i64 + shift;
                let g = got.get(at as usize).copied().unwrap_or(0.0);
                (want[start + i] - g).powi(2)
            })
            .sum()
    };
    let shift = (-(start as i64).min(1200)..=1200)
        .min_by(|a, b| error(*a, 1500).total_cmp(&error(*b, 1500)))
        .unwrap();
    let power: f64 = want[start..start + window].iter().map(|s| s * s).sum();
    10.0 * (power / error(shift, window).max(1e-12)).log10()
}

// ── MP3 ─────────────────────────────────────────────────

#[test]
fn an_mp3_sounds_like_its_source_at_every_rate_and_quality() {
    for rate in [8000, 11025, 12000, 16000, 22050, 24000, 32000, 44100, 48000] {
        for channels in [1u16, 2] {
            let source = voice(rate, channels as usize, 1);
            let input = wav(channels, rate, 16, &source);
            for quality in [10, 50, 85, 100] {
                let name = format!("{rate} Hz, {channels} channels, quality {quality}");
                let mp3 = try_convert(&input, "wav", "mp3", quality).expect(&name);
                let back = Sound::read(&convert(&mp3.files[0].data, "mp3", "wav"));
                assert_eq!(
                    (back.rate, back.channels),
                    (rate, channels as usize),
                    "{name}"
                );
                let want: Vec<f64> = source
                    .iter()
                    .step_by(channels as usize)
                    .map(|s| *s as f64 / 32768.0)
                    .collect();
                let got = back.channel(0);
                let peak = got.iter().fold(0.0f64, |m, s| m.max(s.abs()));
                assert!(peak <= 1.0, "{name}: peak {peak}");
                let snr = snr(&want, &got);
                assert!(snr > 14.0, "{name}: only {snr:.1} dB");
            }
        }
    }
}

#[test]
fn an_mp3_keeps_its_length_and_its_last_moment() {
    let mut source = vec![0i32; 48_000];
    for i in 0..960 {
        let s = ((std::f64::consts::TAU * 1000.0 * i as f64 / 48_000.0).sin() * 20_000.0) as i32;
        source[i] = s;
        source[48_000 - 960 + i] = s;
    }
    let mp3 = convert(&wav(1, 48_000, 16, &source), "wav", "mp3");
    let back = Sound::read(&convert(&mp3, "mp3", "wav"));
    assert_eq!(back.frames(), 48_000);
    let energy = |s: &[i32]| s.iter().map(|v| (*v as f64).powi(2)).sum::<f64>();
    let (first, last) = (
        energy(&back.samples[..960]),
        energy(&back.samples[47_040..]),
    );
    assert!(last > first * 0.8, "{first} {last}");
}

#[test]
fn an_mp3_from_another_encoder_starts_and_ends_where_it_should() {
    let back = Sound::read(&convert(&fixture("gapless.mp3"), "mp3", "wav"));
    assert_eq!(back.frames(), 24_000);
}

/// 30 kHz can't be heard, and must not come back as an audible 18 kHz.
#[test]
fn high_rate_sound_is_brought_down_cleanly() {
    let tone = |hz: f64| -> Vec<i32> {
        (0..96_000)
            .map(|i| ((std::f64::consts::TAU * hz * i as f64 / 192_000.0).sin() * 4e6) as i32)
            .collect()
    };
    let through = |hz: f64| {
        let mp3 = try_convert(&wav(1, 192_000, 24, &tone(hz)), "wav", "mp3", 100).unwrap();
        let back = Sound::read(&convert(&mp3.files[0].data, "mp3", "wav"));
        assert_eq!(back.rate, 48_000);
        back
    };
    let full = 4e6 / 8_388_608.0;
    assert!(through(30_000.0).tone(0, 18_000.0) < full * 1e-3);
    let kept = through(15_000.0).tone(0, 15_000.0) / full;
    assert!(
        (0.95..1.05).contains(&kept),
        "15 kHz came back at {kept:.3}"
    );
}

#[test]
fn every_speaker_is_heard_in_a_stereo_mp3() {
    // Rear left is the third channel of quad, and the fifth of 5.1.
    for (name, left, right) in [
        ("quad.flac", vec![300.0, 700.0], vec![500.0, 900.0]),
        (
            "surround.flac",
            vec![300.0, 700.0, 1100.0],
            vec![500.0, 700.0, 1300.0],
        ),
    ] {
        let mp3 = try_convert(&fixture(name), "flac", "mp3", 100).unwrap();
        assert!(
            mp3.notes.iter().any(|n| n.contains("stereo")),
            "{:?}",
            mp3.notes
        );
        let back = Sound::read(&convert(&mp3.files[0].data, "mp3", "wav"));
        assert_eq!(back.channels, 2);
        for (c, wanted) in [left, right].iter().enumerate() {
            for hz in wanted {
                assert!(back.tone(c, *hz) > 0.03, "{name}: {hz} Hz in side {c}");
            }
        }
        assert!(back.tone(0, 500.0) < 0.003 && back.tone(1, 300.0) < 0.003);
    }
}

// ── Lossless ────────────────────────────────────────────

#[test]
fn lossless_sound_keeps_every_bit() {
    for bits in [16u16, 24] {
        let top = (1i32 << (bits - 1)) - 1;
        let mut samples = vec![top, -top - 1, 0, 1, -1, top - 1, -top, 2];
        samples.extend(noise(30_000).iter().map(|n| (n * top as f64) as i32));
        let source = wav(2, 44_100, bits, &samples);
        for path in [&["wav"][..], &["flac", "wav"], &["wav", "flac", "wav"]] {
            let (mut data, mut from) = (source.clone(), "wav");
            for to in path {
                data = convert(&data, from, to);
                from = to;
            }
            let back = Sound::read(&data);
            assert_eq!(back.bits, bits);
            assert!(back.samples == samples, "{bits} bits through {path:?}");
        }
    }
}

#[test]
fn deep_sound_stays_deep() {
    for (name, from) in [("alac24.m4a", "m4a"), ("float.wav", "wav")] {
        let back = Sound::read(&convert(&fixture(name), from, "wav"));
        assert_eq!(back.bits, 24, "{name}");
        assert!((back.tone(0, 300.0) - 0.25).abs() < 0.001);
    }
}

#[test]
fn a_flac_is_never_larger_than_the_sound_in_it() {
    for (bits, level) in [(16u16, 1.0), (16, 0.1), (24, 1.0), (24, 0.5), (24, 0.01)] {
        let top = ((1i32 << (bits - 1)) - 1) as f64 * level;
        let samples: Vec<i32> = noise(80_000).iter().map(|n| (n * top) as i32).collect();
        let source = wav(2, 44_100, bits, &samples);
        let flac = convert(&source, "wav", "flac");
        assert!(
            flac.len() < source.len() + source.len() / 200,
            "{bits} bits at {level}: {} became {}",
            source.len(),
            flac.len()
        );
    }
    let source = wav(2, 44_100, 16, &voice(44_100, 2, 3));
    let flac = convert(&source, "wav", "flac");
    assert!(flac.len() < source.len() * 6 / 10, "{}", flac.len());
}

#[test]
fn flac_takes_studio_rates_and_odd_lengths() {
    for (rate, count) in [
        (192_000, 9_000),
        (384_000, 4_096),
        (176_400, 4_097),
        (44_056, 1),
        (96_000, 17),
    ] {
        let samples: Vec<i32> = noise(count).iter().map(|n| (n * 8e6) as i32).collect();
        let flac = convert(&wav(1, rate, 24, &samples), "wav", "flac");
        let back = Sound::read(&convert(&flac, "flac", "wav"));
        assert_eq!(back.rate, rate);
        assert!(back.samples == samples, "{count} samples at {rate} Hz");
    }
}

#[test]
fn silence_and_constant_sound_are_kept_exactly() {
    for value in [0, -32768, 32767] {
        let samples = vec![value; 20_000];
        let flac = convert(&wav(2, 48_000, 16, &samples), "wav", "flac");
        assert!(flac.len() < 200, "{}", flac.len());
        assert!(Sound::read(&convert(&flac, "flac", "wav")).samples == samples);
    }
}

// ── Surround and other kinds ────────────────────────────

#[test]
fn surround_vorbis_keeps_each_channel_apart() {
    let back = Sound::read(&convert(&fixture("surround.ogg"), "ogg", "wav"));
    assert_eq!(back.channels, 6);
    for c in 0..6 {
        for other in 0..6 {
            let level = back.tone(c, 300.0 + 200.0 * other as f64);
            // The encoder takes everything but the lowest notes out of the
            // subwoofer channel, so its own tone isn't there to be found.
            if c == other && c != 3 {
                assert!(level > 0.2, "channel {c} has {level:.4} of its own tone");
            } else {
                assert!(
                    level < 0.01,
                    "channel {c} has {level:.4} of channel {other}"
                );
            }
        }
    }
}

#[test]
fn a_surround_wav_names_its_speakers() {
    for (name, mask) in [("quad.flac", 0x33u32), ("surround.flac", 0x3f)] {
        let out = convert(&fixture(name), "flac", "wav");
        assert_eq!(out[20..22], 0xfffeu16.to_le_bytes(), "{name}");
        assert_eq!(out[40..44], mask.to_le_bytes(), "{name}");
    }
}

#[test]
fn a_kind_of_sound_that_cannot_be_read_is_refused_by_name() {
    let refusal =
        |name: &str, from: &str| try_convert(&fixture(name), from, "mp3", 85).unwrap_err();
    assert!(refusal("surround.m4a", "m4a").contains("surround sound in AAC"));
    assert!(refusal("opus.ogg", "ogg").contains("Opus"));
    let empty = try_convert(b"", "mp3", "wav", 85).unwrap_err();
    assert!(empty.contains("empty"), "{empty}");
}

#[test]
fn adpcm_wavs_convert() {
    let back = Sound::read(&convert(&fixture("adpcm.wav"), "wav", "wav"));
    assert!((back.tone(1, 500.0) - 0.25).abs() < 0.01);
}

#[test]
fn tags_that_are_left_behind_are_mentioned() {
    let tagged = try_convert(&fixture("tagged.mp3"), "mp3", "flac", 85).unwrap();
    assert!(
        tagged.notes.iter().any(|n| n.contains("artist")),
        "{:?}",
        tagged.notes
    );
    let plain = try_convert(&fixture("gapless.mp3"), "mp3", "flac", 85).unwrap();
    assert_eq!(plain.notes, Vec::<String>::new());
}

// ── Damage ──────────────────────────────────────────────

#[test]
fn damage_in_the_middle_keeps_the_rest_and_the_timing() {
    let samples = voice(44_100, 2, 3);
    let mut flac = convert(&wav(2, 44_100, 16, &samples), "wav", "flac");
    let middle = flac.len() / 2;
    flac[middle..middle + 40].fill(0x55);
    let out = try_convert(&flac, "flac", "wav", 85).unwrap();
    assert!(
        out.notes.iter().any(|n| n.contains("damaged")),
        "{:?}",
        out.notes
    );
    let back = Sound::read(&out.files[0].data);
    assert_eq!(back.samples.len(), samples.len());
    let tail = samples.len() - 40_000;
    assert!(back.samples[tail..] == samples[tail..]);
}

#[test]
fn a_recording_that_was_cut_short_says_so() {
    let samples = voice(44_100, 2, 3);
    let flac = convert(&wav(2, 44_100, 16, &samples), "wav", "flac");
    let out = try_convert(&flac[..flac.len() / 2], "flac", "mp3", 85).unwrap();
    assert!(
        out.notes.iter().any(|n| n.contains("cut short")),
        "{:?}",
        out.notes
    );
}

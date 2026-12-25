//! Sound that used to come out garbled, shortened, relabelled or not at all.
//! The files come from ffmpeg (see `fixtures/generate.py audio-edge`) or are
//! made here.

use std::collections::BTreeMap;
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

/// What the browser's half of a conversion hands over: a WAV file of its
/// samples, with the original in a chunk before them.
fn heard(original: &[u8], to: &str) -> (String, Vec<u8>) {
    let samples: Vec<u8> = (0..44_100)
        .flat_map(|i| ((i as f32 * 0.05).sin() * 0.5).to_le_bytes())
        .collect();
    let mut wav = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x03\0\x01\0".to_vec();
    for word in [44_100u32, 176_400] {
        wav.extend(word.to_le_bytes());
    }
    wav.extend([4, 0, 32, 0]);
    for (name, data) in [(b"orig", original), (b"data", &samples)] {
        wav.extend(name);
        wav.extend((data.len() as u32).to_le_bytes());
        wav.extend(data);
        wav.extend(vec![0; data.len() % 2]);
    }
    let size = wav.len() as u32 - 8;
    wav[4..8].copy_from_slice(&size.to_le_bytes());
    let file = ("song.m4a".to_string(), "pcm", wav);
    let got = check::direct(formats::Engine::Audio, file, to, &formats::Job::default());
    got.unwrap().files.remove(0)
}

#[test]
fn sound_that_the_browser_decoded_keeps_the_tags_of_its_original() {
    let original = fixture("tags.m4a");
    let (name, mp3) = heard(&original, "mp3");
    assert_eq!(name, "song.mp3");
    let title = |data: &[u8]| {
        let at = data.windows(4).position(|w| w == b"TIT2").expect("a title");
        data[at..at + 24].to_vec()
    };
    assert_eq!(title(&mp3), title(&convert(&original, "m4a", "mp3")));

    let back = Sound::read(&heard(&fixture("surround.m4a"), "wav").1);
    assert_eq!((back.channels, back.rate, back.bits), (1, 44_100, 16));
    assert_eq!(back.frames(), 44_100);
    assert!(back.tone(0, 0.05 * 44_100.0 / std::f64::consts::TAU) > 0.49);
}

#[test]
fn a_kind_of_sound_that_cannot_be_read_is_refused_by_name() {
    let refusal =
        |name: &str, from: &str| try_convert(&fixture(name), from, "mp3", 85).unwrap_err();
    assert!(refusal("surround.m4a", "m4a").contains("surround sound in AAC"));
    assert!(refusal("opus_surround.ogg", "ogg").contains("surround sound in Opus"));
    let empty = try_convert(b"", "mp3", "wav", 85).unwrap_err();
    assert!(empty.contains("empty"), "{empty}");
}

#[test]
fn adpcm_wavs_convert() {
    let back = Sound::read(&convert(&fixture("adpcm.wav"), "wav", "wav"));
    assert!((back.tone(1, 500.0) - 0.25).abs() < 0.01);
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

// ── Tags ────────────────────────────────────────────────

/// What a file says, read here by code that doesn't share a line with the
/// converter. The expected values are what ffprobe and metaflac read from the
/// sources, which `fixtures/audio/generate_tags.py` makes with ffmpeg.
#[derive(Debug, Default, PartialEq)]
struct Found {
    fields: BTreeMap<&'static str, String>,
    cover: Option<(String, Vec<u8>)>,
}

const ALL: [(&str, &str); 10] = [
    ("title", "Tëst Söng"),
    ("artist", "Ärtist 歌"),
    ("album", "Älbum"),
    ("album artist", "Album Ärtist"),
    ("track", "3/12"),
    ("disc", "1/2"),
    ("date", "2021"),
    ("genre", "Jazz"),
    ("composer", "Cömposer"),
    ("comment", "A comment"),
];

fn wanted(keys: &[&str], cover: bool) -> Found {
    Found {
        fields: ALL
            .iter()
            .filter(|(k, _)| keys.contains(k))
            .map(|(k, v)| (*k, v.to_string()))
            .collect(),
        cover: cover.then(|| ("image/jpeg".to_string(), fixture("tags_cover.jpg"))),
    }
}

fn be(b: &[u8]) -> usize {
    b.iter().fold(0, |n, x| n << 8 | *x as usize)
}

fn le(b: &[u8]) -> usize {
    b.iter().rev().fold(0, |n, x| n << 8 | *x as usize)
}

/// An ID3v2.4 tag as we write it: UTF-8 text and a front cover.
fn id3_found(tag: &[u8]) -> Found {
    assert_eq!(&tag[..5], b"ID3\x04\0", "an ID3v2.4 tag");
    let size = tag[6..10].iter().fold(0, |n, b| n << 7 | *b as usize);
    let mut found = Found::default();
    let mut at = 10;
    while at < 10 + size {
        let id = std::str::from_utf8(&tag[at..at + 4]).unwrap();
        let n = tag[at + 4..at + 8]
            .iter()
            .fold(0, |n, b| n << 7 | *b as usize);
        let body = &tag[at + 10..at + 10 + n];
        at += 10 + n;
        let key = match id {
            "TIT2" => "title",
            "TPE1" => "artist",
            "TALB" => "album",
            "TPE2" => "album artist",
            "TRCK" => "track",
            "TPOS" => "disc",
            "TDRC" => "date",
            "TCON" => "genre",
            "TCOM" => "composer",
            "COMM" => {
                assert_eq!(
                    &body[..5],
                    b"\x03XXX\0",
                    "an unknown language, no description"
                );
                found
                    .fields
                    .insert("comment", String::from_utf8(body[5..].to_vec()).unwrap());
                continue;
            }
            "APIC" => {
                let mime_end = body[1..].iter().position(|b| *b == 0).unwrap() + 1;
                assert_eq!(
                    &body[mime_end + 1..mime_end + 3],
                    [3, 0],
                    "front cover, no description"
                );
                found.cover = Some((
                    String::from_utf8(body[1..mime_end].to_vec()).unwrap(),
                    body[mime_end + 3..].to_vec(),
                ));
                continue;
            }
            other => panic!("{other} was written, and it is not one of the tags"),
        };
        assert_eq!(body[0], 3, "{id} is UTF-8");
        found
            .fields
            .insert(key, String::from_utf8(body[1..].to_vec()).unwrap());
    }
    found
}

/// Width and height from the first baseline frame header of a JPEG, or zeros.
fn jpeg_size(jpeg: &[u8]) -> (usize, usize) {
    match jpeg.windows(2).position(|w| w == [0xff, 0xc0]) {
        Some(at) => (be(&jpeg[at + 7..at + 9]), be(&jpeg[at + 5..at + 7])),
        None => (0, 0),
    }
}

fn mp3_found(mp3: &[u8]) -> Found {
    id3_found(mp3)
}

fn flac_found(flac: &[u8]) -> Found {
    let mut found = Found::default();
    let mut at = 4;
    loop {
        let (last, kind, size) = (
            flac[at] & 0x80 != 0,
            flac[at] & 0x7f,
            be(&flac[at + 1..at + 4]),
        );
        let body = &flac[at + 4..at + 4 + size];
        at += 4 + size;
        match kind {
            0 => {}
            4 => {
                let vendor = le(&body[..4]);
                let mut p = 4 + vendor + 4;
                for _ in 0..le(&body[4 + vendor..p]) {
                    let n = le(&body[p..p + 4]);
                    let field = std::str::from_utf8(&body[p + 4..p + 4 + n]).unwrap();
                    p += 4 + n;
                    let (key, value) = field.split_once('=').unwrap();
                    let key = match key {
                        "TITLE" => "title",
                        "ARTIST" => "artist",
                        "ALBUM" => "album",
                        "ALBUMARTIST" => "album artist",
                        "TRACKNUMBER" => "track",
                        "DISCNUMBER" => "disc",
                        "DATE" => "date",
                        "GENRE" => "genre",
                        "COMPOSER" => "composer",
                        "COMMENT" => "comment",
                        other => panic!("{other} was written"),
                    };
                    found.fields.insert(key, value.to_string());
                }
            }
            6 => {
                assert_eq!(be(&body[..4]), 3, "a front cover");
                let mime = be(&body[4..8]);
                let mut p = 8 + mime;
                let desc = be(&body[p..p + 4]);
                p += 4 + desc + 16;
                let n = be(&body[p..p + 4]);
                let (w, h) = (
                    be(&body[8 + mime + 4 + desc..][..4]),
                    be(&body[8 + mime + 8 + desc..][..4]),
                );
                let picture = body[p + 4..p + 4 + n].to_vec();
                assert_eq!((w, h), jpeg_size(&picture), "the picture's size is stated");
                found.cover = Some((
                    String::from_utf8(body[8..8 + mime].to_vec()).unwrap(),
                    picture,
                ));
            }
            other => panic!("block {other} was written"),
        }
        if last {
            return found;
        }
    }
}

/// `LIST` `INFO` and the `id3 ` chunk of a WAV file, in the order they sit.
fn wav_found(wav: &[u8]) -> (Found, Option<Found>) {
    let (mut info, mut id3) = (Found::default(), None);
    let mut at = 12;
    while at + 8 <= wav.len() {
        let (id, size) = (&wav[at..at + 4], le(&wav[at + 4..at + 8]));
        let body = &wav[at + 8..at + 8 + size];
        at += 8 + size + size % 2;
        match id {
            b"LIST" => {
                assert_eq!(&body[..4], b"INFO");
                let mut p = 4;
                while p < body.len() {
                    let n = le(&body[p + 4..p + 8]);
                    let text = &body[p + 8..p + 8 + n];
                    p += 8 + n + n % 2;
                    let key = match &body[p - 8 - n - n % 2..][..4] {
                        b"INAM" => "title",
                        b"IART" => "artist",
                        b"IPRD" => "album",
                        b"ITRK" => "track",
                        b"ICRD" => "date",
                        b"IGNR" => "genre",
                        b"IMUS" => "composer",
                        b"ICMT" => "comment",
                        other => panic!("{other:?} was written"),
                    };
                    let text = std::str::from_utf8(text).unwrap().trim_end_matches('\0');
                    info.fields.insert(key, text.to_string());
                }
            }
            b"id3 " => id3 = Some(id3_found(body)),
            _ => {}
        }
    }
    (info, id3)
}

#[test]
fn aud2_tags_and_the_cover_come_across_every_pair() {
    let everything: Vec<&str> = ALL.iter().map(|(k, _)| *k).collect();
    let sources: [(&str, &str, Found); 13] = [
        ("tags_opus.ogg", "opus", wanted(&everything, true)),
        ("tags_opus.ogg", "ogg", wanted(&everything, true)),
        ("tags_v24.mp3", "mp3", wanted(&everything, true)),
        ("tags_v23.mp3", "mp3", wanted(&everything, true)),
        ("tags.m4a", "m4a", wanted(&everything, true)),
        ("tags_alac.m4a", "m4a", wanted(&everything, true)),
        ("tags.flac", "flac", wanted(&everything, true)),
        ("tags.ogg", "ogg", wanted(&everything, true)),
        ("tags_flac.ogg", "ogg", wanted(&everything, true)),
        ("tags.aiff", "aiff", wanted(&everything, true)),
        ("tags.wav", "wav", wanted(&everything, true)),
        (
            "tags_info.wav",
            "wav",
            wanted(
                &[
                    "title", "artist", "album", "track", "date", "genre", "comment",
                ],
                false,
            ),
        ),
        (
            "tags_v1.mp3",
            "mp3",
            Found {
                fields: [
                    ("title", "Test Song"),
                    ("artist", "Artist"),
                    ("album", "Album"),
                    ("track", "3"),
                    ("date", "2021"),
                    ("genre", "Jazz"),
                    ("comment", "Note"),
                ]
                .map(|(k, v)| (k, v.to_string()))
                .into(),
                cover: None,
            },
        ),
    ];
    for (name, from, want) in sources {
        for to in ["mp3", "flac", "wav"] {
            let out = convert(&fixture(name), from, to);
            let what = format!("{name} to {to}");
            match to {
                "mp3" => assert_eq!(mp3_found(&out), want, "{what}"),
                "flac" => assert_eq!(flac_found(&out), want, "{what}"),
                _ => {
                    let (info, id3) = wav_found(&out);
                    let plain = want.fields.iter().all(|(_, v)| v.is_ascii());
                    // The tag chunk is there for the cover and for letters
                    // that LIST INFO can't be trusted with.
                    let (full, _) = (want.cover.is_some(), ());
                    match id3 {
                        Some(id3) => assert_eq!(id3, want, "{what}"),
                        None => assert!(!full && plain, "{what}: no id3 chunk"),
                    }
                    for (k, v) in &info.fields {
                        assert_eq!(want.fields.get(k), Some(v), "{what}: INFO {k}");
                    }
                    assert!(info.fields.contains_key("title"), "{what}");
                }
            }
        }
    }
}

#[test]
fn tags_are_carried_and_not_reported_as_lost() {
    let out = try_convert(&fixture("tagged.mp3"), "mp3", "flac", 85).unwrap();
    assert_eq!(out.notes, Vec::<String>::new());
    let found = flac_found(&out.files[0].data);
    assert_eq!(found.fields["title"], "Song");
    assert_eq!(found.fields["artist"], "Singer");
    assert!(found.cover.is_some());
    let plain = try_convert(&fixture("gapless.mp3"), "mp3", "flac", 85).unwrap();
    assert_eq!(plain.notes, Vec::<String>::new());
}

#[test]
fn what_is_private_stays_in_the_source() {
    for (name, from) in [("tags_private.mp3", "mp3"), ("tags_private.m4a", "m4a")] {
        let source = fixture(name);
        let has = |data: &[u8], needle: &[u8]| data.windows(needle.len()).any(|w| w == needle);
        for needle in [
            &b"buyer@example.com"[..],
            b"Mr Buyer",
            b"Secret Encoder",
            b"hidden",
            b"+51.38",
        ] {
            assert!(
                has(&source, needle) || needle == b"hidden" || name.ends_with("mp3"),
                "{name}"
            );
        }
        for to in ["mp3", "flac", "wav"] {
            let out = convert(&source, from, to);
            for needle in [
                &b"buyer@example.com"[..],
                b"Mr Buyer",
                b"Secret Encoder",
                b"hidden",
                b"+51.38",
                b"PRIV",
                b"GEOB",
                b"apID",
                b"ownr",
            ] {
                assert!(
                    !has(&out, needle),
                    "{name} to {to} carries {}",
                    String::from_utf8_lossy(needle)
                );
            }
            if to == "mp3" {
                assert_eq!(id3_found(&out).fields["title"], "Tëst Söng");
            }
        }
    }
}

/// A WAV file with an ID3v2.4 tag in an `id3 ` chunk, after the sound.
fn wav_with_id3(frames: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let sync = |n: usize| {
        [
            (n >> 21 & 127) as u8,
            (n >> 14 & 127) as u8,
            (n >> 7 & 127) as u8,
            (n & 127) as u8,
        ]
    };
    let mut body = Vec::new();
    for (id, data) in frames {
        body.extend(id.as_bytes());
        body.extend(sync(data.len()));
        body.extend([0, 0]);
        body.extend(data);
    }
    let mut tag = b"ID3\x04\0\0".to_vec();
    tag.extend(sync(body.len()));
    tag.extend(body);
    let mut file = wav(1, 8000, 16, &voice(8000, 1, 1));
    file.extend(b"id3 ");
    file.extend((tag.len() as u32).to_le_bytes());
    file.extend(&tag);
    if tag.len() % 2 == 1 {
        file.push(0);
    }
    let riff = (file.len() - 8) as u32;
    file[4..8].copy_from_slice(&riff.to_le_bytes());
    file
}

#[test]
fn a_cover_over_ten_megabytes_is_left_out_with_a_note() {
    let cover = |size: usize| {
        let mut body = b"\0image/jpeg\0\x03\0\xff\xd8\xff".to_vec();
        body.resize(body.len() + size, 7);
        body
    };
    let title = ("TIT2", [&[3u8][..], b"Kept"].concat());
    for (size, kept) in [(10_000_000 - 3, true), (10_000_000 - 2, false)] {
        let source = wav_with_id3(&[title.clone(), ("APIC", cover(size))]);
        let out = try_convert(&source, "wav", "flac", 85).unwrap();
        let found = flac_found(&out.files[0].data);
        assert_eq!(found.fields["title"], "Kept");
        assert_eq!(found.cover.is_some(), kept, "{size}");
        assert_eq!(
            out.notes.iter().any(|n| n.contains("left out")),
            !kept,
            "{size}: {:?}",
            out.notes
        );
    }
}

// ── Where the sound starts and ends ─────────────────────

/// What ffmpeg decodes from each `gapless` file is stored beside it.
#[test]
fn aud12_lossy_sound_starts_and_ends_where_ffmpeg_puts_them() {
    for (name, from) in [
        ("gapless.m4a", "m4a"),
        ("gapless8k.mp3", "mp3"),
        ("gapless.ogg", "ogg"),
    ] {
        let ours = Sound::read(&convert(&fixture(name), from, "wav"));
        let theirs = Sound::read(&fixture(&format!("{name}.wav")));
        assert_eq!(ours.frames(), theirs.frames(), "{name}");
        let worst = ours
            .samples
            .iter()
            .zip(&theirs.samples)
            .map(|(a, b)| (a - b).abs())
            .max()
            .unwrap();
        // The decoders round differently; a start that was a sample off
        // would differ by thousands here.
        assert!(worst <= 2, "{name}: {worst} steps apart");
    }
}

/// ffmpeg ignores `iTunSMPB`, and decodes this file with its encoder delay
/// and padding: 4096 frames. iTunes and this converter trim them.
#[test]
fn aud12_an_itunes_delay_without_an_edit_list_is_trimmed() {
    let trimmed = Sound::read(&convert(&fixture("gapless_smpb.m4a"), "m4a", "wav"));
    let with_edit_list = Sound::read(&fixture("gapless.m4a.wav"));
    assert_eq!(trimmed.frames(), 2400);
    let worst = trimmed
        .samples
        .iter()
        .zip(&with_edit_list.samples)
        .map(|(a, b)| (a - b).abs())
        .max()
        .unwrap();
    assert!(worst <= 2, "{worst} steps apart");
}

#[test]
fn aud12_the_length_an_m4a_reports_leaves_out_the_encoder_delay() {
    let said = |name| {
        let out = try_convert(&fixture(name), "m4a", formats::ABOUT, 85).unwrap();
        out.report.seconds.unwrap()
    };
    assert!((said("gapless.m4a") - 0.3).abs() < 1e-9);
    assert!((said("gapless_smpb.m4a") - 0.3).abs() < 1e-9);
}

/// The first frame of an MP3 we write says how many frames come first and
/// last that aren't sound. ffmpeg and players use it to trim.
#[test]
fn aud12_the_mp3_we_write_states_its_delay_and_padding() {
    for (rate, channels, frames) in [
        (44_100, 2u16, 20_000),
        (8000, 1, 3_001),
        (22_050, 1, 5_000),
        (48_000, 2, 1),
    ] {
        let source = voice(rate, channels as usize, 1);
        let source = &source[..frames * channels as usize];
        let mp3 = convert(&wav(channels, rate, 16, source), "wav", "mp3");
        let find = |tag: &[u8]| mp3.windows(tag.len()).position(|w| w == tag);
        let counted = be(&mp3[find(b"Xing").or(find(b"Info")).unwrap()..][8..12]);
        let lame = find(b"LAME").unwrap();
        let (a, b, c) = (
            mp3[lame + 21] as usize,
            mp3[lame + 22] as usize,
            mp3[lame + 23] as usize,
        );
        let (delay, padding) = (a << 4 | b >> 4, (b & 15) << 8 | c);
        let per_frame = if rate >= 32_000 { 1152 } else { 576 };
        assert_eq!(
            counted * per_frame - delay - padding,
            frames,
            "{rate} Hz, {channels} channels"
        );
    }
}

// ── Kinds of input ──────────────────────────────────────

/// The largest difference between two sounds, in steps of 16 bits.
fn apart(a: &Sound, b: &Sound) -> i32 {
    assert_eq!((a.channels, a.rate, a.bits), (b.channels, b.rate, b.bits));
    assert_eq!(a.frames(), b.frames(), "the same length");
    a.samples
        .iter()
        .zip(&b.samples)
        .map(|(x, y)| (x - y).abs())
        .max()
        .unwrap_or(0)
}

/// What libopus decodes from each file is stored beside it as FLAC, with the
/// pre-skip and the end trimmed by the Ogg pages. Every packet kind is here:
/// SILK, hybrid and CELT, one and two channels, 2.5 to 60 ms.
#[test]
fn aud17_opus_decodes_in_every_mode_as_libopus_does() {
    for name in [
        "opus_celt_stereo.ogg",
        "opus_celt_mono.ogg",
        "opus_celt_2_5ms.ogg",
        "opus_silk_mono.ogg",
        "opus_silk_stereo.ogg",
        "opus_silk_60ms.ogg",
        "opus_hybrid_mono.ogg",
        "opus_hybrid_stereo.ogg",
    ] {
        let want = Sound::read(&convert(&fixture(&format!("{name}.flac")), "flac", "wav"));
        for from in ["ogg", "opus"] {
            let got = Sound::read(&convert(&fixture(name), from, "wav"));
            assert_eq!(got.rate, 48_000, "{name}");
            assert!(apart(&got, &want) <= 2, "{name} read as {from}");
        }
        assert_eq!(
            want.frames(),
            12_000,
            "{name}: 0.25 s, pre-skip and padding gone"
        );
    }
}

#[test]
fn aud17_an_opus_file_converts_to_every_output() {
    for to in ["mp3", "flac", "wav"] {
        let out = try_convert(&fixture("opus.ogg"), "opus", to, 85).unwrap();
        assert_eq!(out.notes, Vec::<String>::new(), "{to}");
        let back = Sound::read(&convert(&out.files[0].data, to, "wav"));
        assert_eq!(
            (back.rate, back.channels, back.frames()),
            (48_000, 2, 24_000),
            "{to}"
        );
    }
}

#[test]
fn aud17_opus_loudness_follows_the_output_gain_of_its_header() {
    let mut ogg = fixture("opus_celt_mono.ogg");
    let level = |ogg: &[u8]| {
        let wav = Sound::read(&convert(ogg, "ogg", "wav"));
        wav.tone(0, 220.0)
    };
    let before = level(&ogg);
    // Q7.8 dB at byte 16 of OpusHead: +6.02 dB (1541/256) doubles the level.
    // The Ogg page's checksum covers the header, so it is made again.
    let at = ogg.windows(8).position(|w| w == b"OpusHead").unwrap();
    ogg[at + 16..at + 18].copy_from_slice(&1541i16.to_le_bytes());
    let page = ogg[..at].len() - 28;
    let size = 27
        + ogg[page + 26] as usize
        + ogg[page + 27..page + 27 + ogg[page + 26] as usize]
            .iter()
            .map(|b| *b as usize)
            .sum::<usize>();
    ogg[page + 22..page + 26].fill(0);
    let sum = ogg_crc(&ogg[page..page + size]);
    ogg[page + 22..page + 26].copy_from_slice(&sum.to_le_bytes());
    let after = level(&ogg);
    assert!(
        (after / before - 2.0).abs() < 0.02,
        "{before} became {after}"
    );
}

/// The checksum of an Ogg page: CRC-32 with the polynomial 0x04c11db7, not
/// reflected, from zero.
fn ogg_crc(page: &[u8]) -> u32 {
    let mut crc = 0u32;
    for byte in page {
        crc ^= (*byte as u32) << 24;
        for _ in 0..8 {
            crc = if crc & 0x8000_0000 != 0 {
                crc << 1 ^ 0x04c1_1db7
            } else {
                crc << 1
            };
        }
    }
    crc
}

#[test]
fn aud17_alac_in_a_caf_file_is_read_exactly() {
    let got = Sound::read(&convert(&fixture("alac.caf"), "caf", "wav"));
    assert_eq!(apart(&got, &Sound::read(&fixture("alac.caf.wav"))), 0);
}

/// The ADPCM files are ffmpeg's. Its decoders and symphonia's agree to
/// within 0.2% of the peak.
#[test]
fn aud17_adpcm_and_mp2_are_read() {
    for (name, from, most) in [
        ("adpcm_ima.wav", "wav", 20),
        ("adpcm_ms.wav", "wav", 2),
        ("mp2.mp3", "mp3", 2),
    ] {
        let want = Sound::read(&fixture(&format!("{name}.wav")));
        let got = Sound::read(&convert(&fixture(name), from, "wav"));
        assert!(apart(&got, &want) <= most, "{name}");
    }
}

#[test]
fn aud18_a_32_bit_flac_is_refused_by_what_it_is() {
    let said = try_convert(&fixture("s32.flac"), "flac", "wav", 85).unwrap_err();
    assert!(said.contains("32-bit FLAC"), "{said}");
}

#[test]
fn aud17_the_sound_of_an_mp4_m4v_or_mov_is_read() {
    let want = Sound::read(&fixture("video.mp4.wav"));
    for (name, from) in [
        ("video.mp4", "mp4"),
        ("video.mp4", "m4v"),
        ("video.mov", "mov"),
    ] {
        let out = try_convert(&fixture(name), from, "wav", 85).unwrap();
        assert_eq!(out.notes, Vec::<String>::new(), "{name} as {from}");
        assert!(
            apart(&Sound::read(&out.files[0].data), &want) <= 2,
            "{name} as {from}"
        );
    }
}

#[test]
fn aud17_a_second_sound_track_is_mentioned() {
    let out = try_convert(&fixture("two_tracks.mp4"), "mp4", "wav", 85).unwrap();
    assert!(
        out.notes.iter().any(|n| n.contains("first track")),
        "{:?}",
        out.notes
    );
    let first = Sound::read(&out.files[0].data);
    assert!(first.tone(0, 440.0) > 0.1 && first.tone(0, 880.0) < 0.01);
}

// ── Bitrate and loudness ────────────────────────────────

/// The bitrate in the header of the first frame of an MP3.
fn mp3_kbps(mp3: &[u8]) -> u32 {
    let start = if mp3.starts_with(b"ID3") {
        10 + mp3[6..10].iter().fold(0, |n, b| n << 7 | *b as usize)
    } else {
        0
    };
    let (version, index) = ((mp3[start + 1] >> 3) & 3, (mp3[start + 2] >> 4) as usize);
    assert_eq!(mp3[start], 0xff);
    const V1: [u32; 15] = [
        0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
    ];
    const V2: [u32; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
    if version == 3 { V1[index] } else { V2[index] }
}

fn ten_seconds() -> Vec<u8> {
    wav(2, 44_100, 16, &voice(44_100, 2, 10))
}

#[test]
fn aud20_a_default_mp3_asks_for_no_more_than_a_lossy_source_had() {
    let source = ten_seconds();
    for (quality, had) in [(10u8, 96u32), (35, 128), (60, 160)] {
        let mp3 = convert_with(&source, "wav", "mp3", Some(quality));
        assert_eq!(mp3_kbps(&mp3), had, "quality {quality}");
        // The same file again, with no quality chosen.
        let again = convert_with(&mp3, "mp3", "mp3", None);
        assert_eq!(mp3_kbps(&again), had, "from {had} kbps");
        assert!(
            again.len() < mp3.len() * 21 / 20,
            "{} from {}",
            again.len(),
            mp3.len()
        );
        let back = Sound::read(&convert(&again, "mp3", "wav"));
        assert_eq!(back.frames(), 441_000);
        // A quality that is asked for is given.
        let more = convert_with(&mp3, "mp3", "mp3", Some(100));
        assert_eq!(mp3_kbps(&more), 320, "asked for 320 from {had}");
    }
    // A source that took more than the usual default doesn't raise it.
    let rich = convert_with(&source, "wav", "mp3", Some(100));
    assert_eq!(mp3_kbps(&rich), 320);
    assert_eq!(mp3_kbps(&convert_with(&rich, "mp3", "mp3", None)), 192);
    // Lossless sources have no such limit.
    assert_eq!(mp3_kbps(&convert_with(&source, "wav", "mp3", None)), 192);
}

#[test]
fn aud20_other_lossy_sources_set_the_default_too() {
    // Four seconds of 64 kbps AAC.
    let aac = fixture("aac64.m4a");
    assert_eq!(mp3_kbps(&convert_with(&aac, "m4a", "mp3", None)), 64);
    assert_eq!(mp3_kbps(&convert_with(&aac, "m4a", "mp3", Some(100))), 320);
    // Mono has half the default of two channels, and a source of its own.
    let mono = wav(1, 44_100, 16, &voice(44_100, 1, 10));
    assert_eq!(mp3_kbps(&convert_with(&mono, "wav", "mp3", None)), 96);
}

fn convert_with(data: &[u8], from: &str, to: &str, quality: Option<u8>) -> Vec<u8> {
    let mut config = serde_json::json!({ "from": from, "to": to });
    if let Some(q) = quality {
        config["quality"] = q.into();
    }
    check::convert_file(data, &config.to_string())
        .unwrap()
        .files
        .remove(0)
        .data
}

/// Float WAV from numbers, with channels.
fn float_wav(channels: u16, rate: u32, samples: &[f32]) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    let mut w = hound::WavWriter::new(
        &mut out,
        hound::WavSpec {
            channels,
            sample_rate: rate,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        },
    )
    .unwrap();
    samples.iter().for_each(|s| w.write_sample(*s).unwrap());
    w.finalize().unwrap();
    out.into_inner()
}

fn tone(rate: u32, count: usize, peak: f32) -> Vec<f32> {
    (0..count)
        .map(|i| peak * (std::f32::consts::TAU * 440.0 * i as f32 / rate as f32).sin())
        .collect()
}

#[test]
fn aud21_float_sound_above_full_scale_keeps_its_peaks_in_a_wav() {
    for channels in [1u16, 2, 6] {
        let one = tone(48_000, 4_000, 1.5);
        let samples: Vec<f32> = one
            .iter()
            .flat_map(|s| vec![*s; channels as usize])
            .collect();
        let out = try_convert(&float_wav(channels, 48_000, &samples), "wav", "wav", 85).unwrap();
        assert_eq!(out.notes, Vec::<String>::new(), "{channels} channels");
        let mut reader = hound::WavReader::new(Cursor::new(&out.files[0].data)).unwrap();
        assert_eq!(reader.spec().sample_format, hound::SampleFormat::Float);
        assert_eq!(reader.spec().bits_per_sample, 32);
        let back: Vec<f32> = reader.samples::<f32>().map(Result::unwrap).collect();
        assert!(
            back == samples,
            "{channels} channels: peaks of 1.5 survive exactly"
        );
    }
}

#[test]
fn aud21_float_sound_within_full_scale_still_becomes_24_bit() {
    let out = try_convert(
        &float_wav(1, 48_000, &tone(48_000, 4_000, 0.5)),
        "wav",
        "wav",
        85,
    )
    .unwrap();
    assert_eq!(Sound::read(&out.files[0].data).bits, 24);
}

#[test]
fn aud21_what_has_to_be_cut_to_fit_is_said() {
    let loud = float_wav(1, 48_000, &tone(48_000, 4_000, 1.5));
    let flac = try_convert(&loud, "wav", "flac", 85).unwrap();
    assert!(
        flac.notes.iter().any(|n| n.contains("louder")),
        "{:?}",
        flac.notes
    );
    let back = Sound::read(&convert(&flac.files[0].data, "flac", "wav"));
    let top = (1 << 23) - 1;
    assert_eq!(back.samples.iter().max(), Some(&top));
    // A moment that is not too loud has nothing to report.
    let quiet = try_convert(
        &float_wav(1, 48_000, &tone(48_000, 4_000, 0.9)),
        "wav",
        "flac",
        85,
    )
    .unwrap();
    assert!(
        !quiet.notes.iter().any(|n| n.contains("louder")),
        "{:?}",
        quiet.notes
    );
}

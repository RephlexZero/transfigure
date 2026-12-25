//! Audio: decode with symphonia, write WAV and FLAC here and MP3 with
//! rusty_mp3. Everything is pure Rust, and sound flows through in small
//! blocks: an hour of it doesn't fit in a browser tab as decoded samples.

mod flac;
mod resample;

use std::io::Cursor;

use symphonia::core::{
    audio::{Channels, SampleBuffer, SignalSpec},
    codecs::{self, CODEC_TYPE_NULL, CodecParameters, DecoderOptions},
    errors::Error as SymphoniaError,
    formats::{FormatOptions, FormatReader},
    io::MediaSourceStream,
    meta::{MetadataOptions, MetadataRevision, StandardTagKey},
    probe::Hint,
};

use crate::Output;
use flac::FlacWriter;
use resample::Resampler;

pub fn convert(input: &[u8], from: &str, to: &str, quality: Option<u8>) -> Result<Output, String> {
    let mut writer: Option<Writer> = None;
    let mut notes = decode(input, from, &mut |source, samples| {
        let writer = match &mut writer {
            Some(w) => w,
            None => writer.insert(Writer::new(to, source, quality)?),
        };
        writer.push(samples)
    })?;
    let writer = writer.ok_or_else(|| "There is no sound in this file.".to_string())?;
    notes.extend(writer.notes());
    Ok(Output::from(writer.finish()?).notes(notes))
}

// ── Reading ─────────────────────────────────────────────

/// What the sound is made of.
struct Source {
    speakers: Channels,
    channels: usize,
    rate: u32,
    /// How many bits a lossless copy needs; 16 for sources that were lossy.
    bits: u32,
    /// Samples can be louder than full scale, or finer than 24 bits.
    beyond_24: bool,
    /// How many frames to expect, when the file says.
    frames: Option<u64>,
}

type Sink<'a> = &'a mut dyn FnMut(&Source, &[f32]) -> Result<(), String>;

/// Hands the whole recording to `sink` in blocks of samples in [-1, 1], and
/// returns what to say about it.
fn decode(input: &[u8], extension: &str, sink: Sink) -> Result<Vec<String>, String> {
    if input.is_empty() {
        return Err("This file is empty.".into());
    }
    let name = extension.to_uppercase();
    let mss = MediaSourceStream::new(Box::new(Cursor::new(input.to_vec())), Default::default());
    let mut hint = Hint::new();
    hint.with_extension(extension);
    let mut probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions {
                enable_gapless: true,
                ..Default::default()
            },
            &MetadataOptions::default(),
        )
        .map_err(|_| {
            let flac = input.starts_with(b"fLaC") && input.len() > 22;
            if flac && input[20] & 1 == 1 && input[21] >> 4 == 15 {
                "This is a 32-bit FLAC, which Transfigure can’t read yet.".to_string()
            } else {
                format!("This {name} is damaged or isn’t really a {name}.")
            }
        })?;
    let mut notes = Vec::new();
    let mut tagged = probed
        .metadata
        .get()
        .is_some_and(|m| m.current().is_some_and(has_tags));
    let mut format = probed.format;
    tagged |= format.metadata().current().is_some_and(has_tags);
    if tagged {
        notes.push("The title, artist and other tags weren’t copied to the new file.".into());
    }

    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or_else(|| {
            if contains(&input[..input.len().min(4096)], b"OpusHead") {
                "This is Opus sound, which Transfigure can’t read yet.".to_string()
            } else {
                format!("There is no sound in this {name} that Transfigure can read.")
            }
        })?
        .clone();
    let params = track.codec_params;
    let mut decoder = symphonia::default::get_codecs()
        .make(&params, &DecoderOptions::default())
        .map_err(|e| refusal(&name, &params, input, &e.to_string()))?;
    if is_he_aac(extension, &params) {
        notes.push(
            "This looks like HE-AAC. Only the lower half of its pitches can be read, so it will sound duller than the original."
                .into(),
        );
    }

    let mut source: Option<Source> = None;
    let mut buffer: Option<SampleBuffer<f32>> = None;
    let (mut done, mut lost) = (0u64, 0u64);
    let mut broke_off = false;
    // Blocks lost before the first good one can't be measured yet.
    let mut lost_early = 0u64;
    let mut next_ts = None;
    loop {
        let packet = match next_packet(&mut *format) {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(SymphoniaError::ResetRequired) => {
                decoder.reset();
                continue;
            }
            Err(_) if source.is_some() => {
                broke_off = true;
                break;
            }
            Err(_) => return Err(format!("This {name} is damaged and can’t be read.")),
        };
        if packet.track_id() != track.id {
            continue;
        }
        // FLAC blocks are numbered, and the reader steps over damaged ones.
        if params.codec == codecs::CODEC_TYPE_FLAC
            && let Some(s) = &source
            && let Some(gap) = next_ts.and_then(|t| packet.ts().checked_sub(t))
            && gap > 0
        {
            lost += gap;
            done += gap;
            silence(s, gap, sink)?;
        }
        next_ts = Some(packet.ts() + packet.dur());
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            // Keep the timing: what can't be read becomes silence.
            Err(_) => {
                decoder.reset();
                match &source {
                    Some(s) => {
                        let frames = duration(&params, &packet, s.rate);
                        lost += frames;
                        done += frames;
                        silence(s, frames, sink)?;
                    }
                    None => lost_early += 1,
                }
                continue;
            }
        };
        let spec = *decoded.spec();
        let this = match &source {
            // A change of format halfway can't be represented; stop there.
            Some(s) if s.rate != spec.rate || s.channels != spec.channels.count() => {
                notes.push("The kind of sound changes partway through this file. Only the first part was converted.".into());
                broke_off = false;
                source = source.map(|s| Source { frames: None, ..s });
                break;
            }
            Some(s) => s,
            None => source.insert(describe(&params, spec)),
        };
        if decoded.frames() == 0 {
            continue;
        }
        let capacity = decoded.capacity();
        if buffer
            .as_ref()
            .is_none_or(|b| b.capacity() < capacity * this.channels)
        {
            buffer = Some(SampleBuffer::new(capacity as u64, spec));
        }
        if let Some(b) = &mut buffer {
            b.copy_interleaved_ref(decoded);
            done += (b.samples().len() / this.channels) as u64;
            sink(this, b.samples())?;
        }
    }

    let Some(source) = source else {
        return Err(if lost_early > 0 {
            format!("The sound in this {name} is damaged and can’t be read.")
        } else {
            format!("There is no sound in this {name}.")
        });
    };
    if lost + lost_early > 0 {
        notes.push(match lost / (source.rate as u64 / 10).max(1) {
            0 => "A moment of this recording is damaged and was replaced with silence.".into(),
            tenths => format!(
                "About {}.{} seconds of this recording are damaged and were replaced with silence.",
                tenths / 10,
                tenths % 10
            ),
        });
    }
    let short = source
        .frames
        .is_some_and(|all| done + (source.rate as u64 / 5).max(all / 200) < all);
    if short || broke_off {
        notes.push("This recording was cut short, so its end is missing.".into());
    }
    Ok(notes)
}

fn next_packet(
    format: &mut dyn FormatReader,
) -> Result<Option<symphonia::core::formats::Packet>, SymphoniaError> {
    match format.next_packet() {
        Ok(p) => Ok(Some(p)),
        Err(SymphoniaError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

fn contains(data: &[u8], needle: &[u8]) -> bool {
    data.windows(needle.len()).any(|w| w == needle)
}

fn has_tags(m: &MetadataRevision) -> bool {
    use StandardTagKey::{Album, AlbumArtist, Artist, Composer, TrackTitle};
    !m.visuals().is_empty()
        || m.tags().iter().any(|t| {
            matches!(
                t.std_key,
                Some(Album | AlbumArtist | Artist | Composer | TrackTitle)
            )
        })
}

fn refusal(name: &str, params: &CodecParameters, input: &[u8], detail: &str) -> String {
    let surround = detail.contains("too complex") || detail.contains("program config");
    if params.codec == codecs::CODEC_TYPE_AAC && surround {
        "This is Surround AAC, which Transfigure can’t read yet. Stereo AAC works.".into()
    } else if params.codec == codecs::CODEC_TYPE_OPUS
        || contains(&input[..input.len().min(4096)], b"OpusHead")
    {
        "This is Opus sound, which Transfigure can’t read yet.".into()
    } else {
        format!("This {name} holds a kind of sound that Transfigure can’t read yet ({detail}).")
    }
}

/// The depth of a lossless source, from the codec's own header where it has
/// one, because containers leave it out or get it wrong.
fn depth(params: &CodecParameters) -> Option<u32> {
    let extra = params.extra_data.as_deref().unwrap_or_default();
    match params.codec {
        codecs::CODEC_TYPE_FLAC => match extra {
            [head @ .., _] if head.len() > 13 => {
                Some(((extra[12] as u32 & 1) << 4 | extra[13] as u32 >> 4) + 1)
            }
            _ => params.bits_per_sample,
        },
        codecs::CODEC_TYPE_ALAC => extra.get(5).map(|b| *b as u32).or(params.bits_per_sample),
        codecs::CODEC_TYPE_PCM_ALAW | codecs::CODEC_TYPE_PCM_MULAW => Some(16),
        c if is_float(c) => Some(32),
        c if is_pcm(c) => params.bits_per_sample.or(params.bits_per_coded_sample),
        _ => None,
    }
}

fn is_pcm(codec: codecs::CodecType) -> bool {
    use codecs::*;
    [
        CODEC_TYPE_PCM_S8,
        CODEC_TYPE_PCM_U8,
        CODEC_TYPE_PCM_S16LE,
        CODEC_TYPE_PCM_S16BE,
        CODEC_TYPE_PCM_U16LE,
        CODEC_TYPE_PCM_U16BE,
        CODEC_TYPE_PCM_S24LE,
        CODEC_TYPE_PCM_S24BE,
        CODEC_TYPE_PCM_U24LE,
        CODEC_TYPE_PCM_U24BE,
        CODEC_TYPE_PCM_S32LE,
        CODEC_TYPE_PCM_S32BE,
        CODEC_TYPE_PCM_U32LE,
        CODEC_TYPE_PCM_U32BE,
    ]
    .contains(&codec)
}

fn is_float(codec: codecs::CodecType) -> bool {
    [
        codecs::CODEC_TYPE_PCM_F32LE,
        codecs::CODEC_TYPE_PCM_F32BE,
        codecs::CODEC_TYPE_PCM_F64LE,
        codecs::CODEC_TYPE_PCM_F64BE,
    ]
    .contains(&codec)
}

fn describe(params: &CodecParameters, spec: SignalSpec) -> Source {
    let depth = depth(params);
    Source {
        speakers: spec.channels,
        channels: spec.channels.count(),
        rate: spec.rate,
        bits: if depth.is_some_and(|b| b > 16) {
            24
        } else {
            16
        },
        beyond_24: depth.is_some_and(|b| b > 24),
        // A lossy stream without a proper index only has an estimate.
        frames: params.n_frames.filter(|_| depth.is_some()),
    }
}

/// HE-AAC keeps its upper half in an extension that gets skipped. Some files
/// say so. Bare streams never do, but plain AAC at half rate is rare there.
fn is_he_aac(extension: &str, params: &CodecParameters) -> bool {
    if params.codec != codecs::CODEC_TYPE_AAC {
        return false;
    }
    let config = params.extra_data.as_deref().unwrap_or_default();
    let kind = config.first().map_or(0, |b| b >> 3);
    // An appended block names the extension, then says whether it is used.
    let extended = config
        .windows(3)
        .skip(2)
        .any(|w| w[0] == 0x56 && w[1] == 0xe5 && w[2] & 0x80 != 0);
    matches!(kind, 5 | 29)
        || extended
        || (extension == "aac" && params.sample_rate.is_some_and(|r| r <= 24_000))
}

fn duration(params: &CodecParameters, packet: &symphonia::core::formats::Packet, rate: u32) -> u64 {
    match params.time_base {
        Some(tb) => packet.dur() * tb.numer as u64 * rate as u64 / tb.denom.max(1) as u64,
        None => packet.dur(),
    }
}

fn silence(source: &Source, frames: u64, sink: Sink) -> Result<(), String> {
    let block = vec![0.0; 4096 * source.channels];
    let mut left = frames.min(source.rate as u64 * 60) as usize;
    while left > 0 {
        let now = left.min(4096);
        sink(source, &block[..now * source.channels])?;
        left -= now;
    }
    Ok(())
}

// ── Writing ─────────────────────────────────────────────

enum Kind {
    Wav(Vec<u8>),
    Flac(Box<FlacWriter>),
    Mp3(Box<Mp3>),
}

struct Writer {
    kind: Kind,
    bits: u32,
    beyond_24: bool,
    clipped: bool,
    folded: bool,
}

impl Writer {
    fn new(to: &str, source: &Source, quality: Option<u8>) -> Result<Self, String> {
        let kind = match to {
            "wav" => Kind::Wav(wav_start(source)?),
            "flac" => Kind::Flac(Box::new(FlacWriter::new(
                source.channels,
                source.rate,
                source.bits,
            )?)),
            "mp3" => Kind::Mp3(Box::new(Mp3::new(source, quality))),
            _ => return Err(format!("Unsupported audio output: {to}")),
        };
        Ok(Self {
            folded: to == "mp3" && source.channels > 2,
            beyond_24: to != "mp3" && source.beyond_24,
            kind,
            bits: source.bits,
            clipped: false,
        })
    }

    fn push(&mut self, samples: &[f32]) -> Result<(), String> {
        if self.beyond_24 {
            self.clipped |= samples.iter().any(|s| s.abs() > 1.0001);
        }
        let bits = self.bits;
        let whole = samples.iter().map(|s| quantize(*s, bits));
        match &mut self.kind {
            Kind::Wav(out) => {
                let width = bits as usize / 8;
                if out.len() as u64 + (samples.len() * width) as u64 > u32::MAX as u64 - 8 {
                    return Err("This recording is too long for a WAV file, which can’t be larger than 4 GB. Choose FLAC instead.".into());
                }
                whole.for_each(|s| out.extend_from_slice(&s.to_le_bytes()[..width]));
            }
            Kind::Flac(w) => w.push(whole),
            Kind::Mp3(w) => w.push(samples)?,
        }
        Ok(())
    }

    fn notes(&self) -> Vec<String> {
        let mut notes = Vec::new();
        if self.folded {
            notes.push(
                "The surround channels were mixed down to stereo, which is all an MP3 can hold."
                    .into(),
            );
        }
        if self.beyond_24 {
            notes.push("The sound was 32-bit or finer, and was saved as 24-bit.".into());
        }
        if self.clipped {
            notes.push("Some moments were louder than full scale and were cut to fit.".into());
        }
        notes
    }

    fn finish(self) -> Result<Vec<u8>, String> {
        match self.kind {
            Kind::Wav(out) => Ok(wav_end(out)),
            Kind::Flac(w) => Ok(w.finish()),
            Kind::Mp3(w) => w.finish(),
        }
    }
}

/// Decoders divide by 2^(bits-1), so this gives back exactly what they read.
fn quantize(s: f32, bits: u32) -> i32 {
    let full = (1i64 << (bits - 1)) as f32;
    let top = (1i32 << (bits - 1)) - 1;
    ((s * full).round_ties_even() as i32).clamp(-top - 1, top)
}

// ── WAV ─────────────────────────────────────────────────

fn wav_start(source: &Source) -> Result<Vec<u8>, String> {
    let (channels, bits) = (source.channels as u32, source.bits);
    let frame = channels * bits / 8;
    let extensible = channels > 2 || bits > 16;
    let mut out = Vec::new();
    if let Some(frames) = source.frames {
        let expected = frames.saturating_mul(frame as u64).min(1 << 31) as usize;
        // Growing by doubling needs far more room than the file itself.
        let _ = out.try_reserve_exact(expected + 100);
    }
    out.extend(b"RIFF\0\0\0\0WAVEfmt ");
    out.extend(if extensible { 40u32 } else { 16 }.to_le_bytes());
    out.extend(if extensible { 0xfffeu16 } else { 1 }.to_le_bytes());
    out.extend((channels as u16).to_le_bytes());
    out.extend(source.rate.to_le_bytes());
    out.extend((source.rate * frame).to_le_bytes());
    out.extend((frame as u16).to_le_bytes());
    out.extend((bits as u16).to_le_bytes());
    if extensible {
        out.extend(22u16.to_le_bytes());
        out.extend((bits as u16).to_le_bytes());
        // Symphonia numbers the first 18 speakers the way WAV does.
        let speakers = source.speakers.bits() & 0x3_ffff;
        let named = speakers.count_ones() == channels;
        out.extend(if named { speakers } else { 0 }.to_le_bytes());
        out.extend(b"\x01\0\0\0\0\0\x10\0\x80\0\0\xaa\0\x38\x9b\x71");
    }
    out.extend(b"data\0\0\0\0");
    Ok(out)
}

fn wav_end(mut out: Vec<u8>) -> Vec<u8> {
    let start = if out[16] == 40 { 68 } else { 44 };
    let data = (out.len() - start) as u32;
    out[start - 4..start].copy_from_slice(&data.to_le_bytes());
    if data % 2 == 1 {
        out.push(0);
    }
    let riff = (out.len() - 8) as u32;
    out[4..8].copy_from_slice(&riff.to_le_bytes());
    out
}

// ── MP3 ─────────────────────────────────────────────────

const MP3_RATES: [u32; 9] = [8000, 11025, 12000, 16000, 22050, 24000, 32000, 44100, 48000];

/// The nearest rate that loses nothing, or else the top one that divides best.
fn mp3_rate(rate: u32) -> u32 {
    match MP3_RATES.iter().find(|r| **r >= rate) {
        Some(r) => *r,
        None if rate.is_multiple_of(11025) => 44_100,
        None => 48_000,
    }
}

/// Quality slider (10–100) to a constant bitrate. One channel needs half as
/// much as two, and slower rates have less to describe.
fn mp3_bitrate(quality: Option<u8>, channels: usize, rate: u32) -> u32 {
    let stereo = match quality.unwrap_or(85) {
        0..=30 => 96,
        31..=50 => 128,
        51..=70 => 160,
        71..=88 => 192,
        89..=95 => 256,
        _ => 320,
    };
    let share = if channels == 1 { stereo / 2 } else { stereo };
    match rate {
        32_000.. => share,
        16_000.. => (share / 2).max(32),
        _ => (share / 3).clamp(24, 64),
    }
}

struct Mp3 {
    encoder: rusty_mp3::Mp3Encoder,
    mix: Option<Vec<[f32; 2]>>,
    resampler: Option<Resampler>,
    channels: usize,
    rate: u32,
    out: Vec<u8>,
}

impl Mp3 {
    fn new(source: &Source, quality: Option<u8>) -> Self {
        let channels = source.channels.min(2);
        let rate = mp3_rate(source.rate);
        Self {
            encoder: rusty_mp3::Mp3Encoder::new(rusty_mp3::Mp3EncoderConfig {
                bitrate_kbps: mp3_bitrate(quality, channels, rate),
                vbr_quality: None,
            }),
            mix: (source.channels > 2).then(|| stereo_mix(source)),
            resampler: (rate != source.rate).then(|| Resampler::new(channels, source.rate, rate)),
            channels,
            rate,
            out: Vec::new(),
        }
    }

    fn push(&mut self, samples: &[f32]) -> Result<(), String> {
        let mixed;
        let mut now = samples;
        if let Some(mix) = &self.mix {
            mixed = fold_down(samples, mix);
            now = &mixed;
        }
        let resampled;
        if let Some(r) = &mut self.resampler {
            resampled = r.push(now);
            now = &resampled;
        }
        self.encode(now)
    }

    fn encode(&mut self, samples: &[f32]) -> Result<(), String> {
        self.encoder
            .push_pcm_f32(samples, self.channels as u16, self.rate)
            .map_err(|e| format!("The MP3 couldn’t be written: {e}"))?;
        self.drain();
        Ok(())
    }

    fn drain(&mut self) {
        while let Ok(packet) = self.encoder.next_packet() {
            self.out.extend_from_slice(&packet);
        }
    }

    fn finish(mut self) -> Result<Vec<u8>, String> {
        if let Some(mut r) = self.resampler.take() {
            let rest = r.finish();
            self.encode(&rest)?;
        }
        self.encoder.finish();
        self.drain();
        // The first frame says how long the sound is, known only now.
        if let Some(tag) = self.encoder.lame_tag_frame()
            && let Some(first) = self.out.get_mut(..tag.len())
        {
            first.copy_from_slice(tag);
        }
        if self.out.is_empty() {
            return Err("There is no sound in this file.".into());
        }
        Ok(self.out)
    }
}

/// How much of each channel goes to the left and to the right, going by where
/// its speaker stands. The subwoofer channel is left out, as is usual.
fn stereo_mix(source: &Source) -> Vec<[f32; 2]> {
    let half = std::f32::consts::FRAC_1_SQRT_2;
    let left = Channels::REAR_LEFT
        | Channels::SIDE_LEFT
        | Channels::FRONT_LEFT_CENTRE
        | Channels::REAR_LEFT_CENTRE
        | Channels::FRONT_LEFT_WIDE
        | Channels::TOP_FRONT_LEFT
        | Channels::TOP_REAR_LEFT;
    let right = Channels::REAR_RIGHT
        | Channels::SIDE_RIGHT
        | Channels::FRONT_RIGHT_CENTRE
        | Channels::REAR_RIGHT_CENTRE
        | Channels::FRONT_RIGHT_WIDE
        | Channels::TOP_FRONT_RIGHT
        | Channels::TOP_REAR_RIGHT;
    let mut mix: Vec<[f32; 2]> = source
        .speakers
        .iter()
        .map(|speaker| match speaker {
            Channels::FRONT_LEFT => [1.0, 0.0],
            Channels::FRONT_RIGHT => [0.0, 1.0],
            Channels::LFE1 | Channels::LFE2 => [0.0, 0.0],
            s if left.contains(s) => [half, 0.0],
            s if right.contains(s) => [0.0, half],
            _ => [half, half],
        })
        .collect();
    // Loud in every channel at once must still fit.
    let loudest = (0..2)
        .map(|side| mix.iter().map(|m| m[side]).sum::<f32>())
        .fold(1.0, f32::max);
    mix.iter_mut().flatten().for_each(|g| *g /= loudest);
    mix
}

fn fold_down(samples: &[f32], mix: &[[f32; 2]]) -> Vec<f32> {
    samples
        .chunks_exact(mix.len())
        .flat_map(|frame| [0, 1].map(|side| frame.iter().zip(mix).map(|(s, m)| s * m[side]).sum()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitrates_follow_quality_channels_and_rate() {
        assert_eq!(mp3_bitrate(None, 2, 44_100), 192);
        assert_eq!(mp3_bitrate(Some(100), 2, 48_000), 320);
        assert_eq!(mp3_bitrate(Some(10), 2, 44_100), 96);
        assert_eq!(mp3_bitrate(None, 1, 44_100), 96);
        assert_eq!(mp3_bitrate(None, 1, 16_000), 48);
        assert_eq!(mp3_bitrate(Some(100), 2, 8_000), 64);
    }

    #[test]
    fn rates_an_mp3_cannot_have_go_to_the_nearest_that_keeps_everything() {
        for (from, to) in [
            (6_000, 8_000),
            (37_800, 44_100),
            (47_999, 48_000),
            (88_200, 44_100),
            (96_000, 48_000),
        ] {
            assert_eq!(mp3_rate(from), to);
        }
    }

    #[test]
    fn he_aac_is_recognised_from_its_config() {
        let mut params = CodecParameters::new();
        params.for_codec(codecs::CODEC_TYPE_AAC);
        let with = |config: &[u8]| {
            let mut p = params.clone();
            p.with_extra_data(config.into());
            is_he_aac("m4a", &p)
        };
        assert!(with(&[0x2b, 0x92, 0x08, 0x00]));
        assert!(with(&[0x13, 0x10, 0x56, 0xe5, 0x98]));
        assert!(!with(&[0x12, 0x10]));
        assert!(!with(&[0x12, 0x10, 0x56, 0xe5, 0x00]));
    }
}

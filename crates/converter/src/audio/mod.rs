//! Audio: decode with symphonia, write WAV and FLAC here and MP3 with
//! rusty_mp3. Everything is pure Rust, and sound flows through in small
//! blocks: an hour of it doesn't fit in a browser tab as decoded samples.

mod flac;
mod gapless;
mod opus;
mod resample;
mod tags;
mod tagwrite;

use std::io::{Read, Seek, SeekFrom};

use formats::{ABOUT, Code, Fault, Hop, Job, Note, Report, names};
use symphonia::core::{
    audio::{Channels, SampleBuffer, SignalSpec},
    codecs::{self, CODEC_TYPE_NULL, CodecParameters, CodecRegistry, DecoderOptions},
    errors::Error as SymphoniaError,
    formats::{FormatOptions, FormatReader},
    io::{MediaSource, MediaSourceStream},
    meta::MetadataOptions,
    probe::Hint,
};

use crate::io::{Input, Sink, only, unreadable};
use flac::FlacWriter;
use resample::Resampler;

pub fn run(inputs: Vec<Input>, hop: &Hop, job: &Job, out: &mut dyn Sink) -> Result<Report, Fault> {
    let input = only(inputs)?;
    let mut report = Report::default();
    let mut writer: Option<Writer> = None;
    let mut done = 0;
    let name = names::output(&input.name, &hop.to);
    if hop.to == ABOUT {
        return about(input);
    }
    let mut data = input.data;
    let trim = gapless::read(&mut *data);
    let tags = tags::read(&mut *data);
    if tags.too_big > 0 {
        report.note(Note::of(
            Code::PicturesDropped,
            tags.too_big,
            Vec::<String>::new(),
        ));
    }
    decode(
        data,
        &input.id,
        trim,
        &mut report,
        &mut |source, samples| {
            let writer = match &mut writer {
                Some(w) => w,
                None => {
                    out.begin(&name)?;
                    writer.insert(Writer::new(
                        &hop.to,
                        source,
                        job.options.quality,
                        &tags,
                        out,
                    )?)
                }
            };
            done += (samples.len() / source.channels) as u64;
            if let Some(all) = source.expected {
                out.step(done.min(all), all);
            }
            writer.push(samples, out)
        },
    )?;
    let writer = writer.ok_or_else(no_sound)?;
    writer.notes().into_iter().for_each(|n| report.note(n));
    writer.finish(out)?;
    Ok(report)
}

fn no_sound() -> Fault {
    "There is no sound in this file.".into()
}

/// The length, as far as the file says.
fn about(mut input: Input) -> Result<Report, Fault> {
    let trim = gapless::read(&mut *input.data);
    let (format, _) = probe(input.data, &input.id)?;
    let params = &format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or_else(no_sound)?
        .codec_params;
    let seconds = match (params.n_frames, params.sample_rate, trim) {
        (
            _,
            rate,
            Some(gapless::Trim {
                keep: Some(n),
                scale,
                ..
            }),
        ) => match (scale, rate) {
            (0, Some(rate)) => Some(n as f64 / rate as f64),
            (0, None) => None,
            (scale, _) => Some(n as f64 / scale as f64),
        },
        (Some(frames), Some(rate), _) if rate > 0 => Some(frames as f64 / rate as f64),
        _ => None,
    };
    Ok(Report {
        seconds,
        ..Report::default()
    })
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
    /// How many frames there must be, when the file says so for certain.
    frames: Option<u64>,
    /// How many there will be, near enough.
    expected: Option<u64>,
}

type Take<'a> = &'a mut dyn FnMut(&Source, &[f32]) -> Result<(), Fault>;

struct Media(Box<dyn crate::io::Source>);

impl Read for Media {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(into)
    }
}

impl Seek for Media {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.0.seek(to)
    }
}

impl MediaSource for Media {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        Some(self.0.len())
    }
}

type Probed = (Box<dyn FormatReader>, Vec<u8>);

/// Opens the container, and returns the first bytes, which name what the
/// reader can't.
fn probe(mut data: Box<dyn crate::io::Source>, id: &str) -> Result<Probed, Fault> {
    let mut head = Vec::new();
    data.seek(SeekFrom::Start(0)).map_err(unreadable)?;
    data.by_ref()
        .take(4096)
        .read_to_end(&mut head)
        .map_err(unreadable)?;
    data.seek(SeekFrom::Start(0)).map_err(unreadable)?;
    let mut hint = Hint::new();
    hint.with_extension(if id == "pcm" { "wav" } else { id });
    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            MediaSourceStream::new(Box::new(Media(data)), Default::default()),
            &FormatOptions {
                enable_gapless: true,
                ..Default::default()
            },
            &MetadataOptions::default(),
        )
        .map_err(|_| {
            let flac = head.starts_with(b"fLaC") && head.len() > 22;
            if flac && head[20] & 1 == 1 && head[21] >> 4 == 15 {
                Fault::refused("a 32-bit FLAC")
            } else {
                Fault::Damaged
            }
        })?;
    Ok((probed.format, head))
}

/// Hands the whole recording to `take` in blocks of samples in [-1, 1].
fn decode(
    data: Box<dyn crate::io::Source>,
    id: &str,
    trim: Option<gapless::Trim>,
    report: &mut Report,
    take: Take,
) -> Result<(), Fault> {
    let name = id.to_uppercase();
    let (mut format, head) = probe(data, id)?;
    let mut cut = Cut::new(trim);

    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or_else(|| {
            if contains(&head, b"OpusHead") {
                Fault::refused("Opus sound")
            } else {
                no_sound()
            }
        })?
        .clone();
    let others = format
        .tracks()
        .iter()
        .filter(|t| t.codec_params.codec != CODEC_TYPE_NULL && t.id != track.id)
        .count();
    if others > 0 {
        report.note(Note::of(Code::TrackLost, others, Vec::<String>::new()));
    }
    let mut params = track.codec_params;
    if params.codec == codecs::CODEC_TYPE_FLAC && depth(&params).is_some_and(|bits| bits > 24) {
        return Err(Fault::refused("a 32-bit FLAC"));
    }
    if params.codec == codecs::CODEC_TYPE_ALAC
        && let Some(cookie) = params.extra_data.as_deref().and_then(new_cookie)
    {
        params.extra_data = Some(cookie.into());
    }
    let mut codecs = CodecRegistry::new();
    symphonia::default::register_enabled_codecs(&mut codecs);
    codecs.register_all::<opus::OpusAdapter>();
    let mut decoder = codecs
        .make(&params, &DecoderOptions::default())
        .map_err(|e| refusal(&name, &params, &head, &e.to_string()))?;
    if is_he_aac(id, &params) {
        report.note(Note::new(Code::HighsLost));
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
            Err(_) => return Err(Fault::Damaged),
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
            silence(s, gap, &mut |s, b| cut.give(s, b, &mut *take))?;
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
                        silence(s, frames, &mut |s, b| cut.give(s, b, &mut *take))?;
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
                report.note(Note::new(Code::PartOnly));
                broke_off = false;
                source = source.map(|s| Source { frames: None, ..s });
                break;
            }
            Some(s) => s,
            None => {
                let mut s = describe(&params, spec);
                cut.resolve(s.rate);
                if let Some((skip, keep)) = cut.span() {
                    s.frames = Some(skip + keep);
                    s.expected = Some(keep);
                }
                source.insert(s)
            }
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
            cut.give(this, b.samples(), &mut *take)?;
        }
        if cut.finished() {
            break;
        }
    }

    let Some(source) = source else {
        return Err(if lost_early > 0 {
            Fault::Damaged
        } else {
            no_sound()
        });
    };
    if lost + lost_early > 0 {
        let tenths = lost / (source.rate as u64 / 10).max(1);
        let length = (tenths > 0).then(|| format!("{}.{} seconds", tenths / 10, tenths % 10));
        report.note(Note::of(Code::SoundMissing, 1, length));
    }
    let short = source
        .frames
        .is_some_and(|all| done + (source.rate as u64 / 5).max(all / 200) < all);
    if short || broke_off {
        report.note(Note::new(Code::EndMissing));
    }
    Ok(())
}

/// An ALAC cookie in the old QuickTime style, which ffmpeg writes into CAF
/// files, wraps the settings in `frma` and `alac` atoms. Symphonia wants the
/// settings alone, with the channel layout after them if there is one.
fn new_cookie(old: &[u8]) -> Option<Vec<u8>> {
    if old.get(4..8) != Some(b"frma") {
        return None;
    }
    let (mut settings, mut layout) = (None, None);
    let mut at = 0;
    while let Some(head) = old.get(at..at + 8) {
        let size = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        let atom = old.get(at..at.checked_add(size)?)?;
        match &head[4..8] {
            // After its own version and flags come the 24 bytes of settings.
            b"alac" => settings = atom.get(12..36),
            b"chan" => layout = Some(atom),
            _ => {}
        }
        at += size.max(8);
    }
    Some([settings?, layout.unwrap_or_default()].concat())
}

/// What an MP4 file says to drop from the start of the sound and to keep
/// after that, in frames once the rate is known.
struct Cut {
    trim: Option<gapless::Trim>,
    skip: u64,
    keep: Option<u64>,
    ready: bool,
}

impl Cut {
    fn new(trim: Option<gapless::Trim>) -> Self {
        Cut {
            trim,
            skip: 0,
            keep: None,
            ready: false,
        }
    }

    fn resolve(&mut self, rate: u32) {
        if let (false, Some(t)) = (self.ready, self.trim) {
            let scale = if t.scale == 0 { rate } else { t.scale } as u64;
            self.skip = t.skip * rate as u64 / scale;
            self.keep = t.keep.map(|k| k * rate as u64 / scale);
        }
        self.ready = true;
    }

    /// How many frames the decoder has to give for the whole stretch.
    fn span(&self) -> Option<(u64, u64)> {
        self.keep.map(|keep| (self.skip, keep))
    }

    fn give(&mut self, s: &Source, samples: &[f32], take: Take) -> Result<(), Fault> {
        self.resolve(s.rate);
        let frames = (samples.len() / s.channels) as u64;
        let drop = self.skip.min(frames);
        self.skip -= drop;
        let mut now = frames - drop;
        if let Some(keep) = &mut self.keep {
            now = now.min(*keep);
            *keep -= now;
        }
        let from = drop as usize * s.channels;
        match now {
            0 => Ok(()),
            n => take(s, &samples[from..from + n as usize * s.channels]),
        }
    }

    fn finished(&self) -> bool {
        self.keep == Some(0)
    }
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

fn refusal(name: &str, params: &CodecParameters, head: &[u8], detail: &str) -> Fault {
    let surround = detail.contains("too complex") || detail.contains("program config");
    if params.codec == codecs::CODEC_TYPE_AAC && surround {
        Code::Downmixed.into()
    } else if params.codec == codecs::CODEC_TYPE_OPUS && detail.contains("more than two") {
        Fault::refused("surround sound in Opus")
    } else if params.codec == codecs::CODEC_TYPE_OPUS || contains(head, b"OpusHead") {
        Fault::refused("Opus sound that is damaged")
    } else {
        Fault::refused(format!("{name} with a kind of sound inside ({detail})"))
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
        expected: params.n_frames,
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

fn silence(source: &Source, frames: u64, take: Take) -> Result<(), Fault> {
    let block = vec![0.0; 4096 * source.channels];
    let mut left = frames.min(source.rate as u64 * 60) as usize;
    while left > 0 {
        let now = left.min(4096);
        take(source, &block[..now * source.channels])?;
        left -= now;
    }
    Ok(())
}

// ── Writing ─────────────────────────────────────────────

enum Kind {
    Wav { written: u64, head: usize },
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

/// What our files say made them.
const VENDOR: &str = "Transfigure";

const MOST_WAV: u64 = u32::MAX as u64 - 100;

impl Writer {
    fn new(
        to: &str,
        source: &Source,
        quality: Option<u8>,
        tags: &tags::Tags,
        out: &mut dyn Sink,
    ) -> Result<Self, Fault> {
        let kind = match to {
            "wav" => {
                let head = wav_head(source, tags);
                out.write(&head)?;
                out.body()?;
                Kind::Wav {
                    written: 0,
                    head: head.len(),
                }
            }
            "flac" => {
                let mut flac = FlacWriter::new(source.channels, source.rate, source.bits)?;
                flac.add_blocks(&tagwrite::flac_blocks(tags, VENDOR));
                out.write(&std::mem::take(&mut flac.out))?;
                out.body()?;
                Kind::Flac(Box::new(flac))
            }
            "mp3" => Kind::Mp3(Box::new(Mp3::new(source, quality, tags))),
            _ => return Err(format!("Unsupported audio output: {to}").into()),
        };
        Ok(Self {
            folded: to == "mp3" && source.channels > 2,
            beyond_24: to != "mp3" && source.beyond_24,
            kind,
            bits: source.bits,
            clipped: false,
        })
    }

    fn push(&mut self, samples: &[f32], out: &mut dyn Sink) -> Result<(), Fault> {
        if self.beyond_24 {
            self.clipped |= samples.iter().any(|s| s.abs() > 1.0001);
        }
        let bits = self.bits;
        let whole = samples.iter().map(|s| quantize(*s, bits));
        match &mut self.kind {
            Kind::Wav { written, .. } => {
                let width = bits as usize / 8;
                *written += (samples.len() * width) as u64;
                if *written > MOST_WAV {
                    return Err("This recording is too long for a WAV file, which can’t be larger than 4 GB. Choose FLAC instead.".into());
                }
                let mut block = Vec::with_capacity(samples.len() * width);
                whole.for_each(|s| block.extend_from_slice(&s.to_le_bytes()[..width]));
                out.write(&block)
            }
            Kind::Flac(w) => {
                w.push(whole);
                out.write(&std::mem::take(&mut w.out))
            }
            Kind::Mp3(w) => w.push(samples, out),
        }
    }

    fn notes(&self) -> Vec<Note> {
        let mut notes = Vec::new();
        if self.folded {
            notes.push(Note::new(Code::Downmixed));
        }
        if self.beyond_24 {
            notes.push(Note::of(
                Code::DepthReduced,
                1,
                ["32-bit or finer", "24-bit"],
            ));
        }
        if self.clipped {
            notes.push(Note::new(Code::Clipped));
        }
        notes
    }

    fn finish(self, out: &mut dyn Sink) -> Result<(), Fault> {
        match self.kind {
            Kind::Wav { written, head } => {
                let odd = written % 2;
                if odd == 1 {
                    out.write(&[0])?;
                }
                let riff = (head as u64 - 8 + written + odd) as u32;
                out.patch(4, &riff.to_le_bytes())?;
                out.patch(head as u64 - 4, &(written as u32).to_le_bytes())
            }
            Kind::Flac(mut w) => {
                let info = w.finish();
                out.write(&w.out)?;
                out.patch(flac::INFO_AT, &info)
            }
            Kind::Mp3(w) => w.finish(out),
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

fn wav_head(source: &Source, tags: &tags::Tags) -> Vec<u8> {
    let (channels, bits) = (source.channels as u32, source.bits);
    let frame = channels * bits / 8;
    let extensible = channels > 2 || bits > 16;
    let mut out = Vec::new();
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
    out.extend(tagwrite::wav_chunks(tags));
    out.extend(b"data\0\0\0\0");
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
    /// Nothing has been written yet. The first frame is changed at the end.
    fresh: bool,
    /// The tag that goes before the first frame.
    id3: Vec<u8>,
}

impl Mp3 {
    fn new(source: &Source, quality: Option<u8>, tags: &tags::Tags) -> Self {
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
            fresh: true,
            id3: tagwrite::id3(tags).unwrap_or_default(),
        }
    }

    fn push(&mut self, samples: &[f32], out: &mut dyn Sink) -> Result<(), Fault> {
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
        self.encode(now, out)
    }

    fn encode(&mut self, samples: &[f32], out: &mut dyn Sink) -> Result<(), Fault> {
        self.encoder
            .push_pcm_f32(samples, self.channels as u16, self.rate)
            .map_err(|e| format!("The MP3 couldn’t be written: {e}"))?;
        self.drain(out)
    }

    fn drain(&mut self, out: &mut dyn Sink) -> Result<(), Fault> {
        while let Ok(packet) = self.encoder.next_packet() {
            if self.fresh {
                out.write(&self.id3)?;
            }
            out.write(&packet)?;
            if std::mem::take(&mut self.fresh) {
                out.body()?;
            }
        }
        Ok(())
    }

    fn finish(mut self, out: &mut dyn Sink) -> Result<(), Fault> {
        if let Some(mut r) = self.resampler.take() {
            let rest = r.finish();
            self.encode(&rest, out)?;
        }
        self.encoder.finish();
        self.drain(out)?;
        if self.fresh {
            return Err(no_sound());
        }
        // The first frame says how long the sound is, known only now.
        match self.encoder.lame_tag_frame() {
            Some(tag) => out.patch(self.id3.len() as u64, tag),
            None => Ok(()),
        }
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

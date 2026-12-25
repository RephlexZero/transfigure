//! Opus for symphonia, which reads Opus in Ogg but has no decoder for it. The
//! decoder is `opus-decoder` (pure Rust); this is the glue: the pre-skip and
//! the end of the stream, which RFC 7845 defines by the Ogg pages, and the
//! output gain from the header.

use std::borrow::Cow;

use opus_decoder::OpusDecoder;
use symphonia::core::{
    audio::{AudioBuffer, AudioBufferRef, Channels, Signal, SignalSpec},
    codecs::{
        CODEC_TYPE_OPUS, CodecDescriptor, CodecParameters, Decoder, DecoderOptions, FinalizeResult,
    },
    errors::{Error, Result, decode_error, unsupported_error},
    formats::Packet,
    support_codec,
};

const RATE: u32 = 48_000;
/// The longest packet: 120 ms.
const LONGEST: usize = 5_760;

pub struct OpusAdapter {
    params: CodecParameters,
    decoder: OpusDecoder,
    channels: usize,
    /// Frames that come before the sound, from the header.
    pre_skip: usize,
    /// Where the last Ogg page says the stream ends, counted from the first
    /// frame decoded, so the pre-skip is inside it.
    total: Option<usize>,
    /// Frames decoded so far.
    seen: usize,
    gain: f32,
    pcm: Vec<i16>,
    buf: AudioBuffer<f32>,
}

impl OpusAdapter {
    /// The 16-bit output gain of the header, in 1/256 dB, as a factor.
    fn gain_of(head: &[u8]) -> f32 {
        let q8 = head
            .get(16..18)
            .map_or(0, |b| i16::from_le_bytes([b[0], b[1]]));
        10f32.powf(q8 as f32 / (20.0 * 256.0))
    }
}

impl Decoder for OpusAdapter {
    fn try_new(params: &CodecParameters, _: &DecoderOptions) -> Result<Self> {
        let head = params.extra_data.as_deref().unwrap_or_default();
        let channels = head.get(9).copied().map_or(0, usize::from);
        if !head.starts_with(b"OpusHead") || channels == 0 {
            return decode_error("opus: no header");
        }
        if channels > 2 || head.get(18).is_some_and(|family| *family != 0) {
            return unsupported_error("opus: more than two channels");
        }
        let decoder =
            OpusDecoder::new(RATE, channels).map_err(|_| Error::DecodeError("opus: decoder"))?;
        let speakers = if channels == 1 {
            Channels::FRONT_LEFT
        } else {
            Channels::FRONT_LEFT | Channels::FRONT_RIGHT
        };
        let spec = SignalSpec::new(RATE, speakers);
        Ok(Self {
            params: params.clone(),
            decoder,
            channels,
            pre_skip: head
                .get(10..12)
                .map_or(0, |b| u16::from_le_bytes([b[0], b[1]]) as usize),
            total: params.n_frames.and_then(|n| usize::try_from(n).ok()),
            seen: 0,
            gain: Self::gain_of(head),
            pcm: vec![0; LONGEST * channels],
            buf: AudioBuffer::new(LONGEST as u64, spec),
        })
    }

    fn supported_codecs() -> &'static [CodecDescriptor] {
        &[support_codec!(
            CODEC_TYPE_OPUS,
            "opus",
            "Opus (opus-decoder)"
        )]
    }

    fn reset(&mut self) {
        self.decoder.reset();
    }

    fn codec_params(&self) -> &CodecParameters {
        &self.params
    }

    fn decode(&mut self, packet: &Packet) -> Result<AudioBufferRef<'_>> {
        self.buf.clear();
        let made = self
            .decoder
            .decode(packet.buf(), &mut self.pcm, false)
            .map_err(|_| Error::DecodeError("opus: bad packet"))?;
        // The header says how much comes before the sound, and the last
        // page how far the stream goes. Symphonia's own trimming doesn't
        // know Opus's pre-skip, so it isn't used.
        let end = self
            .total
            .map_or(made, |total| made.min(total.saturating_sub(self.seen)));
        let from = self.pre_skip.saturating_sub(self.seen).min(end);
        self.seen += made;
        self.buf.render_reserved(Some(end - from));
        for c in 0..self.channels {
            let plane = self.buf.chan_mut(c);
            for (i, out) in plane.iter_mut().enumerate() {
                *out = self.pcm[(from + i) * self.channels + c] as f32 / 32768.0 * self.gain;
            }
        }
        Ok(AudioBufferRef::F32(Cow::Borrowed(&self.buf)))
    }

    fn finalize(&mut self) -> FinalizeResult {
        FinalizeResult::default()
    }

    fn last_decoded(&self) -> AudioBufferRef<'_> {
        AudioBufferRef::F32(Cow::Borrowed(&self.buf))
    }
}

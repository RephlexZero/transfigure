//! Sound for videos in a format whose old sound doesn't fit the new file.

use rusty_mp3::{Mp3Encoder, Mp3EncoderConfig};
use wasm_bindgen::prelude::*;

/// An MP3 encoder that is given samples and asked for frames.
#[wasm_bindgen]
pub struct Mp3 {
    encoder: Mp3Encoder,
    channels: u16,
    rate: u32,
    first: bool,
}

#[wasm_bindgen]
impl Mp3 {
    #[wasm_bindgen(constructor)]
    pub fn new(channels: u16, rate: u32, kbps: u32) -> Self {
        Self {
            encoder: Mp3Encoder::new(Mp3EncoderConfig {
                bitrate_kbps: kbps,
                vbr_quality: None,
            }),
            channels,
            rate,
            first: true,
        }
    }

    /// Samples of every channel in turn.
    pub fn push(&mut self, samples: &[f32]) -> Result<(), String> {
        self.encoder
            .push_pcm_f32(samples, self.channels, self.rate)
            .map_err(|e| e.to_string())
    }

    pub fn finish(&mut self) {
        self.encoder.finish();
    }

    /// The next frame, or nothing until there are more samples. What the
    /// encoder puts first only tells a player how long an .mp3 file is.
    pub fn frame(&mut self) -> Option<Vec<u8>> {
        if std::mem::take(&mut self.first) {
            match self.encoder.next_packet() {
                Ok(_) => {}
                Err(_) => {
                    self.first = true;
                    return None;
                }
            }
        }
        self.encoder.next_packet().ok()
    }
}

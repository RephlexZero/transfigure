//! An hour of sound has to fit in a browser tab, so a conversion may hold the
//! file it was given and the file it makes, but never the whole recording as
//! decoded samples.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

struct Counting;
static NOW: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let now = NOW.fetch_add(layout.size(), Relaxed) + layout.size();
        PEAK.fetch_max(now, Relaxed);
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        NOW.fetch_sub(layout.size(), Relaxed);
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

#[test]
fn a_long_recording_is_never_held_as_samples() {
    let seconds = 90;
    let mut wav = std::io::Cursor::new(Vec::new());
    let mut w = hound::WavWriter::new(
        &mut wav,
        hound::WavSpec {
            channels: 2,
            sample_rate: 44_100,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )
    .unwrap();
    for i in 0..44_100 * seconds {
        let s = ((i as f32 * 0.05).sin() * 9000.0) as i16;
        w.write_sample(s).unwrap();
        w.write_sample(s / 2).unwrap();
    }
    w.finalize().unwrap();
    let wav = wav.into_inner();
    let mp3 = check::convert_first(&wav, r#"{"from":"wav","to":"mp3"}"#).unwrap();
    let samples = 44_100 * seconds * 2 * 4;

    for (input, from, to, spare) in [
        (&wav, "wav", "mp3", 8_000_000),
        (&wav, "wav", "flac", 8_000_000),
        (&mp3, "mp3", "wav", 8_000_000),
        (&mp3, "mp3", "flac", 8_000_000),
    ] {
        let before = NOW.load(Relaxed);
        PEAK.store(before, Relaxed);
        let out = check::convert_first(
            input,
            &serde_json::json!({ "from": from, "to": to }).to_string(),
        )
        .unwrap();
        let used = PEAK.load(Relaxed) - before;
        // One copy of the input, and an output buffer that grows by doubling.
        let allowed = input.len() + out.len() * 3 + spare;
        assert!(
            used <= allowed,
            "{from} to {to} used {used} bytes; the samples alone are {samples}, {allowed} is allowed"
        );
    }
}

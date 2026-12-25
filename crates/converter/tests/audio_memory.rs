//! An hour of sound has to fit in a browser tab, so a conversion may hold the
//! file it was given and the file it makes, but never the whole recording as
//! decoded samples.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::io::Write as _;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// Counts what the thread that asks for it holds, so that conversions on
/// several threads can each be measured.
struct Counting;

thread_local! {
    static NOW: Cell<isize> = const { Cell::new(0) };
    static PEAK: Cell<isize> = const { Cell::new(0) };
    static LIMIT: Cell<isize> = const { Cell::new(isize::MAX) };
    static CASE: Cell<u64> = const { Cell::new(0) };
}

/// Not `eprintln`, which a test that ends the process never shows.
fn say(what: &str) {
    let _ = writeln!(std::io::stderr(), "{what}");
}

/// A conversion past its limit is stopped at once, not once it returns: one
/// that never stops growing would take the whole computer with it.
fn grow(by: isize) {
    let _ = NOW.try_with(|now| {
        let all = now.get() + by;
        now.set(all);
        let _ = PEAK.try_with(|peak| peak.set(peak.get().max(all)));
        if by > 0 && LIMIT.try_with(|most| all > most.get()).unwrap_or(false) {
            LIMIT.set(isize::MAX);
            say(&format!(
                "case {} asked for {by} bytes and would hold {all}, over its limit",
                CASE.get()
            ));
            if std::env::var_os("FUZZ_TRACE").is_some() {
                say(&std::backtrace::Backtrace::force_capture().to_string());
            }
            std::process::abort();
        }
    });
}

/// Runs `work` as case `n`, which may hold no more than `most`.
fn limited<T>(n: u64, most: usize, work: impl FnOnce() -> T) -> T {
    CASE.set(n);
    LIMIT.set(NOW.get() + most as isize);
    let made = work();
    LIMIT.set(isize::MAX);
    made
}

/// What `work` held at most, beyond what was held before it.
fn measure<T>(work: impl FnOnce() -> T) -> (T, usize) {
    let before = NOW.get();
    PEAK.set(before);
    let made = work();
    (made, (PEAK.get() - before).max(0) as usize)
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        grow(layout.size() as isize);
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        grow(-(layout.size() as isize));
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new: usize) -> *mut u8 {
        grow(new as isize - layout.size() as isize);
        unsafe { System.realloc(ptr, layout, new) }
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
        let (out, used) = measure(|| {
            check::convert_first(
                input,
                &serde_json::json!({ "from": from, "to": to }).to_string(),
            )
            .unwrap()
        });
        // One copy of the input, and an output buffer that grows by doubling.
        let allowed = input.len() + out.len() * 3 + spare;
        assert!(
            used <= allowed,
            "{from} to {to} used {used} bytes; the samples alone are {samples}, {allowed} is allowed"
        );
    }
}

// ── Damaged files ───────────────────────────────────────

const CASES: u64 = 200;
const MOST_MEMORY: usize = 64_000_000;
const MOST_SECONDS: u64 = 30;

/// Repeatable noise.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

/// One of four kinds of damage: bytes flipped anywhere, a file cut short,
/// bytes flipped in its first few hundred (where the headers are), and a run
/// of zeros or ones with the end cut off.
fn damage(good: &[u8], name: &str, case: u64) -> (Vec<u8>, String) {
    let seed = name.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100_0000_01b3)
    });
    let mut dice = Dice(seed ^ (case + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut data = good.to_vec();
    let how = match case % 4 {
        0 => {
            let flips = 1 + dice.below(16);
            for _ in 0..flips {
                let at = dice.below(data.len());
                data[at] ^= 1 + dice.below(255) as u8;
            }
            format!("{flips} bytes flipped")
        }
        1 => {
            let keep = dice.below(data.len());
            data.truncate(keep);
            format!("cut to {keep}")
        }
        2 => {
            let flips = 1 + dice.below(8);
            for _ in 0..flips {
                let at = dice.below(data.len().min(400));
                data[at] ^= 1 << dice.below(8);
            }
            format!("{flips} bits flipped near the start")
        }
        _ => {
            let at = dice.below(data.len());
            let run = (1 + dice.below(3000)).min(data.len() - at);
            let fill = if dice.next() & 1 == 0 { 0 } else { 0xff };
            data[at..at + run].fill(fill);
            let keep = at + run + dice.below(data.len() - at - run + 1);
            data.truncate(keep);
            format!("{run} bytes of {fill:#x} at {at}, cut to {keep}")
        }
    };
    (data, how)
}

fn sound_files() -> Vec<(String, String, Vec<u8>)> {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut found: BTreeMap<String, PathBuf> = BTreeMap::new();
    for dir in [tests.clone(), tests.join("audio")] {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or_default();
            let sound = formats::find(ext)
                .is_some_and(|f| matches!(f.kind, formats::Kind::Audio | formats::Kind::Video));
            if sound && path.is_file() {
                found.insert(entry.file_name().to_string_lossy().into_owned(), path);
            }
        }
    }
    found
        .into_iter()
        .map(|(name, path)| {
            let ext = path.extension().and_then(|e| e.to_str()).unwrap();
            let id = formats::find(ext).unwrap().id.to_string();
            (name, id, std::fs::read(path).unwrap())
        })
        .collect()
}

/// Every sound fixture, 200 times over, broken in other ways each time, goes
/// to every output. It may be refused, but it may not panic, run for ever or
/// grow past 64 MB.
#[test]
fn damaged_sound_never_panics_hangs_or_swells() {
    let files = sound_files();
    assert!(files.len() > 60, "{} fixtures", files.len());
    let total = files.len() as u64 * CASES;
    let from = |name: &str| std::env::var(name).ok().and_then(|n| n.parse().ok());
    let next = AtomicU64::new(from("FUZZ_FROM").unwrap_or(0));
    let finished = AtomicUsize::new(0);
    let last = Mutex::new(Instant::now());
    let problems: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let location = std::sync::Arc::new(Mutex::new(String::new()));
    let hook_location = location.clone();
    std::panic::set_hook(Box::new(move |info| {
        *hook_location.lock().unwrap_or_else(|e| e.into_inner()) = info.to_string();
    }));
    // A case that ends the process says its number: FUZZ_FROM=number
    // FUZZ_THREADS=1 FUZZ_TRACE=1 names it.
    let workers = from("FUZZ_THREADS").map_or_else(
        || std::thread::available_parallelism().map_or(2, |n| n.get().min(4)),
        |n| n as usize,
    );
    let trace = std::env::var_os("FUZZ_TRACE").is_some();
    std::thread::scope(|scope| {
        // A hang can't be caught from inside, so it is the end of the run.
        scope.spawn(|| {
            while finished.load(Relaxed) < workers {
                std::thread::sleep(Duration::from_secs(1));
                if last.lock().unwrap().elapsed() > Duration::from_secs(MOST_SECONDS * 4) {
                    say(&format!(
                        "no conversion finished in {} seconds: a loop that doesn't end",
                        MOST_SECONDS * 4
                    ));
                    std::process::abort();
                }
            }
        });
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    let n = next.fetch_add(1, Relaxed);
                    if n >= total {
                        break;
                    }
                    let (name, from, good) = &files[(n / CASES) as usize];
                    let (data, how) = damage(good, name, n % CASES);
                    for to in ["mp3", "flac", "wav"] {
                        let config = serde_json::json!({ "from": from, "to": to }).to_string();
                        let what = format!("{name} ({how}) to {to}");
                        if trace {
                            say(&format!("case {n}: {what}"));
                        }
                        let began = Instant::now();
                        let done = limited(n, MOST_MEMORY, || {
                            catch_unwind(AssertUnwindSafe(|| {
                                check::convert_file(&data, &config).map(drop)
                            }))
                        });
                        *last.lock().unwrap() = Instant::now();
                        if let Err(why) = done {
                            let said = why
                                .downcast_ref::<String>()
                                .cloned()
                                .or_else(|| why.downcast_ref::<&str>().map(|s| s.to_string()));
                            let at = location.lock().unwrap_or_else(|e| e.into_inner()).clone();
                            problems
                                .lock()
                                .unwrap()
                                .push(format!("{what} panicked: {said:?} {at}"));
                        }
                        if began.elapsed() > Duration::from_secs(MOST_SECONDS) {
                            problems
                                .lock()
                                .unwrap()
                                .push(format!("{what} took {:?}", began.elapsed()));
                        }
                    }
                }
                finished.fetch_add(1, Relaxed);
            });
        }
    });
    let _ = std::panic::take_hook();
    let problems = problems.into_inner().unwrap();
    assert!(
        problems.is_empty(),
        "{} of {} conversions went wrong:\n{}",
        problems.len(),
        total * 3,
        problems
            .iter()
            .take(if trace { usize::MAX } else { 25 })
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

/// Small files whose damaged headers claim gigabytes. Each made a conversion
/// hold between 90 MB and all there was, before anything had been read.
#[test]
fn a_size_that_a_file_only_claims_is_not_believed() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/audio/swelling");
    let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().collect();
    files.sort_by_key(|f| f.file_name());
    assert_eq!(files.len(), 13);
    for file in files {
        let path = file.path();
        let from = path.extension().unwrap().to_str().unwrap();
        let data = std::fs::read(&path).unwrap();
        let case = path.file_name().unwrap().to_string_lossy();
        let case = case.split('-').next().unwrap().parse().unwrap();
        for to in ["mp3", "flac", "wav"] {
            let config = serde_json::json!({ "from": from, "to": to }).to_string();
            limited(case, 8_000_000, || {
                let _ = check::convert_file(&data, &config);
            });
        }
    }
}

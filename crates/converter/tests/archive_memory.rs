//! A pile of large files has to become an archive in a browser tab, so an
//! archive may hold a slice of a file and a slice of its own output, never
//! the files or the finished archive.

use std::alloc::{GlobalAlloc, Layout, System};
use std::io::{Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use converter::io::{Input, Sink, Source};
use formats::{Engine, Fault, Hop, Job};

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
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new: usize) -> *mut u8 {
        if new > layout.size() {
            let now = NOW.fetch_add(new - layout.size(), Relaxed) + new - layout.size();
            PEAK.fetch_max(now, Relaxed);
        } else {
            NOW.fetch_sub(layout.size() - new, Relaxed);
        }
        unsafe { System.realloc(ptr, layout, new) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// A file that is made as it is read: noise that does not compress when
/// `noise`, lines of text when not.
struct Made {
    length: u64,
    at: u64,
    seed: u64,
    noise: bool,
}

impl Read for Made {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let n = buffer.len().min((self.length - self.at) as usize);
        for (i, byte) in buffer[..n].iter_mut().enumerate() {
            let at = self.at + i as u64;
            *byte = if self.noise {
                ((at + self.seed).wrapping_mul(2_654_435_761) >> 13) as u8
            } else {
                b"the same line of text, again\n"[(at % 29) as usize]
            };
        }
        self.at += n as u64;
        Ok(n)
    }
}

impl Seek for Made {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.at = match to {
            SeekFrom::Start(n) => n,
            SeekFrom::End(n) => self.length.saturating_add_signed(n),
            SeekFrom::Current(n) => self.at.saturating_add_signed(n),
        };
        Ok(self.at)
    }
}

impl Source for Made {
    fn len(&self) -> u64 {
        self.length
    }
}

/// Keeps nothing of what is written, and the size of the biggest piece.
#[derive(Default)]
struct Counted {
    begun: Vec<String>,
    written: u64,
    biggest: usize,
}

impl Sink for Counted {
    fn begin(&mut self, name: &str) -> Result<(), Fault> {
        self.begun.push(name.into());
        Ok(())
    }
    fn write(&mut self, chunk: &[u8]) -> Result<(), Fault> {
        self.written += chunk.len() as u64;
        self.biggest = self.biggest.max(chunk.len());
        Ok(())
    }
    fn body(&mut self) -> Result<(), Fault> {
        Ok(())
    }
    fn patch(&mut self, _: u64, _: &[u8]) -> Result<(), Fault> {
        Err(Fault::from("An archive is written once."))
    }
    fn step(&mut self, _: u64, _: u64) {}
}

const FILES: u64 = 50;
const SIZE: u64 = 4 * 1024 * 1024;

fn inputs() -> Vec<Input> {
    (0..FILES)
        .map(|i| {
            // Most are pictures and the like, which are stored; a few are text.
            let text = i % 10 == 0;
            let name = format!(
                "folder{}/file{i}.{}",
                i % 5,
                if text { "txt" } else { "jpg" }
            );
            Input {
                name,
                id: "txt".into(),
                data: Box::new(Made {
                    length: SIZE,
                    at: 0,
                    seed: i,
                    noise: !text,
                }),
            }
        })
        .collect()
}

/// The counts are of the whole program, so one archive is made at a time.
static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn run(to: &str) -> (Counted, usize) {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let hop = Hop {
        engine: Engine::Archive,
        from: "txt".into(),
        to: to.into(),
    };
    let mut out = Counted::default();
    let inputs = inputs();
    let before = NOW.load(Relaxed);
    PEAK.store(before, Relaxed);
    converter::run(inputs, &hop, &Job::default(), &mut out).expect("an archive");
    (out, PEAK.load(Relaxed) - before)
}

#[test]
fn fifty_files_of_four_megabytes_are_zipped_without_holding_them() {
    let (out, peak) = run("zip");
    assert_eq!(out.begun, ["Transfigure.zip"]);
    assert!(out.written > 45 * SIZE, "{} bytes written", out.written);
    eprintln!("zip peak {peak}");
    assert!(
        peak < 20 * 1024 * 1024,
        "{peak} bytes were held at once, for {} bytes of files",
        FILES * SIZE
    );
}

#[test]
fn a_tar_gz_is_streamed_too() {
    let (out, peak) = run("tar.gz");
    assert_eq!(out.begun, ["Transfigure.tar.gz"]);
    assert!(peak < 20 * 1024 * 1024, "{peak} bytes were held at once");
}

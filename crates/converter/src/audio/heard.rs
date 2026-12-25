//! Sound that the browser decoded: a WAV file of its samples, with the file
//! they came from in a chunk of its own, for the tags.

use std::io::{Read, Result, Seek, SeekFrom};

use super::Source;
use crate::io;

const CHUNK: &[u8] = b"orig";

/// A part of a file, read as if it were one.
pub struct Part<'a> {
    whole: &'a mut dyn io::Source,
    from: u64,
    length: u64,
    at: u64,
}

impl Read for Part<'_> {
    fn read(&mut self, into: &mut [u8]) -> Result<usize> {
        let left = self.length.saturating_sub(self.at);
        let most = left.min(into.len() as u64) as usize;
        self.whole.seek(SeekFrom::Start(self.from + self.at))?;
        let got = self.whole.read(&mut into[..most])?;
        self.at += got as u64;
        Ok(got)
    }
}

impl Seek for Part<'_> {
    fn seek(&mut self, to: SeekFrom) -> Result<u64> {
        let at = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::End(by) => self.length.checked_add_signed(by),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
        };
        self.at = at.ok_or(std::io::ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}

impl io::Source for Part<'_> {
    fn len(&self) -> u64 {
        self.length
    }
}

pub fn original<'a>(id: &str, whole: &'a mut dyn io::Source) -> Option<Part<'a>> {
    if id != "pcm" {
        return None;
    }
    let all = whole.len();
    let mut at = 12;
    while at + 8 <= all {
        let mut head = [0; 8];
        whole.seek(SeekFrom::Start(at)).ok()?;
        whole.read_exact(&mut head).ok()?;
        let length = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as u64;
        if head.starts_with(CHUNK) {
            return Some(Part {
                length: length.min(all - at - 8),
                from: at + 8,
                at: 0,
                whole,
            });
        }
        at += 8 + length + length % 2;
    }
    None
}

/// The samples are exact, but what they were made from wasn't.
pub fn lossy(source: Source) -> Source {
    Source {
        bits: 16,
        beyond_24: false,
        float: None,
        lossy: true,
        ..source
    }
}

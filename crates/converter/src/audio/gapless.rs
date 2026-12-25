//! Where the sound of an MP4 file begins and ends. An encoder has to start
//! before the music does, so an AAC file says in its edit list (or in an
//! iTunes `iTunSMPB` tag) how much of what comes out of the decoder is
//! really the recording. Symphonia doesn't use either. MP3 and Vorbis are
//! trimmed by their own readers.

use super::tags::{At, atom, find_atom, ilst};
use crate::io::Source;

/// What to keep of the decoded sound, in the units of the track's clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trim {
    /// Frames to drop from the start.
    pub skip: u64,
    /// How many to keep after that, when the file says.
    pub keep: Option<u64>,
    /// Ticks in a second of the clock `skip` and `keep` are in; zero when they
    /// are in frames of the decoded sound.
    pub scale: u32,
}

pub fn read(source: &mut dyn Source) -> Option<Trim> {
    let len = source.len();
    let mut at = At { source, len };
    let head = at.bytes(0, 12)?;
    if head.get(4..8) != Some(b"ftyp") && head.get(4..8) != Some(b"moov") {
        return None;
    }
    edit_list(&mut at).or_else(|| itunes(&mut at))
}

/// How much of an MP4 file is the sound itself: what its `mdat` atoms hold.
pub fn sound_bytes(source: &mut dyn Source) -> Option<u64> {
    let len = source.len();
    let mut at = At { source, len };
    if at.bytes(4, 4)?.as_slice() != b"ftyp" {
        return None;
    }
    let (mut pos, mut total) = (0, 0);
    for _ in 0..64 {
        let Some((kind, start, stop)) = atom(&mut at, pos, len) else {
            break;
        };
        if &kind == b"mdat" {
            total += stop - start;
        }
        pos = stop;
    }
    (total > 0).then_some(total)
}

fn be(b: &[u8]) -> u64 {
    b.iter().fold(0, |n, x| n << 8 | *x as u64)
}

/// A child by its type, and what it holds.
fn child(at: &mut At, from: u64, to: u64, kind: &[u8; 4]) -> Option<Vec<u8>> {
    let (start, stop) = find_atom(at, from, to, kind)?;
    at.bytes(start, stop - start)
}

/// The clock of a `mvhd` or `mdhd`, from after its version and flags.
fn timescale(body: &[u8]) -> Option<u32> {
    let at = if *body.first()? == 1 { 4 + 16 } else { 4 + 8 };
    u32::try_from(be(body.get(at..at + 4)?)).ok()
}

fn edit_list(at: &mut At) -> Option<Trim> {
    let end = at.len;
    let (moov, moov_end) = find_atom(at, 0, end, b"moov")?;
    let movie = timescale(&child(at, moov, moov_end, b"mvhd")?)?;
    // The first track that is sound.
    let mut pos = moov;
    for _ in 0..64 {
        let (kind, start, stop) = atom(at, pos, moov_end)?;
        pos = stop;
        if &kind != b"trak" {
            continue;
        }
        let (mdia, mdia_end) = find_atom(at, start, stop, b"mdia")?;
        let handler = child(at, mdia, mdia_end, b"hdlr")?;
        if handler.get(8..12) != Some(b"soun") {
            continue;
        }
        let media = timescale(&child(at, mdia, mdia_end, b"mdhd")?)?;
        let (edts, edts_end) = find_atom(at, start, stop, b"edts")?;
        let list = child(at, edts, edts_end, b"elst")?;
        return trim_of(&list, movie, media);
    }
    None
}

/// The one stretch of the track that plays, when the list has just one.
fn trim_of(list: &[u8], movie: u32, media: u32) -> Option<Trim> {
    let wide = *list.first()? == 1;
    let count = be(list.get(4..8)?) as usize;
    let size = if wide { 20 } else { 12 };
    let mut plays = Vec::new();
    for i in 0..count.min(64) {
        let entry = list.get(8 + i * size..8 + (i + 1) * size)?;
        let (length, from) = if wide {
            (be(&entry[..8]), be(&entry[8..16]) as i64)
        } else {
            (be(&entry[..4]), be(&entry[4..8]) as u32 as i32 as i64)
        };
        // An empty edit only delays the start.
        if from >= 0 {
            plays.push((length, from as u64));
        }
    }
    let [(length, from)] = plays[..] else {
        return None;
    };
    // A length of zero means to the end.
    let keep = (length > 0).then(|| length.saturating_mul(media as u64) / movie.max(1) as u64);
    Some(Trim {
        skip: from,
        keep,
        scale: media,
    })
}

/// `iTunSMPB`: hexadecimal words for the delay at the start, the padding at
/// the end and the length of the recording.
fn itunes(at: &mut At) -> Option<Trim> {
    let list = ilst(at).ok()?;
    let mut pos = 0;
    while let Some(head) = list.get(pos..pos + 8) {
        let size = be(&head[..4]) as usize;
        if size < 8 || pos + size > list.len() {
            return None;
        }
        let item = &list[pos + 8..pos + size];
        pos += size;
        if &head[4..8] != b"----" || !item.windows(8).any(|w| w == b"iTunSMPB") {
            continue;
        }
        // After the `data` atom's type come its flags and locale.
        let value = item.windows(4).rposition(|w| w == b"data")? + 4 + 8;
        let text = String::from_utf8_lossy(item.get(value..)?).into_owned();
        let text = text.as_str();
        let words: Vec<u64> = text
            .split_whitespace()
            .filter(|w| w.len() <= 16 && w.bytes().all(|b| b.is_ascii_hexdigit()))
            .filter_map(|w| u64::from_str_radix(w, 16).ok())
            .collect();
        let [_, delay, _, total, ..] = words[..] else {
            return None;
        };
        return Some(Trim {
            skip: delay,
            keep: (total > 0).then_some(total),
            scale: 0,
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_edit_list_with_one_stretch_gives_start_and_length() {
        // Version 0, one entry: 225924 long at the movie's 44100 ticks, from
        // frame 1024 of a track that ticks 44100 times a second.
        let mut list = vec![0, 0, 0, 0, 0, 0, 0, 1];
        list.extend(225_924u32.to_be_bytes());
        list.extend(1024u32.to_be_bytes());
        list.extend([0, 1, 0, 0]);
        let trim = trim_of(&list, 44_100, 44_100).unwrap();
        assert_eq!((trim.skip, trim.keep), (1024, Some(225_924)));
        // A silent lead-in before it changes nothing.
        let mut with_gap = vec![
            0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 5, 0xff, 0xff, 0xff, 0xff, 0, 1, 0, 0,
        ];
        with_gap.extend(&list[8..]);
        assert_eq!(trim_of(&with_gap, 44_100, 44_100), Some(trim));
        // The movie clock may tick slower than the sound's.
        assert_eq!(
            trim_of(&list, 1000, 44_100).unwrap().keep,
            Some(225_924 * 44_100 / 1000)
        );
    }
}

//! The tags worth carrying from one sound file to another: title, artist,
//! album, album artist, track, disc, date, genre, composer, comment and the
//! front cover. Every container is read here, by hand and only for those
//! fields, so that whatever else it holds (private frames, purchase accounts,
//! encoder settings, places) never leaves the source. Nothing here may panic
//! or reserve more than a bounded amount for a damaged file.

use std::borrow::Cow;
use std::io::SeekFrom;

use crate::io::Source;

/// A cover above this is left out and mentioned.
pub const MOST_COVER: usize = 10_000_000;
/// The most that is read at once as a block of tags.
const MOST_BLOCK: u64 = 20_000_000;
const MOST_TEXT: usize = 20_000;
const MOST_CHUNKS: usize = 5_000;
/// Several artists, say, are written one after the other.
const AND: &str = "; ";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    /// `3` or `3/12`.
    pub track: Option<String>,
    pub disc: Option<String>,
    /// A year or a full date.
    pub date: Option<String>,
    pub genre: Option<String>,
    pub composer: Option<String>,
    pub comment: Option<String>,
    pub cover: Option<Picture>,
    /// Covers that were too large to carry.
    pub too_big: usize,
    front: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub mime: String,
    pub data: Vec<u8>,
}

impl Tags {
    pub fn is_empty(&self) -> bool {
        self.fields().iter().all(|(_, v)| v.is_none()) && self.cover.is_none()
    }

    fn fields(&self) -> [(&'static str, &Option<String>); 10] {
        [
            ("title", &self.title),
            ("artist", &self.artist),
            ("album", &self.album),
            ("album artist", &self.album_artist),
            ("track", &self.track),
            ("disc", &self.disc),
            ("date", &self.date),
            ("genre", &self.genre),
            ("composer", &self.composer),
            ("comment", &self.comment),
        ]
    }

    fn slots(&mut self) -> [&mut Option<String>; 10] {
        [
            &mut self.title,
            &mut self.artist,
            &mut self.album,
            &mut self.album_artist,
            &mut self.track,
            &mut self.disc,
            &mut self.date,
            &mut self.genre,
            &mut self.composer,
            &mut self.comment,
        ]
    }

    /// What `other` knows that this doesn't.
    fn fill(&mut self, mut other: Tags) {
        for (mine, theirs) in self.slots().into_iter().zip(other.slots()) {
            if mine.is_none() {
                *mine = theirs.take();
            }
        }
        if self.cover.is_none() {
            self.cover = other.cover;
            self.front = other.front;
        }
        self.too_big += other.too_big;
    }

    /// A picture of the given kind: 3 is the front cover, which wins.
    fn offer(&mut self, kind: u8, mime: &str, data: &[u8]) {
        if data.len() > MOST_COVER {
            self.too_big += 1;
            return;
        }
        let front = kind == 3;
        if data.is_empty() || (self.cover.is_some() && (self.front || !front)) {
            return;
        }
        let Some(mime) = image_type(mime, data) else {
            return;
        };
        self.front = front;
        self.cover = Some(Picture {
            mime,
            data: data.to_vec(),
        });
    }
}

fn put(slot: &mut Option<String>, value: &str) {
    let value: String = value
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .take(MOST_TEXT)
        .collect();
    let value = value.trim();
    if slot.is_none() && !value.is_empty() {
        *slot = Some(value.to_string());
    }
}

/// The image type, from what the tag says or else from the picture itself.
fn image_type(said: &str, data: &[u8]) -> Option<String> {
    let seen = match data {
        [0xff, 0xd8, 0xff, ..] => "image/jpeg",
        [0x89, b'P', b'N', b'G', ..] => "image/png",
        [b'G', b'I', b'F', b'8', ..] => "image/gif",
        [b'B', b'M', ..] => "image/bmp",
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => "image/webp",
        _ => "",
    };
    let said = said.trim().to_ascii_lowercase();
    let said = if said == "image/jpg" {
        "image/jpeg".into()
    } else {
        said
    };
    match (seen, said.starts_with("image/") && said.len() < 40) {
        ("", true) => Some(said),
        ("", false) => None,
        (seen, _) => Some(seen.to_string()),
    }
}

// ── Reading a file ──────────────────────────────────────

pub(super) struct At<'a> {
    pub(super) source: &'a mut dyn Source,
    pub(super) len: u64,
}

impl At<'_> {
    pub(super) fn bytes(&mut self, from: u64, count: u64) -> Option<Vec<u8>> {
        if count > MOST_BLOCK || from.checked_add(count)? > self.len {
            return None;
        }
        self.source.seek(SeekFrom::Start(from)).ok()?;
        let mut data = vec![0; count as usize];
        self.source.read_exact(&mut data).ok()?;
        Some(data)
    }

    fn up_to(&mut self, from: u64, count: u64) -> Vec<u8> {
        let count = count.min(self.len.saturating_sub(from));
        self.bytes(from, count).unwrap_or_default()
    }
}

/// The tags of any sound file, told apart by what is inside.
pub fn read(source: &mut dyn Source) -> Tags {
    let len = source.len();
    let mut at = At { source, len };
    let mut tags = Tags::default();
    let mut start = 0;
    if let Some(size) = at.bytes(0, 10).and_then(|head| id3_size(&head)) {
        match at.bytes(0, size) {
            Some(tag) => tags.fill(id3(&tag)),
            None if size > MOST_BLOCK => tags.too_big += 1,
            None => {}
        }
        start = size;
    }
    let head = at.up_to(start, 12);
    match &head[..] {
        [b'f', b'L', b'a', b'C', ..] => tags.fill(flac(&mut at, start + 4)),
        [b'R', b'I', b'F', b'F' | b'6', ..] if head.get(8..12) == Some(b"WAVE") => {
            tags.fill(riff(&mut at, start + 12, false));
        }
        [b'F', b'O', b'R', b'M', ..] => tags.fill(riff(&mut at, start + 12, true)),
        [b'O', b'g', b'g', b'S', ..] => tags.fill(ogg(&mut at, start)),
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => tags.fill(mp4(&mut at)),
        _ => {}
    }
    tags.fill(id3v1(&mut at));
    tags
}

// ── ID3 ─────────────────────────────────────────────────

/// How long the whole tag is, from its first ten bytes.
fn id3_size(head: &[u8]) -> Option<u64> {
    let [b'I', b'D', b'3', version, _, flags, sizes @ ..] = head else {
        return None;
    };
    if !(2..=4).contains(version) || sizes.len() < 4 || sizes[..4].iter().any(|b| b & 0x80 != 0) {
        return None;
    }
    let size = sizes[..4].iter().fold(0u64, |n, b| n << 7 | *b as u64);
    let footer = if *version == 4 && flags & 0x10 != 0 {
        10
    } else {
        0
    };
    Some(10 + size + footer)
}

fn synchsafe(b: &[u8]) -> Option<usize> {
    b.iter()
        .all(|b| b & 0x80 == 0)
        .then(|| b.iter().fold(0usize, |n, b| n << 7 | *b as usize))
}

fn big_endian(b: &[u8]) -> usize {
    b.iter().fold(0usize, |n, b| n << 8 | *b as usize)
}

/// Undoes the zero that follows every 0xff.
fn unsync(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        out.push(data[i]);
        i += if data[i] == 0xff && data.get(i + 1) == Some(&0) {
            2
        } else {
            1
        };
    }
    out
}

/// A whole ID3v2 tag, from its first byte.
fn id3(tag: &[u8]) -> Tags {
    let mut tags = Tags::default();
    let (Some(version), Some(flags)) = (tag.get(3).copied(), tag.get(5).copied()) else {
        return tags;
    };
    let mut body: Cow<[u8]> = Cow::Borrowed(tag.get(10..).unwrap_or_default());
    if version == 2 && flags & 0x40 != 0 {
        return tags;
    }
    if version < 4 && flags & 0x80 != 0 {
        body = Cow::Owned(unsync(&body));
    }
    let whole_unsync = version == 4 && flags & 0x80 != 0;
    let mut at = 0;
    if flags & 0x40 != 0 && version >= 3 {
        let size = body.get(..4).map_or(0, |s| {
            if version == 4 {
                synchsafe(s).unwrap_or(0)
            } else {
                big_endian(s) + 4
            }
        });
        at = size.min(body.len());
    }
    let header = if version == 2 { 6 } else { 10 };
    let mut found = Vec::new();
    while at + header <= body.len() && found.len() < 2_000 {
        let name = &body[at..at + if version == 2 { 3 } else { 4 }];
        if name[0] == 0
            || !name
                .iter()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        {
            break;
        }
        let size_bytes = &body[at + name.len()..at + name.len() + if version == 2 { 3 } else { 4 }];
        let size = match version {
            2 | 3 => big_endian(size_bytes),
            _ => synchsafe(size_bytes).unwrap_or_else(|| big_endian(size_bytes)),
        };
        let flag = if version == 2 {
            [0, 0]
        } else {
            [body[at + 8], body[at + 9]]
        };
        let start = at + header;
        let Some(end) = start.checked_add(size).filter(|e| *e <= body.len()) else {
            break;
        };
        at = end;
        let mut data = &body[start..end];
        let (mut skip, mut unsynced) = (false, whole_unsync);
        match version {
            3 => {
                skip = flag[1] & 0xc0 != 0;
                if flag[1] & 0x20 != 0 {
                    data = data.get(1..).unwrap_or_default();
                }
            }
            4 => {
                skip = flag[1] & 0x0c != 0;
                unsynced |= flag[1] & 0x02 != 0;
                if flag[1] & 0x40 != 0 {
                    data = data.get(1..).unwrap_or_default();
                }
                if flag[1] & 0x01 != 0 {
                    data = data.get(4..).unwrap_or_default();
                }
            }
            _ => {}
        }
        if skip {
            continue;
        }
        let data = if unsynced {
            unsync(data)
        } else {
            data.to_vec()
        };
        found.push((long_name(name), data));
    }
    for (name, data) in found {
        id3_frame(&mut tags, version, &name, &data);
    }
    tags
}

/// ID3v2.2 names become the later ones.
fn long_name(name: &[u8]) -> String {
    let name = String::from_utf8_lossy(name).into_owned();
    let long = match name.as_str() {
        "TT2" => "TIT2",
        "TP1" => "TPE1",
        "TAL" => "TALB",
        "TP2" => "TPE2",
        "TRK" => "TRCK",
        "TPA" => "TPOS",
        "TYE" => "TYER",
        "TCO" => "TCON",
        "TCM" => "TCOM",
        "COM" => "COMM",
        "PIC" => "APIC",
        _ => &name,
    };
    long.to_string()
}

fn id3_frame(tags: &mut Tags, version: u8, name: &str, data: &[u8]) {
    let Some((&enc, rest)) = data.split_first() else {
        return;
    };
    match name {
        "TIT2" => put(&mut tags.title, &texts(enc, rest)),
        "TPE1" => put(&mut tags.artist, &texts(enc, rest)),
        "TALB" => put(&mut tags.album, &texts(enc, rest)),
        "TPE2" => put(&mut tags.album_artist, &texts(enc, rest)),
        "TRCK" => put(&mut tags.track, &texts(enc, rest)),
        "TPOS" => put(&mut tags.disc, &texts(enc, rest)),
        "TCOM" => put(&mut tags.composer, &texts(enc, rest)),
        "TCON" => put(&mut tags.genre, &genres(&texts(enc, rest))),
        // The recording time wins over the year.
        "TDRC" => {
            tags.date = None;
            put(&mut tags.date, &texts(enc, rest));
        }
        "TYER" if tags.date.is_none() => put(&mut tags.date, &texts(enc, rest)),
        "COMM" => {
            let (_, rest) = rest.split_at(rest.len().min(3));
            let (label, text) = terminated(enc, rest);
            if !decode(enc, label).starts_with("iTun") {
                put(&mut tags.comment, &texts(enc, text));
            }
        }
        "APIC" => {
            let (kind, picture, mime) = if version == 2 {
                let format = String::from_utf8_lossy(&rest[..3.min(rest.len())]).to_lowercase();
                let mime = match format.as_str() {
                    "jpg" => "image/jpeg".to_string(),
                    other => format!("image/{other}"),
                };
                (rest.get(3).copied(), rest.get(4..), mime)
            } else {
                let end = rest.iter().position(|b| *b == 0).unwrap_or(rest.len());
                let mime = decode(0, &rest[..end]);
                (rest.get(end + 1).copied(), rest.get(end + 2..), mime)
            };
            let (Some(kind), Some(picture)) = (kind, picture) else {
                return;
            };
            let (_, image) = terminated(enc, picture);
            tags.offer(kind, &mime, image);
        }
        _ => {}
    }
}

/// The text up to the first terminator, and what follows it.
fn terminated(enc: u8, data: &[u8]) -> (&[u8], &[u8]) {
    if enc == 1 || enc == 2 {
        for i in (0..data.len().saturating_sub(1)).step_by(2) {
            if data[i] == 0 && data[i + 1] == 0 {
                return (&data[..i], &data[i + 2..]);
            }
        }
    } else if let Some(i) = data.iter().position(|b| *b == 0) {
        return (&data[..i], &data[i + 1..]);
    }
    (data, &[])
}

fn decode(enc: u8, data: &[u8]) -> String {
    match enc {
        1 | 2 => {
            let (big, data) = match data {
                [0xfe, 0xff, rest @ ..] => (true, rest),
                [0xff, 0xfe, rest @ ..] => (false, rest),
                _ => (enc == 2, data),
            };
            let units = data.as_chunks::<2>().0.iter().map(|p| {
                if big {
                    u16::from_be_bytes([p[0], p[1]])
                } else {
                    u16::from_le_bytes([p[0], p[1]])
                }
            });
            char::decode_utf16(units)
                .map(|c| c.unwrap_or('\u{fffd}'))
                .collect()
        }
        3 => String::from_utf8_lossy(data).into_owned(),
        // Latin-1 is what the standard says, but UTF-8 is what many tools put
        // here. Text that is valid UTF-8 and isn't ASCII isn't Latin-1.
        _ => match std::str::from_utf8(data) {
            Ok(s) => s.to_string(),
            Err(_) => data.iter().map(|b| *b as char).collect(),
        },
    }
}

/// Every string of a text frame, one after the other.
fn texts(enc: u8, mut data: &[u8]) -> String {
    let mut all = Vec::new();
    while !data.is_empty() && all.len() < 50 {
        let (one, rest) = terminated(enc, data);
        let one = decode(enc, one);
        if !one.trim().is_empty() {
            all.push(one);
        }
        data = rest;
    }
    all.join(AND)
}

/// `(13)Pop`, `(13)` and `13` all mean Pop.
fn genres(text: &str) -> String {
    let named = |n: &str| n.parse::<usize>().ok().and_then(genre_name);
    let mut text = text.trim();
    let mut first = None;
    while let Some(rest) = text.strip_prefix('(') {
        let Some((number, after)) = rest.split_once(')') else {
            break;
        };
        if number.starts_with('(') {
            break;
        }
        first = first.or(match number {
            "RX" => Some("Remix"),
            "CR" => Some("Cover"),
            n => named(n),
        });
        text = after;
    }
    match (text.trim(), first) {
        ("", Some(name)) => name.to_string(),
        (rest, _) => named(rest).unwrap_or(rest).to_string(),
    }
}

pub fn genre_name(n: usize) -> Option<&'static str> {
    GENRES.get(n).copied()
}

fn id3v1(at: &mut At) -> Tags {
    let mut tags = Tags::default();
    let Some(tag) = at
        .len
        .checked_sub(128)
        .and_then(|from| at.bytes(from, 128))
        .filter(|t| t.starts_with(b"TAG"))
    else {
        return tags;
    };
    let field = |from: usize, to: usize| -> String {
        let raw = &tag[from..to];
        let end = raw.iter().position(|b| *b == 0).unwrap_or(raw.len());
        decode(0, &raw[..end])
    };
    put(&mut tags.title, &field(3, 33));
    put(&mut tags.artist, &field(33, 63));
    put(&mut tags.album, &field(63, 93));
    put(&mut tags.date, &field(93, 97));
    // A zero before the last two bytes of the comment gives a track number.
    if tag[125] == 0 && tag[126] != 0 {
        put(&mut tags.comment, &field(97, 125));
        put(&mut tags.track, &tag[126].to_string());
    } else {
        put(&mut tags.comment, &field(97, 127));
    }
    if let Some(name) = genre_name(tag[127] as usize) {
        put(&mut tags.genre, name);
    }
    tags
}

// ── Vorbis comments and FLAC ────────────────────────────

fn le32(b: &[u8]) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(..4)?.try_into().ok()?) as usize)
}

fn be32(b: &[u8]) -> Option<usize> {
    Some(u32::from_be_bytes(b.get(..4)?.try_into().ok()?) as usize)
}

/// Vorbis comments, as in a FLAC block or after `\x03vorbis`.
fn vorbis(data: &[u8]) -> Tags {
    let mut tags = Tags::default();
    let (mut track_of, mut disc_of) = (None, None);
    let mut many: Vec<(String, String)> = Vec::new();
    let mut read = || -> Option<()> {
        let vendor = le32(data)?;
        let mut at = 4usize.checked_add(vendor)?;
        let count = le32(data.get(at..)?)?;
        at += 4;
        for _ in 0..count.min(5_000) {
            let size = le32(data.get(at..)?)?;
            at += 4;
            let field = data.get(at..at.checked_add(size)?)?;
            at += size;
            let Some(eq) = field.iter().position(|b| *b == b'=') else {
                continue;
            };
            let key = String::from_utf8_lossy(&field[..eq]).to_ascii_uppercase();
            if key == "METADATA_BLOCK_PICTURE" {
                if let Some(block) = base64(&field[eq + 1..]) {
                    picture_block(&mut tags, &block);
                }
                continue;
            }
            many.push((key, String::from_utf8_lossy(&field[eq + 1..]).into_owned()));
        }
        Some(())
    };
    read();
    let joined = |keys: &[&str]| -> String {
        let all: Vec<&str> = many
            .iter()
            .filter(|(k, v)| keys.contains(&k.as_str()) && !v.trim().is_empty())
            .map(|(_, v)| v.trim())
            .collect();
        all.join(AND)
    };
    put(&mut tags.title, &joined(&["TITLE"]));
    put(&mut tags.artist, &joined(&["ARTIST"]));
    put(&mut tags.album, &joined(&["ALBUM"]));
    put(
        &mut tags.album_artist,
        &joined(&["ALBUMARTIST", "ALBUM ARTIST"]),
    );
    put(&mut tags.date, &joined(&["DATE", "YEAR"]));
    put(&mut tags.genre, &joined(&["GENRE"]));
    put(&mut tags.composer, &joined(&["COMPOSER"]));
    put(&mut tags.comment, &joined(&["COMMENT", "DESCRIPTION"]));
    put(&mut tags.track, &joined(&["TRACKNUMBER"]));
    put(&mut track_of, &joined(&["TRACKTOTAL", "TOTALTRACKS"]));
    put(&mut tags.disc, &joined(&["DISCNUMBER"]));
    put(&mut disc_of, &joined(&["DISCTOTAL", "TOTALDISCS"]));
    with_total(&mut tags.track, track_of);
    with_total(&mut tags.disc, disc_of);
    tags
}

fn with_total(number: &mut Option<String>, total: Option<String>) {
    if let (Some(n), Some(t)) = (number.as_mut(), total)
        && !n.contains('/')
    {
        n.push('/');
        n.push_str(&t);
    }
}

/// A FLAC PICTURE block.
fn picture_block(tags: &mut Tags, block: &[u8]) {
    let mut read = || -> Option<()> {
        let kind = be32(block)?;
        let mime_len = be32(block.get(4..)?)?;
        let mime = block.get(8..8usize.checked_add(mime_len)?)?;
        let mut at = 8 + mime_len;
        let desc = be32(block.get(at..)?)?;
        at = at.checked_add(4 + desc + 16)?;
        let size = be32(block.get(at..)?)?;
        let data = block.get(at + 4..(at + 4).checked_add(size)?)?;
        tags.offer(kind as u8, &String::from_utf8_lossy(mime), data);
        Some(())
    };
    read();
}

/// Walks FLAC metadata blocks from the start of the first.
fn flac(at: &mut At, mut pos: u64) -> Tags {
    let mut tags = Tags::default();
    for _ in 0..MOST_CHUNKS {
        let Some(head) = at.bytes(pos, 4) else { break };
        let (last, kind) = (head[0] & 0x80 != 0, head[0] & 0x7f);
        let size = big_endian(&head[1..]) as u64;
        pos += 4;
        match kind {
            4 if size <= MOST_BLOCK => {
                if let Some(block) = at.bytes(pos, size) {
                    tags.fill(vorbis(&block));
                }
            }
            6 if size > MOST_COVER as u64 + 4_096 => tags.too_big += 1,
            6 => {
                if let Some(block) = at.bytes(pos, size) {
                    picture_block(&mut tags, &block);
                }
            }
            _ => {}
        }
        pos += size;
        if last {
            break;
        }
    }
    tags
}

// ── Ogg ─────────────────────────────────────────────────

/// The first packets of the first stream: what comes before the sound.
fn ogg(at: &mut At, mut pos: u64) -> Tags {
    let mut packets: Vec<Vec<u8>> = Vec::new();
    let mut partial: Vec<u8> = Vec::new();
    let mut serial = None;
    let mut taken = 0u64;
    'pages: for _ in 0..MOST_CHUNKS {
        let Some(head) = at.bytes(pos, 27) else { break };
        if &head[..4] != b"OggS" {
            break;
        }
        let this = le32(&head[14..]);
        if serial.is_some_and(|s| Some(s) != this) {
            break;
        }
        serial = this;
        let Some(lacing) = at.bytes(pos + 27, head[26] as u64) else {
            break;
        };
        let size: u64 = lacing.iter().map(|b| *b as u64).sum();
        let Some(data) = at.bytes(pos + 27 + lacing.len() as u64, size) else {
            break;
        };
        pos += 27 + lacing.len() as u64 + size;
        taken += size;
        let mut from = 0;
        for l in lacing {
            partial.extend_from_slice(&data[from..from + l as usize]);
            from += l as usize;
            if l < 255 {
                packets.push(std::mem::take(&mut partial));
                if headers_done(&packets) {
                    break 'pages;
                }
            }
        }
        if taken > MOST_BLOCK {
            break;
        }
    }
    let mut tags = Tags::default();
    match packets.first().map(Vec::as_slice) {
        Some([0x7f, b'F', b'L', b'A', b'C', ..]) => {
            for block in packets.iter().skip(1) {
                let Some((head, body)) = block.split_first_chunk::<4>() else {
                    continue;
                };
                match head[0] & 0x7f {
                    4 => tags.fill(vorbis(body)),
                    6 => picture_block(&mut tags, body),
                    _ => {}
                }
            }
        }
        _ => {
            let second = packets.get(1).map(Vec::as_slice).unwrap_or_default();
            if let Some(body) = second
                .strip_prefix(b"\x03vorbis")
                .or_else(|| second.strip_prefix(b"OpusTags"))
            {
                tags.fill(vorbis(body));
            }
        }
    }
    tags
}

/// Whether the packets before the sound have all been read: two for Vorbis
/// and Opus, and for FLAC as many as its first packet announces, or else up
/// to the block marked last.
fn headers_done(packets: &[Vec<u8>]) -> bool {
    match packets.first().map(Vec::as_slice) {
        Some([0x7f, b'F', b'L', b'A', b'C', _, _, a, b, ..]) => {
            match u16::from_be_bytes([*a, *b]) as usize {
                0 => packets.len() > 1 && packets.last().is_some_and(|p| p[0] & 0x80 != 0),
                n => packets.len() > n,
            }
        }
        _ => packets.len() >= 2,
    }
}

// ── WAV and AIFF ────────────────────────────────────────

/// Walks RIFF or IFF chunks from the first.
fn riff(at: &mut At, mut pos: u64, aiff: bool) -> Tags {
    let mut tags = Tags::default();
    let mut native = Tags::default();
    for _ in 0..MOST_CHUNKS {
        let Some(head) = at.bytes(pos, 8) else { break };
        let size = if aiff {
            u32::from_be_bytes([head[4], head[5], head[6], head[7]])
        } else {
            u32::from_le_bytes([head[4], head[5], head[6], head[7]])
        } as u64;
        pos += 8;
        let id = &head[..4];
        match id {
            b"LIST" if !aiff && at.bytes(pos, 4).as_deref() == Some(b"INFO") => {
                if let Some(list) = at.bytes(pos + 4, size.saturating_sub(4)) {
                    native.fill(info(&list));
                }
            }
            b"id3 " | b"ID3 " => {
                if let Some(tag) = at.bytes(pos, size) {
                    tags.fill(id3(&tag));
                }
            }
            b"NAME" | b"AUTH" | b"ANNO" if aiff => {
                let text = at
                    .bytes(pos, size.min(MOST_TEXT as u64))
                    .unwrap_or_default();
                let text = decode(0, text.split(|b| *b == 0).next().unwrap_or_default());
                match id {
                    b"NAME" => put(&mut native.title, &text),
                    b"AUTH" => put(&mut native.artist, &text),
                    _ => put(&mut native.comment, &text),
                }
            }
            b"data" | b"SSND" if size == u32::MAX as u64 => break,
            _ => {}
        }
        pos += size + size % 2;
    }
    tags.fill(native);
    tags
}

/// The sub-chunks of a `LIST` `INFO`.
fn info(list: &[u8]) -> Tags {
    let mut tags = Tags::default();
    let mut at = 0;
    while let Some(head) = list.get(at..at + 8) {
        let size = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        let Some(text) = list.get(at + 8..(at + 8).saturating_add(size)) else {
            break;
        };
        at += 8 + size + size % 2;
        let text = decode(0, text.split(|b| *b == 0).next().unwrap_or_default());
        match &head[..4] {
            b"INAM" => put(&mut tags.title, &text),
            b"IART" => put(&mut tags.artist, &text),
            b"IPRD" => put(&mut tags.album, &text),
            b"ITRK" | b"IPRT" => put(&mut tags.track, &text),
            b"ICRD" => put(&mut tags.date, &text),
            b"IGNR" => put(&mut tags.genre, &text),
            b"ICMT" => put(&mut tags.comment, &text),
            b"IMUS" => put(&mut tags.composer, &text),
            _ => {}
        }
    }
    tags
}

// ── MP4 ─────────────────────────────────────────────────

/// An atom's type, where its contents start and where it ends.
pub(super) fn atom(at: &mut At, pos: u64, end: u64) -> Option<([u8; 4], u64, u64)> {
    let head = at.bytes(pos, 8)?;
    let size = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as u64;
    let kind = [head[4], head[5], head[6], head[7]];
    let (start, size) = match size {
        0 => (pos + 8, end - pos),
        1 => {
            let big = at.bytes(pos + 8, 8)?;
            (pos + 16, u64::from_be_bytes(big.try_into().ok()?))
        }
        n => (pos + 8, n),
    };
    let stop = pos.checked_add(size).filter(|s| *s <= end && *s >= start)?;
    Some((kind, start, stop))
}

pub(super) fn find_atom(at: &mut At, from: u64, to: u64, wanted: &[u8; 4]) -> Option<(u64, u64)> {
    let mut pos = from;
    for _ in 0..MOST_CHUNKS {
        let (kind, start, stop) = atom(at, pos, to)?;
        if &kind == wanted {
            return Some((start, stop));
        }
        pos = stop;
    }
    None
}

/// The items of `moov` `udta` `meta` `ilst`, as one block.
pub(super) fn ilst(at: &mut At) -> Result<Vec<u8>, bool> {
    let end = at.len;
    let (moov, moov_end) = find_atom(at, 0, end, b"moov").ok_or(false)?;
    let (udta, udta_end) = find_atom(at, moov, moov_end, b"udta").ok_or(false)?;
    let (meta, meta_end) = find_atom(at, udta, udta_end, b"meta").ok_or(false)?;
    // `meta` starts with a version and flags, except in older QuickTime files.
    let inner = if at.bytes(meta + 4, 4).as_deref() == Some(b"hdlr") {
        meta
    } else {
        meta + 4
    };
    let (start, stop) = find_atom(at, inner, meta_end, b"ilst").ok_or(false)?;
    at.bytes(start, stop - start)
        .ok_or(stop - start > MOST_COVER as u64)
}

fn mp4(at: &mut At) -> Tags {
    let mut tags = Tags::default();
    let list = match ilst(at) {
        Ok(list) => list,
        Err(too_big) => {
            tags.too_big += too_big as usize;
            return tags;
        }
    };
    let mut pos = 0;
    while let Some(head) = list.get(pos..pos + 8) {
        let size = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        if size < 8 || pos + size > list.len() {
            break;
        }
        let item = &list[pos + 8..pos + size];
        pos += size;
        // Every item holds `data` atoms: size, `data`, flags, locale, value.
        let Some(data) = item.get(8..).filter(|_| item.get(4..8) == Some(b"data")) else {
            continue;
        };
        let (Some(flags), Some(value)) = (data.get(..4), data.get(8..)) else {
            continue;
        };
        let kind = big_endian(&flags[1..]);
        let text = || String::from_utf8_lossy(value).into_owned();
        let number = |at: usize| value.get(at..at + 2).map_or(0, big_endian);
        let of = |n: usize, total: usize| match (n, total) {
            (0, _) => None,
            (n, 0) => Some(n.to_string()),
            (n, t) => Some(format!("{n}/{t}")),
        };
        match &head[4..8] {
            b"\xa9nam" => put(&mut tags.title, &text()),
            b"\xa9ART" => put(&mut tags.artist, &text()),
            b"\xa9alb" => put(&mut tags.album, &text()),
            b"aART" => put(&mut tags.album_artist, &text()),
            b"\xa9day" => put(&mut tags.date, &text()),
            b"\xa9wrt" => put(&mut tags.composer, &text()),
            b"\xa9cmt" => put(&mut tags.comment, &text()),
            b"\xa9gen" => put(&mut tags.genre, &text()),
            b"gnre" => {
                if let Some(name) = number(0).checked_sub(1).and_then(genre_name) {
                    put(&mut tags.genre, name);
                }
            }
            b"trkn" => {
                if let Some(t) = of(number(2), number(4)) {
                    put(&mut tags.track, &t);
                }
            }
            b"disk" => {
                if let Some(d) = of(number(2), number(4)) {
                    put(&mut tags.disc, &d);
                }
            }
            b"covr" => {
                let mime = match kind {
                    13 => "image/jpeg",
                    14 => "image/png",
                    _ => "",
                };
                tags.offer(3, mime, value);
            }
            _ => {}
        }
    }
    tags
}

// ── Small things ────────────────────────────────────────

/// Standard base64, lenient about spaces and missing padding.
pub fn base64(text: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut have) = (0u32, 0);
    for b in text {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b' ' | b'\n' | b'\r' => continue,
            _ => return None,
        };
        bits = bits << 6 | v as u32;
        have += 6;
        if have >= 8 {
            have -= 8;
            out.push((bits >> have) as u8);
        }
    }
    Some(out)
}

const GENRES: [&str; 148] = [
    "Blues",
    "Classic Rock",
    "Country",
    "Dance",
    "Disco",
    "Funk",
    "Grunge",
    "Hip-Hop",
    "Jazz",
    "Metal",
    "New Age",
    "Oldies",
    "Other",
    "Pop",
    "R&B",
    "Rap",
    "Reggae",
    "Rock",
    "Techno",
    "Industrial",
    "Alternative",
    "Ska",
    "Death Metal",
    "Pranks",
    "Soundtrack",
    "Euro-Techno",
    "Ambient",
    "Trip-Hop",
    "Vocal",
    "Jazz+Funk",
    "Fusion",
    "Trance",
    "Classical",
    "Instrumental",
    "Acid",
    "House",
    "Game",
    "Sound Clip",
    "Gospel",
    "Noise",
    "Alternative Rock",
    "Bass",
    "Soul",
    "Punk",
    "Space",
    "Meditative",
    "Instrumental Pop",
    "Instrumental Rock",
    "Ethnic",
    "Gothic",
    "Darkwave",
    "Techno-Industrial",
    "Electronic",
    "Pop-Folk",
    "Eurodance",
    "Dream",
    "Southern Rock",
    "Comedy",
    "Cult",
    "Gangsta",
    "Top 40",
    "Christian Rap",
    "Pop/Funk",
    "Jungle",
    "Native American",
    "Cabaret",
    "New Wave",
    "Psychedelic",
    "Rave",
    "Showtunes",
    "Trailer",
    "Lo-Fi",
    "Tribal",
    "Acid Punk",
    "Acid Jazz",
    "Polka",
    "Retro",
    "Musical",
    "Rock & Roll",
    "Hard Rock",
    "Folk",
    "Folk-Rock",
    "National Folk",
    "Swing",
    "Fast Fusion",
    "Bebop",
    "Latin",
    "Revival",
    "Celtic",
    "Bluegrass",
    "Avantgarde",
    "Gothic Rock",
    "Progressive Rock",
    "Psychedelic Rock",
    "Symphonic Rock",
    "Slow Rock",
    "Big Band",
    "Chorus",
    "Easy Listening",
    "Acoustic",
    "Humour",
    "Speech",
    "Chanson",
    "Opera",
    "Chamber Music",
    "Sonata",
    "Symphony",
    "Booty Bass",
    "Primus",
    "Porn Groove",
    "Satire",
    "Slow Jam",
    "Club",
    "Tango",
    "Samba",
    "Folklore",
    "Ballad",
    "Power Ballad",
    "Rhythmic Soul",
    "Freestyle",
    "Duet",
    "Punk Rock",
    "Drum Solo",
    "A Cappella",
    "Euro-House",
    "Dance Hall",
    "Goa",
    "Drum & Bass",
    "Club-House",
    "Hardcore",
    "Terror",
    "Indie",
    "BritPop",
    "Negerpunk",
    "Polsk Punk",
    "Beat",
    "Christian Gangsta Rap",
    "Heavy Metal",
    "Black Metal",
    "Crossover",
    "Contemporary Christian",
    "Christian Rock",
    "Merengue",
    "Salsa",
    "Thrash Metal",
    "Anime",
    "JPop",
    "Synthpop",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn genres_are_named_however_they_are_written() {
        for text in ["(13)", "13", "(13)Pop", "Pop"] {
            assert_eq!(genres(text), "Pop", "{text}");
        }
        assert_eq!(genres("Deep House"), "Deep House");
        assert_eq!(genres("(RX)"), "Remix");
        assert_eq!(genres("(13)(RX)"), "Pop");
    }

    #[test]
    fn text_frames_in_each_encoding_agree() {
        assert_eq!(decode(0, b"T\xebst"), "Tëst");
        assert_eq!(decode(3, "Tëst".as_bytes()), "Tëst");
        assert_eq!(decode(1, b"\xff\xfeT\0\xeb\0"), "Të");
        assert_eq!(decode(1, b"\xfe\xff\0T\0\xeb"), "Të");
        assert_eq!(decode(2, b"\0T\0\xeb"), "Të");
        assert_eq!(texts(3, b"A\0B\0"), "A; B");
        assert_eq!(texts(1, b"\xff\xfeA\0\0\0\xff\xfeB\0\0\0"), "A; B");
    }

    #[test]
    fn base64_is_read_with_or_without_padding() {
        assert_eq!(base64(b"TWFu").unwrap(), b"Man");
        assert_eq!(base64(b"TWE=").unwrap(), b"Ma");
        assert_eq!(base64(b"TWE").unwrap(), b"Ma");
        assert!(base64(b"T*E").is_none());
    }
}

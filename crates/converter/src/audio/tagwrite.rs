//! Writing the tags of `tags.rs` into the three kinds of file we make: an
//! ID3v2.4 tag for MP3 (and inside WAV), Vorbis comments with a picture block
//! for FLAC, and `LIST` `INFO` for WAV.

use super::tags::{Picture, Tags};

/// Text with a length in front.
fn pascal32(out: &mut Vec<u8>, data: &[u8], big: bool) {
    let n = data.len() as u32;
    out.extend(if big {
        n.to_be_bytes()
    } else {
        n.to_le_bytes()
    });
    out.extend(data);
}

// ── ID3v2.4 ─────────────────────────────────────────────

fn synchsafe(n: usize) -> [u8; 4] {
    [
        (n >> 21 & 0x7f) as u8,
        (n >> 14 & 0x7f) as u8,
        (n >> 7 & 0x7f) as u8,
        (n & 0x7f) as u8,
    ]
}

fn frame(out: &mut Vec<u8>, id: &[u8; 4], body: &[u8]) {
    out.extend(id);
    out.extend(synchsafe(body.len()));
    out.extend([0, 0]);
    out.extend(body);
}

fn text_frame(out: &mut Vec<u8>, id: &[u8; 4], text: &str) {
    let mut body = vec![3];
    body.extend(text.as_bytes());
    frame(out, id, &body);
}

/// An ID3v2.4 tag, with every string in UTF-8. Nothing when there is nothing
/// to say.
pub fn id3(tags: &Tags) -> Option<Vec<u8>> {
    if tags.is_empty() {
        return None;
    }
    let mut frames = Vec::new();
    let text = [
        (b"TIT2", &tags.title),
        (b"TPE1", &tags.artist),
        (b"TALB", &tags.album),
        (b"TPE2", &tags.album_artist),
        (b"TRCK", &tags.track),
        (b"TPOS", &tags.disc),
        (b"TDRC", &tags.date),
        (b"TCON", &tags.genre),
        (b"TCOM", &tags.composer),
    ];
    for (id, value) in text {
        if let Some(value) = value {
            text_frame(&mut frames, id, value);
        }
    }
    if let Some(comment) = &tags.comment {
        // Encoding, an unknown language, an empty description, the text.
        let mut body = vec![3];
        body.extend(b"XXX\0");
        body.extend(comment.as_bytes());
        frame(&mut frames, b"COMM", &body);
    }
    if let Some(Picture { mime, data }) = &tags.cover {
        let mut body = vec![0];
        body.extend(mime.as_bytes());
        // End of the type, a front cover, an empty description.
        body.extend([0, 3, 0]);
        body.extend(data);
        frame(&mut frames, b"APIC", &body);
    }
    let mut out = b"ID3\x04\0\0".to_vec();
    out.extend(synchsafe(frames.len()));
    out.extend(frames);
    Some(out)
}

// ── Vorbis comments and FLAC ────────────────────────────

fn fields(tags: &Tags) -> Vec<(&'static str, &str)> {
    [
        ("TITLE", &tags.title),
        ("ARTIST", &tags.artist),
        ("ALBUM", &tags.album),
        ("ALBUMARTIST", &tags.album_artist),
        ("TRACKNUMBER", &tags.track),
        ("DISCNUMBER", &tags.disc),
        ("DATE", &tags.date),
        ("GENRE", &tags.genre),
        ("COMPOSER", &tags.composer),
        ("COMMENT", &tags.comment),
    ]
    .into_iter()
    .filter_map(|(key, value)| Some((key, value.as_deref()?)))
    .collect()
}

/// The body of a Vorbis comment, with the cover as a `PICTURE` block in
/// base64 when `picture` says so (Ogg has no other place for it).
pub fn vorbis_comment(tags: &Tags, vendor: &str, picture: bool) -> Vec<u8> {
    let mut out = Vec::new();
    pascal32(&mut out, vendor.as_bytes(), false);
    let mut list: Vec<Vec<u8>> = fields(tags)
        .into_iter()
        .map(|(key, value)| format!("{key}={value}").into_bytes())
        .collect();
    if let (true, Some(cover)) = (picture, &tags.cover) {
        let mut field = b"METADATA_BLOCK_PICTURE=".to_vec();
        field.extend(to_base64(&picture_block(cover)));
        list.push(field);
    }
    out.extend((list.len() as u32).to_le_bytes());
    for field in list {
        pascal32(&mut out, &field, false);
    }
    out
}

/// A FLAC `PICTURE` block's body, for the front cover.
pub fn picture_block(cover: &Picture) -> Vec<u8> {
    let (width, height, depth, colours) = dimensions(&cover.data);
    let mut out = 3u32.to_be_bytes().to_vec();
    pascal32(&mut out, cover.mime.as_bytes(), true);
    pascal32(&mut out, b"", true);
    for n in [width, height, depth, colours] {
        out.extend(n.to_be_bytes());
    }
    pascal32(&mut out, &cover.data, true);
    out
}

/// Width, height, bits and palette size of a JPEG or PNG; zeros when it is
/// something else, which the block allows.
fn dimensions(data: &[u8]) -> (u32, u32, u32, u32) {
    let be = |at: usize, n: usize| {
        data.get(at..at + n)
            .map_or(0, |b| b.iter().fold(0u32, |v, x| v << 8 | *x as u32))
    };
    if data.starts_with(b"\x89PNG") {
        let channels = match data.get(25) {
            Some(0) | Some(3) => 1,
            Some(2) => 3,
            Some(4) => 2,
            Some(6) => 4,
            _ => 0,
        };
        let colours = if data.get(25) == Some(&3) {
            1 << be(24, 1)
        } else {
            0
        };
        return (be(16, 4), be(20, 4), be(24, 1) * channels, colours);
    }
    if data.starts_with(&[0xff, 0xd8]) {
        let mut at = 2;
        while at + 4 <= data.len() {
            if data[at] != 0xff {
                break;
            }
            let marker = data[at + 1];
            if marker == 0xff {
                at += 1;
                continue;
            }
            let size = be(at + 2, 2) as usize;
            if (0xc0..=0xcf).contains(&marker) && ![0xc4, 0xc8, 0xcc].contains(&marker) {
                return (
                    be(at + 7, 2),
                    be(at + 5, 2),
                    be(at + 4, 1) * be(at + 9, 1),
                    0,
                );
            }
            if marker == 0xda || size < 2 {
                break;
            }
            at += 2 + size;
        }
    }
    (0, 0, 0, 0)
}

/// The blocks that follow STREAMINFO in a FLAC file, the last one marked so.
pub fn flac_blocks(tags: &Tags, vendor: &str) -> Vec<u8> {
    let mut blocks: Vec<(u8, Vec<u8>)> = Vec::new();
    if !fields(tags).is_empty() {
        blocks.push((4, vorbis_comment(tags, vendor, false)));
    }
    if let Some(cover) = &tags.cover {
        blocks.push((6, picture_block(cover)));
    }
    let count = blocks.len();
    let mut out = Vec::new();
    for (i, (kind, body)) in blocks.into_iter().enumerate() {
        out.push(kind | if i + 1 == count { 0x80 } else { 0 });
        out.extend(&(body.len() as u32).to_be_bytes()[1..]);
        out.extend(body);
    }
    out
}

pub fn to_base64(data: &[u8]) -> Vec<u8> {
    const SET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | (*b as u32) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= chunk.len() {
                SET[(n >> (18 - 6 * i) & 63) as usize]
            } else {
                b'='
            });
        }
    }
    out
}

// ── WAV ─────────────────────────────────────────────────

fn chunk(out: &mut Vec<u8>, id: &[u8; 4], body: &[u8]) {
    out.extend(id);
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    if body.len() % 2 == 1 {
        out.push(0);
    }
}

/// `LIST` `INFO` for the plain fields, and an `id3 ` chunk when there is a
/// picture or something that isn't Latin-1, which `INFO` can't say safely.
pub fn wav_chunks(tags: &Tags) -> Vec<u8> {
    let mut out = Vec::new();
    let mut list = b"INFO".to_vec();
    for (id, value) in [
        (b"INAM", &tags.title),
        (b"IART", &tags.artist),
        (b"IPRD", &tags.album),
        (b"ITRK", &tags.track),
        (b"ICRD", &tags.date),
        (b"IGNR", &tags.genre),
        (b"IMUS", &tags.composer),
        (b"ICMT", &tags.comment),
    ] {
        if let Some(value) = value {
            let mut text = value.as_bytes().to_vec();
            text.push(0);
            chunk(&mut list, id, &text);
        }
    }
    if list.len() > 4 {
        chunk(&mut out, b"LIST", &list);
    }
    let beyond_latin = fields(tags)
        .iter()
        .any(|(_, v)| v.chars().any(|c| c as u32 > 0xff));
    if (tags.cover.is_some() || beyond_latin)
        && let Some(tag) = id3(tags)
    {
        chunk(&mut out, b"id3 ", &tag);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_goes_there_and_back() {
        for n in 0..9 {
            let data: Vec<u8> = (0..n).map(|i| (i * 37) as u8).collect();
            assert_eq!(super::super::tags::base64(&to_base64(&data)).unwrap(), data);
        }
        assert_eq!(to_base64(b"Ma"), b"TWE=");
    }
}

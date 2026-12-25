//! What a photo file carries besides its pixels: details about when, where and
//! with what it was taken, and pages after the first.

/// EXIF details an output may hold: the date, the camera, the lens and the
/// exposure. Everything else goes, because it is a list of what is safe that
/// stays safe: places, owners, serial numbers, comments, maker notes and
/// thumbnails are all left behind.
const KEPT_MAIN: [u16; 3] = [
    0x010f, // Make
    0x0110, // Model
    0x0132, // DateTime
];
const KEPT_PHOTO: [u16; 14] = [
    0x829a, // ExposureTime
    0x829d, // FNumber
    0x8822, // ExposureProgram
    0x8827, // ISOSpeedRatings
    0x9003, // DateTimeOriginal
    0x9004, // DateTimeDigitized
    0x9010, // OffsetTime
    0x9011, // OffsetTimeOriginal
    0x9012, // OffsetTimeDigitized
    0x9204, // ExposureBiasValue
    0x920a, // FocalLength
    0xa405, // FocalLengthIn35mmFilm
    0xa433, // LensMake
    0xa434, // LensModel
];
const PHOTO_IFD: u16 = 0x8769;

struct Bytes<'a> {
    data: &'a [u8],
    big: bool,
}

impl Bytes<'_> {
    fn u16(&self, at: usize) -> Option<u16> {
        let b = self.data.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if self.big {
            u16::from_be_bytes(b)
        } else {
            u16::from_le_bytes(b)
        })
    }

    fn u32(&self, at: usize) -> Option<u32> {
        let b = self.data.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if self.big {
            u32::from_be_bytes(b)
        } else {
            u32::from_le_bytes(b)
        })
    }
}

fn tiff_header(data: &[u8]) -> Option<Bytes<'_>> {
    let big = match data.get(..4)? {
        b"II*\0" => false,
        b"MM\0*" => true,
        _ => return None,
    };
    Some(Bytes { data, big })
}

struct Entry {
    tag: u16,
    kind: u16,
    count: u32,
    /// Always little-endian, whatever the source was.
    value: Vec<u8>,
}

fn entries(b: &Bytes, at: usize, keep: impl Fn(u16) -> bool) -> Option<Vec<Entry>> {
    let mut found = Vec::new();
    for i in 0..b.u16(at)? as usize {
        let e = at + 2 + i * 12;
        let (Some(tag), Some(kind), Some(count)) = (b.u16(e), b.u16(e + 2), b.u32(e + 4)) else {
            break;
        };
        let unit = match kind {
            2 => 1,
            3 => 2,
            4 | 9 => 4,
            5 | 10 => 8,
            _ => continue,
        };
        // Real values are short; a long one is something hidden in a kept tag.
        if !keep(tag) || count == 0 || count > 128 {
            continue;
        }
        let size = unit * count as usize;
        let from = if size <= 4 {
            e + 8
        } else {
            match b.u32(e + 8) {
                Some(offset) => offset as usize,
                None => continue,
            }
        };
        let Some(raw) = from.checked_add(size).and_then(|to| b.data.get(from..to)) else {
            continue;
        };
        let mut value = raw.to_vec();
        if kind == 2 {
            // Text stops at its first NUL; what follows it could be anything.
            let end = value.iter().position(|c| *c == 0).unwrap_or(value.len());
            value.truncate(end);
            value.push(0);
        } else if b.big {
            let word = if unit == 2 { 2 } else { 4 };
            value.chunks_mut(word).for_each(<[u8]>::reverse);
        }
        found.push(Entry {
            tag,
            kind,
            count: if kind == 2 { value.len() as u32 } else { count },
            value,
        });
    }
    Some(found)
}

fn write_ifd(out: &mut Vec<u8>, entries: &[Entry]) {
    let values_at = out.len() + 2 + entries.len() * 12 + 4;
    let mut values: Vec<u8> = Vec::new();
    out.extend((entries.len() as u16).to_le_bytes());
    for e in entries {
        out.extend(e.tag.to_le_bytes());
        out.extend(e.kind.to_le_bytes());
        out.extend(e.count.to_le_bytes());
        if e.value.len() <= 4 {
            let mut inline = e.value.clone();
            inline.resize(4, 0);
            out.extend(inline);
        } else {
            out.extend(((values_at + values.len()) as u32).to_le_bytes());
            values.extend(&e.value);
            if values.len() % 2 == 1 {
                values.push(0);
            }
        }
    }
    out.extend(0u32.to_le_bytes());
    out.extend(values);
}

/// The details worth keeping, as a new EXIF block. The turning a phone asks
/// for is not among them, since the pixels are turned by then.
pub fn kept_details(exif: &[u8]) -> Option<Vec<u8>> {
    let exif = exif.strip_prefix(b"Exif\0\0").unwrap_or(exif);
    let b = tiff_header(exif)?;
    let main_at = b.u32(4)? as usize;
    let mut main = entries(&b, main_at, |tag| KEPT_MAIN.contains(&tag))?;
    let photo = entries(&b, main_at, |tag| tag == PHOTO_IFD)?
        .first()
        .and_then(|e| Some(u32::from_le_bytes(e.value.get(..4)?.try_into().ok()?)))
        .and_then(|at| entries(&b, at as usize, |tag| KEPT_PHOTO.contains(&tag)))
        .unwrap_or_default();
    if main.is_empty() && photo.is_empty() {
        return None;
    }
    let mut out = b"II*\0\x08\0\0\0".to_vec();
    if photo.is_empty() {
        write_ifd(&mut out, &main);
        return Some(out);
    }
    main.push(Entry {
        tag: PHOTO_IFD,
        kind: 4,
        count: 1,
        value: vec![0; 4],
    });
    let pointer = out.len() + 2 + (main.len() - 1) * 12 + 8;
    write_ifd(&mut out, &main);
    let photo_at = out.len() as u32;
    out[pointer..pointer + 4].copy_from_slice(&photo_at.to_le_bytes());
    write_ifd(&mut out, &photo);
    Some(out)
}

/// Whether the photo names its author or its copyright, which are left out.
pub fn has_credit(exif: &[u8]) -> bool {
    let exif = exif.strip_prefix(b"Exif\0\0").unwrap_or(exif);
    tiff_header(exif)
        .and_then(|b| entries(&b, b.u32(4)? as usize, |tag| matches!(tag, 0x013b | 0x8298)))
        .is_some_and(|found| {
            found
                .iter()
                .any(|e| e.value.iter().any(|c| c.is_ascii_graphic() || *c > 127))
        })
}

// ── JPEG ────────────────────────────────────────────────

/// One marker segment, or a stretch of compressed picture data.
struct Segment {
    marker: u8,
    range: std::ops::Range<usize>,
}

/// Splits a JPEG into its segments. The flag says whether its end was found;
/// anything after that end is not part of the picture.
fn segments(data: &[u8]) -> Option<(Vec<Segment>, bool)> {
    if !data.starts_with(&[0xff, 0xd8]) {
        return None;
    }
    let mut found = Vec::new();
    let mut i = 2;
    while i + 1 < data.len() {
        if data[i] != 0xff {
            return None;
        }
        let marker = data[i + 1];
        match marker {
            0xff => i += 1,
            0xd9 => return Some((found, true)),
            0x01 | 0xd0..=0xd7 => i += 2,
            _ => {
                let len = u16::from_be_bytes([*data.get(i + 2)?, *data.get(i + 3)?]) as usize;
                let mut end = i + 2 + len;
                if end > data.len() {
                    return Some((found, false));
                }
                if marker == 0xda {
                    while end < data.len()
                        && !(data[end] == 0xff
                            && data
                                .get(end + 1)
                                .is_some_and(|m| !matches!(m, 0 | 0xff | 0xd0..=0xd7)))
                    {
                        end += 1;
                    }
                }
                found.push(Segment {
                    marker,
                    range: i..end,
                });
                i = end;
            }
        }
    }
    Some((found, false))
}

/// The same picture data without comments and application data: photo
/// details, thumbnails, edit history and anything stored after the picture.
/// The JFIF and Adobe markers stay, because they say how the colours are stored.
pub fn bare_jpeg(data: &[u8]) -> Option<Vec<u8>> {
    let (segments, _) = segments(data)?;
    let mut out = vec![0xff, 0xd8];
    for s in segments {
        let body = &data[s.range];
        match s.marker {
            0xe0 if body.get(4..9) == Some(b"JFIF\0") => {
                out.extend(b"\xff\xe0\0\x10JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
            }
            0xee if body.len() == 16 && body[4..9] == *b"Adobe" => out.extend(body),
            0xe0..=0xef | 0xfe => {}
            _ => out.extend(body),
        }
    }
    out.extend([0xff, 0xd9]);
    Some(out)
}

pub struct JpegShape {
    pub components: u8,
    /// The file ends without the marker that closes a JPEG.
    pub open_ended: bool,
    /// An Adobe marker is there, so four-colour data is stored inverted.
    pub adobe: bool,
}

pub fn jpeg_shape(data: &[u8]) -> Option<JpegShape> {
    let (segments, closed) = segments(data)?;
    let frame = segments
        .iter()
        .find(|s| matches!(s.marker, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf))?;
    Some(JpegShape {
        components: *data.get(frame.range.start + 9)?,
        open_ended: !closed,
        adobe: segments
            .iter()
            .any(|s| s.marker == 0xee && data[s.range.clone()].get(4..9) == Some(b"Adobe")),
    })
}

// ── TIFF pages ──────────────────────────────────────────

/// Where each full-size page of a TIFF is described; small previews of a page
/// are not pages. Empty when the file isn't a classic TIFF.
pub fn tiff_pages(data: &[u8]) -> Vec<u32> {
    let Some(b) = tiff_header(data) else {
        return Vec::new();
    };
    let mut pages = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut next = b.u32(4);
    while let Some(at) = next.filter(|at| *at != 0) {
        if !seen.insert(at) || seen.len() > 10_000 {
            break;
        }
        let at_byte = at as usize;
        let Some(count) = b.u16(at_byte) else { break };
        let preview = (0..count as usize).any(|i| {
            let e = at_byte + 2 + i * 12;
            b.u16(e) == Some(0x00fe) && b.u32(e + 8).is_some_and(|kind| kind & 1 == 1)
        });
        if !preview || pages.is_empty() {
            pages.push(at);
        }
        next = b.u32(at_byte + 2 + count as usize * 12);
    }
    pages
}

/// The colour profile of a TIFF's current page. The `tiff` crate only returns
/// it when it is typed as bytes, and most programs type it as "undefined".
pub fn tiff_profile(data: &[u8]) -> Option<Vec<u8>> {
    let b = tiff_header(data)?;
    let at = b.u32(4)? as usize;
    (0..b.u16(at)? as usize)
        .map(|i| at + 2 + i * 12)
        .find(|e| b.u16(*e) == Some(0x8773))
        .and_then(|e| {
            let (count, from) = (b.u32(e + 4)? as usize, b.u32(e + 8)? as usize);
            data.get(from..from.checked_add(count)?).map(<[u8]>::to_vec)
        })
}

/// Makes readers that only open the first page open another one.
pub fn turn_to_page(tiff: &mut [u8], page: u32) {
    let bytes = if tiff.starts_with(b"MM") {
        page.to_be_bytes()
    } else {
        page.to_le_bytes()
    };
    tiff[4..8].copy_from_slice(&bytes);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn details_hidden_in_a_kept_field_are_dropped() {
        let mut exif = b"II*\0\x08\0\0\0\x01\0".to_vec();
        exif.extend(0x0110u16.to_le_bytes());
        exif.extend(2u16.to_le_bytes());
        exif.extend(16u32.to_le_bytes());
        exif.extend(26u32.to_le_bytes());
        exif.extend([0; 4]);
        exif.extend(b"Acme\0owner:Jo\0\0\0");
        let kept = kept_details(&exif).unwrap();
        assert!(kept.ends_with(b"Acme\0\0"), "{kept:?}");
    }

    #[test]
    fn damaged_details_are_ignored() {
        assert!(kept_details(b"").is_none());
        assert!(kept_details(b"II*\0\xff\xff\xff\xff").is_none());
        let looping = b"II*\0\x08\0\0\0\x01\0\x69\x87\x04\0\x01\0\0\0\x08\0\0\0\0\0\0\0";
        assert!(kept_details(looping).is_none());
        assert_eq!(tiff_pages(b"II*\0\x08\0\0\0\0\0\x08\0\0\0").len(), 1);
    }
}

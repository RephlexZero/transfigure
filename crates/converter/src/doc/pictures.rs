//! Pictures inside documents: which format they are, how large they are and
//! how they travel as `data:` addresses.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

/// What a document can carry between formats.
pub const KINDS: [&str; 6] = ["png", "jpg", "gif", "webp", "svg", "bmp"];

/// The format of a picture's bytes, whatever its file was called.
pub fn kind(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("jpg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("gif")
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("webp")
    } else if is_bmp(bytes) {
        Some("bmp")
    } else if is_svg(bytes) {
        Some("svg")
    } else {
        None
    }
}

fn is_bmp(bytes: &[u8]) -> bool {
    bytes.len() > 26
        && bytes.starts_with(b"BM")
        && matches!(
            u32::from_le_bytes([bytes[14], bytes[15], bytes[16], bytes[17]]),
            12 | 40 | 52 | 56 | 64 | 108 | 124
        )
}

fn is_svg(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(4096)];
    let text = String::from_utf8_lossy(head);
    let text = text.trim_start_matches('\u{feff}').trim_start();
    (text.starts_with("<svg") || text.starts_with("<?xml") || text.starts_with("<!"))
        && text.contains("<svg")
}

pub fn mime(kind: &str) -> &'static str {
    match kind {
        "png" => "image/png",
        "jpg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        _ => "application/octet-stream",
    }
}

pub fn extension(kind: &str) -> &'static str {
    match kind {
        "jpg" => "jpeg",
        "png" => "png",
        "gif" => "gif",
        "webp" => "webp",
        "svg" => "svg",
        "bmp" => "bmp",
        _ => "bin",
    }
}

pub fn data_url(kind: &str, bytes: &[u8]) -> String {
    format!("data:{};base64,{}", mime(kind), STANDARD.encode(bytes))
}

/// The bytes inside a `data:` address, however they are escaped.
pub fn from_data_url(url: &str) -> Option<Vec<u8>> {
    let url = url.trim();
    let rest = url
        .get(..5)
        .filter(|head| head.eq_ignore_ascii_case("data:"))
        .map(|_| &url[5..])?;
    let (head, payload) = rest.split_once(',')?;
    if head.to_ascii_lowercase().ends_with(";base64") {
        let clean: String = payload
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect::<String>()
            .replace("%3D", "=")
            .replace("%2B", "+")
            .replace("%2F", "/");
        let clean = clean.trim_end_matches('=');
        base64::engine::general_purpose::STANDARD_NO_PAD
            .decode(clean)
            .ok()
    } else {
        Some(percent_decode(payload))
    }
}

pub fn percent_decode(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |at: usize| {
            bytes
                .get(at)
                .and_then(|b| char::from(*b).to_digit(16))
                .map(|d| d as u8)
        };
        match (bytes[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(high), Some(low)) => {
                out.push(high * 16 + low);
                i += 3;
            }
            (byte, ..) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    out
}

/// Width and height in pixels, where the file says.
pub fn pixels(bytes: &[u8], kind: &str) -> Option<[u32; 2]> {
    let be32 = |at: usize| -> Option<u32> {
        Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
    };
    let le16 = |at: usize| -> Option<u32> {
        Some(u32::from(u16::from_le_bytes(
            bytes.get(at..at + 2)?.try_into().ok()?,
        )))
    };
    let size = match kind {
        "png" => [be32(16)?, be32(20)?],
        "gif" => [le16(6)?, le16(8)?],
        "bmp" => {
            let width = i32::from_le_bytes(bytes.get(18..22)?.try_into().ok()?);
            let height = i32::from_le_bytes(bytes.get(22..26)?.try_into().ok()?);
            [width.unsigned_abs(), height.unsigned_abs()]
        }
        "jpg" => jpeg_pixels(bytes)?,
        "webp" => webp_pixels(bytes)?,
        "svg" => return svg_pixels(bytes),
        _ => return None,
    };
    (size[0] > 0 && size[1] > 0 && size[0] < 1 << 20 && size[1] < 1 << 20).then_some(size)
}

fn jpeg_pixels(bytes: &[u8]) -> Option<[u32; 2]> {
    let mut at = 2;
    while at + 9 < bytes.len() {
        if bytes[at] != 0xff {
            at += 1;
            continue;
        }
        let marker = bytes[at + 1];
        if marker == 0xff || marker == 0 || (0xd0..=0xd8).contains(&marker) || marker == 0x01 {
            at += if marker == 0xff { 1 } else { 2 };
            continue;
        }
        let length = usize::from(u16::from_be_bytes([bytes[at + 2], bytes[at + 3]]));
        if (0xc0..=0xcf).contains(&marker) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
            let height = u32::from(u16::from_be_bytes([bytes[at + 5], bytes[at + 6]]));
            let width = u32::from(u16::from_be_bytes([bytes[at + 7], bytes[at + 8]]));
            return Some([width, height]);
        }
        at += 2 + length.max(2);
    }
    None
}

fn webp_pixels(bytes: &[u8]) -> Option<[u32; 2]> {
    let chunk = bytes.get(12..16)?;
    let body = bytes.get(20..)?;
    match chunk {
        b"VP8X" if body.len() >= 10 => {
            let at = |i: usize| u32::from_le_bytes([body[i], body[i + 1], body[i + 2], 0]);
            Some([at(4) + 1, at(7) + 1])
        }
        b"VP8L" if body.len() >= 5 && body[0] == 0x2f => {
            let bits = u32::from_le_bytes([body[1], body[2], body[3], body[4]]);
            Some([(bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1])
        }
        b"VP8 " if body.len() >= 10 && body[3..6] == [0x9d, 0x01, 0x2a] => {
            let width = u32::from(u16::from_le_bytes([body[6], body[7]]) & 0x3fff);
            let height = u32::from(u16::from_le_bytes([body[8], body[9]]) & 0x3fff);
            Some([width, height])
        }
        _ => None,
    }
}

fn svg_pixels(bytes: &[u8]) -> Option<[u32; 2]> {
    let text = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]).to_string();
    let start = text.find("<svg")?;
    let tag = &text[start..text[start..].find('>').map_or(text.len(), |i| start + i)];
    let number = |name: &str| -> Option<f32> {
        let at = tag.find(&format!("{name}=\""))? + name.len() + 2;
        let value: String = tag[at..]
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        value.parse().ok()
    };
    if let (Some(w), Some(h)) = (number("width"), number("height")) {
        return Some([w.round().max(1.0) as u32, h.round().max(1.0) as u32]);
    }
    let at = tag.find("viewBox=\"")? + 9;
    let nums: Vec<f32> = tag[at..]
        .split('"')
        .next()?
        .split([' ', ','])
        .filter_map(|n| n.parse().ok())
        .collect();
    (nums.len() == 4).then(|| {
        [
            nums[2].round().max(1.0) as u32,
            nums[3].round().max(1.0) as u32,
        ]
    })
}

/// Points, at 96 pixels to the inch.
pub fn points(pixels: [u32; 2]) -> [f32; 2] {
    [pixels[0] as f32 * 0.75, pixels[1] as f32 * 0.75]
}

/// Whether an SVG has anything in it that runs or reaches out.
pub fn svg_runs_something(bytes: &[u8]) -> bool {
    let lower = String::from_utf8_lossy(bytes).to_ascii_lowercase();
    [
        "<script",
        "<foreignobject",
        "<iframe",
        "<embed",
        "<object",
        "script:",
        "<set ",
        "<animate",
    ]
    .iter()
    .any(|bad| lower.contains(bad))
        || lower.match_indices(" on").any(|(at, _)| {
            let name = &lower[at + 1..];
            let end = name.find(|c: char| !c.is_ascii_alphabetic());
            end.is_some_and(|end| name[end..].trim_start().starts_with('='))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_are_told_by_their_bytes() {
        assert_eq!(kind(b"\x89PNG\r\n\x1a\n"), Some("png"));
        assert_eq!(kind(b"\xff\xd8\xff\xe0"), Some("jpg"));
        assert_eq!(kind(b"GIF89a"), Some("gif"));
        assert_eq!(kind(b"  <svg xmlns=\"x\"/>"), Some("svg"));
        assert_eq!(kind(b"\x01\0\0\0 EMF"), None);
    }

    #[test]
    fn data_addresses_decode() {
        assert_eq!(
            from_data_url("data:text/plain;base64,aGk=").unwrap(),
            b"hi".to_vec()
        );
        assert_eq!(from_data_url("data:,a%20b").unwrap(), b"a b".to_vec());
        assert_eq!(from_data_url("https://x"), None);
    }

    #[test]
    fn svg_that_runs_is_told_from_svg_that_draws() {
        assert!(svg_runs_something(b"<svg><script>x()</script></svg>"));
        assert!(svg_runs_something(b"<svg onload=\"x()\"/>"));
        assert!(!svg_runs_something(b"<svg><rect width=\"1\"/></svg>"));
    }
}

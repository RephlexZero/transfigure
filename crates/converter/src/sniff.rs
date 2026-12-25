//! What a file really is, from its first bytes. Names are often wrong: phones
//! and chat apps hand out HEIC photos called `.jpg`, and downloads lose their
//! ending altogether.

use crate::{Kind, canonical, kind};

/// The format to read `bytes` as. A signature beats the name; the name
/// decides between formats that have none, such as CSV and Markdown.
pub fn detect(filename: &str, bytes: &[u8]) -> Option<String> {
    let named = crate::detect_format(filename);
    let Some(real) = signature(bytes, named.as_deref()) else {
        return named;
    };
    match named {
        // Keep the spelling the person used when it means the same thing.
        Some(n) if canonical(&n) == real => Some(n),
        _ => Some(real.to_string()),
    }
}

fn signature(b: &[u8], named: Option<&str>) -> Option<&'static str> {
    let named = named.map(canonical);
    let raw_photo = named.is_none() && is_tiff(b);
    let found = match b {
        [0xff, 0xd8, 0xff, ..] => "jpg",
        [0x89, b'P', b'N', b'G', ..] => "png",
        [b'G', b'I', b'F', b'8', ..] => "gif",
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
        ] => "webp",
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
            b'A',
            b'V',
            b'E',
            ..,
        ] => "wav",
        [b'q', b'o', b'i', b'f', ..] => "qoi",
        [b'D', b'D', b'S', b' ', ..] => "dds",
        [0x76, 0x2f, 0x31, 0x01, ..] => "exr",
        [b'#', b'?', b'R', ..] => "hdr",
        [0, 0, 1, 0, n, 0, ..] if *n > 0 => "ico",
        // Camera raw files are TIFFs inside; without a .tif name, leave them.
        _ if is_tiff(b) && !raw_photo => "tiff",
        [b'B', b'M', ..] if b.len() > 30 && b[6..10] == [0; 4] => "bmp",
        [_, _, _, _, b'f', b't', b'y', b'p', brand @ ..] => return iso_brand(brand),
        [b'f', b'L', b'a', b'C', ..] => "flac",
        [b'O', b'g', b'g', b'S', ..] => "ogg",
        [b'c', b'a', b'f', b'f', ..] => "caf",
        [b'F', b'O', b'R', b'M', _, _, _, _, b'A', b'I', b'F', ..] => "aiff",
        [b'{', b'\\', b'r', b't', b'f', ..] => "rtf",
        [b'P', b'K', 3, 4, ..] => return zipped(b),
        [0xd0, 0xcf, 0x11, 0xe0, ..] if holds_utf16(b, "Workbook") => "xls",
        _ if b[..b.len().min(1024)].windows(5).any(|w| w == b"%PDF-") => "pdf",
        // Too weak to overrule a name that says anything but sound.
        [0xff, second, ..] if named.is_none_or(|n| kind(n) == Some(Kind::Audio)) => {
            match second & 0xf6 {
                0xf0 => "aac",
                _ if second & 0xe6 == 0xe2 => "mp3",
                _ => return None,
            }
        }
        [b'I', b'D', b'3', ..] if named.is_none_or(|n| kind(n) != Some(Kind::Audio)) => "mp3",
        _ => return None,
    };
    Some(found)
}

fn is_tiff(b: &[u8]) -> bool {
    matches!(b, [b'I', b'I', 42, 0, ..] | [b'M', b'M', 0, 42, ..])
}

fn iso_brand(brand: &[u8]) -> Option<&'static str> {
    match brand.get(..4)? {
        b"heic" | b"heix" | b"hevc" | b"hevx" | b"heim" | b"heis" | b"mif1" | b"msf1" => {
            let compatible = &brand[..brand.len().min(64)];
            let avif = compatible.windows(4).any(|w| w == b"avif");
            (!avif).then_some("heic")
        }
        b"M4A " | b"M4B " => Some("m4a"),
        _ => None,
    }
}

fn zipped(b: &[u8]) -> Option<&'static str> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(b)).ok()?;
    if let Ok(mut kind) = zip.by_name("mimetype") {
        let mut text = String::new();
        std::io::Read::read_to_string(&mut kind, &mut text).ok()?;
        return match text.trim() {
            "application/vnd.oasis.opendocument.text" => Some("odt"),
            "application/vnd.oasis.opendocument.spreadsheet" => Some("ods"),
            _ => None,
        };
    }
    [("word/document.xml", "docx"), ("xl/workbook.xml", "xlsx")]
        .into_iter()
        .find(|(part, _)| zip.index_for_name(part).is_some())
        .map(|(_, format)| format)
}

fn holds_utf16(b: &[u8], word: &str) -> bool {
    let wide: Vec<u8> = word.encode_utf16().flat_map(u16::to_le_bytes).collect();
    b.windows(wide.len()).any(|w| w == wide)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contents_beat_a_wrong_or_missing_name() {
        let heic = b"\0\0\0\x18ftypheic\0\0\0\0mif1heic";
        assert_eq!(detect("IMG_1.jpg", heic).as_deref(), Some("heic"));
        assert_eq!(detect("IMG_1", heic).as_deref(), Some("heic"));
        assert_eq!(detect("a.png", b"\xff\xd8\xff\xe0").as_deref(), Some("jpg"));
        assert_eq!(detect("a.csv", b"%PDF-1.7\n").as_deref(), Some("pdf"));
    }

    #[test]
    fn a_right_name_keeps_its_spelling() {
        assert_eq!(
            detect("a.JPEG", b"\xff\xd8\xff\xe0").as_deref(),
            Some("jpeg")
        );
        assert_eq!(detect("a.tif", b"II*\0").as_deref(), Some("tif"));
    }

    #[test]
    fn text_goes_by_its_name() {
        assert_eq!(detect("a.csv", b"a,b\n1,2\n").as_deref(), Some("csv"));
        assert_eq!(detect("a.md", b"# Title").as_deref(), Some("md"));
        assert_eq!(
            detect("a.csv", b"\xff\xfea\0,\0b\0").as_deref(),
            Some("csv")
        );
        assert_eq!(detect("notes", b"hello"), None);
    }

    #[test]
    fn formats_we_cannot_read_are_not_mistaken_for_ones_we_can() {
        assert_eq!(detect("a", b"\0\0\0\x1cftypavif\0\0\0\0avifmif1"), None);
        assert_eq!(detect("photo.nef", b"MM\0*\0\0\0\x08"), None);
        assert_eq!(detect("a.zip", b"PK\x03\x04"), None);
    }

    #[test]
    fn sound_with_a_tag_keeps_its_name() {
        assert_eq!(detect("a.aac", b"ID3\x04\0\0").as_deref(), Some("aac"));
        assert_eq!(detect("song", b"ID3\x04\0\0").as_deref(), Some("mp3"));
        assert_eq!(detect("song", b"\xff\xfb\x90\x64").as_deref(), Some("mp3"));
    }
}

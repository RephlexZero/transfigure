//! What a file really is, from its first and last bytes. Names are often
//! wrong: phones and chat apps hand out HEIC photos called `.jpg`, and
//! downloads lose their ending altogether.

use crate::{Id, Kind, find, format};

/// How much of the start `sniff` wants to see.
pub const HEAD: usize = 4096;
/// And of the end, where a zip keeps its list of files.
pub const TAIL: usize = 65_536;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sniffed {
    /// What to read it as.
    pub id: Option<Id>,
    /// What its name says.
    pub named: Option<Id>,
    /// Recognised, and known not to be something we read.
    pub refuse: Option<&'static str>,
}

enum Seen {
    Is(Id),
    Refuse(&'static str),
    /// Nothing certain; the name decides.
    Unsure,
    /// Not text, so the name can't be right if it says text.
    NotText,
}

/// A signature beats the name. The name decides between formats that have
/// none, such as CSV and Markdown.
pub fn sniff(head: &[u8], tail: &[u8], name: &str) -> Sniffed {
    let named = name
        .rsplit_once('.')
        .and_then(|(_, ext)| find(ext))
        .map(|f| f.id);
    let (id, refuse) = match look(head, tail, named) {
        Seen::Is(id) => (Some(id), None),
        Seen::Refuse(what) => (None, Some(what)),
        Seen::Unsure => (named, None),
        Seen::NotText => match named {
            Some(id) if is_text(id) => (None, Some("not a text file")),
            _ => (named, None),
        },
    };
    // Most files with this ending are programs in TypeScript.
    #[cfg(feature = "video")]
    let (id, named, refuse) = match named {
        Some("ts") if id != named || !stream(head) => (
            id.filter(|id| *id != "ts"),
            None,
            refuse.filter(|what| *what != "a text file"),
        ),
        _ => (id, named, refuse),
    };
    Sniffed { id, named, refuse }
}

/// Whether it comes in the packets of a television broadcast. Those of a
/// camcorder have four more bytes in front.
#[cfg(feature = "video")]
fn stream(b: &[u8]) -> bool {
    let every = |from: usize, size: usize| {
        let mut starts = b.iter().skip(from).step_by(size).take(4);
        b.len() > 3 * size + from && starts.all(|c| *c == 0x47)
    };
    every(0, 188) || every(4, 192)
}

fn is_text(id: &str) -> bool {
    matches!(
        id,
        "txt" | "md" | "html" | "csv" | "tsv" | "json" | "yaml" | "toml" | "xml" | "base64" | "svg"
    )
}

fn look(b: &[u8], tail: &[u8], named: Option<Id>) -> Seen {
    use Seen::{Is, NotText, Refuse, Unsure};
    let sound = named
        .is_none_or(|n| format(n).is_some_and(|f| matches!(f.kind, Kind::Audio | Kind::Video)));
    match b {
        [0xff, 0xd8, 0xff, ..] => Is("jpg"),
        [0x89, b'P', b'N', b'G', ..] => Is("png"),
        [b'G', b'I', b'F', b'8', ..] => Is("gif"),
        [b'R', b'I', b'F' | b'X', b'F' | b'X', _, _, _, _, form @ ..] => riff(form),
        [b'R', b'F', b'6', b'4', ..] => Is("wav"),
        [b'q', b'o', b'i', b'f', ..] => Is("qoi"),
        [b'D', b'D', b'S', b' ', ..] => Is("dds"),
        [0x76, 0x2f, 0x31, 0x01, ..] => Is("exr"),
        [b'#', b'?', b'R', ..] => Is("hdr"),
        [0, 0, 1, 0, n, 0, ..] if *n > 0 => Is("ico"),
        [b'I', b'I', 42, 0, ..] | [b'M', b'M', 0, 42, ..] => tiff(b, named),
        [b'B', b'M', ..] if b.len() > 30 && b[6..10] == [0; 4] => Is("bmp"),
        [_, _, _, _, b'f', b't', b'y', b'p', brand @ ..] => movie(brand),
        [
            _,
            _,
            _,
            _,
            b'm' | b'w',
            b'o' | b'i',
            b'o' | b'd',
            b'v' | b'e',
            ..,
        ]
        | [_, _, _, _, b'm', b'd', b'a', b't', ..] => Is("mov"),
        [0, 0, 0, 12, b'J', b'X', b'L', b' ', ..] | [0xff, 0x0a, ..] => Refuse("a JPEG XL picture"),
        [0, 0, 0, 12, b'j', b'P', ..] | [0xff, 0x4f, 0xff, 0x51, ..] => {
            Refuse("a JPEG 2000 picture")
        }
        [b'8', b'B', b'P', b'S', ..] => Refuse("a Photoshop file"),
        [b'f', b'L', b'a', b'C', ..] => Is("flac"),
        [b'O', b'g', b'g', b'S', ..] => ogg(b),
        [b'c', b'a', b'f', b'f', ..] => Is("caf"),
        [b'F', b'O', b'R', b'M', _, _, _, _, b'A', b'I', b'F', ..] => Is("aiff"),
        #[cfg(feature = "video")]
        [0x1a, 0x45, 0xdf, 0xa3, ..] => Is(if holds(b, b"webm") { "webm" } else { "mkv" }),
        #[cfg(feature = "video")]
        _ if stream(b) => Is("ts"),
        #[cfg(not(feature = "video"))]
        [0x1a, 0x45, 0xdf, 0xa3, ..] => Refuse(if holds(b, b"webm") {
            "a WebM video"
        } else {
            "an MKV video"
        }),
        [0x30, 0x26, 0xb2, 0x75, ..] => Refuse("a Windows Media file"),
        [b'F', b'L', b'V', 1, ..] => Refuse("a Flash video"),
        [0, 0, 1, 0xba | 0xb3, ..] => Refuse("an MPEG video"),
        [b'{', b'\\', b'r', b't', b'f', ..] => Is("rtf"),
        [b'P', b'K', 3 | 5, 4 | 6, ..] => zipped(b, tail, named),
        [0xd0, 0xcf, 0x11, 0xe0, ..] => office(b, tail, named),
        [b'7', b'z', 0xbc, 0xaf, ..] => Refuse("a 7z archive"),
        [b'R', b'a', b'r', b'!', ..] => Refuse("a RAR archive"),
        [0x1f, 0x8b, ..] if named == Some("svg") => Is("svg"),
        [0x1f, 0x8b, ..] => Refuse("a gzip archive"),
        [0xfd, b'7', b'z', b'X', b'Z', ..] => Refuse("an xz archive"),
        [b'M', b'Z', ..] if holds(b, b"DOS mode") => Refuse("a Windows program"),
        [0x7f, b'E', b'L', b'F', ..] => Refuse("a program"),
        [b'I', b'D', b'3', ..] => match named {
            Some("aac" | "flac" | "aiff" | "wav") => Unsure,
            _ => Is("mp3"),
        },
        // Too weak to overrule a name that says anything but sound.
        [0xff, second, ..] if sound && *second != 0xfe => match second & 0xf6 {
            0xf0 => Is("aac"),
            _ if second & 0xe6 == 0xe2 => Is("mp3"),
            _ if second & 0xe0 == 0xe0 => Unsure,
            _ => NotText,
        },
        _ if holds(&b[..b.len().min(1024)], b"%PDF-") => Is("pdf"),
        _ if !reads_as_text(b) => NotText,
        _ => text(b, named),
    }
}

fn holds(b: &[u8], word: &[u8]) -> bool {
    b.windows(word.len()).any(|w| w == word)
}

fn holds_utf16(b: &[u8], word: &str) -> bool {
    let wide: Vec<u8> = word.encode_utf16().flat_map(u16::to_le_bytes).collect();
    holds(b, &wide)
}

fn riff(form: &[u8]) -> Seen {
    match form {
        [b'W', b'E', b'B', b'P', ..] => Seen::Is("webp"),
        [b'W', b'A', b'V', b'E', ..] => Seen::Is("wav"),
        [b'A', b'V', b'I', b' ', ..] => Seen::Refuse("an AVI video"),
        _ => Seen::NotText,
    }
}

/// Cameras keep their raw photos in TIFFs of their own kind.
fn tiff(b: &[u8], named: Option<Id>) -> Seen {
    if named == Some("tiff") {
        return Seen::Is("tiff");
    }
    let camera = [&b"NIKON"[..], b"Canon", b"SONY", b"FUJI", b"PENTAX", b"DNG"];
    if holds(&b[..b.len().min(16)], b"CR\x02") || camera.iter().any(|c| holds(b, c)) {
        return Seen::Refuse("a camera’s raw photo");
    }
    Seen::Is("tiff")
}

fn movie(brand: &[u8]) -> Seen {
    let Some(main) = brand.first_chunk::<4>() else {
        return Seen::NotText;
    };
    let brands = &brand[..brand.len().min(64)];
    match main {
        b"avif" | b"avis" => Seen::Is("avif"),
        b"heic" | b"heix" | b"hevc" | b"hevx" | b"heim" | b"heis" | b"mif1" | b"msf1" => {
            Seen::Is(if holds(brands, b"avif") {
                "avif"
            } else {
                "heic"
            })
        }
        b"M4A " | b"M4B " | b"M4P " => Seen::Is("m4a"),
        b"qt  " => Seen::Is("mov"),
        b"crx " => Seen::Refuse("a camera’s raw photo"),
        _ => Seen::Is("mp4"),
    }
}

fn ogg(b: &[u8]) -> Seen {
    if holds(b, b"OpusHead") {
        Seen::Is("opus")
    } else if holds(b, b"\x80theora") {
        Seen::Refuse("an Ogg video")
    } else {
        Seen::Is("ogg")
    }
}

/// Office files are zips. The first entry often says which kind, and the list
/// of names at the end always does.
fn zipped(b: &[u8], tail: &[u8], named: Option<Id>) -> Seen {
    let any = |word: &[u8]| holds(b, word) || holds(tail, word);
    let kinds: [(&[u8], Seen); 9] = [
        (b"opendocument.text", Seen::Is("odt")),
        (b"opendocument.spreadsheet", Seen::Is("ods")),
        (b"opendocument.presentation", Seen::Refuse("a presentation")),
        (b"application/epub+zip", Seen::Is("epub")),
        (b"word/document.xml", Seen::Is("docx")),
        (b"xl/workbook.bin", Seen::Refuse("a binary Excel workbook")),
        (b"xl/workbook.xml", Seen::Is("xlsx")),
        (b"ppt/presentation.xml", Seen::Refuse("a presentation")),
        (
            b"Index/Document.iwa",
            Seen::Refuse("a Pages, Numbers or Keynote file"),
        ),
    ];
    if let Some((_, seen)) = kinds.into_iter().find(|(word, _)| any(word)) {
        return seen;
    }
    match named {
        // Its list can be longer than the part we were shown.
        Some("docx" | "xlsx" | "odt" | "ods" | "epub") => Seen::Unsure,
        _ => Seen::Refuse("a zip archive"),
    }
}

/// The old Office container, whose list of streams can sit anywhere.
fn office(b: &[u8], tail: &[u8], named: Option<Id>) -> Seen {
    let any = |word: &str| holds_utf16(b, word) || holds_utf16(tail, word);
    if any("EncryptedPackage") {
        Seen::Refuse("an Office file locked with a password")
    } else if named == Some("xls") || any("Workbook") || any("Book") {
        Seen::Is("xls")
    } else if any("WordDocument") {
        Seen::Refuse("an old Word document (.doc)")
    } else if any("PowerPoint Document") {
        Seen::Refuse("a presentation")
    } else {
        Seen::Refuse("an old Office file")
    }
}

/// Text in UTF-16 has zeros, but in every other place.
fn reads_as_text(b: &[u8]) -> bool {
    if b.starts_with(&[0xff, 0xfe]) || b.starts_with(&[0xfe, 0xff]) || !b.contains(&0) {
        return !b
            .iter()
            .take(512)
            .any(|c| matches!(c, 1..=8 | 14..=26) && !b.starts_with(&[0xff, 0xfe]));
    }
    let zeros = |odd: usize| b.iter().skip(odd).step_by(2).filter(|c| **c == 0).count();
    let (even, odd, pairs) = (zeros(0), zeros(1), b.len() / 2);
    (odd * 10 >= pairs * 7 && even * 20 < pairs) || (even * 10 >= pairs * 7 && odd * 20 < pairs)
}

/// Text formats that announce themselves, for a file without a name or with
/// one that can't be right.
fn text(b: &[u8], named: Option<Id>) -> Seen {
    if named.is_some_and(is_text) {
        return Seen::Unsure;
    }
    let head = String::from_utf8_lossy(&b[..b.len().min(1024)]).to_lowercase();
    let head = head.trim_start_matches('\u{feff}').trim_start();
    if head.starts_with("<svg") || (head.starts_with("<?xml") && head.contains("<svg")) {
        Seen::Is("svg")
    } else if head.starts_with("<!doctype html") || head.starts_with("<html") {
        Seen::Is("html")
    } else if head.starts_with("<?xml") {
        Seen::Is("xml")
    } else if named.is_some_and(|n| n != "tga") && !b.is_empty() {
        // "photo.jpg" that is really a web page or an error message.
        Seen::Refuse("a text file")
    } else {
        Seen::Unsure
    }
}

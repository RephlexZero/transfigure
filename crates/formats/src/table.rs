//! The format table: the one list of what can be opened and written.

use crate::{Engines, Job, job::route};

/// The one name of a format, such as `jpg`.
pub type Id = &'static str;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Image,
    Audio,
    Video,
    Document,
    Table,
    Data,
    /// Other files packed together, or written as text.
    Wrapped,
}

#[derive(Debug)]
pub struct Format {
    pub id: Id,
    /// Every ending it goes by, the usual one first.
    pub exts: &'static [&'static str],
    pub mime: &'static str,
    pub kind: Kind,
    /// Saving it again loses a little each time.
    pub lossy: bool,
}

const fn f(
    id: Id,
    exts: &'static [&'static str],
    mime: &'static str,
    kind: Kind,
    lossy: bool,
) -> Format {
    Format {
        id,
        exts,
        mime,
        kind,
        lossy,
    }
}

use Kind::*;

#[rustfmt::skip]
pub static FORMATS: &[Format] = &[
    f("png", &["png", "apng"], "image/png", Image, false),
    f("jpg", &["jpg", "jpeg", "jfif", "jpe"], "image/jpeg", Image, true),
    f("webp", &["webp"], "image/webp", Image, true),
    f("avif", &["avif"], "image/avif", Image, true),
    f("gif", &["gif"], "image/gif", Image, false),
    f("bmp", &["bmp"], "image/bmp", Image, false),
    f("tiff", &["tiff", "tif"], "image/tiff", Image, false),
    f("ico", &["ico"], "image/x-icon", Image, false),
    f("qoi", &["qoi"], "image/qoi", Image, false),
    f("tga", &["tga"], "image/x-tga", Image, false),
    f("hdr", &["hdr"], "image/vnd.radiance", Image, false),
    f("dds", &["dds"], "image/vnd-ms.dds", Image, false),
    f("exr", &["exr"], "image/x-exr", Image, false),
    f("svg", &["svg", "svgz"], "image/svg+xml", Image, false),
    f("heic", &["heic", "heif"], "image/heic", Image, true),
    f("mp3", &["mp3"], "audio/mpeg", Audio, true),
    f("wav", &["wav"], "audio/wav", Audio, false),
    f("flac", &["flac"], "audio/flac", Audio, false),
    f("m4a", &["m4a", "m4b", "m4r"], "audio/mp4", Audio, true),
    f("ogg", &["ogg", "oga"], "audio/ogg", Audio, true),
    f("opus", &["opus"], "audio/ogg", Audio, true),
    f("aac", &["aac"], "audio/aac", Audio, true),
    f("aiff", &["aiff", "aif", "aifc"], "audio/aiff", Audio, false),
    f("caf", &["caf"], "audio/x-caf", Audio, false),
    f("mp4", &["mp4", "m4v"], "video/mp4", Video, true),
    f("mov", &["mov", "qt"], "video/quicktime", Video, true),
    #[cfg(feature = "video")]
    f("webm", &["webm"], "video/webm", Video, true),
    #[cfg(feature = "video")]
    f("mkv", &["mkv"], "video/x-matroska", Video, true),
    #[cfg(feature = "video")]
    f("ts", &["ts", "mts", "m2ts"], "video/mp2t", Video, true),
    f("pdf", &["pdf"], "application/pdf", Document, false),
    f("docx", &["docx"], "application/vnd.openxmlformats-officedocument.wordprocessingml.document", Document, false),
    f("html", &["html", "htm", "xhtml"], "text/html", Document, false),
    f("md", &["md", "markdown"], "text/markdown", Document, false),
    f("txt", &["txt", "text"], "text/plain", Document, false),
    f("odt", &["odt"], "application/vnd.oasis.opendocument.text", Document, false),
    f("rtf", &["rtf"], "application/rtf", Document, false),
    f("epub", &["epub"], "application/epub+zip", Document, false),
    f("xlsx", &["xlsx", "xlsm"], "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", Table, false),
    f("csv", &["csv"], "text/csv", Table, false),
    f("tsv", &["tsv", "tab"], "text/tab-separated-values", Table, false),
    f("xls", &["xls"], "application/vnd.ms-excel", Table, false),
    f("ods", &["ods"], "application/vnd.oasis.opendocument.spreadsheet", Table, false),
    f("json", &["json", "jsonl", "ndjson", "geojson"], "application/json", Data, false),
    f("yaml", &["yaml", "yml"], "application/yaml", Data, false),
    f("toml", &["toml"], "application/toml", Data, false),
    f("xml", &["xml", "rss", "atom", "gpx", "kml"], "application/xml", Data, false),
    f("base64", &["base64", "b64"], "text/plain", Wrapped, false),
    f("bin", &["bin"], "application/octet-stream", Wrapped, false),
    f("zip", &["zip"], "application/zip", Wrapped, false),
    f("tar.gz", &["tar.gz", "tgz"], "application/gzip", Wrapped, false),
    f("tar.xz", &["tar.xz", "txz"], "application/x-xz", Wrapped, false),
    f("7z", &["7z"], "application/x-7z-compressed", Wrapped, false),
];

/// The format an ending stands for, whatever its case.
pub fn find(ext: &str) -> Option<&'static Format> {
    FORMATS
        .iter()
        .find(|f| f.exts.iter().any(|e| e.eq_ignore_ascii_case(ext)))
}

pub fn format(id: &str) -> Option<&'static Format> {
    FORMATS.iter().find(|f| f.id == id)
}

const PICTURES: &[Id] = &[
    "png", "jpg", "webp", "avif", "pdf", "gif", "tiff", "bmp", "ico", "qoi", "tga",
];
const SOUNDS: &[Id] = &["mp3", "wav", "flac", "m4a", "opus", "ogg"];
#[cfg(feature = "video")]
const VIDEOS: &[Id] = &[
    "mp4", "webm", "gif", "mov", "mkv", "mp3", "wav", "flac", "m4a", "opus", "ogg",
];
#[cfg(feature = "video")]
const MOVING: &[Id] = &[
    "png", "jpg", "webp", "avif", "mp4", "webm", "pdf", "tiff", "bmp", "ico", "qoi", "tga",
];
const DOCUMENTS: &[Id] = &["pdf", "docx", "html", "md", "txt"];
const TABLES: &[Id] = &["xlsx", "csv", "json", "tsv"];
const DATA: &[Id] = &["json", "yaml", "toml", "xml"];

/// What a file can become with the engines at hand, the likeliest first. Its
/// own format comes after the others, and writing it as text comes last.
pub fn outputs(from: Id, have: &Engines) -> Vec<Id> {
    let (lead, usual): (&[Id], &[Id]) = match (from, format(from).map(|f| f.kind)) {
        ("heic" | "avif", _) => (&["jpg"], PICTURES),
        ("jpg" | "png", _) => (&["webp"], PICTURES),
        ("md", _) => (&["html"], DOCUMENTS),
        ("pdf", _) => (&["docx", "jpg", "png", "txt", "md", "html", "webp"], &[]),
        ("json", _) => (&["yaml", "csv", "xlsx", "toml", "xml", "tsv"], &[]),
        ("base64", _) => return vec!["bin"],
        #[cfg(feature = "video")]
        ("gif", _) => (&[], MOVING),
        (_, Some(Image)) => (&[], PICTURES),
        #[cfg(feature = "video")]
        ("mp4", _) => (&["mp3"], VIDEOS),
        #[cfg(feature = "video")]
        (_, Some(Video)) => (&[], VIDEOS),
        #[cfg(not(feature = "video"))]
        (_, Some(Video)) => (&[], SOUNDS),
        (_, Some(Audio)) => (&[], SOUNDS),
        (_, Some(Document)) => (&[], DOCUMENTS),
        (_, Some(Table)) => (&[], TABLES),
        (_, Some(Data)) => (&[], DATA),
        (_, Some(Wrapped) | None) => return vec!["base64"],
    };
    let possible = |to: &Id| route(&[from], to, &Job::default(), have).is_some();
    let mut out: Vec<Id> = Vec::new();
    for to in lead.iter().chain(usual).copied() {
        if to != from && !out.contains(&to) && possible(&to) {
            out.push(to);
        }
    }
    if possible(&from) {
        out.push(from);
    }
    out.push("base64");
    out
}

/// The target to start with, or nothing for a file that can't be read: its
/// bytes as text are on offer, but never assumed to be wanted.
pub fn first(from: Id, have: &Engines) -> Option<Id> {
    outputs(from, have).into_iter().find(|to| *to != "base64")
}

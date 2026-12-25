use formats::Kind;
use wasm_bindgen::JsCast;

use crate::engine::Held;

pub fn format_size(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

/// Size change between input and output in words, e.g. "42% smaller" or
/// "3.5× the size" once percentages stop being readable. Returns None when the
/// change rounds to zero or the input is empty.
pub fn format_size_delta(input: usize, output: usize) -> Option<String> {
    if input == 0 {
        return None;
    }
    let ratio = output as f64 / input as f64;
    if ratio >= 10.0 {
        return Some(format!("{ratio:.0}× the size"));
    }
    if ratio >= 2.0 {
        return Some(format!("{ratio:.1}× the size"));
    }
    match ((ratio - 1.0) * 100.0).round() as i64 {
        0 => None,
        p if p > 0 => Some(format!("{p}% larger")),
        p => Some(format!("{}% smaller", -p)),
    }
}

/// Conversion duration for display, e.g. "12 ms" or "1.3 s".
pub fn format_elapsed(ms: u32) -> String {
    if ms < 1000 {
        format!("{ms} ms")
    } else {
        format!("{:.1} s", ms as f64 / 1000.0)
    }
}

/// Broad file family.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Category {
    Image,
    Audio,
    Document,
    Data,
    Config,
    Encoding,
    Other,
}

impl Category {
    pub fn name(self) -> &'static str {
        match self {
            Category::Image => "image",
            Category::Audio => "audio",
            Category::Document => "document",
            Category::Data => "spreadsheet",
            Category::Config => "data",
            Category::Encoding => "base64",
            Category::Other => "unknown type",
        }
    }
}

pub fn category_of(id: &str) -> Category {
    match formats::format(id).map(|f| f.kind) {
        Some(Kind::Image) => Category::Image,
        Some(Kind::Audio | Kind::Video) => Category::Audio,
        Some(Kind::Document) => Category::Document,
        Some(Kind::Table) => Category::Data,
        Some(Kind::Data) => Category::Config,
        Some(Kind::Wrapped) if matches!(id, "base64" | "bin") => Category::Encoding,
        _ => Category::Other,
    }
}

/// A format as the interface writes it: lowercase with its dot, `.jpg`.
pub fn ext_label(ext: &str) -> String {
    if ext.is_empty() {
        ".?".to_string()
    } else {
        format!(".{}", ext.to_lowercase())
    }
}

pub fn mime_type_for(id: &str) -> &'static str {
    formats::format(id).map_or("application/octet-stream", |f| f.mime)
}

pub fn download(file: &Held, name: &str, mime: &str) -> Option<()> {
    let url = file.url(mime)?;
    let document = web_sys::window()?.document()?;
    let link: web_sys::HtmlAnchorElement = document.create_element("a").ok()?.dyn_into().ok()?;
    link.set_href(&url);
    link.set_download(name);
    link.click();
    web_sys::Url::revoke_object_url(&url).ok()
}

/// How the browser can show a format in the viewer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PreviewKind {
    Image,
    Audio,
    Text,
    None,
}

pub fn preview_kind(ext: &str) -> PreviewKind {
    match ext {
        "png" | "jpg" | "webp" | "avif" | "gif" | "bmp" | "ico" | "svg" => PreviewKind::Image,
        "mp3" | "wav" | "flac" | "m4a" | "aac" | "ogg" => PreviewKind::Audio,
        "md" | "html" | "txt" | "csv" | "tsv" | "json" | "yaml" | "toml" | "xml" | "base64" => {
            PreviewKind::Text
        }
        _ => PreviewKind::None,
    }
}

/// The start of a text file, cut at a character boundary. `whole` says that
/// there is no more of it.
pub fn text_excerpt(data: &[u8], whole: bool) -> String {
    let mut end = data.len();
    if !whole {
        // The last character may be cut in half.
        let start = (1..=4.min(end)).find(|n| data[end - n] & 0xc0 != 0x80);
        end -= start.unwrap_or(0);
    }
    let mut text = String::from_utf8_lossy(&data[..end]).into_owned();
    if !whole {
        text.push('…');
    }
    text
}

// Choices (never files) remembered between visits. Storage can be blocked,
// in which case nothing is remembered.

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok()?
}

pub fn load_pref(key: &str) -> Option<String> {
    storage()?.get_item(&format!("transfigure.{key}")).ok()?
}

pub fn save_pref(key: &str, value: &str) {
    if let Some(s) = storage() {
        let _ = s.set_item(&format!("transfigure.{key}"), value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── format_size ─────────────────────────────────

    #[test]
    fn format_size_bytes() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(1023), "1023 B");
    }

    #[test]
    fn format_size_kilobytes() {
        assert_eq!(format_size(1024), "1.0 KB");
        assert_eq!(format_size(1536), "1.5 KB");
    }

    #[test]
    fn format_size_megabytes() {
        assert_eq!(format_size(1024 * 1024), "1.0 MB");
        assert_eq!(format_size(2 * 1024 * 1024 + 512 * 1024), "2.5 MB");
    }

    // ── format_size_delta ───────────────────────────

    #[test]
    fn size_delta_smaller() {
        assert_eq!(format_size_delta(1000, 580), Some("42% smaller".into()));
    }

    #[test]
    fn size_delta_larger() {
        assert_eq!(format_size_delta(1000, 1080), Some("8% larger".into()));
        assert_eq!(format_size_delta(1000, 3500), Some("3.5× the size".into()));
        assert_eq!(format_size_delta(788, 39_600), Some("50× the size".into()));
    }

    #[test]
    fn size_delta_unchanged() {
        assert_eq!(format_size_delta(1000, 1000), None);
        assert_eq!(format_size_delta(1000, 1001), None); // rounds to 0
    }

    #[test]
    fn size_delta_empty_input() {
        assert_eq!(format_size_delta(0, 500), None);
    }

    // ── format_elapsed ──────────────────────────────

    #[test]
    fn elapsed_millis() {
        assert_eq!(format_elapsed(0), "0 ms");
        assert_eq!(format_elapsed(999), "999 ms");
    }

    #[test]
    fn elapsed_seconds() {
        assert_eq!(format_elapsed(1000), "1.0 s");
        assert_eq!(format_elapsed(2350), "2.4 s");
    }

    // ── category_of ─────────────────────────────────

    #[test]
    fn category_of_known_families() {
        assert_eq!(category_of("png"), Category::Image);
        assert_eq!(category_of("svg"), Category::Image);
        assert_eq!(category_of("flac"), Category::Audio);
        assert_eq!(category_of("md"), Category::Document);
        assert_eq!(category_of("csv"), Category::Data);
        assert_eq!(category_of("toml"), Category::Config);
        assert_eq!(category_of("heic"), Category::Image);
        assert_eq!(category_of("m4a"), Category::Audio);
        assert_eq!(category_of("xlsx"), Category::Data);
        assert_eq!(category_of("base64"), Category::Encoding);
        assert_eq!(category_of(""), Category::Other);
    }

    #[test]
    fn category_names() {
        assert_eq!(Category::Config.name(), "data");
    }

    // ── ext_label ───────────────────────

    #[test]
    fn ext_labels() {
        assert_eq!(ext_label("JPG"), ".jpg");
        assert_eq!(ext_label(""), ".?");
    }

    // ── mime_type_for ───────────────────────────────

    #[test]
    fn mime_type_images() {
        assert_eq!(mime_type_for("png"), "image/png");
        assert_eq!(mime_type_for("jpg"), "image/jpeg");
        assert_eq!(mime_type_for("gif"), "image/gif");
        assert_eq!(mime_type_for("webp"), "image/webp");
    }

    #[test]
    fn mime_type_text() {
        assert_eq!(mime_type_for("html"), "text/html");
        assert_eq!(mime_type_for("csv"), "text/csv");
        assert_eq!(mime_type_for("txt"), "text/plain");
    }

    #[test]
    fn mime_type_unknown() {
        assert_eq!(mime_type_for("xyz"), "application/octet-stream");
    }

    // ── previews ────────────────────────────────────

    #[test]
    fn excerpts_never_split_a_character() {
        assert_eq!(text_excerpt("abc".as_bytes(), true), "abc");
        assert_eq!(text_excerpt(&"aéé".as_bytes()[..4], false), "aé…");
        assert_eq!(text_excerpt("aéé".as_bytes(), false), "aé…");
    }

    #[test]
    fn preview_kinds() {
        assert_eq!(preview_kind("jpg"), PreviewKind::Image);
        assert_eq!(preview_kind("tiff"), PreviewKind::None);
        assert_eq!(preview_kind("yaml"), PreviewKind::Text);
    }
}

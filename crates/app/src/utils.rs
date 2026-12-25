use wasm_bindgen::JsCast;
use web_sys::js_sys;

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

pub fn category_of(ext: &str) -> Category {
    match ext {
        "png" | "jpg" | "jpeg" | "jfif" | "webp" | "gif" | "bmp" | "tiff" | "tif" | "ico"
        | "qoi" | "tga" | "hdr" | "dds" | "exr" | "svg" | "avif" | "heic" | "heif" => {
            Category::Image
        }
        "mp3" | "flac" | "ogg" | "oga" | "wav" | "m4a" | "m4b" | "m4r" | "aac" | "aiff" | "aif"
        | "caf" => Category::Audio,
        "md" | "markdown" | "html" | "htm" | "txt" | "text" | "docx" | "odt" | "rtf" | "pdf" => {
            Category::Document
        }
        "csv" | "tsv" | "xlsx" | "xls" | "ods" => Category::Data,
        "json" | "yaml" | "yml" | "toml" | "xml" => Category::Config,
        "base64" | "bin" => Category::Encoding,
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

/// Distinct input formats (aliases folded) and distinct output formats.
pub fn format_counts() -> (usize, usize) {
    let mut inputs: Vec<&str> = converter::ALL_INPUT_FORMATS
        .iter()
        .map(|e| converter::canonical(e))
        .collect();
    inputs.sort_unstable();
    inputs.dedup();
    let outputs = all_outputs();
    (inputs.len(), outputs.len())
}

/// Every format the converter can write, excluding the raw `bin` that
/// decoding Base64 produces.
pub fn all_outputs() -> Vec<&'static str> {
    let mut out: Vec<&'static str> = converter::ALL_INPUT_FORMATS
        .iter()
        .flat_map(|e| converter::get_output_formats(e))
        .filter(|f| *f != "bin")
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

pub fn mime_type_for(ext: &str) -> &'static str {
    match ext {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "tiff" | "tif" => "image/tiff",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "qoi" => "image/qoi",
        "tga" => "image/x-tga",
        "hdr" => "image/vnd.radiance",
        "dds" => "image/vnd.ms-dds",
        "exr" => "image/x-exr",
        "html" => "text/html",
        "md" | "markdown" => "text/markdown",
        "txt" | "text" => "text/plain",
        "rtf" => "application/rtf",
        "pdf" => "application/pdf",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "csv" => "text/csv",
        "tsv" => "text/tab-separated-values",
        "json" => "application/json",
        "yaml" | "yml" => "application/x-yaml",
        "toml" => "application/toml",
        "xml" => "application/xml",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "svg" => "image/svg+xml",
        "m4a" => "audio/mp4",
        "aac" => "audio/aac",
        "ogg" => "audio/ogg",
        "mp3" => "audio/mpeg",
        "flac" => "audio/flac",
        "wav" => "audio/wav",
        "base64" => "text/plain",
        _ => "application/octet-stream",
    }
}

pub fn make_output_name(original_name: &str, target_ext: &str) -> String {
    // Base64 wraps the whole file, so keep its name: `photo.png.base64`
    // decodes back to `photo.png`.
    if target_ext == "base64" {
        return format!("{original_name}.base64");
    }
    if target_ext == "bin" {
        let lower = original_name.to_lowercase();
        for suffix in [".base64", ".b64"] {
            if lower.ends_with(suffix) {
                let inner = &original_name[..original_name.len() - suffix.len()];
                if inner.contains('.') {
                    return inner.to_string();
                }
                return format!("{inner}.bin");
            }
        }
    }
    if let Some((stem, _)) = original_name.rsplit_once('.')
        && !stem.is_empty()
    {
        format!("{stem}.{target_ext}")
    } else {
        format!("{original_name}.{target_ext}")
    }
}

/// The name of one of several files from the same source:
/// `budget.csv` with label `Costs` is `budget - Costs.csv`.
pub fn part_name(output_name: &str, label: &str) -> String {
    if label.is_empty() {
        return output_name.to_string();
    }
    let label = label.replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "-");
    match output_name.rsplit_once('.') {
        Some((stem, ext)) => format!("{stem} - {label}.{ext}"),
        None => format!("{output_name} - {label}"),
    }
}

pub fn download_blob(data: &[u8], filename: &str, mime: &str) {
    let array = js_sys::Uint8Array::from(data);
    let parts = js_sys::Array::new();
    parts.push(&array.buffer());

    let opts = web_sys::BlobPropertyBag::new();
    opts.set_type(mime);

    let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &opts).unwrap();
    let url = web_sys::Url::create_object_url_with_blob(&blob).unwrap();

    let window = web_sys::window().unwrap();
    let document = window.document().unwrap();
    let a = document.create_element("a").unwrap();
    a.set_attribute("href", &url).unwrap();
    a.set_attribute("download", filename).unwrap();

    let el: &web_sys::HtmlElement = a.unchecked_ref();
    el.click();

    web_sys::Url::revoke_object_url(&url).unwrap();
}

/// An object URL for previewing bytes; the caller revokes it.
pub fn object_url(data: &[u8], mime: &str) -> Option<String> {
    let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(data));
    let opts = web_sys::BlobPropertyBag::new();
    opts.set_type(mime);
    let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &opts).ok()?;
    web_sys::Url::create_object_url_with_blob(&blob).ok()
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
    match converter::canonical(ext) {
        "png" | "jpg" | "webp" | "avif" | "gif" | "bmp" | "ico" | "svg" => PreviewKind::Image,
        "mp3" | "wav" | "flac" | "m4a" | "aac" | "ogg" => PreviewKind::Audio,
        "md" | "html" | "txt" | "csv" | "tsv" | "json" | "yaml" | "toml" | "xml" | "base64" => {
            PreviewKind::Text
        }
        _ => PreviewKind::None,
    }
}

/// The start of a text file, cut at a character boundary.
pub fn text_excerpt(data: &[u8], max: usize) -> String {
    let mut end = data.len().min(max);
    while end < data.len() && end > 0 && data[end] & 0xc0 == 0x80 {
        end -= 1;
    }
    let mut text = String::from_utf8_lossy(&data[..end]).into_owned();
    if end < data.len() {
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

/// Yield to the browser's event loop via setTimeout(0) so pending paints run.
/// A resolved-Promise microtask is NOT enough: the renderer never gets a
/// chance to repaint between microtasks, which freezes status updates while
/// a batch is converting.
pub async fn next_tick() {
    let promise = js_sys::Promise::new(&mut |resolve, _reject| {
        web_sys::window()
            .unwrap()
            .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 0)
            .unwrap();
    });
    let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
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

    // ── format_counts ───────────────────────────────

    #[test]
    fn format_counts_fold_aliases() {
        let (inputs, outputs) = format_counts();
        // jpeg/jfif/jpg are one format; bin is not offered as an output.
        assert!(inputs < converter::ALL_INPUT_FORMATS.len());
        assert!(!all_outputs().contains(&"bin"));
        assert!(all_outputs().contains(&"avif"));
        assert!(outputs > 20);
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
        assert_eq!(text_excerpt("abc".as_bytes(), 10), "abc");
        assert_eq!(text_excerpt("aéé".as_bytes(), 4), "aé…");
    }

    #[test]
    fn preview_kinds() {
        assert_eq!(preview_kind("jpeg"), PreviewKind::Image);
        assert_eq!(preview_kind("tiff"), PreviewKind::None);
        assert_eq!(preview_kind("yml"), PreviewKind::Text);
    }

    // ── make_output_name ────────────────────────────

    #[test]
    fn make_output_name_replaces_extension() {
        assert_eq!(make_output_name("photo.png", "jpg"), "photo.jpg");
        assert_eq!(make_output_name("doc.md", "html"), "doc.html");
    }

    #[test]
    fn make_output_name_no_extension() {
        assert_eq!(make_output_name("README", "txt"), "README.txt");
    }

    #[test]
    fn base64_names_round_trip() {
        assert_eq!(make_output_name("photo.png", "base64"), "photo.png.base64");
        assert_eq!(make_output_name("photo.png.base64", "bin"), "photo.png");
        assert_eq!(make_output_name("blob.b64", "bin"), "blob.bin");
    }

    #[test]
    fn parts_are_named_after_their_source() {
        assert_eq!(part_name("budget.csv", ""), "budget.csv");
        assert_eq!(part_name("budget.csv", "Q1/Q2"), "budget - Q1-Q2.csv");
    }

    #[test]
    fn make_output_name_dotfile() {
        assert_eq!(make_output_name(".env", "json"), ".env.json");
    }

    #[test]
    fn make_output_name_multiple_dots() {
        assert_eq!(make_output_name("my.file.png", "jpg"), "my.file.jpg");
    }
}

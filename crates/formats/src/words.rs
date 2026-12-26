//! What the page says about a format before anything is converted.

use crate::{Kind, format};

/// Asked for so seldom that it is offered in smaller letters.
pub fn rare(to: &str) -> bool {
    matches!(
        to,
        "gif" | "bmp" | "tiff" | "ico" | "qoi" | "tga" | "base64"
    )
}

/// One line about choosing `to` for a file that is `from`.
pub fn hint(from: &str, to: &str) -> &'static str {
    if from == "pdf" && to == "pdf" {
        return "Make it smaller, or join, split, turn and reorder its pages.";
    }
    if from == to {
        return "The same format, made smaller.";
    }
    match to {
        "jpg" => "Opens everywhere. Shrinks photos by dropping detail you’re unlikely to miss.",
        "png" => "Keeps every pixel exactly. Large for photos, right for screenshots and logos.",
        "webp" => "Smaller than .jpg at the same quality. Every current browser opens it.",
        "avif" => "Very small files. Slow to make, and older programs can’t open them.",
        "pdf" if kind(from) == Some(Kind::Image) => {
            "Puts the picture on a page of its own, ready to print or send."
        }
        "pdf" => "Fixed pages, ready to print or send.",
        "gif" => "At most 256 colours. It moves if the original does.",
        "bmp" => "Every pixel, unpacked. Only for old software that asks for it.",
        "tiff" => "For print shops and scanners. Large, and loses nothing.",
        "ico" => "Icons for Windows and websites, in several sizes in one file.",
        "qoi" => "Loses nothing and is very quick to open. Few programs know it.",
        "tga" => "For games and 3D tools.",
        #[cfg(feature = "video")]
        "mp4" => "Plays on every phone, computer and television.",
        #[cfg(feature = "video")]
        "webm" => "Small, and made for web pages. Some televisions and older phones can’t play it.",
        #[cfg(feature = "video")]
        "mov" => "For QuickTime, iMovie and Final Cut.",
        #[cfg(feature = "video")]
        "mkv" => "Holds almost anything, but phones and browsers often can’t play it.",
        "mp3" => "Plays everywhere. Drops what you’re unlikely to hear.",
        "wav" => "Unpacked sound for editing. Large.",
        "flac" => "Loses nothing, at about half the size of .wav.",
        "docx" => "Word and Google Docs open it, ready to edit.",
        "html" => "One web page with the headings, links and tables in place.",
        "md" => "Plain text with light marks for headings and links.",
        "txt" => "Only the words.",
        "xlsx" => "Excel, Numbers and Google Sheets open it.",
        "csv" => "Plain rows and commas. Every spreadsheet and database reads it.",
        "json" => "For programs and scripts.",
        "tsv" => "Like .csv, with tabs in place of commas.",
        "yaml" => "Easy to read, and common in settings files.",
        "toml" => "For settings files, with sections.",
        "xml" => "For older systems that ask for it.",
        "base64" => "Wraps the file as plain text, to paste where files can’t go.",
        "bin" => "Unwraps the text back into the original file.",
        _ => "",
    }
}

fn kind(id: &str) -> Option<Kind> {
    format(id).map(|f| f.kind)
}

/// What one such file is called in a sentence.
pub fn noun(id: &str) -> &'static str {
    match (id, kind(id)) {
        ("heic" | "jpg", _) => "photo",
        (_, Some(Kind::Image)) => "picture",
        (_, Some(Kind::Audio)) => "recording",
        #[cfg(feature = "video")]
        (_, Some(Kind::Video)) => {
            "The picture is only made anew when the format or size asks for it."
        }
        #[cfg(not(feature = "video"))]
        (_, Some(Kind::Video)) => "video",
        (_, Some(Kind::Document)) => "document",
        (_, Some(Kind::Table)) => "spreadsheet",
        (_, Some(Kind::Data)) => "data file",
        _ => "file",
    }
}

/// What to know about a file that has nothing to set.
pub fn tip(id: &str) -> &'static str {
    match (id, kind(id)) {
        ("base64", _) => "Unwraps the text back into the original file.",
        ("pdf", _) => {
            "A PDF’s layout is rebuilt from where its words sit, so check it. Its pictures are left out."
        }
        (_, Some(Kind::Image)) => "Photos stay the right way up, and any picture can become a PDF.",
        (_, Some(Kind::Audio)) => {
            "Titles and artists come along, and lossless sound keeps its bit depth."
        }
        (_, Some(Kind::Video)) => "Takes the sound out of the video. The picture is left behind.",
        (_, Some(Kind::Document)) => "Headings, lists, links and tables survive.",
        (_, Some(Kind::Table)) => {
            "Column order and leading zeros survive, and semicolon CSVs are detected."
        }
        (_, Some(Kind::Data)) => {
            "Nested structures included. Lists of records can also become spreadsheets."
        }
        _ => "",
    }
}

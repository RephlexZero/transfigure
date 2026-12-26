//! What the page says. Plain functions from facts to sentences.

use formats::{Failure, Fault, Kind, format};

/// `2.50` for 2.5 and two places. The standard library's way is exact for any
/// number there is, and as large as this whole file.
pub fn fixed(n: f64, places: u32) -> String {
    let one = 10_i64.pow(places);
    let all = (n * one as f64).round() as i64;
    let sign = if all < 0 { "-" } else { "" };
    let (whole, rest) = (all.abs() / one, all.abs() % one);
    match places as usize {
        0 => format!("{sign}{whole}"),
        wide => format!("{sign}{whole}.{rest:0wide$}"),
    }
}

/// The number that `2.5` and `.5` write down.
fn number(text: &str) -> Option<f64> {
    let (whole, rest) = text.split_once('.').unwrap_or((text, ""));
    let digits = format!("{whole}{rest}");
    let all: u32 = digits.parse().ok()?;
    Some(f64::from(all) / 10_f64.powi(rest.len() as i32))
}

/// Decimal units: 212 B, 6.6 KB, 821 KB, 2.3 MB.
pub fn size(bytes: usize) -> String {
    let n = bytes as f64;
    match bytes {
        0..1000 => format!("{bytes} B"),
        1000..9950 => fixed(n / 1e3, 1) + " KB",
        9950..999_500 => fixed(n / 1e3, 0) + " KB",
        999_500..999_950_000 => fixed(n / 1e6, 1) + " MB",
        _ => fixed(n / 1e9, 1) + " GB",
    }
}

/// 24.5 to 28.8 MB, or 212 B to 6.6 KB.
pub fn span(from: usize, to: usize) -> String {
    let (a, b) = (size(from), size(to));
    match (a.split_once(' '), b.split_once(' ')) {
        (Some((n, u)), Some((_, v))) if u == v => format!("{n} to {b}"),
        _ => format!("{a} to {b}"),
    }
}

pub fn change(from: usize, to: usize) -> String {
    if from == 0 {
        return "larger".into();
    }
    let ratio = to as f64 / from as f64;
    match ((ratio - 1.0) * 100.0).round() as i64 {
        0 => "the same size".into(),
        p if p < 0 => format!("{}% smaller", -p),
        p if p > 200 => fixed(ratio, 0) + " times larger",
        p => format!("{p}% larger"),
    }
}

pub fn verdict(like: f64) -> &'static str {
    match like {
        l if l > 0.955 => "Looks the same.",
        l if l > 0.92 => "Hard to tell apart.",
        l if l > 0.86 => "A little soft.",
        _ => "Visibly worse.",
    }
}

pub fn counted(n: usize, one: &str) -> String {
    match n {
        1 => format!("1 {one}"),
        n => format!("{n} {one}s"),
    }
}

pub fn capital(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// The name of a file and the ending that goes with it: `IMG_1`, `.heic`.
pub fn split(path: &str) -> (&str, &str) {
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.rfind('.') {
        Some(at) if at > 0 && name.len() - at <= 13 => name.split_at(at),
        _ => (name, ""),
    }
}

pub fn lasting(seconds: f64) -> String {
    let whole = seconds.round() as u64;
    match whole {
        0..100 => counted(whole as usize, "second"),
        _ => format!("{}:{:02} minutes", whole / 60, whole % 60),
    }
}

/// How long a conversion took.
pub fn took(ms: u32) -> String {
    fixed((f64::from(ms) / 1000.0).max(0.1), 1) + " seconds"
}

/// Ways to put a failure right.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fix {
    KeepTop,
    Again,
    Unlock,
}

/// What a failed file has to say: one line for its row, and a panel.
#[derive(Clone, PartialEq, Debug)]
pub struct Trouble {
    pub short: String,
    pub title: String,
    pub body: String,
    pub fixes: Vec<Fix>,
}

fn trouble(short: &str, title: &str, body: String, fixes: &[Fix]) -> Trouble {
    Trouble {
        short: short.into(),
        title: title.into(),
        body,
        fixes: fixes.into(),
    }
}

/// `ending` is what the file is called, such as `.jpg`.
pub fn explain(why: &Failure, ending: &str, to: &str) -> Trouble {
    let picture = format(to).is_some_and(|f| f.kind == Kind::Image) || to == "pdf";
    let fault = match why {
        Failure::Crashed => {
            return trouble(
                "The converter stopped on this file",
                "The converter stopped on this file",
                "It may be damaged, or too large for this device’s memory. The other files aren’t \
                 affected."
                    .into(),
                &[Fix::Again],
            );
        }
        Failure::Missing | Failure::Fault(Fault::Needs { .. }) => {
            return trouble(
                "Part of the converter didn’t load",
                "Part of the converter didn’t load",
                "This file needs a part that couldn’t be fetched. Check your connection, then try \
                 again."
                    .into(),
                &[Fix::Again],
            );
        }
        Failure::Cancelled => return trouble("Stopped", "Stopped", String::new(), &[Fix::Again]),
        Failure::Fault(fault) => fault,
    };
    match fault {
        Fault::Empty => trouble(
            "The file is empty",
            "This file is empty",
            "It holds 0 bytes, so there’s nothing to convert. If it came from a download or a \
             cloud drive, fetch it again."
                .into(),
            &[],
        ),
        Fault::Truncated { kept } if *kept >= 0.005 && *kept < 0.995 && picture => {
            let lost = 100 - (kept * 100.0).round() as u32;
            trouble(
                &format!("The bottom {lost}% is missing"),
                "This picture stops partway",
                format!(
                    "The bottom {lost}% is missing, so a copy or a download was probably cut off. \
                     Fetch it again if you can, or keep what is here."
                ),
                &[Fix::KeepTop, Fix::Again],
            )
        }
        Fault::Truncated { .. } => trouble(
            "It ends too early",
            "This file ends too early",
            "Part of it is missing, so a copy or a download was probably cut off. Fetch it again \
             from where it came from."
                .into(),
            &[Fix::Again],
        ),
        Fault::Damaged => {
            let (short, title) = match ending {
                "" => (
                    "It’s damaged".to_string(),
                    "This file can’t be read".to_string(),
                ),
                _ => (
                    format!("It’s damaged, or isn’t really a {ending}"),
                    format!("This isn’t a working {ending}"),
                ),
            };
            let named = match ending {
                "" => "What’s inside can’t be read. It may be damaged.".to_string(),
                _ => format!(
                    "The file ends in {ending}, but what’s inside can’t be read. It may be \
                     damaged, or have been renamed."
                ),
            };
            trouble(
                &short,
                &title,
                format!("{named} Fetch it again from where it came from."),
                &[Fix::Again],
            )
        }
        Fault::NoText if ending == ".pdf" => trouble(
            "No text in it, only scanned pages",
            "There’s no text in this PDF",
            format!(
                "It’s a scan: pictures of pages. Transfigure reads the text in a PDF, so there \
                 was nothing to put in the .{to}. Run it through text recognition (OCR) first, \
                 then add it again."
            ),
            &[],
        ),
        Fault::NoText => trouble(
            "There are no words in it",
            "There are no words in this file",
            format!("Nothing in it can be read as text, so there was nothing to put in the .{to}."),
            &[],
        ),
        Fault::Locked { tried } if ending == ".pdf" => trouble(
            "It’s locked with a password",
            match tried {
                true => "That password didn’t open it",
                false => "This PDF is locked",
            },
            "Type its password to open it. It’s used here, for this file, and never saved.".into(),
            &[Fix::Unlock],
        ),
        Fault::Locked { .. } => trouble(
            "It’s locked with a password",
            "This file is locked",
            "It needs a password, and Transfigure can’t ask for one yet. Open it in the program \
             you usually use, save a copy without the password, and add that."
                .into(),
            &[],
        ),
        Fault::Refused { what } => trouble(
            &format!("It’s {what}, which can’t be read"),
            "Transfigure can’t read this file",
            format!("It’s {what}. It can still be wrapped as Base64 text."),
            &[],
        ),
        Fault::OverLimit { least } => trouble(
            "It can’t be made that small",
            "It can’t be made that small",
            format!(
                "The smallest it gets is {}. Allow a larger file, or pick another format.",
                size(*least as usize)
            ),
            &[],
        ),
        Fault::TooBig => trouble(
            "Too large for this browser",
            "This file is too large",
            "Opening it takes more memory than a browser allows. The other files aren’t affected."
                .into(),
            &[],
        ),
        Fault::Elsewhere { .. } | Fault::Other { .. } => trouble(
            "It didn’t convert",
            "This file didn’t convert",
            fault.words(),
            &[],
        ),
        Fault::Needs { .. } => unreachable!("answered above"),
    }
}

/// What someone typed instead of picking a format.
#[derive(Clone, PartialEq, Debug)]
pub struct Typed {
    /// Nothing when only a size was typed.
    pub to: Option<String>,
    pub limit: Option<u64>,
}

/// Reads `webp`, `.jpg`, `400 KB`, `webp 200 KB` and `mp3 under 5 MB`.
pub fn typed(text: &str) -> Option<Typed> {
    let text = text.trim().to_lowercase();
    let mut rest = text.trim_start_matches('.');
    let mut limit = None;
    let number_end = rest
        .strip_suffix('b')
        .unwrap_or(rest)
        .strip_suffix(['k', 'm']);
    if let Some(before) = number_end {
        let before = before.trim_end();
        let digits = before.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
        let alone = digits.is_empty() || digits.ends_with([' ', '<']);
        if let (true, Some(n)) = (alone, number(&before[digits.len()..])) {
            let unit = if text.trim_end_matches('b').ends_with('m') {
                1e6
            } else {
                1e3
            };
            limit = Some((n * unit).round() as u64).filter(|n| *n > 0);
            rest = digits.trim_end();
            for word in ["under", "below", "max", "<"] {
                rest = rest.strip_suffix(word).unwrap_or(rest).trim_end();
            }
        }
    }
    let plain = rest.chars().all(|c| c.is_ascii_alphanumeric());
    if !plain || (rest.is_empty() && limit.is_none()) {
        return None;
    }
    let to = (!rest.is_empty())
        .then(|| formats::find(rest).map_or_else(|| rest.to_string(), |f| f.id.to_string()));
    Some(Typed { to, limit })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_written_and_read() {
        for (n, places, said) in [
            (2.5, 2, "2.50"),
            (0.04, 1, "0.0"),
            (0.06, 1, "0.1"),
            (-1.25, 1, "-1.3"),
            (9.96, 1, "10.0"),
            (41.7, 0, "42"),
            (0.0123, 4, "0.0123"),
        ] {
            assert_eq!(fixed(n, places), said);
        }
        assert_eq!(number("2.5"), Some(2.5));
        assert_eq!(number(".5"), Some(0.5));
        assert_eq!(number("3."), Some(3.0));
        assert_eq!(
            (number(""), number("."), number("1.2.3")),
            (None, None, None)
        );
    }

    #[test]
    fn sizes_are_short_and_never_say_1000_kb() {
        for (n, said) in [
            (212, "212 B"),
            (999, "999 B"),
            (6600, "6.6 KB"),
            (9999, "10 KB"),
            (821_000, "821 KB"),
            (999_900, "1.0 MB"),
            (2_318_044, "2.3 MB"),
            (999_990_000, "1.0 GB"),
        ] {
            assert_eq!(size(n), said);
        }
    }

    #[test]
    fn a_shared_unit_is_said_once() {
        assert_eq!(span(24_500_000, 28_800_000), "24.5 to 28.8 MB");
        assert_eq!(span(212, 6600), "212 B to 6.6 KB");
    }

    #[test]
    fn changes_read_as_people_say_them() {
        assert_eq!(change(1000, 580), "42% smaller");
        assert_eq!(change(1000, 1104), "10% larger");
        assert_eq!(change(1000, 1003), "the same size");
        assert_eq!(change(212, 6600), "31 times larger");
        assert_eq!(change(0, 10), "larger");
    }

    #[test]
    fn names_keep_their_endings() {
        assert_eq!(split("Trip/IMG_1.heic"), ("IMG_1", ".heic"));
        assert_eq!(split("README"), ("README", ""));
        assert_eq!(split(".profile"), (".profile", ""));
    }

    #[test]
    fn typed_formats_and_limits() {
        let ask = |text: &str| typed(text).map(|t| (t.to.unwrap_or_default(), t.limit));
        assert_eq!(ask("webp"), Some(("webp".into(), None)));
        assert_eq!(ask(".JPEG"), Some(("jpg".into(), None)));
        assert_eq!(ask("400 KB"), Some(("".into(), Some(400_000))));
        assert_eq!(ask("webp 200 KB"), Some(("webp".into(), Some(200_000))));
        assert_eq!(ask("mp3 under 5 MB"), Some(("mp3".into(), Some(5_000_000))));
        assert_eq!(ask("jpg <1.5mb"), Some(("jpg".into(), Some(1_500_000))));
        assert_eq!(ask("mp3"), Some(("mp3".into(), None)));
        assert_eq!(ask("md"), Some(("md".into(), None)));
        assert_eq!(ask("mp4"), Some(("mp4".into(), None)));
        assert_eq!(ask(""), None);
        assert_eq!(ask("make it smaller"), None);
    }

    #[test]
    fn each_failure_has_its_own_words() {
        let faults = [
            Fault::Empty,
            Fault::Damaged,
            Fault::NoText,
            Fault::Truncated { kept: 0.44 },
            Fault::Truncated { kept: 0.0 },
            Fault::Locked { tried: false },
            Fault::Refused {
                what: "AVI video".into(),
            },
            Fault::OverLimit { least: 43_000 },
            Fault::TooBig,
            Fault::from("Anything else."),
        ];
        let mut said: Vec<String> = faults
            .into_iter()
            .map(Failure::from)
            .chain([Failure::Crashed, Failure::Missing])
            .map(|why| explain(&why, ".pdf", "docx").short)
            .collect();
        said.sort();
        let all = said.len();
        said.dedup();
        // For a document both ways of stopping early read the same.
        assert_eq!(said.len(), all - 1);
        let cut = explain(&Fault::Truncated { kept: 0.44 }.into(), ".jpg", "webp");
        assert_eq!(cut.short, "The bottom 56% is missing");
        assert_eq!(cut.fixes, [Fix::KeepTop, Fix::Again]);
    }
}

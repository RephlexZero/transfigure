//! File names: what a result is called, and what may go into an archive.

use std::collections::HashSet;

use crate::find;

/// `photo.heic` to JPG is `photo.jpg`. Folders in the name stay. Text that
/// stands for a whole file keeps its name, `photo.png.base64`, so that it
/// becomes `photo.png` again.
pub fn output(name: &str, to: &str) -> String {
    if to == "base64" {
        return format!("{name}.base64");
    }
    if to == "bin"
        && let Some((inner, ext)) = name.rsplit_once('.')
        && find(ext).is_some_and(|f| f.id == "base64")
        && inner.contains('.')
    {
        return inner.to_string();
    }
    format!("{}.{to}", stem(name))
}

/// A picture made smaller in its own format is `photo-small.jpg`, so that it
/// can lie beside the original.
pub fn beside(made: String, original: &str) -> String {
    if !made.eq_ignore_ascii_case(original) {
        return made;
    }
    match made.rsplit_once('.') {
        Some((stem, ext)) => format!("{stem}-small.{ext}"),
        None => made,
    }
}

/// One of several files made from the same source: `Budget - Costs.csv`.
pub fn part(name: &str, label: &str, to: &str) -> String {
    if label.is_empty() {
        return output(name, to);
    }
    // A sheet can be called "In/Out", which must not make a folder.
    let label = safe(&label.replace(['/', '\\'], "-"));
    format!("{} - {label}.{to}", stem(name))
}

/// The name without its ending, if it has one we know. `v1.2 notes` keeps its
/// dot.
fn stem(name: &str) -> &str {
    let double = [".tar.gz", ".tar.xz"]
        .iter()
        .find_map(|end| name.strip_suffix(end));
    if let Some(stem) = double.filter(|s| !s.is_empty()) {
        return stem;
    }
    match name.rsplit_once('.') {
        Some((stem, ext))
            if !stem.is_empty() && !stem.ends_with('/') && (find(ext).is_some() || plain(ext)) =>
        {
            stem
        }
        _ => name,
    }
}

/// Looks like an ending: short, with a letter, and nothing but letters and
/// digits.
fn plain(ext: &str) -> bool {
    (1..=5).contains(&ext.len())
        && ext.bytes().all(|b| b.is_ascii_alphanumeric())
        && ext.bytes().any(|b| b.is_ascii_alphabetic())
}

/// A path that stays inside the folder it is unpacked in, on every system.
pub fn safe(path: &str) -> String {
    let parts: Vec<String> = path
        .split(['/', '\\'])
        .map(clean_part)
        .filter(|p| !p.is_empty())
        .collect();
    if parts.is_empty() {
        "file".into()
    } else {
        parts.join("/")
    }
}

fn clean_part(part: &str) -> String {
    let cleaned: String = part
        .chars()
        .map(|c| match c {
            ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            // These turn the letters after them round, to disguise an ending.
            '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => '_',
            c => c,
        })
        .collect();
    // Windows drops these from the end, so "a." and "a" would collide.
    let cleaned = cleaned.trim_start().trim_end_matches([' ', '.']);
    let base = cleaned.split('.').next().unwrap_or_default();
    let reserved = matches!(
        base.to_ascii_uppercase().as_str(),
        "CON" | "PRN" | "AUX" | "NUL"
    ) || (base.len() == 4
        && base.is_char_boundary(3)
        && matches!(&base[..3].to_ascii_uppercase()[..], "COM" | "LPT")
        && base.as_bytes()[3].is_ascii_digit());
    if reserved {
        format!("_{cleaned}")
    } else {
        cleaned.to_string()
    }
}

/// Gives paths that differ only in case, or not at all, a number:
/// `photo.webp`, `photo (2).webp`.
pub fn unique(paths: &mut [String]) {
    let mut seen = HashSet::new();
    for path in paths {
        if seen.insert(path.to_lowercase()) {
            continue;
        }
        let folder = path.rfind('/').map_or(0, |at| at + 1);
        let at = path[folder..]
            .rfind('.')
            .filter(|dot| *dot > 0)
            .map_or(path.len(), |dot| folder + dot);
        let (stem, ext) = path.split_at(at);
        let mut n = 2;
        let free = loop {
            let name = format!("{stem} ({n}){ext}");
            if seen.insert(name.to_lowercase()) {
                break name;
            }
            n += 1;
        };
        *path = free;
    }
}

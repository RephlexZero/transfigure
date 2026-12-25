//! Documents come from anywhere, and what we write from them is opened in a
//! browser or an office program: nothing in them may run there.

use formats::{Code, Note, Report};

use super::assemble::each_inline_mut;
use super::model::{Doc, Inline};
use super::pictures;

/// Whether a link only goes somewhere, rather than running something.
pub fn link_goes_somewhere(address: &str) -> bool {
    // Browsers skip these inside the scheme, so `java\tscript:` runs.
    let address: String = address
        .chars()
        .filter(|c| !c.is_control() && !c.is_whitespace())
        .collect();
    let Some(end) = address.find([':', '/', '?', '#']) else {
        return true;
    };
    !address[end..].starts_with(':')
        || matches!(
            address[..end].to_ascii_lowercase().as_str(),
            "http" | "https" | "mailto" | "tel"
        )
}

/// Whether some markup has a script, a frame or an event handler in it.
pub fn runs_something(markup: &str) -> bool {
    let lower = markup.to_ascii_lowercase();
    ["<script", "<iframe", "<object", "<embed", "script:"]
        .iter()
        .any(|bad| lower.contains(bad))
        || lower.match_indices(" on").any(|(at, _)| {
            let name = &lower[at + 1..];
            let end = name.find(|c: char| !c.is_ascii_alphabetic());
            end.is_some_and(|end| name[end..].starts_with('='))
                && lower[..at].rfind('<') > lower[..at].rfind('>')
        })
}

/// Take what runs something out of a document that has been read: links
/// that do, and pictures that carry scripts.
pub fn doc(doc: &mut Doc, report: &mut Report) {
    let mut removed = false;
    each_inline_mut(&mut doc.blocks, &mut |inline| {
        if let Inline::Text { link, .. } = inline
            && link.as_deref().is_some_and(|l| !link_goes_somewhere(l))
        {
            *link = None;
            removed = true;
        }
    });
    for note in &mut doc.notes {
        each_inline_mut(note, &mut |inline| {
            if let Inline::Text { link, .. } = inline
                && link.as_deref().is_some_and(|l| !link_goes_somewhere(l))
            {
                *link = None;
                removed = true;
            }
        });
    }
    let mut dropped = Vec::new();
    for picture in &mut doc.pictures {
        if picture.id == "svg" && pictures::svg_runs_something(&picture.bytes) {
            picture.bytes.clear();
            removed = true;
            dropped.push(if picture.alt.is_empty() {
                "svg picture".to_string()
            } else {
                picture.alt.clone()
            });
        }
    }
    if !dropped.is_empty() {
        report.note(Note::of(Code::PicturesDropped, dropped.len(), dropped));
    }
    if removed || report.has(Code::ScriptsRemoved) {
        note(report);
    }
}

pub fn note(report: &mut Report) {
    if !report.has(Code::ScriptsRemoved) {
        report.note(Note::new(Code::ScriptsRemoved));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_that_run_are_not_links_that_go() {
        assert!(!link_goes_somewhere("javascript:alert(1)"));
        assert!(!link_goes_somewhere("java\tscript:alert(1)"));
        assert!(!link_goes_somewhere("data:text/html,x"));
        assert!(link_goes_somewhere("https://example.com/a?b=1"));
        assert!(link_goes_somewhere("mailto:a@example.com"));
        assert!(link_goes_somewhere("#notes"));
        assert!(link_goes_somewhere("other.md"));
    }
}

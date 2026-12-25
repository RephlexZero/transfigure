//! Documents come from anywhere, and what we write from them is opened in a
//! browser or an office program: nothing in them may run there.

use std::borrow::Cow;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use formats::{Code, Note, Report};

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

pub fn html(markup: &str, report: &mut Report) -> String {
    let removed = Arc::new(AtomicBool::new(runs_something(markup)));
    let seen = removed.clone();
    let clean = ammonia::Builder::default()
        // What a browser never shows as text goes with its element.
        .clean_content_tags(
            [
                "script", "style", "title", "noscript", "template", "iframe", "svg", "canvas",
            ]
            .into(),
        )
        .add_tags(["input", "font", "main"])
        .add_tag_attributes("input", ["type", "checked", "disabled"])
        .add_tag_attributes("ol", ["start"])
        .add_tag_attributes("a", ["name"])
        .add_generic_attributes(["id", "class", "align"])
        .add_url_schemes(["data"])
        .link_rel(None)
        .id_prefix(None)
        .attribute_filter(move |element, attribute, value| {
            let kept = match (element, attribute) {
                ("img", "src") => {
                    let data = value.trim_start().to_ascii_lowercase();
                    !data.starts_with("data:") || data.starts_with("data:image/")
                }
                (_, "href" | "src" | "cite") => link_goes_somewhere(value),
                _ => true,
            };
            if !kept {
                seen.store(true, Ordering::Relaxed);
            }
            kept.then_some(Cow::Borrowed(value))
        })
        .clean(markup)
        .to_string();
    if removed.load(Ordering::Relaxed) {
        note(report);
    }
    clean
}

fn runs_something(markup: &str) -> bool {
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

/// Take the links that run something off their text.
pub fn doc(doc: &mut super::old::Doc, report: &mut Report) {
    let mut removed = false;
    doc.for_each_span_mut(&mut |span| {
        if span
            .link
            .as_deref()
            .is_some_and(|l| !link_goes_somewhere(l))
        {
            span.link = None;
            removed = true;
        }
    });
    if removed {
        note(report);
    }
}

fn note(report: &mut Report) {
    if !report.has(Code::ScriptsRemoved) {
        report.note(Note::new(Code::ScriptsRemoved));
    }
}

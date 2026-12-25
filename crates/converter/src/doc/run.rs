use formats::{ABOUT, Fault, Hop, Job, Report, names};

use super::old::{Block, Doc, Omitted, push_text};
use super::{docx, html, markdown, model, odt, rtf, safe, text};
use crate::io::{Input, Sink, all, only};

pub fn run(inputs: Vec<Input>, hop: &Hop, _job: &Job, out: &mut dyn Sink) -> Result<Report, Fault> {
    let mut input = only(inputs)?;
    let data = all(&mut *input.data)?;
    let mut report = Report::default();
    let made = match (hop.from.as_str(), hop.to.as_str()) {
        // comrak renders every Markdown feature (footnotes, images, raw HTML).
        ("md", "html") => {
            markdown::to_html(&text_of(&data, "md", &mut report)?, &mut report).into_bytes()
        }
        // htmd handles arbitrary real-world HTML better than a round trip.
        ("html", "md") => {
            let clean = safe::html(&text_of(&data, "html", &mut report)?, &mut report);
            html::to_markdown(&clean).into_bytes()
        }
        (from, to) => {
            let doc = read(&data, from, &mut report)?;
            match to {
                ABOUT => return Ok(report),
                "doc" => model::Doc::from(&doc).write()?,
                "md" => markdown::write(&doc).into_bytes(),
                "html" => html::write(&doc).into_bytes(),
                "txt" => text::write(&doc).into_bytes(),
                "docx" => docx::write(&doc)?,
                _ => return Err(format!("Unsupported document output: {to}").into()),
            }
        }
    };
    out.file(&names::output(&input.name, &hop.to), &made)?;
    Ok(report)
}

/// Read a document, adding to `report` whatever the reader had to guess or
/// leave behind.
fn read(input: &[u8], from: &str, report: &mut Report) -> Result<Doc, Fault> {
    let mut doc = read_format(input, from, report)?;
    safe::doc(&mut doc, report);
    // Headings are bold by definition; explicit bold on them (common in word
    // processor output) would only add noise like `# **Title**`.
    for b in &mut doc.blocks {
        if let Block::Heading(_, inl) = b {
            for s in inl.iter_mut() {
                s.style.bold = false;
            }
            let merged = std::mem::take(inl);
            for s in merged {
                push_text(inl, &s.text, s.style, s.link.as_deref());
            }
        }
    }
    Ok(doc)
}

fn text_of(input: &[u8], from: &str, report: &mut Report) -> Result<String, Fault> {
    let label = (from == "html")
        .then(|| crate::text::declared(input))
        .flatten();
    let (text, note) = crate::text::decode(input, label.as_deref())?;
    note.into_iter().for_each(|n| report.note(n));
    Ok(text)
}

/// Read with a tally of what is left out, and say so in `report`.
fn counted(report: &mut Report, read: impl FnOnce(&mut Omitted) -> Doc) -> Doc {
    let mut omitted = Omitted::default();
    let doc = read(&mut omitted);
    omitted.report(report);
    doc
}

fn read_format(input: &[u8], from: &str, report: &mut Report) -> Result<Doc, Fault> {
    match from {
        "md" => {
            let text = text_of(input, from, report)?;
            Ok(counted(report, |omitted| {
                markdown::read_counting(&text, omitted)
            }))
        }
        "html" => {
            let text = text_of(input, from, report)?;
            Ok(counted(report, |omitted| html::read(&text, omitted)))
        }
        "txt" => Ok(text::read(&text_of(input, from, report)?)),
        "docx" => docx::read(input, report),
        "odt" => odt::read(input, report),
        "rtf" => rtf::read(input, report),
        "doc" => Ok((&model::Doc::read(input)?).into()),
        _ => Err(format!("Unsupported document format: {from}").into()),
    }
}

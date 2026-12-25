use formats::{ABOUT, Code, Fault, Hop, Job, Note, Report};

use super::assemble::first_row_is_all_bold;
use super::model::{self, Block, Doc};
use super::{docx, docx_write, epub, html, html_write, markdown, odt, rtf, safe, text};
use crate::io::{Input, Sink, all, only};

pub fn run(inputs: Vec<Input>, hop: &Hop, _job: &Job, out: &mut dyn Sink) -> Result<Report, Fault> {
    let mut input = only(inputs)?;
    let data = all(&mut *input.data)?;
    let mut report = Report::default();
    let doc = read(&data, hop.from.as_str(), &mut report)?;
    let made = match hop.to.as_str() {
        ABOUT => return Ok(report),
        "doc" => {
            // The document goes on to the PDF writer, which draws no pictures
            // yet. Take this out when it does.
            let names: Vec<String> = doc
                .pictures
                .iter()
                .filter(|p| !p.bytes.is_empty())
                .map(|p| p.alt.clone())
                .collect();
            if !names.is_empty() {
                report.note(Note::of(Code::PicturesDropped, names.len(), names));
            }
            doc.write()?
        }
        "md" => markdown::write(&doc, &mut report).into_bytes(),
        "html" => html_write::write(&doc, &mut report).into_bytes(),
        "txt" => text::write(&doc, &mut report).into_bytes(),
        "docx" => docx_write::write(&doc, &mut report)?,
        to => return Err(format!("Unsupported document output: {to}").into()),
    };
    out.file(&formats::names::output(&input.name, &hop.to), &made)?;
    Ok(report)
}

/// Read a document, adding to `report` whatever the reader had to guess or
/// leave behind.
fn read(input: &[u8], from: &str, report: &mut Report) -> Result<Doc, Fault> {
    let mut doc = read_format(input, from, report)?;
    safe::doc(&mut doc, report);
    unbold(&mut doc.blocks);
    Ok(doc)
}

/// Headings and the header rows of tables are bold by definition; explicit
/// bold on them (common in word processor output) would only add noise like
/// `# **Title**`.
fn unbold(blocks: &mut [Block]) {
    let plain = |para: &mut model::Para| {
        for inline in &mut para.inlines {
            if let model::Inline::Text { style, .. } = inline {
                style.bold = false;
            }
        }
    };
    for block in blocks {
        match block {
            Block::Heading { para, .. } => plain(para),
            Block::Table(table) => {
                // A first row set in bold is the head of the table, as a
                // word processor's "Table Heading" style makes it.
                if table.header_rows == 0 && table.rows.len() > 1 && first_row_is_all_bold(table) {
                    table.header_rows = 1;
                }
                let header = table.header_rows;
                for (r, row) in table.rows.iter_mut().enumerate() {
                    for cell in row {
                        if r < header {
                            for inner in &mut cell.blocks {
                                if let Block::Para(para) | Block::Heading { para, .. } = inner {
                                    plain(para);
                                }
                            }
                        }
                        unbold(&mut cell.blocks);
                    }
                }
            }
            Block::List(list) => list.items.iter_mut().for_each(|i| unbold(i)),
            Block::Quote(inner) => unbold(inner),
            _ => {}
        }
    }
}

fn text_of(input: &[u8], from: &str, report: &mut Report) -> Result<String, Fault> {
    let label = (from == "html")
        .then(|| crate::text::declared(input))
        .flatten();
    let (text, note) = crate::text::decode(input, label.as_deref())?;
    note.into_iter().for_each(|n| report.note(n));
    Ok(text)
}

fn read_format(input: &[u8], from: &str, report: &mut Report) -> Result<Doc, Fault> {
    match from {
        "md" => Ok(markdown::read(&text_of(input, from, report)?, report)),
        "html" => Ok(html::read(&text_of(input, from, report)?, report)),
        "txt" => Ok(text::read(&text_of(input, from, report)?)),
        "docx" => docx::read(input, report),
        "odt" => odt::read(input, report),
        "rtf" => rtf::read(input, report),
        "epub" => epub::read(input, report),
        "doc" => model::Doc::read(input),
        _ => Err(format!("Unsupported document format: {from}").into()),
    }
}

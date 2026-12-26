//! Looking at PDFs: their pages as pictures, and their words as a document.

mod columns;
mod draw;
mod glyphs;
mod grid;
mod lines;
mod read;
mod running;

use converter::io::{Input, Sink, all, only};
use formats::{ABOUT, Fault, Hop, Job, Report, names};
use hayro_syntax::{DecryptionError, LoadPdfError, Pdf};

pub fn run(inputs: Vec<Input>, hop: &Hop, job: &Job, out: &mut dyn Sink) -> Result<Report, Fault> {
    let mut input = only(inputs)?;
    if input.data.is_empty() {
        return Err(Fault::Empty);
    }
    let pdf = open(all(&mut *input.data)?, job.own(0).password.as_deref())?;
    let mut report = Report {
        pages: Some(pdf.pages().len() as u32),
        ..Report::default()
    };
    match hop.to.as_str() {
        ABOUT => {}
        "raw" => draw::pages(&pdf, &input.name, job, out, &mut report)?,
        "doc" => {
            let doc = read::read(&pdf, out, &mut report)?;
            out.file(&names::output(&input.name, "doc"), &doc.write()?)?;
        }
        other => return Err(format!("A PDF can’t become {other} here.").into()),
    }
    Ok(report)
}

fn open(bytes: Vec<u8>, password: Option<&str>) -> Result<Pdf, Fault> {
    // An empty password opens a file that only limits what may be done with it.
    Pdf::new_with_password(bytes, password.unwrap_or_default()).map_err(|e| match e {
        LoadPdfError::Decryption(DecryptionError::PasswordProtected) => Fault::Locked {
            tried: password.is_some(),
        },
        LoadPdfError::Decryption(_) => "This PDF is locked in a way that can’t be opened.".into(),
        LoadPdfError::Invalid => Fault::Damaged,
    })
}

//! Reading PDFs.

mod words;

use converter::io::{Input, Sink, all, only};
use formats::{ABOUT, Fault, Hop, Job, Report, names};

pub fn run(inputs: Vec<Input>, hop: &Hop, _job: &Job, out: &mut dyn Sink) -> Result<Report, Fault> {
    let mut input = only(inputs)?;
    if input.data.is_empty() {
        return Err(Fault::Empty);
    }
    let pdf = words::open(&all(&mut *input.data)?)?;
    let mut report = Report {
        pages: Some(pdf.get_pages().len() as u32),
        ..Report::default()
    };
    match hop.to.as_str() {
        ABOUT => {}
        "doc" => {
            let doc = words::read(&pdf, &mut report)?;
            out.file(&names::output(&input.name, "doc"), &doc.write()?)?;
        }
        other => return Err(format!("A PDF can’t become {other} here.").into()),
    }
    Ok(report)
}

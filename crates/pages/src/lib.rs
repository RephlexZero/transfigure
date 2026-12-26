//! Puts the pages of PDFs in another order, together or apart, and makes PDFs
//! smaller. Pages are moved, never drawn.

mod assemble;
mod form;
mod mend;
mod open;
mod outline;
mod squeeze;

use converter::io::{Input, Sink, all, only};
use formats::{
    ABOUT, Code, Fault, Hop, Job, Note, Options, PageRef, PdfPictures, Report, Shape, names,
};
use lopdf::{Document, SaveOptions};

use assemble::Pick;
use open::Source;

pub fn run(inputs: Vec<Input>, hop: &Hop, job: &Job, out: &mut dyn Sink) -> Result<Report, Fault> {
    let mut report = Report::default();
    if hop.to == ABOUT {
        let source = open(only(inputs)?, job, 0, &mut report)?.1;
        report.pages = Some(source.pages.len() as u32);
        return Ok(report);
    }
    if hop.to != "pdf" {
        return Err(format!("A PDF can’t become {} here.", hop.to).into());
    }
    match (inputs.len(), job.options.shape) {
        (1, Shape::EveryPage) => apart(only(inputs)?, job, out, &mut report)?,
        (1, _) => alone(only(inputs)?, job, out, &mut report)?,
        _ => together(inputs, job, out, &mut report)?,
    }
    Ok(report)
}

/// The file's bytes, and what they hold.
fn open(
    mut input: Input,
    job: &Job,
    at: usize,
    report: &mut Report,
) -> Result<(Vec<u8>, Source), Fault> {
    let bytes = all(&mut *input.data)?;
    let mut source = Source::open(&bytes, job.own(at).password.as_deref())?;
    source.signed = form::unsign(&mut source.doc);
    if source.locked {
        report.note(Note::new(Code::PasswordRemoved));
    }
    Ok((bytes, source))
}

fn picks(order: &[PageRef], sources: &[Source]) -> Vec<Pick> {
    if !order.is_empty() {
        let pick = |p: &PageRef| Pick {
            file: p.file as usize,
            page: p.page as usize,
            turn: i64::from(p.turn),
        };
        return order.iter().map(pick).collect();
    }
    let pages = |(file, s): (usize, &Source)| {
        (0..s.pages.len()).map(move |page| Pick {
            file,
            page,
            turn: 0,
        })
    };
    sources.iter().enumerate().flat_map(pages).collect()
}

/// One PDF as another. While no page moves it stays the document it was, with
/// everything that only its own program knows about.
fn alone(input: Input, job: &Job, out: &mut dyn Sink, report: &mut Report) -> Result<(), Fault> {
    let name = input.name.clone();
    let (bytes, source) = open(input, job, 0, report)?;
    let picks = picks(&job.order, std::slice::from_ref(&source));
    let same_pages =
        picks.len() == source.pages.len() && picks.iter().enumerate().all(|(i, p)| p.page == i);
    let signed = source.signed;
    let same = same_pages && picks.iter().all(|p| p.turn == 0) && !source.locked;
    report.pages = Some(picks.len() as u32);

    let doc = if same_pages {
        let mut doc = source.doc;
        for pick in picks.iter().filter(|p| p.turn != 0) {
            open::turn(&mut doc, source.pages[pick.page], pick.turn);
        }
        doc
    } else {
        assemble::assemble(&mut [source], &picks, false, report)?
    };
    let made = fitted(doc, &job.options, out)?;
    // A file that is as small as it gets is better left alone.
    let (made, kept) = match same && made.len() >= bytes.len() {
        true => (bytes, true),
        false => (made, false),
    };
    within(made.len(), &job.options)?;
    report.untouched = kept;
    if kept {
        report.note(Note::new(Code::CopiedExactly));
    } else if signed {
        report.note(Note::new(Code::SignaturesRemoved));
    }
    let moved = !same_pages || picks.iter().any(|p| p.turn != 0);
    let name = match moved {
        true => called(&name, "-edited"),
        false => names::output(&name, "pdf"),
    };
    out.file(&name, &made)
}

/// `report.pdf` as `report-edited.pdf`, so that nobody takes it for the original.
fn called(name: &str, end: &str) -> String {
    let made = names::output(name, "pdf");
    format!("{}{end}.pdf", made.strip_suffix(".pdf").unwrap_or(&made))
}

fn together(
    inputs: Vec<Input>,
    job: &Job,
    out: &mut dyn Sink,
    report: &mut Report,
) -> Result<(), Fault> {
    let name = inputs.first().map_or("pages", |i| &i.name);
    let name = called(name, "-merged");
    let mut sources = Vec::new();
    for (i, input) in inputs.into_iter().enumerate() {
        sources.push(open(input, job, i, report)?.1);
    }
    if sources.iter().any(|s| s.signed) {
        report.note(Note::new(Code::SignaturesRemoved));
    }
    let picks = picks(&job.order, &sources);
    let doc = assemble::assemble(&mut sources, &picks, false, report)?;
    drop(sources);
    report.pages = Some(picks.len() as u32);
    let made = fitted(doc, &job.options, out)?;
    within(made.len(), &job.options)?;
    out.file(&name, &made)
}

fn apart(input: Input, job: &Job, out: &mut dyn Sink, report: &mut Report) -> Result<(), Fault> {
    let name = input.name.clone();
    let (_, source) = open(input, job, 0, report)?;
    let picks = picks(&job.order, std::slice::from_ref(&source));
    if source.signed {
        report.note(Note::new(Code::SignaturesRemoved));
    }
    let digits = source.pages.len().to_string().len();
    let mut sources = [source];
    // What each page loses by standing alone is no news: they were asked for.
    let mut quiet = Report::default();
    for (i, pick) in picks.iter().enumerate() {
        out.step(i as u64, picks.len() as u64);
        let doc = assemble::assemble(&mut sources, &[*pick], true, &mut quiet)?;
        let made = fitted(doc, &job.options, out)?;
        within(made.len(), &job.options)?;
        let label = format!("page {:0digits$}", pick.page + 1);
        out.file(&names::part(&name, &label, "pdf"), &made)?;
    }
    if picks.len() > 1 {
        report.note(Note::new(Code::PagesSplit));
    }
    Ok(())
}

/// The document as a file, with its pictures as they were asked for. A limit
/// makes them coarser, step by step.
fn fitted(doc: Document, options: &Options, out: &mut dyn Sink) -> Result<Vec<u8>, Fault> {
    let limit = options.max_bytes.unwrap_or(u64::MAX);
    if options.pictures == PdfPictures::AsTheyAre && options.max_bytes.is_none() {
        return save(doc);
    }
    let steps = [(150.0, 75), (120.0, 62), (96.0, 50), (72.0, 38)];
    let steps = match options.max_bytes {
        Some(_) => &steps[..],
        None => &steps[..1],
    };
    let mut least = Vec::new();
    let mut doc = Some(doc);
    for (i, (dpi, quality)) in steps.iter().enumerate() {
        out.step(i as u64, steps.len() as u64);
        // Each step starts from the original; the last one can have it.
        let copy = match i + 1 == steps.len() {
            true => doc.take(),
            false => doc.clone(),
        };
        let Some(mut smaller) = copy else { break };
        squeeze::squeeze(&mut smaller, *dpi, *quality);
        least = save(smaller)?;
        if least.len() as u64 <= limit {
            break;
        }
    }
    Ok(least)
}

fn within(size: usize, options: &Options) -> Result<(), Fault> {
    match options.max_bytes {
        Some(limit) if size as u64 > limit => Err(Fault::OverLimit { least: size as u64 }),
        _ => Ok(()),
    }
}

fn save(mut doc: Document) -> Result<Vec<u8>, Fault> {
    doc.prune_objects();
    // Some say a length that was never right, and were read all the same.
    for stream in doc
        .objects
        .values_mut()
        .filter_map(|o| o.as_stream_mut().ok())
    {
        let length = stream.content.len() as i64;
        stream.dict.set("Length", length);
    }
    doc.compress();
    let options = SaveOptions::builder()
        .use_object_streams(true)
        .use_xref_streams(true)
        .compression_level(9)
        .build();
    let mut made = Vec::new();
    doc.save_with_options(&mut made, options)
        .map_err(|_| Fault::Damaged)?;
    Ok(made)
}

//! Runs conversions natively, along the same routes the page uses.

mod route;
mod simple;

pub use route::{Got, convert, direct, engines, run};
pub use simple::{
    Output, Part, convert as convert_first, convert_file, detect_format, get_output_formats,
};

use formats::{Code, Fault, Id, Job, Options, Report, Shape, format};

pub fn has(report: &Report, code: Code) -> bool {
    report.has(code)
}

/// One file in memory, named after its format.
pub fn bytes(data: &[u8], from: &str, to: &str, options: Options) -> Result<Got, Fault> {
    let id = known(from);
    let job = Job {
        options,
        ..Job::default()
    };
    run(vec![(format!("test.{id}"), id, data.to_vec())], to, &job)
}

/// The only file a conversion makes.
pub fn one(data: &[u8], from: &str, to: &str) -> Result<Vec<u8>, Fault> {
    let mut got = bytes(data, from, to, Options::default())?;
    assert_eq!(got.files.len(), 1, "{from} → {to}");
    Ok(got.files.remove(0).1)
}

/// Several files into one.
pub fn together(files: Vec<(&str, &[u8])>, to: &str) -> Result<Got, Fault> {
    let mut job = Job::default();
    job.options.shape = Shape::One;
    let files = files
        .into_iter()
        .map(|(name, data)| {
            let ext = name.rsplit_once('.').map_or(name, |(_, ext)| ext);
            (name.to_string(), known(ext), data.to_vec())
        })
        .collect();
    run(files, to, &job)
}

fn known(ext: &str) -> Id {
    formats::find(ext)
        .or_else(|| format(ext))
        .unwrap_or_else(|| panic!("no format called {ext}"))
        .id
}

//! One file in, by format names alone: enough for most tests.

use formats::{ABOUT, Engine, Id, Job, Kind, Options, Report, find, format, outputs};

use crate::route::{direct, engines, run};

/// What a conversion made, with notes and faults in words.
#[derive(Debug, Default)]
pub struct Output {
    pub files: Vec<Part>,
    pub notes: Vec<String>,
    pub report: Report,
}

#[derive(Debug, Default)]
pub struct Part {
    /// Tells several files from one source apart. Empty when there is one.
    pub label: String,
    pub data: Vec<u8>,
}

/// `config` holds `from`, `to` and any of the page's options, as JSON.
pub fn convert_file(input: &[u8], config: &str) -> Result<Output, String> {
    let config: serde_json::Value =
        serde_json::from_str(config).map_err(|e| format!("Invalid config: {e}"))?;
    let name = |key: &str| config[key].as_str().unwrap_or_default().to_lowercase();
    let (from, to) = (name("from"), name("to"));
    let from = id(&from).ok_or_else(|| format!("Unsupported conversion: {from} → {to}"))?;
    let to = id(&to).unwrap_or(&to);
    let options: Options = serde_json::from_value(config.clone()).map_err(|e| e.to_string())?;
    let job = Job {
        options,
        ..Job::default()
    };
    let file = (format!("test.{from}"), from, input.to_vec());
    // The page doesn't offer to read and rewrite the same format, but the
    // engines can, and it shows what they keep.
    let same = format(from).and_then(|f| match f.kind {
        Kind::Audio => Some(Engine::Audio),
        Kind::Table | Kind::Data => Some(Engine::Data),
        Kind::Document if from != "pdf" => Some(Engine::Doc),
        _ => None,
    });
    let got = match same.filter(|_| from == to) {
        Some(engine) => direct(engine, file, to, &job),
        None => run(vec![file], to, &job),
    }
    .map_err(|fault| fault.words())?;
    let files = got
        .files
        .into_iter()
        .map(|(name, data)| Part {
            label: name
                .strip_suffix(&format!(".{to}"))
                .and_then(|stem| stem.strip_prefix("test - "))
                .unwrap_or_default()
                .to_string(),
            data,
        })
        .collect();
    Ok(Output {
        files,
        notes: got.report.notes.iter().map(|n| n.words()).collect(),
        report: got.report,
    })
}

/// The first file it made.
pub fn convert(input: &[u8], config: &str) -> Result<Vec<u8>, String> {
    let first = convert_file(input, config)?.files.into_iter().next();
    first
        .map(|f| f.data)
        .ok_or_else(|| "no file was made".into())
}

pub fn detect_format(name: &str) -> Option<String> {
    let (_, ext) = name.rsplit_once('.')?;
    find(ext).map(|f| f.id.to_string())
}

pub fn get_output_formats(ext: &str) -> Vec<Id> {
    match id(ext) {
        Some(id) => outputs(id, &engines()),
        None => outputs("", &engines()),
    }
}

fn id(ext: &str) -> Option<Id> {
    match ext {
        ABOUT => Some(ABOUT),
        ext => find(ext).map(|f| f.id),
    }
}

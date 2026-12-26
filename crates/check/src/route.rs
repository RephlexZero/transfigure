//! What the worker does, without a browser: follow a route, hand each
//! engine's output to the next, and join their reports.

use std::path::Path;

use converter::io::{Files, Input};
use formats::{
    Code, Engine, Engines, Fault, Hop, Id, Job, Report, detour, names::beside, route, sniff,
};

#[derive(Debug)]
pub struct Got {
    pub files: Vec<(String, Vec<u8>)>,
    pub report: Report,
}

/// Every engine that runs without a browser.
pub fn engines() -> Engines {
    [
        Engine::Image,
        Engine::Heic,
        Engine::Webp,
        Engine::Avif,
        Engine::Svg,
        Engine::Audio,
        Engine::Doc,
        Engine::Pdf,
        Engine::Paper,
        Engine::Pages,
        Engine::Data,
        Engine::Archive,
    ]
    .into_iter()
    .collect()
}

/// Converts files by path, told apart by their contents as on the page.
pub fn convert(fixtures: &[&str], to: &str, job: Job) -> Result<Got, Fault> {
    let files = fixtures
        .iter()
        .map(|path| {
            let data = std::fs::read(path).unwrap_or_else(|e| panic!("{path}: {e}"));
            let name = Path::new(path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let seen = sniff(
                &data[..data.len().min(formats::HEAD)],
                &data[data.len().saturating_sub(formats::TAIL)..],
                &name,
            );
            match (seen.id, seen.refuse) {
                (Some(id), _) => Ok((name, id, data)),
                (None, Some(what)) => Err(Fault::refused(what)),
                _ => Err(Fault::from("This kind of file isn’t known.")),
            }
        })
        .collect::<Result<Vec<_>, _>>()?;
    run(files, to, &job)
}

pub fn run(files: Vec<(String, Id, Vec<u8>)>, to: &str, job: &Job) -> Result<Got, Fault> {
    let have = engines();
    let from: Vec<Id> = files.iter().map(|(_, id, _)| *id).collect();
    let mut way = route(&from, to, job, &have).ok_or_else(|| {
        Fault::from(format!(
            "Unsupported conversion: {} → {to}",
            from.join(", ")
        ))
    })?;
    let originals: Vec<String> = files.iter().map(|(name, ..)| name.clone()).collect();
    let mut report = Report::default();
    let mut results: Vec<(String, String, Vec<u8>)> = Vec::new();
    for (at, (name, id, data)) in files.into_iter().enumerate() {
        let own = Job {
            own: vec![job.own(at)],
            ..job.clone()
        };
        let start = (name, id.to_string(), data);
        // A second copy only when there may be another way round.
        let unsure = Fault::Elsewhere {
            why: Code::DrawnByFallback,
        };
        let again = detour(&way, at, &unsure, &have).map(|_| start.clone());
        let done = match (follow(&way.each[at], start, &own), again) {
            (Err(fault), Some(start)) => match detour(&way, at, &fault, &have) {
                Some(other) => {
                    way = other;
                    follow(&way.each[at], start, &own)
                }
                None => Err(fault),
            },
            (done, _) => done,
        };
        let (made, said) = done?;
        report = report.then(said);
        results.extend(made);
    }
    if let Some(all) = &way.all {
        let inputs = results
            .drain(..)
            .map(|(name, id, data)| Input::new(name, id, data))
            .collect();
        let (made, said) = step(inputs, all, job)?;
        report = report.then(said);
        results = made;
    }
    Ok(Got {
        files: results
            .into_iter()
            .map(|(name, _, data)| (originals.iter().fold(name, |n, o| beside(n, o)), data))
            .collect(),
        report,
    })
}

/// One engine on its own, whatever the routes say.
pub fn direct(
    engine: Engine,
    file: (String, Id, Vec<u8>),
    to: &str,
    job: &Job,
) -> Result<Got, Fault> {
    let hop = Hop {
        engine,
        from: file.1.into(),
        to: to.into(),
    };
    let (made, report) = step(vec![Input::new(file.0, file.1, file.2)], &hop, job)?;
    Ok(Got {
        files: made.into_iter().map(|(n, _, data)| (n, data)).collect(),
        report,
    })
}

type Made = Vec<(String, String, Vec<u8>)>;

fn follow(
    hops: &[Hop],
    start: (String, String, Vec<u8>),
    job: &Job,
) -> Result<(Made, Report), Fault> {
    let Some((hop, rest)) = hops.split_first() else {
        return Ok((vec![start], Report::default()));
    };
    let (name, id, data) = start;
    // Only documents ask for fonts, and nothing else has to be kept for it.
    let again = matches!(hop.engine, Engine::Pdf | Engine::Paper).then(|| data.clone());
    let made = step(vec![Input::new(&*name, &*id, data)], hop, job);
    let (made, mut report) = match (made, again) {
        // What the page does when a document needs more fonts.
        (Err(Fault::Needs { packs }), Some(data)) => {
            provide(&packs);
            return follow(hops, (name, id, data), job);
        }
        (done, _) => done?,
    };
    let mut results = Vec::new();
    for file in made {
        let (last, said) = follow(rest, file, job)?;
        report = report.then(said);
        results.extend(last);
    }
    Ok((results, report))
}

fn provide(names: &[String]) {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    for name in names {
        // Tests share them, so another may have brought it already.
        if converter::packs::get(name).is_ok() {
            continue;
        }
        let file = ["ttf", "otf"]
            .iter()
            .find_map(|ext| std::fs::read(folder.join(format!("{name}.{ext}"))).ok());
        converter::packs::provide(name, file.unwrap_or_else(|| panic!("no pack {name}")));
    }
}

fn step(inputs: Vec<Input>, hop: &Hop, job: &Job) -> Result<(Made, Report), Fault> {
    let mut out = Files::default();
    let report = match hop.engine {
        Engine::Paper => paper::run(inputs, hop, job, &mut out)?,
        Engine::Pages => pages::run(inputs, hop, job, &mut out)?,
        _ => converter::run(inputs, hop, job, &mut out)?,
    };
    let made = out
        .files
        .into_iter()
        .map(|(name, data)| (name, hop.to.clone(), data))
        .collect();
    Ok((made, report))
}

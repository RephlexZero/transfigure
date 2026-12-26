//! The one interface every engine has in the browser. Each engine is this
//! crate built with a different feature.

mod port;

use converter::io::{Input, Sink};
#[cfg(any(feature = "paper", feature = "pages"))]
use formats::Engine;
use formats::{Fault, Hop, Job, Report};
use wasm_bindgen::prelude::*;

use port::{FromPage, Port, ToPage};

/// Converts one file, or several into one. `files` lists the names and formats
/// of what the port holds. Gives a report, or a fault, as JSON.
#[wasm_bindgen]
pub fn run(port: Port, files: &str, hop: &str, job: &str) -> Result<String, String> {
    convert(port, files, hop, job)
        .and_then(|report| serde_json::to_string(&report).map_err(internal))
        .map_err(|fault| {
            serde_json::to_string(&fault).unwrap_or_else(|_| r#"{"fault":"Damaged"}"#.into())
        })
}

/// Hands over a font or another file that a run said it `Needs`.
#[wasm_bindgen]
pub fn provide(name: &str, bytes: Vec<u8>) {
    converter::packs::provide(name, bytes);
}

#[derive(serde::Deserialize)]
struct About {
    name: String,
    id: String,
}

fn internal(e: serde_json::Error) -> Fault {
    format!("The page and its engine don’t match ({e}). Reload the page.").into()
}

fn convert(port: Port, files: &str, hop: &str, job: &str) -> Result<Report, Fault> {
    let files: Vec<About> = serde_json::from_str(files).map_err(internal)?;
    let hop: Hop = serde_json::from_str(hop).map_err(internal)?;
    let job: Job = serde_json::from_str(job).map_err(internal)?;
    let port = port::share(port);
    let inputs = files
        .into_iter()
        .enumerate()
        .map(|(i, about)| {
            Ok(Input {
                name: about.name,
                id: about.id,
                data: Box::new(FromPage::open(port.clone(), i as u32)?),
            })
        })
        .collect::<Result<_, Fault>>()?;
    let mut out = ToPage::new(port);
    let report = dispatch(inputs, &hop, &job, &mut out)?;
    out.flush()?;
    Ok(report)
}

fn dispatch(inputs: Vec<Input>, hop: &Hop, job: &Job, out: &mut dyn Sink) -> Result<Report, Fault> {
    match hop.engine {
        #[cfg(feature = "paper")]
        Engine::Paper => paper::run(inputs, hop, job, out),
        #[cfg(feature = "pages")]
        Engine::Pages => pages::run(inputs, hop, job, out),
        _ => converter::run(inputs, hop, job, out),
    }
}

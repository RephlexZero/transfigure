//! The JavaScript that only the build with video has, packed with the library
//! that reads and writes the containers.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use serde_json::Value;

use crate::Outcome;

const LIBRARY: &str = "node_modules/mediabunny";

fn pack(name: &str, more: &[String]) -> Outcome<PathBuf> {
    let out = PathBuf::from("target/video").join(format!("{name}.js"));
    let done = Command::new("node_modules/.bin/esbuild")
        .arg(format!("crates/media/js/{name}.js"))
        .args(["--bundle", "--minify", "--format=esm", "--target=es2022"])
        .args(["--legal-comments=eof", "--log-level=warning"])
        .arg(format!("--outfile={}", out.display()))
        .args(more)
        .status()
        .map_err(|e| format!("esbuild: {e}. Run npm ci first."))?;
    match done.success() {
        true => Ok(out),
        false => Err(format!("{name}.js was not packed").into()),
    }
}

/// The media engine comes with its library; the others are as they were made.
pub fn bundled(module: &str, glue: PathBuf) -> Outcome<PathBuf> {
    match module {
        "media" => pack(
            module,
            &[format!(
                "--alias:glue={}",
                fs::canonicalize(glue)?.display()
            )],
        ),
        _ => Ok(glue),
    }
}

pub fn films() -> Outcome<PathBuf> {
    pack("films", &[])
}

/// What it is and where its source is, and its terms.
pub fn notice() -> Outcome<(String, String)> {
    let about = fs::read_to_string(format!("{LIBRARY}/package.json"))?;
    let about: Value = serde_json::from_str(&about)?;
    let get = |key: &str| about[key].as_str().unwrap_or_default();
    let line = format!(
        "mediabunny {0}: {1}. https://github.com/Vanilagy/mediabunny/tree/v{0}",
        get("version"),
        get("license")
    );
    Ok((line, fs::read_to_string(format!("{LIBRARY}/LICENSE"))?))
}

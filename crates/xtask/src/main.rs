//! Builds the site: `cargo xtask build`. With `--only image,webp` the other
//! engines are taken from the last build, however old they are.

mod engines;
mod licences;
mod site;

use std::error::Error;
use std::path::PathBuf;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

fn main() -> Outcome {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::env::set_current_dir(root())?;
    let after = |flag: &str| {
        let at = args.iter().position(|a| a == flag)?;
        args.get(at + 1).cloned()
    };
    match args.first().map(String::as_str) {
        Some("build") => {
            let only = after("--only").map(|names| names.split(',').map(String::from).collect());
            let dist = after("--out").unwrap_or_else(|| "dist".into());
            site::build(dist.as_ref(), only)
        }
        Some("sizes") => site::sizes(after("--of").unwrap_or_else(|| "dist".into()).as_ref()),
        _ => Err("usage: cargo xtask build [--only image,webp] [--out dist] | sizes".into()),
    }
}

fn root() -> PathBuf {
    let mut here = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    here.pop();
    here.pop();
    here
}

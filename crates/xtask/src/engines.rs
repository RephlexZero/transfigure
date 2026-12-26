//! One WASM module for the page and one for each engine. A finished module is
//! kept under a hash of everything that went into it, in one folder for all
//! worktrees, because each takes minutes to build.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest, Sha256};
use wasm_bindgen_cli_support::Bindgen;

use crate::Outcome;

pub struct Module {
    pub name: &'static str,
    package: &'static str,
    opt: &'static str,
    simd: bool,
    /// Folders only this module is made of, besides what all of them share.
    own: &'static [&'static str],
}

const APP: Module = Module {
    name: "app",
    package: "transfigure-app",
    opt: "z",
    simd: false,
    own: &["crates/app/src", "crates/app/Cargo.toml"],
};

const fn engine(
    name: &'static str,
    opt: &'static str,
    simd: bool,
    own: &'static [&'static str],
) -> Module {
    Module {
        name,
        package: "engine",
        opt,
        simd,
        own,
    }
}

const PICTURES: &[&str] = &["crates/converter/src/image"];

pub const ENGINES: &[Module] = &[
    engine("image", "3", true, PICTURES),
    engine("heic", "3", true, PICTURES),
    engine("webp", "3", true, PICTURES),
    engine("avif", "3", true, PICTURES),
    engine("svg", "z", false, PICTURES),
    engine(
        "audio",
        "3",
        true,
        &["crates/converter/src/audio", "vendor"],
    ),
    engine("doc", "z", false, &["crates/converter/src/doc"]),
    engine(
        "pdf",
        "z",
        false,
        &["crates/converter/src/pdf", "crates/converter/src/doc"],
    ),
    engine("paper", "3", true, &["crates/paper"]),
    engine("pages", "s", true, &["crates/pages"]),
    engine(
        "data",
        "s",
        true,
        &["crates/converter/src/table", "crates/converter/src/data"],
    ),
    engine("archive", "z", false, &["crates/converter/src/archive"]),
    #[cfg(feature = "video")]
    Module {
        name: "media",
        package: "media",
        opt: "3",
        simd: true,
        own: &["crates/media/src", "crates/media/Cargo.toml"],
    },
];

/// What every module is made of. The app needs only some of it, but it is
/// quick to build.
const SHARED: &[&str] = &[
    "Cargo.lock",
    "Cargo.toml",
    ".cargo/config.toml",
    "rust-toolchain.toml",
    "crates/formats/src",
    "crates/engine/src",
    "crates/engine/Cargo.toml",
    "crates/converter/Cargo.toml",
    "crates/converter/src/doc/model.rs",
    "crates/converter/src/table/model.rs",
];

/// A folder holding `<name>.js` and `<name>_bg.wasm`.
pub struct Built {
    pub name: &'static str,
    pub folder: PathBuf,
}

pub fn all(only: Option<&[String]>) -> Outcome<Vec<Built>> {
    std::iter::once(&APP)
        .chain(ENGINES)
        .map(|module| {
            let wanted = only.is_none_or(|names| names.iter().any(|n| n == module.name));
            module.build(wanted || module.name == APP.name)
        })
        .collect()
}

fn cache() -> Outcome<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|h| h.join(".cache")))
        .ok_or("no folder to cache engines in")?;
    Ok(base.join("transfigure-engines"))
}

/// With `NAMES=1` in the environment functions keep their names, so that a
/// stack trace from the browser can be read.
fn names() -> bool {
    std::env::var_os("NAMES").is_some()
}

impl Module {
    fn build(&self, fresh: bool) -> Outcome<Built> {
        let cache = cache()?;
        let latest = cache.join(format!("{}-latest", self.name));
        let folder = cache.join(format!("{}-{}", self.name, &self.fingerprint()?[..24]));
        let done = |folder| {
            Ok(Built {
                name: self.name,
                folder,
            })
        };
        if !fresh && let Ok(last) = fs::read_to_string(&latest) {
            return done(cache.join(last));
        }
        if !folder.join("done").exists() {
            println!("building {}", self.name);
            self.compile(&folder)?;
            fs::write(folder.join("done"), "")?;
        }
        let name = folder.file_name().ok_or("no folder name")?;
        fs::write(latest, name.to_string_lossy().as_bytes())?;
        done(folder)
    }

    /// Everyone waits for the app, so it leaves out the words that panics have
    /// for programmers: about 25 KB of 340. That takes a standard library
    /// built the same way, which the pinned toolchain can do when asked to.
    /// `NAMES=1` brings the words back.
    fn lean(&self) -> bool {
        self.name == APP.name && !names()
    }

    fn flags(&self) -> Vec<&'static str> {
        let mut flags = vec!["--cfg", "getrandom_backend=\"wasm_js\""];
        if self.simd {
            flags.extend(["-C", "target-feature=+simd128"]);
        }
        if self.lean() {
            flags.extend(["-Zunstable-options", "-Cpanic=immediate-abort"]);
            flags.push("-Zlocation-detail=none");
        }
        flags
    }

    /// The cargo feature it is built with.
    pub fn feature(&self) -> Option<&'static str> {
        match self.package {
            "engine" => Some(self.name),
            "transfigure-app" if cfg!(feature = "video") => Some("video"),
            _ => None,
        }
    }

    fn compile(&self, folder: &Path) -> Outcome {
        let opt = match self.opt {
            "s" | "z" => format!("\"{}\"", self.opt),
            number => number.into(),
        };
        let mut cargo = Command::new(env!("CARGO"));
        cargo
            .args(["build", "--release", "--locked", "--quiet"])
            .args(["--target", "wasm32-unknown-unknown"])
            .args(["--package", self.package])
            .arg("--config")
            .arg(format!("profile.release.opt-level={opt}"))
            .arg("--config")
            .arg(format!("profile.release.strip={}", !names()))
            .env("CARGO_ENCODED_RUSTFLAGS", self.flags().join("\u{1f}"));
        if let Some(feature) = self.feature() {
            cargo.args(["--features", feature]);
        }
        if self.lean() {
            cargo
                .args(["-Zbuild-std=std,panic_abort"])
                .args(["-Zbuild-std-features=optimize_for_size"])
                .env("RUSTC_BOOTSTRAP", "1");
        }
        if !cargo.status()?.success() {
            return Err(format!("{} did not build", self.name).into());
        }
        let target = std::env::var("CARGO_TARGET_DIR").unwrap_or_else(|_| "target".into());
        let wasm = Path::new(&target)
            .join("wasm32-unknown-unknown/release")
            .join(format!("{}.wasm", self.package));
        fs::create_dir_all(folder)?;
        Bindgen::new()
            .input_path(wasm)
            .web(true)?
            .typescript(false)
            .omit_default_module_path(true)
            .remove_name_section(!names())
            .remove_producers_section(true)
            .out_name(self.name)
            .generate(folder)?;
        Ok(())
    }

    fn fingerprint(&self) -> Outcome<String> {
        let mut hash = Sha256::new();
        hash.update(format!(
            "{} {} {:?} {}{}",
            self.name,
            self.opt,
            self.flags(),
            names(),
            self.feature()
                .filter(|f| *f != self.name)
                .unwrap_or_default()
        ));
        let rustc = Command::new("rustc").arg("-vV").output()?;
        hash.update(rustc.stdout);
        let mut files = Vec::new();
        for place in SHARED.iter().chain(self.own) {
            list(Path::new(place), &mut files)?;
        }
        // Loose files are shared by every engine; the folders belong to one.
        for entry in fs::read_dir("crates/converter/src")? {
            let path = entry?.path();
            if path.is_file() {
                files.push(path);
            }
        }
        files.sort();
        for file in files {
            hash.update(file.to_string_lossy().as_bytes());
            hash.update(Sha256::digest(fs::read(&file)?));
        }
        Ok(format!("{:x}", hash.finalize()))
    }
}

pub fn list(place: &Path, files: &mut Vec<PathBuf>) -> Outcome {
    if place.is_file() {
        files.push(place.into());
    } else if place.is_dir() {
        for entry in fs::read_dir(place)? {
            list(&entry?.path(), files)?;
        }
    }
    Ok(())
}

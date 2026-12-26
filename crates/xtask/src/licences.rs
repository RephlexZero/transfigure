//! Writes down whose work is inside the site and on what terms, from the
//! packages it was made of.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::Path;
use std::process::Command;

use serde_json::Value;

use crate::Outcome;

const INTRO: &str = "Transfigure is free software under the AGPL-3.0-only licence.
Its source, and its changes to anyone else's, are at
https://github.com/RephlexZero/transfigure

This software is based in part on the work of the Independent JPEG Group.

It is built with the work of these projects:

";

/// The packages that end up on a page.
const ROOTS: &[&str] = &[
    "transfigure-app",
    "engine",
    #[cfg(feature = "video")]
    "media",
];

const NOTICES: &[&str] = &["licence", "license", "copying", "notice", "copyright"];

pub fn text(dist: &Path) -> Outcome<String> {
    let mut lines = BTreeSet::new();
    let own = same(&fs::read_to_string("LICENSE")?);
    let mut texts: BTreeMap<String, Terms> = BTreeMap::new();
    let mut add = |text: String, whose: String| {
        let terms = texts.entry(same(&text)).or_default();
        terms.add(&text, whose);
    };

    for package in packages()? {
        let get = |key: &str| package[key].as_str().unwrap_or_default();
        let name = format!("{} {}", get("name"), get("version"));
        let from = match get("repository") {
            "" => format!("https://crates.io/crates/{}", get("name")),
            url => url.to_string(),
        };
        let terms = package["license"]
            .as_str()
            .unwrap_or("see its licence file");
        lines.insert(format!("{name}: {terms}. {from}"));
        let folder = Path::new(get("manifest_path"))
            .parent()
            .ok_or("no folder")?;
        for entry in fs::read_dir(folder)? {
            let path = entry?.path();
            let file = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase();
            if path.is_file()
                && NOTICES.iter().any(|n| file.starts_with(n))
                && let Ok(text) = fs::read_to_string(&path)
            {
                add(text, name.clone());
            }
        }
    }
    for folder in [
        dist.join("fonts"),
        "crates/app/styles".into(),
        "packs".into(),
    ] {
        for entry in fs::read_dir(folder)? {
            let path = entry?.path();
            let file = path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            if let Some(whose) = file.strip_prefix("LICENSE-") {
                add(fs::read_to_string(&path)?, whose.to_string());
            }
        }
    }
    #[cfg(feature = "video")]
    {
        let (line, terms) = crate::video::notice()?;
        lines.insert(line);
        add(terms, "mediabunny".into());
    }
    texts.remove(&own);

    let rule = format!("\n\n{}\n\n", "=".repeat(72));
    let mut parts: Vec<String> = texts.into_values().map(|terms| terms.written()).collect();
    parts.sort();
    let lines: Vec<String> = lines.into_iter().collect();
    parts.insert(0, format!("{INTRO}{}", lines.join("\n")));
    Ok(parts.join(&rule) + "\n")
}

/// One licence text, with everyone who uses it and every line that says whose
/// the work is.
#[derive(Default)]
struct Terms {
    text: String,
    names: BTreeSet<String>,
    credits: BTreeSet<String>,
}

impl Terms {
    fn add(&mut self, text: &str, whose: String) {
        let text = text.replace('\r', "");
        self.names.insert(whose);
        self.credits.extend(
            text.lines()
                .map(str::trim)
                .filter(|l| credit(l))
                .map(String::from),
        );
        if self.text.is_empty() {
            let rest: Vec<&str> = text.lines().filter(|l| !credit(l.trim())).collect();
            self.text = rest.join("\n").trim().to_string();
        }
    }

    fn written(&self) -> String {
        let list = |all: &BTreeSet<String>, by: &str| {
            let all: Vec<&str> = all.iter().map(String::as_str).collect();
            all.join(by)
        };
        let credits = match self.credits.is_empty() {
            true => String::new(),
            false => list(&self.credits, "\n") + "\n\n",
        };
        format!("{}\n\n{credits}{}", list(&self.names, ", "), self.text)
    }
}

/// `Copyright (c) 2019 Someone`, and not `copyright notice, this list of`.
fn credit(line: &str) -> bool {
    let line = line.to_lowercase();
    let year = line.split(|c: char| !c.is_ascii_digit());
    line.strip_prefix("copyright").is_some_and(|rest| {
        rest.contains("(c)")
            || rest.contains('©')
            || year
                .into_iter()
                .any(|n| n.len() == 4 && (n.starts_with("19") || n.starts_with("20")))
    })
}

/// What two copies of a licence have in common, however they are laid out and
/// whoever they name. The Apache licence ends with advice on how to use it,
/// which is not part of the terms.
fn same(text: &str) -> String {
    let words: Vec<String> = text
        .lines()
        .filter(|l| !credit(l.trim()))
        .flat_map(|l| l.split(|c: char| !c.is_alphanumeric()))
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    let words = words.join(" ");
    const END: &str = "end of terms and conditions";
    match words.split_once(END) {
        Some((terms, advice))
            if terms.starts_with("apache license version 2 0") && advice.len() < 1500 =>
        {
            terms.to_string()
        }
        _ => words,
    }
}

/// Everything compiled into the app or an engine, without what only runs
/// while building.
fn packages() -> Outcome<Vec<Value>> {
    let features: Vec<String> = crate::engines::ENGINES
        .iter()
        .filter_map(|e| Some(format!("engine/{}", e.feature()?)))
        .collect();
    let output = Command::new(env!("CARGO"))
        .args(["metadata", "--format-version", "1", "--locked"])
        .args(["--filter-platform", "wasm32-unknown-unknown"])
        .args(["--features", &features.join(",")])
        .output()?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned().into());
    }
    let meta: Value = serde_json::from_slice(&output.stdout)?;
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let id = |v: &Value| v["id"].as_str().unwrap_or_default().to_string();
    let packages: HashMap<String, Value> = list(&meta["packages"])
        .into_iter()
        .map(|p| (id(&p), p))
        .collect();
    let nodes: HashMap<String, Value> = list(&meta["resolve"]["nodes"])
        .into_iter()
        .map(|n| (id(&n), n))
        .collect();
    let ours: Vec<Value> = list(&meta["workspace_members"]);

    let mut queue: Vec<String> = packages
        .values()
        .filter(|p| p["name"].as_str().is_some_and(|n| ROOTS.contains(&n)))
        .filter(|p| ours.contains(&p["id"]))
        .map(id)
        .collect();
    let mut used = BTreeSet::new();
    while let Some(next) = queue.pop() {
        let macros = list(&packages[&next]["targets"])
            .iter()
            .any(|t| list(&t["kind"]).iter().any(|k| k == "proc-macro"));
        if macros || !used.insert(next.clone()) {
            continue;
        }
        for dep in list(&nodes[&next]["deps"]) {
            if list(&dep["dep_kinds"]).iter().any(|k| k["kind"].is_null()) {
                queue.push(dep["pkg"].as_str().unwrap_or_default().to_string());
            }
        }
    }
    Ok(used
        .iter()
        .map(|id| packages[id].clone())
        .filter(|p| !ours.contains(&p["id"]))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIT: &str = "MIT License\n\nCopyright (c) 2019 Ann\n\nPermission is granted, if the above\ncopyright notice is kept.";

    #[test]
    fn one_text_for_many_and_no_name_lost() {
        let other = MIT.replace("2019 Ann", "2024 Bob").replace("\n", "\r\n ");
        assert_eq!(same(MIT), same(&other));
        assert_ne!(same(MIT), same(&MIT.replace("granted", "refused")));
        let mut terms = Terms::default();
        terms.add(MIT, "a 1".into());
        terms.add(&other, "b 2".into());
        assert_eq!(
            terms.written(),
            "a 1, b 2\n\nCopyright (c) 2019 Ann\nCopyright (c) 2024 Bob\n\nMIT License\n\n\n\
             Permission is granted, if the above\ncopyright notice is kept."
        );
    }

    #[test]
    fn the_advice_after_the_apache_terms_does_not_matter() {
        let terms = "Apache License\nVersion 2.0\nDo this.\nEND OF TERMS AND CONDITIONS\n";
        let more = format!("{terms}APPENDIX: How to\nCopyright 2020 Cee\n");
        assert_eq!(same(terms), same(&more));
        assert!(credit("Copyright 2020 Cee"));
        assert_ne!(
            same(terms),
            same(&format!("{terms}{}", "More terms. ".repeat(200)))
        );
    }
}

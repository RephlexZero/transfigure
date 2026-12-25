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

const NOTICES: &[&str] = &["licence", "license", "copying", "notice", "copyright"];

pub fn text(dist: &Path) -> Outcome<String> {
    let mut lines = BTreeSet::new();
    let mut texts: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut add = |text: String, whose: String| {
        texts.entry(clean(&text)).or_default().insert(whose);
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
    texts.remove(&clean(&fs::read_to_string("LICENSE")?));

    let rule = format!("\n\n{}\n\n", "=".repeat(72));
    let mut parts: Vec<String> = texts
        .into_iter()
        .map(|(text, names)| {
            let names: Vec<String> = names.into_iter().collect();
            format!("{}\n\n{text}", names.join(", "))
        })
        .collect();
    parts.sort();
    let lines: Vec<String> = lines.into_iter().collect();
    parts.insert(0, format!("{INTRO}{}", lines.join("\n")));
    Ok(parts.join(&rule) + "\n")
}

fn clean(text: &str) -> String {
    text.replace('\r', "").trim().to_string()
}

/// Everything compiled into the app or an engine, without what only runs
/// while building.
fn packages() -> Outcome<Vec<Value>> {
    let features: Vec<String> = crate::engines::ENGINES
        .iter()
        .map(|e| format!("engine/{}", e.name))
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
        .filter(|p| matches!(p["name"].as_str(), Some("transfigure-app" | "engine")))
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

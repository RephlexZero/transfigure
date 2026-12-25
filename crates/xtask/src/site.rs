//! Puts `dist/` together. Every file whose name holds a hash of its contents
//! is in `/a/`, and nothing else is.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{Outcome, engines, licences};

const SCRIPTS: &[&str] = &["port", "pixels", "sound", "worker", "page"];
const STYLES: &[&str] = &["reset", "app"];

/// Files that are served but not needed to open the page without a connection.
const NOT_KEPT: &[&str] = &[
    "/404.html",
    "/_headers",
    "/licences.txt",
    "/llms.txt",
    "/og.png",
    "/robots.txt",
    "/sitemap.xml",
    "/sw.js",
    "/worker.js",
];

/// The fonts that most PDFs need.
const USUAL: &[&str] = &["LiberationSans-Regular", "LiberationSans-Bold"];

/// The host refuses files above 25 MiB; ours stay well below.
const LARGEST: u64 = 20 << 20;

fn hash(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))[..16].to_string()
}

struct Hashed<'a> {
    dist: &'a Path,
}

impl Hashed<'_> {
    fn add(&self, name: &str, ext: &str, data: &[u8]) -> Outcome<String> {
        let url = format!("/a/{name}-{}.{ext}", hash(data));
        fs::write(self.dist.join(&url[1..]), data)?;
        Ok(url)
    }
}

fn edit(text: &str, from: &str, to: &str) -> Outcome<String> {
    if !text.contains(from) {
        return Err(format!("nothing says {from}").into());
    }
    Ok(text.replacen(from, to, 1))
}

pub fn build(dist: &Path, only: Option<Vec<String>>) -> Outcome {
    let built = engines::all(only.as_deref())?;

    if dist.exists() {
        fs::remove_dir_all(dist)?;
    }
    fs::create_dir_all(dist.join("a"))?;
    copy(Path::new("crates/app/static"), dist)?;
    let a = Hashed { dist };

    let mut modules = BTreeMap::new();
    for module in &built {
        let wasm = fs::read(module.folder.join(format!("{}_bg.wasm", module.name)))?;
        let js = fs::read(module.folder.join(format!("{}.js", module.name)))?;
        let bytes = wasm.len();
        modules.insert(
            module.name,
            json!({
                "js": a.add(module.name, "js", &js)?,
                "wasm": a.add(module.name, "wasm", &wasm)?,
                "bytes": bytes,
            }),
        );
    }
    let app = modules.remove("app").ok_or("the app was not built")?;

    // A script names the ones before it, so each can carry their hashes.
    let mut scripts: Vec<(String, String)> = Vec::new();
    for name in SCRIPTS {
        let mut code = fs::read_to_string(format!("crates/app/js/{name}.js"))?;
        for (before, url) in &scripts {
            code = code.replace(&format!("\"./{before}.js\""), &format!("\"{url}\""));
        }
        if code.contains("from \"./") {
            return Err(format!("{name}.js imports a script that comes after it").into());
        }
        scripts.push((name.to_string(), a.add(name, "js", code.as_bytes())?));
    }
    let script = |name: &str| scripts.iter().find(|(n, _)| n == name).map(|(_, url)| url);

    let mut css = String::new();
    for name in STYLES {
        css += &squeezed(&fs::read_to_string(format!(
            "crates/app/styles/{name}.css"
        ))?);
    }
    let css = a.add("style", "css", css.as_bytes())?;

    let mut packs = BTreeMap::new();
    for entry in fs::read_dir("packs")? {
        let path = entry?.path();
        let part =
            |p: Option<&std::ffi::OsStr>| p.unwrap_or_default().to_string_lossy().into_owned();
        let (name, ext) = (part(path.file_stem()), part(path.extension()));
        if matches!(ext.as_str(), "ttf" | "otf") {
            let data = fs::read(&path)?;
            let url = a.add(&name, &ext, &data)?;
            packs.insert(name, json!({ "url": url, "bytes": data.len() }));
        }
    }

    let mut manifest = json!({
        "app": app,
        "worker": script("worker"),
        "engines": modules,
        "packs": packs,
    });
    let build = hash(manifest.to_string().as_bytes());
    manifest["build"] = build.into();

    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let mut head = vec![
        format!(r#"<link rel="stylesheet" href="{css}" />"#),
        format!(
            r#"<link rel="modulepreload" href="{}" />"#,
            text(&app["js"])
        ),
        format!(
            r#"<link rel="preload" href="{}" as="fetch" type="application/wasm" crossorigin />"#,
            text(&app["wasm"])
        ),
    ];
    for (name, url) in &scripts {
        if name != "page" && name != "worker" {
            head.push(format!(r#"<link rel="modulepreload" href="{url}" />"#));
        }
    }
    head.push(format!(
        r#"<script type="application/json" id="manifest">{manifest}</script>"#
    ));
    head.push(format!(
        r#"<script type="module" src="{}"></script>"#,
        script("page").ok_or("there is no page.js")?
    ));
    let html = fs::read_to_string("crates/app/index.html")?;
    let html = edit(&html, "<!-- build -->", &head.join("\n    "))?;
    fs::write(dist.join("index.html"), &html)?;

    fs::write(dist.join("licences.txt"), licences::text(dist)?)?;
    offline(dist, &html, &manifest)?;
    check(dist)?;
    sizes(dist)
}

/// Tells the service worker what makes up this build.
fn offline(dist: &Path, html: &str, manifest: &Value) -> Outcome {
    let mut files = Vec::new();
    engines::list(dist, &mut files)?;
    let mut urls: Vec<String> = files
        .iter()
        .filter_map(|f| f.strip_prefix(dist).ok())
        .map(|f| format!("/{}", f.to_string_lossy().replace('\\', "/")))
        .filter(|f| !NOT_KEPT.contains(&f.as_str()) && !f.contains("/LICENSE"))
        .collect();
    urls.sort();
    let engines: Vec<&str> = manifest["engines"]
        .as_object()
        .into_iter()
        .flat_map(|e| e.values())
        .flat_map(|e| [e["js"].as_str(), e["wasm"].as_str()])
        .flatten()
        .collect();
    let (fonts, urls): (Vec<_>, Vec<_>) = urls
        .into_iter()
        .filter(|f| f != "/index.html")
        .partition(|f| f.ends_with(".ttf") || f.ends_with(".otf"));
    let (mut more, mut first): (Vec<_>, Vec<_>) = urls
        .into_iter()
        .partition(|f| engines.contains(&f.as_str()));
    // Enough to write an ordinary PDF without a connection.
    let (usual, rare): (Vec<_>, Vec<_>) = fonts.into_iter().partition(|f| {
        USUAL
            .iter()
            .any(|name| f.starts_with(&format!("/a/{name}-")))
    });
    more.extend(usual);

    let mut all = Sha256::new();
    all.update(html);
    for url in first.iter().chain(&more).chain(&rare) {
        all.update(url);
        all.update(Sha256::digest(fs::read(dist.join(&url[1..]))?));
    }
    let build = format!("{:x}", all.finalize())[..16].to_string();
    first.insert(0, "/".into());
    let sw = fs::read_to_string(dist.join("sw.js"))?;
    let sw = edit(
        &sw,
        "const BUILD = \"dev\";",
        &format!("const BUILD = \"{build}\";"),
    )?;
    let sw = edit(
        &sw,
        "const FILES = [];",
        &format!("const FILES = {};", json!(first)),
    )?;
    let sw = edit(
        &sw,
        "const MORE = [];",
        &format!("const MORE = {};", json!(more)),
    )?;
    let sw = edit(
        &sw,
        "const RARE = [];",
        &format!("const RARE = {};", json!(rare)),
    )?;
    fs::write(dist.join("sw.js"), sw)?;
    Ok(())
}

/// What the host would refuse or quietly ignore.
fn check(dist: &Path) -> Outcome {
    let mut files = Vec::new();
    engines::list(dist, &mut files)?;
    for file in files {
        let size = fs::metadata(&file)?.len();
        if size > LARGEST {
            return Err(format!("{} is {size} bytes, too large to host", file.display()).into());
        }
    }
    let headers = fs::read_to_string(dist.join("_headers"))?;
    if let Some(long) = headers.lines().find(|line| line.len() > 2000) {
        return Err(format!("this line of _headers is too long: {}…", &long[..60]).into());
    }
    Ok(())
}

fn copy(from: &Path, to: &Path) -> Outcome {
    let mut files = Vec::new();
    engines::list(from, &mut files)?;
    for file in files {
        let path = to.join(file.strip_prefix(from)?);
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::copy(&file, path)?;
    }
    Ok(())
}

/// CSS without its comments and indentation. Notices stay.
fn squeezed(css: &str) -> String {
    let mut out = String::new();
    let mut rest = css;
    while let Some(at) = rest.find("/*") {
        out += &rest[..at];
        let end = rest[at..].find("*/").map_or(rest.len(), |n| at + n + 2);
        if rest[at..end].contains("licence") {
            out += &rest[at..end];
        }
        rest = &rest[end..];
    }
    out += rest;
    let lines: Vec<&str> = out
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    lines.join("\n") + "\n"
}

pub fn sizes(dist: &Path) -> Outcome {
    let mut files = Vec::new();
    engines::list(&dist.join("a"), &mut files)?;
    files.sort();
    let mut total = 0;
    for file in files {
        let size = fs::metadata(&file)?.len();
        total += size;
        println!("{size:>10}  {}", file.strip_prefix(dist)?.display());
    }
    println!("{total:>10}  in all");
    Ok(())
}

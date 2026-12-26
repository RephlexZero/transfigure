//! Puts `dist/` together. Every file whose name holds a hash of its contents
//! is in `/a/`, and nothing else is.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use base64::prelude::{BASE64_STANDARD as BASE64, Engine};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{Outcome, engines, licences};

const SCRIPTS: &[&str] = &[
    "port", "pixels", "sound", "worker", "press", "look", "plates", "page", "sections",
];
const STYLES: &[&str] = &["tokens", "sheet", "poster", "bench", "sections", "narrow"];

/// Files that are served but not needed to open the page without a connection.
const NOT_KEPT: &[&str] = &[
    "/404.html",
    "/_headers",
    "/_redirects",
    "/favicon.ico",
    "/llms.txt",
    "/og.png",
    "/robots.txt",
    "/sitemap.xml",
    "/sw.js",
    "/worker.js",
];

/// What “Try with samples” adds on the first page. Every other page has the
/// one its numbers are from.
const SAMPLES: &[&str] = &[
    "IMG_2041.heic",
    "IMG_2042.heic",
    "IMG_2043.heic",
    "IMG_2044.heic",
    "IMG_2045.heic",
    "IMG_2046.heic",
    "IMG_2047.heic",
    "IMG_2048.heic",
    "IMG_2049.heic",
    "IMG_2050.heic",
    "IMG_2051.heic",
    "IMG_2052.heic",
    "Choir rehearsal.m4a",
    "Allotment minutes.docx",
    "Seed order.csv",
    "Pier.jpg",
    "Open day.pdf",
];

/// The fonts that most PDFs need: those of plain documents, and of Word's own default for many years.
const USUAL: &[&str] = &[
    "LiberationSans-Regular",
    "LiberationSans-Bold",
    "Carlito-Regular",
    "Carlito-Bold",
];

/// The host refuses files above 25 MiB; ours stay well below.
const LARGEST: u64 = 20 << 20;

pub fn hash(data: &[u8]) -> String {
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
        let js = module.folder.join(format!("{}.js", module.name));
        #[cfg(feature = "video")]
        let js = crate::video::bundled(module.name, js)?;
        let js = fs::read(js)?;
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

    let mut packs = BTreeMap::new();
    for entry in fs::read_dir("packs")? {
        let path = entry?.path();
        let part =
            |p: Option<&std::ffi::OsStr>| p.unwrap_or_default().to_string_lossy().into_owned();
        let (name, ext) = (part(path.file_stem()), part(path.extension()));
        if matches!(ext.as_str(), "ttf" | "otf") {
            packs.insert(name.clone(), a.add(&name, &ext, &fs::read(&path)?)?);
        }
    }

    let folder = Path::new("crates/site/samples");
    let put = |file: &str| -> Outcome<Value> {
        let ext = file.rsplit('.').next().unwrap_or_default();
        let url = a.add("sample", ext, &fs::read(folder.join(file))?)?;
        Ok(json!([file, url]))
    };
    let mut samples = BTreeMap::new();
    samples.insert(
        "all",
        SAMPLES
            .iter()
            .map(|f| put(f))
            .collect::<Outcome<Vec<_>>>()?,
    );
    for page in site::PAGES {
        let own = page.samples.iter().map(|f| put(f));
        samples.insert(page.slug, own.collect::<Outcome<Vec<_>>>()?);
    }

    let have = site::engines(built.iter().map(|m| m.name.to_string()));
    // A script names the ones before it, so each can carry their hashes.
    let lists = format!(
        "export const packs = {};\nexport const samples = {};\nexport const table = {};\n",
        json!(packs),
        json!(samples),
        site::table(&have),
    );
    let mut scripts = vec![("lists".to_string(), a.add("lists", "js", lists.as_bytes())?)];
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
    #[cfg(feature = "video")]
    {
        css += &squeezed(&fs::read_to_string("crates/app/styles/video.css")?);
    }
    let css = a.add("style", "css", css.as_bytes())?;

    let mut manifest = json!({
        "app": app,
        "worker": script("worker"),
        "port": script("port"),
        "press": script("press"),
        "engines": modules,
        "cuts": a.add("cuts", "jpg", &fs::read("crates/site/cuts.jpg")?)?,
    });
    let build = hash(manifest.to_string().as_bytes());
    manifest["build"] = build.into();

    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let mut head = vec![
        format!(r#"<link rel="stylesheet" href="{css}">"#),
        format!(r#"<link rel="modulepreload" href="{}">"#, text(&app["js"])),
        format!(
            r#"<link rel="preload" href="{}" as="fetch" type="application/wasm" crossorigin>"#,
            text(&app["wasm"])
        ),
    ];
    for name in ["lists", "port", "pixels", "sound", "look", "plates"] {
        let url = script(name).ok_or("a script is missing")?;
        head.push(format!(r#"<link rel="modulepreload" href="{url}">"#));
    }
    #[cfg(feature = "video")]
    {
        let films = a.add("films", "js", &fs::read(crate::video::films()?)?)?;
        head.push(format!(r#"<script type="module" src="{films}"></script>"#));
    }
    for name in ["page", "sections"] {
        let url = script(name).ok_or("a script is missing")?;
        head.push(format!(r#"<script type="module" src="{url}"></script>"#));
    }

    let early = bare(&fs::read_to_string("crates/app/js/early.js")?);
    let sum = BASE64.encode(Sha256::digest(&early));
    let headers = fs::read_to_string(dist.join("_headers"))?;
    let headers = edit(&headers, "'early'", &format!("'sha256-{sum}'"))?;
    fs::write(dist.join("_headers"), headers)?;

    let pages = site::pages(
        &site::Build {
            head: head.join("\n"),
            early,
            measured: serde_json::from_str(&fs::read_to_string("crates/site/measured.json")?)?,
            manifest: manifest.clone(),
            engines: have,
        },
        &licences::text(dist)?,
    );
    for (file, html) in &pages {
        fs::write(dist.join(file), html)?;
    }
    fs::write(dist.join("sitemap.xml"), sitemap())?;

    offline(dist, &pages, &manifest)?;
    check(dist)?;
    sizes(dist)
}

/// The pages of a finished build, by file name.
pub fn pages_of(dist: &Path) -> Outcome<Vec<(String, String)>> {
    let mut files = Vec::new();
    engines::list(dist, &mut files)?;
    files.sort();
    files
        .iter()
        .filter(|f| f.extension().is_some_and(|e| e == "html"))
        .map(|f| {
            let name = f.strip_prefix(dist)?.to_string_lossy().into_owned();
            Ok((name, fs::read_to_string(f)?))
        })
        .collect()
}

fn sitemap() -> String {
    let urls: String = site::addresses()
        .iter()
        .map(|url| format!("  <url><loc>{url}</loc></url>\n"))
        .collect();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<urlset \
         xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n{urls}</urlset>\n"
    )
}

/// A script without the lines that are only comments, and without indents.
fn bare(code: &str) -> String {
    let lines = code.lines().map(str::trim);
    let kept: Vec<&str> = lines
        .filter(|l| !l.is_empty() && !l.starts_with("//") && !l.starts_with("/**"))
        .collect();
    kept.join("\n")
}

/// Tells the service worker what makes up this build.
fn offline(dist: &Path, pages: &[(String, String)], manifest: &Value) -> Outcome {
    let mut files = Vec::new();
    engines::list(dist, &mut files)?;
    let mut urls: Vec<String> = files
        .iter()
        .filter_map(|f| f.strip_prefix(dist).ok())
        .map(|f| format!("/{}", f.to_string_lossy().replace('\\', "/")))
        .filter(|f| !NOT_KEPT.contains(&f.as_str()) && !f.contains("/LICENSE"))
        .filter(|f| !f.ends_with(".html"))
        .collect();
    urls.sort();
    let engines = manifest["engines"].as_object().into_iter().flat_map(|e| {
        let files = e.values().flat_map(|e| [&e["js"], &e["wasm"]]);
        files.filter_map(Value::as_str)
    });
    let mut later: Vec<&str> = engines.collect();
    later.extend(manifest["cuts"].as_str());
    let (rare, urls): (Vec<_>, Vec<_>) = urls.into_iter().partition(|f| {
        let font = f.ends_with(".ttf") || f.ends_with(".otf");
        // Enough to write an ordinary PDF without a connection.
        let usual = |name: &&str| f.starts_with(&format!("/a/{name}-"));
        (font && !USUAL.iter().any(usual)) || f.starts_with("/a/sample-")
    });
    let (mut more, mut first): (Vec<_>, Vec<_>) = urls
        .into_iter()
        .partition(|f| later.contains(&f.as_str()) || f.ends_with(".ttf"));

    let mut all = Sha256::new();
    for (_, html) in pages {
        all.update(html);
    }
    for url in first.iter().chain(&more).chain(&rare) {
        all.update(url);
        all.update(Sha256::digest(fs::read(dist.join(&url[1..]))?));
    }
    let build = format!("{:x}", all.finalize())[..16].to_string();
    first.insert(0, "/".into());
    more.extend(site::PAGES.iter().map(|p| format!("/{}", p.slug)));
    more.push("/formats".into());
    let mut sw = fs::read_to_string(dist.join("sw.js"))?;
    for (name, was, value) in [
        ("BUILD", "\"dev\"", json!(build)),
        ("FILES", "[]", json!(first)),
        ("MORE", "[]", json!(more)),
        ("RARE", "[]", json!(rare)),
    ] {
        let from = format!("const {name} = {was};");
        sw = edit(&sw, &from, &format!("const {name} = {value};"))?;
    }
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

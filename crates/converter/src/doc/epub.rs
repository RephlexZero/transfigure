//! EPUB reading: a book is a zip of XHTML chapters, listed in reading order
//! (the spine) by its package file, with its pictures beside them.

use std::collections::HashMap;

use formats::{Fault, Report};

use super::assemble::Parts;
use super::model::Doc;
use super::package::{Package, resolve};
use super::{html, pictures};
use crate::xml::{self, Element};

/// More chapters than this are not a book anyone reads in one file.
const MOST_CHAPTERS: usize = 5000;

pub fn read(input: &[u8], report: &mut Report) -> Result<Doc, Fault> {
    let package = Package::open(input)?;
    if let Some(encryption) = package.text("META-INF/encryption.xml")?
        && locked(&encryption)
    {
        return Err(Fault::refused(
            "a book with copy protection, whose chapters can’t be read",
        ));
    }
    let container = package
        .text("META-INF/container.xml")?
        .ok_or_else(|| "META-INF/container.xml not found — is this an EPUB book?".to_string())?;
    let container = xml::parse(&container)?;
    let opf_path = container
        .find("rootfile")
        .and_then(|r| r.attr("full-path"))
        .ok_or_else(|| "This EPUB book doesn’t say where its package file is.".to_string())?
        .to_string();
    let opf = package
        .text(&opf_path)?
        .ok_or_else(|| format!("{opf_path} not found in this EPUB book."))?;
    let opf = xml::parse(&opf)?;
    let folder = opf_path
        .rsplit_once('/')
        .map_or("", |(dir, _)| dir)
        .to_string();

    let manifest: HashMap<&str, &str> = opf
        .child("manifest")
        .map(|m| {
            m.elements()
                .filter_map(|i| Some((i.attr("id")?, i.attr("href")?)))
                .collect()
        })
        .unwrap_or_default();
    let spine: Vec<&str> = opf
        .child("spine")
        .map(|s| {
            s.elements()
                .filter(|i| i.name == "itemref" && i.attr("linear") != Some("no"))
                .filter_map(|i| i.attr("idref"))
                .collect()
        })
        .unwrap_or_default();
    if spine.is_empty() {
        return Err("This EPUB book has no chapters in it.".into());
    }

    let mut parts = Parts {
        title: metadata(&opf, "dc:title"),
        language: metadata(&opf, "dc:language"),
        ..Parts::default()
    };
    let mut blocks = Vec::new();
    for idref in spine.into_iter().take(MOST_CHAPTERS) {
        let Some(href) = manifest.get(idref) else {
            continue;
        };
        let path = resolve(&folder, &decoded(href));
        let Some(bytes) = package.bytes(&path)? else {
            continue;
        };
        let label = crate::text::declared(&bytes);
        let Ok((text, _)) = crate::text::decode(&bytes, label.as_deref()) else {
            continue;
        };
        let chapter_folder = path.rsplit_once('/').map_or("", |(dir, _)| dir).to_string();
        let load = |src: &str| -> Option<Vec<u8>> {
            let src = src.split('#').next().unwrap_or(src);
            if src.contains("://") || src.starts_with("data:") {
                return None;
            }
            package.picture(&resolve(&chapter_folder, &decoded(src)))
        };
        blocks.extend(html::read_with(&text, &mut parts, Some(&load)));
    }
    parts.report(report);
    Ok(parts.finish(blocks))
}

fn metadata(opf: &Element, name: &str) -> Option<String> {
    let text = opf.child("metadata")?.child(name)?.text();
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then_some(text)
}

fn decoded(href: &str) -> String {
    String::from_utf8_lossy(&pictures::percent_decode(href)).into_owned()
}

/// Whether some of the book's files are encrypted for real. Fonts are
/// scrambled by almost every publisher, which keeps no text from us.
fn locked(encryption: &str) -> bool {
    let Ok(root) = xml::parse(encryption) else {
        return false;
    };
    let mut stack = vec![&root];
    while let Some(el) = stack.pop() {
        if el.name.ends_with("EncryptedData") {
            let method = el.elements().find(|c| c.name.ends_with("EncryptionMethod"));
            let algorithm = method.and_then(|m| m.attr("Algorithm")).unwrap_or("");
            let font =
                algorithm.ends_with("2008/embedding") || algorithm.contains("font-obfuscation");
            if !font {
                return true;
            }
        }
        stack.extend(el.elements());
    }
    false
}

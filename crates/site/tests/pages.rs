use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;

use formats::Engine;
use site::{Build, PAGES, Page, pages};

fn build() -> Build {
    let engines = Engine::ALL
        .into_iter()
        .filter(|e| !matches!(e, Engine::AudioMore | Engine::Pages | Engine::Media))
        .collect();
    let measured = include_str!("../measured.json");
    Build {
        head: "<link rel=\"stylesheet\" href=\"/a/style.css\">".into(),
        early: "early()".into(),
        manifest: serde_json::json!({ "build": "test" }),
        engines,
        measured: serde_json::from_str(measured).expect("measured.json"),
    }
}

fn made() -> BTreeMap<String, String> {
    let licences =
        "Transfigure is free.\n\nIt is built with the work of these projects:\n\na 1: MIT";
    pages(&build(), licences).into_iter().collect()
}

fn words(page: &Page) -> String {
    let mut all = vec![page.lede, page.about[0], page.about[1]];
    for (a, b) in page.ledger.iter().chain(page.questions) {
        all.extend([*a, *b]);
    }
    all.join(" ")
}

#[test]
fn a_page_only_offers_what_the_converter_does() {
    let have = build().engines;
    for page in PAGES {
        let to = formats::outputs(page.from, &have);
        assert!(to.contains(&page.to), "{}", page.slug);
        assert!(
            Path::new("samples").join(page.sample).exists(),
            "{}",
            page.sample
        );
        let end = page.sample.rsplit('.').next().unwrap_or_default();
        assert_eq!(formats::find(end).map(|f| f.id), Some(page.from));
    }
}

#[test]
fn titles_and_descriptions_are_unique_and_fit_a_result_list() {
    let mut seen = HashSet::new();
    for page in PAGES {
        assert!(seen.insert(page.slug) && seen.insert(page.title));
        assert!(seen.insert(page.description) && seen.insert(page.heading));
        let n = page.description.chars().count();
        assert!((90..=160).contains(&n), "{} has {n}", page.slug);
        assert!(page.title.chars().count() <= 65, "{}", page.title);
    }
}

#[test]
fn pages_say_their_own_things() {
    let runs = |page: &Page| -> HashSet<Vec<String>> {
        let text = words(page).to_lowercase();
        let all: Vec<String> = text
            .split(|c: char| !c.is_alphanumeric() && c != '’')
            .filter(|w| !w.is_empty())
            .map(String::from)
            .collect();
        all.windows(5).map(<[String]>::to_vec).collect()
    };
    for a in PAGES {
        for b in PAGES.iter().filter(|b| b.slug != a.slug) {
            let (mine, theirs) = (runs(a), runs(b));
            let shared = mine.intersection(&theirs).count() as f64 / mine.len() as f64;
            assert!(shared < 0.3, "{} and {}: {shared:.2}", a.slug, b.slug);
        }
    }
}

#[test]
fn every_link_leads_somewhere_and_every_page_is_linked() {
    let made = made();
    let mut inbound: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (file, html) in &made {
        let ids: HashSet<&str> = html
            .split(" id=\"")
            .skip(1)
            .filter_map(|s| s.split('"').next())
            .collect();
        for href in html.split("href=\"").skip(1) {
            let href = href.split('"').next().unwrap_or_default();
            if let Some(id) = href.strip_prefix('#') {
                assert!(ids.contains(id), "{file}: {href}");
                continue;
            }
            let Some(path) = href.strip_prefix('/') else {
                assert!(href.starts_with("https://"), "{file}: {href}");
                continue;
            };
            let path = path.split('#').next().unwrap_or_default();
            if path.contains('.') || path.starts_with("a/") {
                continue;
            }
            let to = match path {
                "" => "index.html".to_string(),
                slug => format!("{slug}.html"),
            };
            assert!(made.contains_key(&to), "{file}: {href}");
            inbound.entry(to).or_default().insert(file.clone());
        }
    }
    for page in PAGES {
        let from = &inbound[&format!("{}.html", page.slug)];
        assert!(from.len() >= 2, "{}", page.slug);
        assert!(PAGES.iter().any(|p| p.related.contains(&page.slug)));
    }
}

#[test]
fn anchors_on_the_first_page_exist() {
    let made = made();
    for id in ["formats", "privacy", "faq", "go"] {
        assert!(made["index.html"].contains(&format!(" id=\"{id}\"")));
    }
}

#[test]
fn every_page_has_numbers_measured_for_it() {
    let measured = build().measured;
    for page in PAGES {
        let one = &measured[page.slug];
        let bytes = std::fs::metadata(Path::new("samples").join(page.sample)).expect("a sample");
        assert_eq!(one["before"].as_u64(), Some(bytes.len()), "{}", page.slug);
        assert!(one["after"].as_u64().is_some(), "{}", page.slug);
    }
}

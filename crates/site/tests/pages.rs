use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;

use formats::Engine;
use site::{Build, PAGES, Page, pages};

fn build() -> Build {
    let engines = Engine::ALL
        .into_iter()
        .filter(|e| !matches!(e, Engine::AudioMore | Engine::Media))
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
        for sample in page.samples {
            assert!(Path::new("samples").join(sample).exists(), "{sample}");
            let end = sample.rsplit('.').next().unwrap_or_default();
            assert_eq!(formats::find(end).map(|f| f.id), Some(page.from));
        }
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
        let bytes = |f| std::fs::metadata(Path::new("samples").join(f)).map(|m| m.len());
        let whole = page.samples.iter().map(bytes).sum::<Result<u64, _>>();
        assert_eq!(one["before"].as_u64(), whole.ok(), "{}", page.slug);
        assert!(one["after"].as_u64().is_some(), "{}", page.slug);
    }
}

fn title_of(html: &str) -> &str {
    html.split("<title>")
        .nth(1)
        .and_then(|s| s.split("</title>").next())
        .unwrap_or_default()
}

#[test]
fn the_formats_page_lists_every_format_and_links_every_conversion() {
    let made = made();
    let page = &made["formats.html"];
    let have = build().engines;
    for f in formats::FORMATS {
        if formats::outputs(f.id, &have).is_empty() {
            continue;
        }
        let ends: Vec<String> = f.exts.iter().map(|e| format!(".{e}")).collect();
        assert!(page.contains(&ends.join(" ")), "{} is missing", f.id);
    }
    for p in PAGES {
        assert!(
            page.contains(&format!("href=\"/{}\"", p.slug)),
            "{} isn't linked",
            p.slug
        );
    }
    assert!(page.contains("<h1>") && page.contains("<th scope=\"row\">"));
    assert!(!page.contains("<script"), "it reads without JavaScript");
}

#[test]
fn the_formats_page_has_a_title_of_its_own_and_is_found() {
    let made = made();
    let title = title_of(&made["formats.html"]);
    let others = made
        .iter()
        .filter(|(file, _)| *file != "formats.html")
        .map(|(_, html)| title_of(html));
    assert!(others.clone().all(|t| t != title), "{title}");
    let desc = made["formats.html"]
        .split("name=\"description\" content=\"")
        .nth(1)
        .and_then(|s| s.split('"').next())
        .unwrap_or_default();
    assert!((90..=160).contains(&desc.chars().count()), "{desc}");
    assert!(title.chars().count() <= 65);
    assert!(site::addresses().contains(&format!("{}/formats", site::HOME)));
    for (file, html) in &made {
        if file != "formats.html" && file != "404.html" {
            assert!(html.contains("href=\"/formats\""), "{file} doesn't link it");
        }
    }
}

#[test]
fn search_engines_find_a_picture_icon_before_the_drawn_one() {
    let served = Path::new("../app/static");
    for (file, html) in made() {
        let icons: Vec<&str> = html
            .split("<link rel=\"icon\" href=\"/")
            .skip(1)
            .filter_map(|s| s.split('"').next())
            .collect();
        assert_eq!(icons, ["icon-192.png", "icon.svg"], "{file}");
        assert!(icons.iter().all(|icon| served.join(icon).exists()));
    }
    let ico = std::fs::read(served.join("favicon.ico")).expect("favicon.ico");
    assert_eq!(ico[..4], [0, 0, 1, 0]);
}

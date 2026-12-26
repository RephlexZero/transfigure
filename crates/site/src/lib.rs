//! The site's pages, written once while it is built. The converter then runs
//! inside them, so what a visitor reads is there before any script is.

mod pages;

use formats::{Engine, Engines, FORMATS, Id, Kind};
use serde_json::{Value, json};

pub use pages::{PAGES, Page};

pub const HOME: &str = "https://transfigure.ing";

/// What a build gives its pages: what goes in the head, and the script that
/// goes inside the page itself.
pub struct Build {
    pub head: String,
    pub early: String,
    pub manifest: Value,
    pub engines: Engines,
    /// Sizes before and after, by page.
    pub measured: Value,
}

/// Every page and the file it goes in.
pub fn pages(build: &Build, licences: &str) -> Vec<(String, String)> {
    let mut out = vec![("index.html".to_string(), home(build))];
    out.extend(
        PAGES
            .iter()
            .map(|p| (format!("{}.html", p.slug), landing(build, p))),
    );
    out.push(("formats.html".into(), formats_page(build)));
    out.push(("licences.html".into(), licence_page(build, licences)));
    out.push(("404.html".into(), missing(build)));
    out
}

/// The addresses to be found by.
pub fn addresses() -> Vec<String> {
    let pages = PAGES.iter().map(|p| format!("{HOME}/{}", p.slug));
    [format!("{HOME}/")]
        .into_iter()
        .chain(pages)
        .chain([format!("{HOME}/formats")])
        .collect()
}

#[cfg(not(feature = "video"))]
const WEBM: [Engine; 0] = [];
#[cfg(feature = "video")]
const WEBM: [Engine; 1] = [Engine::Webm];

pub fn engines(built: impl IntoIterator<Item = String>) -> Engines {
    built
        .into_iter()
        .filter_map(|name| Engine::named(&name))
        .chain([Engine::Browser, Engine::Canvas, Engine::Listen])
        .chain(WEBM)
        .collect()
}

/// Puts words in their places. A place left empty, or a word without one, is
/// a mistake in this crate.
fn fill(template: &str, words: &[(&str, &str)]) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some(at) = rest.find('{') {
        let end = rest[at..].find('}').map(|n| at + n);
        let name = end.map(|end| &rest[at + 1..end]);
        let word = name.and_then(|name| words.iter().find(|(n, _)| *n == name));
        let (_, word) = word.unwrap_or_else(|| panic!("nothing goes in {:?}", name));
        out += &rest[..at];
        out += word;
        rest = &rest[end.unwrap_or(at) + 1..];
    }
    out + rest
}

pub fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

// ── What scripts read ───────────────────────────────

/// How wide `.ending` is at size 1, in the heaviest Bricolage Grotesque and
/// tracked by −0.055em. Measured in a browser; measure again if the font
/// changes.
fn em(id: &str) -> Option<f64> {
    const WIDTHS: &str = "heic 1.87 jpg 1.42 png 1.74 webp 2.42 avif 1.66 pdf 1.59 gif 1.21 \
        bmp 2.07 tiff 1.33 ico 1.39 qoi 1.42 tga 1.48 svg 1.6 dds 1.72 hdr 1.6 exr 1.5 mp3 2.05 \
        m4a 2.06 aac 1.68 wav 1.83 flac 1.67 ogg 1.7 aiff 1.53 caf 1.5 docx 2.19 odt 1.56 \
        rtf 1.2 md 1.55 html 2.02 txt 1.31 xlsx 1.81 xls 1.35 ods 1.71 csv 1.61 tsv 1.42 \
        json 1.89 yaml 2.17 toml 1.99 xml 1.69 base64 3.26 bin 1.43";
    let mut words = WIDTHS.split_whitespace();
    words.find(|w| *w == id)?;
    words.next()?.parse().ok()
}

/// What each format is called, can become and is good for.
pub fn table(have: &Engines) -> Value {
    let mut all = serde_json::Map::new();
    for f in FORMATS {
        let mut one = json!({ "ends": f.exts });
        if let Some(em) = em(f.id) {
            one["em"] = em.into();
        }
        let to = formats::outputs(f.id, have);
        if !to.is_empty() {
            one["to"] = to.join(" ").into();
        }
        let hint = formats::hint("", f.id);
        if !hint.is_empty() {
            one["hint"] = hint.into();
        }
        if formats::hint("heic", f.id) != hint {
            one["picture"] = formats::hint("heic", f.id).into();
        }
        if f.kind == Kind::Image {
            one["image"] = true.into();
        }
        if formats::rare(f.id) {
            one["rare"] = true.into();
        }
        all.insert(f.id.into(), one);
    }
    all.into()
}

// ── Parts ───────────────────────────────────────────

fn plate(id: &str, side: &str, word: &str, em: f64) -> String {
    let at = match side {
        "out" => r#"x="100%" text-anchor="end""#,
        _ => r#"x="0""#,
    };
    format!(
        r##"<svg class="plate plate-{side}" aria-hidden="true"><mask id="{id}" maskUnits="userSpaceOnUse" x="0" y="0" width="100%" height="100%"><rect width="100%" height="100%" fill="#fff"/><text {at} y="100%" style="--em:{em}">{word}</text></mask><rect width="100%" height="100%" mask="url(#{id})"/></svg>"##
    )
}

fn plates(from: Id, to: Id) -> String {
    let width = |id| em(id).unwrap_or(2.0);
    plate("p1", "in", &format!(".{from}"), width(from))
        + &plate("p2", "out", &format!(".{to}"), width(to))
}

fn mast(home: bool, own: bool) -> String {
    let away = |here: bool| if here { "" } else { "/" };
    fill(
        include_str!("html/mast.html"),
        &[
            ("root", away(home)),
            ("privacy", away(own)),
            ("questions", away(own)),
        ],
    )
}

fn foot() -> String {
    let links: Vec<String> = PAGES
        .iter()
        .map(|p| format!(r#"<a href="/{}">{}</a>"#, p.slug, p.name()))
        .collect();
    fill(
        include_str!("html/foot.html"),
        &[("pages", &links.join(" "))],
    )
}

fn wire() -> String {
    // Both words start at the left: online, that is all that shows of the red one.
    let red = plate("p4", "in", "offline", 2.53).replace("plate-in", "plate-out");
    let plates = plate("p3", "in", "online", 2.4) + &red;
    fill(include_str!("html/wire.html"), &[("plates", &plates)])
}

fn questions(heading: &str, all: &[(&str, &str)]) -> String {
    let each: String = all
        .iter()
        .map(|(q, a)| format!("      <div><h3>{q}</h3><p>{a}</p></div>\n"))
        .collect();
    format!(
        "  <section id=\"faq\" class=\"faq\" aria-labelledby=\"faq-title\">\n    <h2 \
         id=\"faq-title\">{heading}</h2>\n    <div class=\"faq-grid\">\n{each}    </div>\n  \
         </section>\n"
    )
}

/// JSON that can sit inside a script element.
fn inside(value: &Value) -> String {
    value.to_string().replace("</", "<\\/")
}

struct Words<'a> {
    title: &'a str,
    description: &'a str,
    url: String,
    about: Value,
}

/// A page with the converter in it.
fn whole(build: &Build, words: Words, body: String) -> String {
    let share = fill(
        include_str!("html/share.html"),
        &[
            ("url", &words.url),
            ("title", &escaped(words.title)),
            ("description", &escaped(words.description)),
        ],
    );
    let head = format!(
        "{share}<script type=\"application/ld+json\">{}</script>\n<script \
         type=\"application/json\" id=\"manifest\">{}</script>\n<script>{}</script>\n{}",
        inside(&words.about),
        inside(&build.manifest),
        build.early,
        build.head,
    );
    let html = fill(
        include_str!("html/page.html"),
        &[
            ("title", &escaped(words.title)),
            ("description", &escaped(words.description)),
            ("robots", ""),
            ("head", &head),
            ("body", &body),
        ],
    );
    // Pages may arrive unpacked, so they carry no indents.
    let lines: Vec<&str> = html.lines().map(str::trim).collect();
    lines.join("\n") + "\n"
}

fn application(url: &str, description: &str) -> Value {
    json!({
        "@type": "WebApplication",
        "name": "Transfigure",
        "url": url,
        "description": description,
        "applicationCategory": "UtilitiesApplication",
        "operatingSystem": "Any",
        "browserRequirements": "Needs JavaScript",
        "isAccessibleForFree": true,
        "offers": { "@type": "Offer", "price": "0", "priceCurrency": "GBP" },
        "author": { "@type": "Person", "name": "RephlexZero", "url": "https://github.com/RephlexZero" },
    })
}

// ── The first page ──────────────────────────────────

const PAIRS: [(Id, Id); 6] = [
    ("heic", "jpg"),
    ("jpg", "pdf"),
    ("png", "webp"),
    ("m4a", "mp3"),
    ("docx", "pdf"),
    ("xlsx", "csv"),
];

const FAMILIES: &[(&str, &str)] = &[
    (
        "Images",
        "heic jpg png webp avif gif svg bmp tiff ico qoi tga dds hdr exr",
    ),
    #[cfg(not(feature = "video"))]
    ("Sound", "mp3 m4a aac wav flac ogg opus aiff caf mp4 mov"),
    #[cfg(feature = "video")]
    ("Sound", "mp3 m4a aac wav flac ogg opus aiff caf"),
    #[cfg(feature = "video")]
    ("Video", "mp4 mov webm mkv ts"),
    ("Documents", "docx odt rtf epub pdf md html txt"),
    ("Spreadsheets", "xlsx xls ods csv tsv"),
    ("Data", "json yaml toml xml"),
    ("Encoding", "base64"),
];

/// What each format is called in a sentence.
fn called(id: Id) -> Option<&'static str> {
    const NAMES: &str = "png=PNG picture;jpg=JPEG photo;webp=WebP picture;avif=AVIF picture;\
        gif=GIF picture;bmp=Bitmap picture;tiff=TIFF picture;ico=Icon;qoi=QOI picture;\
        tga=Targa picture;hdr=Radiance HDR picture;dds=DirectDraw texture;exr=OpenEXR picture;\
        svg=SVG drawing;heic=HEIC photo;mp3=MP3 sound;wav=WAV sound;flac=FLAC sound;\
        m4a=MPEG-4 audio;ogg=Ogg Vorbis sound;opus=Opus sound;aac=AAC sound;aiff=AIFF sound;\
        caf=Core Audio sound;mp4=MPEG-4 video;mov=QuickTime video;pdf=PDF document;\
        docx=Word document;html=Web page;md=Markdown document;txt=Plain text;\
        odt=OpenDocument text;rtf=Rich Text document;epub=EPUB book;xlsx=Excel workbook;\
        csv=Comma-separated table;tsv=Tab-separated table;xls=Old Excel workbook;\
        ods=OpenDocument spreadsheet;json=JSON data;yaml=YAML data;toml=TOML data;\
        xml=XML data;webm=WebM video;mkv=Matroska video;ts=Broadcast video;base64=Base64 text;bin=Raw bytes;zip=ZIP archive;\
        tar.gz=Gzipped tar archive;tar.xz=XZ-packed tar archive;7z=7-Zip archive";
    NAMES
        .split(';')
        .find_map(|pair| pair.trim().split_once('=').filter(|(k, _)| *k == id))
        .map(|(_, name)| name)
}

pub const CUTS: [(Id, &str, &str); 6] = [
    (
        "jpg",
        "The same small square everywhere, 8 pixels wide. Plain sky costs nearly as much as busy \
         detail, and hard edges can show the squares.",
        "Best for photos that have to open anywhere.",
    ),
    (
        "webp",
        "Squares of 16 pixels, split into fours where the picture is busy. The sky needs far \
         fewer cuts than the huts.",
        "Best for the web: usually a quarter to a third smaller than .jpg.",
    ),
    (
        "avif",
        "Blocks up to 128 pixels wide, split again and again until each one fits what’s inside \
         it.",
        "Best when size matters most. Slow to make.",
    ),
    (
        "png",
        "Line by line. Each row is stored as the difference from the row above, and nothing is \
         thrown away.",
        "Best for screenshots, logos and text.",
    ),
    (
        "heic",
        "Blocks from 64 pixels down to 8, fitted to the picture. It’s how iPhones keep photos \
         small.",
        "Best kept on Apple devices. Elsewhere, convert it.",
    ),
    (
        "pdf",
        "No cuts at all. It’s a page with the picture on it, and the picture in a .jpg goes in \
         untouched.",
        "Best for printing, or for sending several pictures as pages.",
    ),
];

#[cfg(not(feature = "video"))]
const LIMITS: &str = "It can’t read text in a scan or open copy-protected files. Word and PDF \
                      layouts are rebuilt, so check anything with a complicated design. It \
                      doesn’t convert video yet, but it can take the sound out of one.";
#[cfg(feature = "video")]
const LIMITS: &str = "It can’t read text in a scan or open copy-protected files. Word and PDF \
                      layouts are rebuilt, so check anything with a complicated design. Which \
                      videos it can read and write depends on this browser.";

const HOME_QUESTIONS: [(&str, &str); 6] = [
    (
        "Is there a file size limit?",
        "There’s no fixed limit. Sound and video are read a piece at a time. Pictures, PDFs and \
         documents are opened whole, so a very large one needs that much memory.",
    ),
    (
        "What is kept when I close the tab?",
        "Your files and results are gone. The browser keeps the app itself, so it opens offline, \
         and your last quality and format choices.",
    ),
    (
        "Why did my file get bigger?",
        "HEIC and AVIF pack photos tighter than JPG, and PNG keeps every pixel exactly. Choose \
         “Adjust the size” to bring it down while you watch the picture.",
    ),
    (
        "Can it make images smaller?",
        "Yes. Change the size or quality in the sentence beside your files, or open the formats \
         and type a limit such as “webp 200 KB”.",
    ),
    ("What can’t it do?", LIMITS),
    (
        "What does it cost?",
        "Nothing. There are no accounts, ads, tracking or usage caps, and the source is open \
         under the AGPL-3.0 licence.",
    ),
];

const HOME_TITLE: &str = "Transfigure: convert files without an upload";
const HOME_DESCRIPTION: &str = "Convert HEIC, images, audio, PDFs, documents, spreadsheets and data in \
                                your browser. Files never leave your device. Free, open source, \
                                no account.";

fn pair(from: Id, to: Id, on: bool) -> String {
    let class = if on { r#" class="on""# } else { "" };
    format!(
        r#"<li><button type="button"{class} data-choose="{from} {to}"><span class="have">.{from}</span><i>to</i><span class="get">.{to}</span></button></li>"#
    )
}

fn home(build: &Build) -> String {
    let pairs: String = PAIRS
        .iter()
        .enumerate()
        .map(|(i, (from, to))| pair(from, to, i == 0))
        .collect();
    let intro = format!(
        "<p>Images, audio, documents, spreadsheets and data. Paste, or drop files and folders \
         anywhere.</p>\n      <ul id=\"pairs\" aria-label=\"Popular conversions\">{pairs}</ul>"
    );
    let kinds: String = FAMILIES
        .iter()
        .map(|(name, all)| {
            let each: String = all
                .split(' ')
                .map(|id| {
                    let on = id == "heic";
                    format!(
                        r#"<button type="button" class="kind" data-x="{id}" aria-pressed="{on}">{id}</button>"#
                    )
                })
                .collect();
            format!(
                r#"<div class="family"><h3>{name}</h3><div role="group" aria-label="{name}">{each}</div></div>"#
            )
        })
        .collect();
    let wants: String = formats::outputs("heic", &build.engines)
        .into_iter()
        .map(|id| {
            let class = if formats::rare(id) {
                r#" class="rare""#
            } else {
                ""
            };
            let on = id == "jpg";
            format!(
                r#"<button type="button"{class} data-x="{id}" aria-pressed="{on}">{id}</button>"#
            )
        })
        .collect();
    let cuts: String = CUTS
        .iter()
        .map(|(id, how, best)| {
            let on = *id == "webp";
            format!(
                r#"<button type="button" data-x="{id}" data-how="{how}" data-best="{best}" aria-pressed="{on}">.{id}</button>"#
            )
        })
        .collect();
    let case = fill(
        include_str!("html/case.html"),
        &[
            ("families", &kinds),
            ("wants", &wants),
            ("tip", formats::hint("heic", "jpg")),
            ("cuts", &cuts),
            ("note", &format!("{} <b>{}</b>", CUTS[1].1, CUTS[1].2)),
        ],
    );
    let body = sheet(Sheet {
        home: "",
        samples: "all",
        roll: true,
        heading: "Convert files without an upload",
        facts: "It happens in this tab, on your own device.",
        choose: "Choose files",
        intro: &intro,
        plates: &plates("heic", "jpg"),
        sections: &(case + &wire() + &questions("Questions", &HOME_QUESTIONS)),
    });
    let mut about = application(&format!("{HOME}/"), HOME_DESCRIPTION);
    about["@context"] = "https://schema.org".into();
    let words = Words {
        title: HOME_TITLE,
        description: HOME_DESCRIPTION,
        url: format!("{HOME}/"),
        about,
    };
    whole(build, words, body)
}

struct Sheet<'a> {
    home: &'a str,
    samples: &'a str,
    roll: bool,
    heading: &'a str,
    facts: &'a str,
    choose: &'a str,
    intro: &'a str,
    plates: &'a str,
    sections: &'a str,
}

fn sheet(s: Sheet) -> String {
    let own = s.home.split(' ').next().and_then(formats::format);
    let ends = own.map(|f| f.exts.join(" ")).unwrap_or_default();
    let pause = r##"<button type="button" class="icon-btn pause" id="pause" aria-label="Pause the poster"><svg aria-hidden="true"><use href="#i-pause"/></svg></button>"##;
    fill(
        include_str!("html/sheet.html"),
        &[
            ("home", s.home),
            ("ends", &ends),
            ("samples", s.samples),
            (
                "try",
                if s.roll {
                    "Try with samples"
                } else {
                    "Try with a sample"
                },
            ),
            ("roll", if s.roll { " data-roll" } else { "" }),
            ("mast", &mast(s.roll, true)),
            ("heading", s.heading),
            ("facts", s.facts),
            ("choose", s.choose),
            ("intro", s.intro),
            ("plates", s.plates),
            ("pause", if s.roll { pause } else { "" }),
            ("sections", s.sections),
            ("foot", &foot()),
        ],
    )
}

// ── A page for one conversion ───────────────────────

/// A photo cut the way a format does it, or just the ending on its plate.
fn figure(id: Id, side: &str) -> String {
    if CUTS.iter().any(|(cut, ..)| *cut == id) {
        return format!(r#"<div class="cuts-pic" data-cut="{id}"></div>"#);
    }
    let word = plate(
        &format!("p-{side}"),
        side,
        &format!(".{id}"),
        em(id).unwrap_or(2.0),
    );
    format!(r#"<div class="cuts-pic bare" aria-hidden="true">{word}</div>"#)
}

/// 282 KB: as the page writes sizes.
pub fn size(bytes: u64) -> String {
    let n = bytes as f64;
    match bytes {
        0..1000 => format!("{bytes} B"),
        1000..10_000 => format!("{:.1} KB", n / 1e3),
        10_000..999_500 => format!("{:.0} KB", n / 1e3),
        _ => format!("{:.1} MB", n / 1e6),
    }
}

/// The page's own sample, before and after, as last measured in a browser.
fn example(build: &Build, page: &Page) -> Option<String> {
    let of = |key: &str| build.measured[page.slug][key].as_u64();
    let (before, after) = (size(of("before")?), size(of("after")?));
    let names = page.samples.join(" and ");
    let what = match (page.samples.len(), of("files")) {
        (1, None) => format!("{names} is {before} here and becomes {after}"),
        (1, Some(n)) => format!("{names} is {before} here and becomes {n} files, {after} together"),
        _ => format!("{names} are {before} together and become one file of {after}"),
    };
    Some(format!("{what}. Press “Try with a sample” to see it done."))
}

fn landing(build: &Build, page: &Page) -> String {
    let (from, to) = (page.from, page.to);
    let intro = format!(
        "<p>{}</p>\n      <p>Not this one? <a href=\"/\">Every other conversion</a></p>",
        page.lede
    );
    let mut rows = page.ledger.to_vec();
    let example = example(build, page);
    if let Some(words) = &example {
        rows.push(("For example", words));
    }
    let ledger: String = rows
        .iter()
        .map(|(what, how)| format!("      <div><dt>{what}</dt><dd>{how}</dd></div>\n"))
        .collect();
    let others: Vec<String> = page
        .related
        .iter()
        .filter_map(|slug| PAGES.iter().find(|p| p.slug == *slug))
        .map(|p| format!(r#"<a href="/{}">{}</a>"#, p.slug, p.name()))
        .collect();
    let (what, heading) = match page.slug {
        "merge-pdf" => (
            "What happens when PDFs become one".into(),
            "Questions about merging PDFs".into(),
        ),
        "compress-pdf" => (
            "What changes when a .pdf gets smaller".into(),
            "Questions about smaller PDFs".into(),
        ),
        _ => (
            format!("What changes when .{from} becomes .{to}"),
            format!("Questions about .{from} and .{to}"),
        ),
    };
    let why = fill(
        include_str!("html/why.html"),
        &[
            ("what", &what),
            ("from", from),
            ("to", to),
            ("have", &figure(from, "in")),
            ("get", &figure(to, "out")),
            ("about-from", page.about[0]),
            ("about-to", page.about[1]),
            ("ledger", &ledger),
            ("others", &format!("Close by: {}", others.join(" "))),
        ],
    );
    let body = sheet(Sheet {
        home: &format!("{from} {to}"),
        samples: page.slug,
        roll: false,
        heading: page.heading,
        facts: page.facts,
        choose: &format!("Choose .{from} files"),
        intro: &intro,
        plates: &plates(from, to),
        sections: &(why + &wire() + &questions(&heading, page.questions)),
    });
    let url = format!("{HOME}/{}", page.slug);
    let step = |n: u32, name: &str, item: &str| json!({ "@type": "ListItem", "position": n, "name": name, "item": item });
    let about = json!({
        "@context": "https://schema.org",
        "@graph": [
            application(&url, page.description),
            {
                "@type": "BreadcrumbList",
                "itemListElement": [
                    step(1, "Transfigure", &format!("{HOME}/")),
                    step(2, page.heading, &url),
                ],
            },
        ],
    });
    let words = Words {
        title: page.title,
        description: page.description,
        url,
        about,
    };
    whole(build, words, body)
}

// ── Plain pages ─────────────────────────────────────

fn plain(build: &Build, title: &str, description: &str, robots: &str, main: &str) -> String {
    let body = format!(
        "<body class=\"plain\">\n<a class=\"skip\" href=\"#main\">Skip to the page</a>\n{}<main \
         id=\"main\">\n{main}</main>\n{}</body>",
        mast(false, false),
        foot()
    );
    let style = build.head.lines().find(|l| l.contains("stylesheet"));
    fill(
        include_str!("html/page.html"),
        &[
            ("title", title),
            ("description", description),
            ("robots", robots),
            ("head", style.unwrap_or_default()),
            ("body", &body),
        ],
    )
}

fn missing(build: &Build) -> String {
    plain(
        build,
        "Page not found: Transfigure",
        "There’s nothing at this address.",
        "<meta name=\"robots\" content=\"noindex\">\n",
        &format!(
            "<section class=\"lost\"><div class=\"plates\" aria-hidden=\"true\">{}</div>\n<div \
             class=\"lost-text\"><h1>There’s nothing at this address</h1>\n<p>The page may have \
             moved, or the address may have a typing mistake.</p>\n<p><a class=\"link\" \
             href=\"/\">Go to the converter</a></p></div></section>\n",
            plate("p1", "in", ".404", 1.95)
        ),
    )
}

fn becomes(from: Id, have: &Engines) -> String {
    let page = |to| PAGES.iter().filter(move |p| p.from == from && p.to == to);
    let each: Vec<String> = formats::outputs(from, have)
        .into_iter()
        .map(|to| match page(to).count() {
            0 => format!(".{to}"),
            1 => page(to)
                .map(|p| format!(r#"<a href="/{}">.{to}</a>"#, p.slug))
                .collect(),
            // Several things to do that end in the same format.
            _ => {
                let all: Vec<String> = page(to)
                    .map(|p| format!(r#"<a href="/{}">{}</a>"#, p.slug, p.name()))
                    .collect();
                format!(".{to} ({})", all.join(", "))
            }
        })
        .collect();
    each.join(" ")
}

/// Every format, by family, made from the same table that the converter uses.
fn formats_page(build: &Build) -> String {
    let named: Vec<Id> = FAMILIES
        .iter()
        .flat_map(|(_, all)| all.split(' '))
        .collect();
    let rest: Vec<&str> = FORMATS
        .iter()
        .map(|f| f.id)
        .filter(|id| !named.contains(id))
        .collect();
    let rest = rest.join(" ");
    let mut families: Vec<(&str, &str)> = FAMILIES.to_vec();
    families.push(("Archives and raw bytes", &rest));
    let mut main = String::from(
        "<section class=\"formats\"><h1>Every format</h1>\n<p>What Transfigure opens, what each \
         format is called, the endings it goes by and what it can become. Where a conversion has a \
         page of its own, the ending links to it.</p>\n",
    );
    for (name, all) in families {
        let rows: String = all
            .split(' ')
            .filter_map(formats::format)
            .map(|f| {
                let ends: Vec<String> = f.exts.iter().map(|e| format!(".{e}")).collect();
                format!(
                    "<tr><th scope=\"row\">{}<span>{}</span></th><td>{}</td></tr>\n",
                    called(f.id).unwrap_or(f.id),
                    ends.join(" "),
                    becomes(f.id, &build.engines),
                )
            })
            .collect();
        if rows.is_empty() {
            continue;
        }
        let slug = name.to_lowercase().replace(' ', "-");
        main += &format!(
            "<h2 id=\"{slug}\">{name}</h2>\n<table aria-labelledby=\"{slug}\">\n<thead><tr><th \
             scope=\"col\">Format and endings</th><th scope=\"col\">Can become</th></tr></thead>\n<tbody>\n{rows}</tbody></table>\n"
        );
    }
    main += "</section>\n";
    plain(
        build,
        "All supported formats and what they become: Transfigure",
        "Every file format Transfigure opens, the endings it goes by and what each can become, from HEIC and PDF to XLSX and FLAC. Free, in your browser.",
        "",
        &main,
    )
}

fn licence_page(build: &Build, licences: &str) -> String {
    let rule = format!("\n\n{}\n\n", "=".repeat(72));
    let mut parts = licences.split(&rule).map(str::trim);
    let first = parts.next().unwrap_or_default();
    let texts: String = parts
        .map(|part| {
            let (whose, text) = part.split_once("\n\n").unwrap_or(("", part));
            format!(
                "<details><summary>{}</summary><pre>{}</pre></details>\n",
                escaped(whose),
                escaped(text)
            )
        })
        .collect();
    let (intro, list) = first.split_once("It is built with").unwrap_or((first, ""));
    let intro: String = intro
        .trim()
        .split("\n\n")
        .map(|p| format!("<p>{}</p>\n", escaped(p)))
        .collect();
    let list: String = list
        .lines()
        .skip(1)
        .filter(|l| !l.is_empty())
        .map(|l| format!("<li>{}</li>\n", escaped(l)))
        .collect();
    plain(
        build,
        "Licences: Transfigure",
        "The free software and fonts inside Transfigure, who made them, and on what terms.",
        "",
        &format!(
            "<section class=\"terms\"><h1>Whose work this is</h1>\n{intro}<p>It is built with the \
             work of these projects:</p>\n<ul>\n{list}</ul>\n<h2>Their terms in \
             full</h2>\n{texts}</section>\n"
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slot_takes_its_word() {
        assert_eq!(
            fill("<b>{a}</b>{b}", &[("a", "1"), ("b", "2")]),
            "<b>1</b>2"
        );
    }

    #[test]
    #[should_panic]
    fn a_slot_without_a_word_is_a_mistake() {
        fill("{a}", &[]);
    }

    #[test]
    fn every_format_has_a_name() {
        for f in FORMATS {
            assert!(called(f.id).is_some(), "{}", f.id);
        }
    }

    #[test]
    fn widths_are_looked_up_by_the_whole_name() {
        assert_eq!(em("xls"), Some(1.35));
        assert_eq!(em("xlsx"), Some(1.81));
        assert_eq!(em("nope"), None);
    }
}

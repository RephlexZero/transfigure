//! A conversion as the page describes it: the path through the engines, and
//! the choices that go with it.

use serde::{Deserialize, Serialize};

use crate::{Code, Fault, Id, Kind, table::format};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Engine {
    Image,
    Heic,
    Webp,
    Avif,
    Svg,
    Audio,
    AudioMore,
    Doc,
    Pdf,
    Paper,
    Pages,
    Data,
    Archive,
    Media,
    /// The browser's own picture decoder, in the worker.
    Browser,
    /// The browser drawing an SVG, on the page.
    Canvas,
    /// The browser's own sound decoder, on the page.
    Listen,
    /// The browser writing the pictures of a .webm, in the worker.
    #[cfg(feature = "video")]
    Webm,
}

impl Engine {
    pub const ALL: [Engine; 17 + cfg!(feature = "video") as usize] = [
        Engine::Image,
        Engine::Heic,
        Engine::Webp,
        Engine::Avif,
        Engine::Svg,
        Engine::Audio,
        Engine::AudioMore,
        Engine::Doc,
        Engine::Pdf,
        Engine::Paper,
        Engine::Pages,
        Engine::Data,
        Engine::Archive,
        Engine::Media,
        Engine::Browser,
        Engine::Canvas,
        Engine::Listen,
        #[cfg(feature = "video")]
        Engine::Webm,
    ];

    /// The name of its files, and of its cargo feature.
    pub fn name(self) -> &'static str {
        match self {
            Engine::Image => "image",
            Engine::Heic => "heic",
            Engine::Webp => "webp",
            Engine::Avif => "avif",
            Engine::Svg => "svg",
            Engine::Audio => "audio",
            Engine::AudioMore => "audio-more",
            Engine::Doc => "doc",
            Engine::Pdf => "pdf",
            Engine::Paper => "paper",
            Engine::Pages => "pages",
            Engine::Data => "data",
            Engine::Archive => "archive",
            Engine::Media => "media",
            Engine::Browser => "browser",
            Engine::Canvas => "canvas",
            Engine::Listen => "listen",
            #[cfg(feature = "video")]
            Engine::Webm => "webm",
        }
    }

    pub fn named(name: &str) -> Option<Engine> {
        Engine::ALL.into_iter().find(|e| e.name() == name)
    }
}

/// The engines at hand. A pair no route can reach with them isn't offered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Engines(pub u32);

impl Engines {
    pub fn with(self, engine: Engine) -> Self {
        Self(self.0 | 1 << engine as u32)
    }

    pub fn has(&self, engine: Engine) -> bool {
        self.0 & 1 << engine as u32 != 0
    }
}

impl FromIterator<Engine> for Engines {
    fn from_iter<T: IntoIterator<Item = Engine>>(engines: T) -> Self {
        engines.into_iter().fold(Self::default(), Self::with)
    }
}

/// One engine's part of a conversion. Between engines a picture travels as
/// `raw`, a document as `doc` and sound as `pcm`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hop {
    pub engine: Engine,
    pub from: String,
    pub to: String,
}

/// A hop to this converts nothing: the engine reads the file and reports its
/// pages, sheets, size or length.
pub const ABOUT: &str = "about";

fn hop(engine: Engine, from: &str, to: &str) -> Hop {
    Hop {
        engine,
        from: from.into(),
        to: to.into(),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Route {
    /// One list for each file, which may be empty.
    pub each: Vec<Vec<Hop>>,
    /// Then once, over every result.
    pub all: Option<Hop>,
}

impl Route {
    pub fn hops(&self) -> impl Iterator<Item = &Hop> {
        self.each.iter().flatten().chain(&self.all)
    }
}

pub fn route(from: &[Id], to: &str, job: &Job, have: &Engines) -> Option<Route> {
    plan(from, to, job, have).filter(|route| reachable(route, have))
}

fn reachable(route: &Route, have: &Engines) -> bool {
    route.hops().all(|h| have.has(h.engine))
}

fn plan(from: &[Id], to: &str, job: &Job, have: &Engines) -> Option<Route> {
    if matches!(to, "zip" | "tar.gz" | "tar.xz" | "7z") {
        return Some(Route {
            each: vec![Vec::new(); from.len()],
            all: Some(hop(Engine::Archive, "", to)),
        });
    }
    if to != "pdf" || job.options.shape != Shape::One {
        return Some(Route {
            each: from
                .iter()
                .map(|f| path(f, to, have))
                .collect::<Option<_>>()?,
            all: None,
        });
    }
    if from.iter().all(|f| is(f, Kind::Image)) {
        // Only finished files wait for the rest, never pixels.
        let ready = |f: &str| match f {
            "heic" | "avif" => path(f, "jpg", have),
            "svg" => path(f, "png", have),
            _ => Some(Vec::new()),
        };
        return Some(Route {
            each: from.iter().map(|f| ready(f)).collect::<Option<_>>()?,
            all: Some(hop(Engine::Image, "", "pdf")),
        });
    }
    let ready = |f: &str| match f {
        "pdf" => Some(Vec::new()),
        _ => path(f, "pdf", have),
    };
    Some(Route {
        each: from.iter().map(|f| ready(f)).collect::<Option<_>>()?,
        all: Some(hop(Engine::Pages, "pdf", "pdf")),
    })
}

fn is(id: &str, kind: Kind) -> bool {
    format(id).is_some_and(|f| f.kind == kind)
}

fn path(from: &str, to: &str, have: &Engines) -> Option<Vec<Hop>> {
    if to == "base64" || from == "base64" {
        return (to == "base64" || to == "bin").then(|| vec![hop(Engine::Archive, from, to)]);
    }
    #[cfg(feature = "video")]
    if let Some(hops) = film(from, to, have) {
        return Some(hops);
    }
    match format(from)?.kind {
        Kind::Image => picture(from, to, have),
        Kind::Audio | Kind::Video => sound(from, to),
        Kind::Document => document(from, to, have),
        Kind::Table | Kind::Data => {
            (to == ABOUT || data_target(from, to)).then(|| vec![hop(Engine::Data, from, to)])
        }
        Kind::Wrapped => None,
    }
}

fn picture(from: &str, to: &str, have: &Engines) -> Option<Vec<Hop>> {
    let decoder = match from {
        "heic" => Some(Engine::Heic),
        "avif" => Some(Engine::Browser),
        "svg" if have.has(Engine::Canvas) => Some(Engine::Canvas),
        "svg" => Some(Engine::Svg),
        _ => None,
    };
    if to == ABOUT {
        return Some(vec![hop(decoder.unwrap_or(Engine::Image), from, to)]);
    }
    let mut hops = Vec::new();
    let mut now = from;
    if let Some(engine) = decoder {
        hops.push(hop(engine, from, "raw"));
        now = "raw";
    }
    match to {
        "webp" | "avif" => {
            let encoder = if to == "webp" {
                Engine::Webp
            } else {
                Engine::Avif
            };
            hops.push(hop(Engine::Image, now, "raw"));
            hops.push(hop(encoder, "raw", to));
        }
        "raw" | "png" | "jpg" | "pdf" | "gif" | "bmp" | "tiff" | "ico" | "qoi" | "tga" => {
            hops.push(hop(Engine::Image, now, to));
        }
        _ => return None,
    }
    Some(hops)
}

fn sound(from: &str, to: &str) -> Option<Vec<Hop>> {
    let engine = match to {
        "mp3" | ABOUT => Engine::Audio,
        // The same samples in another box would be the same file.
        "wav" | "flac" if from != to => Engine::Audio,
        "m4a" | "opus" | "ogg" => Engine::AudioMore,
        _ => return None,
    };
    Some(vec![hop(engine, from, to)])
}

/// What the media engine does. The sound of an .mp4 or .mov stays with the
/// audio engine, which carries it over exactly where it can.
#[cfg(feature = "video")]
fn film(from: &str, to: &str, have: &Engines) -> Option<Vec<Hop>> {
    let video = is(from, Kind::Video);
    let whole = matches!(to, "mp4" | "mov" | "mkv") || (to == "webm" && have.has(Engine::Webm));
    if whole && (video || from == "gif") || video && matches!(to, "gif" | "jpg" | ABOUT) {
        return have
            .has(Engine::Media)
            .then(|| vec![hop(Engine::Media, from, to)]);
    }
    if !video || matches!(from, "mp4" | "mov") {
        return None;
    }
    let mut hops = vec![hop(Engine::Media, from, "pcm")];
    hops.extend(sound("pcm", to)?);
    Some(hops)
}

fn document(from: &str, to: &str, have: &Engines) -> Option<Vec<Hop>> {
    let read = if from == "pdf" {
        Engine::Paper
    } else {
        Engine::Doc
    };
    Some(match (from, to) {
        // Counting pages takes no renderer.
        ("pdf", ABOUT) if have.has(Engine::Pages) => vec![hop(Engine::Pages, from, to)],
        (_, ABOUT) => vec![hop(read, from, to)],
        ("pdf", "pdf") => vec![hop(Engine::Pages, from, to)],
        ("pdf", "docx" | "html" | "md" | "txt") => {
            vec![hop(read, from, "doc"), hop(Engine::Doc, "doc", to)]
        }
        ("pdf", "jpg" | "png") => vec![hop(read, from, "raw"), hop(Engine::Image, "raw", to)],
        ("pdf", "webp") => vec![hop(read, from, "raw"), hop(Engine::Webp, "raw", to)],
        (_, "pdf") => vec![hop(read, from, "doc"), hop(Engine::Pdf, "doc", to)],
        (_, "docx" | "html" | "md" | "txt") if from != to => vec![hop(read, from, to)],
        _ => return None,
    })
}

fn data_target(from: &str, to: &str) -> bool {
    let table = matches!(to, "xlsx" | "csv" | "tsv" | "json");
    from != to
        && match format(from).map(|f| f.kind) {
            Some(Kind::Table) => table,
            _ => matches!(to, "json" | "yaml" | "toml" | "xml") || (table && from == "json"),
        }
}

/// Another way round for one file, after an engine said that the browser may
/// do better, or the browser refused.
pub fn detour(tried: &Route, file: usize, fault: &Fault, have: &Engines) -> Option<Route> {
    if !matches!(fault, Fault::Elsewhere { .. }) {
        return None;
    }
    let hops = tried.each.get(file)?;
    let first = hops.first()?;
    let (engine, target) = match first.engine {
        Engine::Audio | Engine::AudioMore if first.from != "pcm" => (Engine::Listen, "pcm"),
        Engine::Canvas => (Engine::Svg, "raw"),
        _ => return None,
    };
    let mut other = vec![hop(engine, &first.from, target)];
    if engine == Engine::Listen {
        other.push(hop(first.engine, "pcm", &first.to));
    }
    other.extend(hops[1..].iter().cloned());
    let mut route = tried.clone();
    route.each[file] = other;
    Some(route).filter(|route| reachable(route, have))
}

// ── Choices ─────────────────────────────────────────────

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Shape {
    /// A file for each file.
    #[default]
    Each,
    /// One file from all of them.
    One,
    /// A file for every page.
    EveryPage,
}

/// How much of a photo's hidden details its copy keeps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Details {
    /// The date and the camera, but nothing about places or people.
    #[default]
    Useful,
    All,
    None,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PaperSize {
    #[default]
    A4,
    Letter,
    /// As large as the picture.
    Picture,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PaperTurn {
    #[default]
    Fit,
    Portrait,
    Landscape,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Paper {
    pub size: PaperSize,
    pub turn: PaperTurn,
    /// In points.
    pub margin: f32,
}

impl Default for Paper {
    fn default() -> Self {
        Self {
            size: PaperSize::A4,
            turn: PaperTurn::Fit,
            margin: 36.0,
        }
    }
}

/// What happens to the pictures inside a PDF that becomes a smaller one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PdfPictures {
    #[default]
    Dpi150,
    AsTheyAre,
}

/// Choices that are the same for every file in the batch.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    /// From 1 to 100.
    pub quality: Option<u8>,
    /// Pictures get no more pixels than this on their longer side.
    pub max_edge: Option<u32>,
    /// No file may come out larger than this.
    pub max_bytes: Option<u64>,
    pub details: Details,
    pub shape: Shape,
    pub paper: Paper,
    pub pictures: PdfPictures,
}

/// Choices that belong to one file. Never saved and never logged.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Own {
    /// One sheet by name, or every visible one.
    pub sheet: Option<String>,
    /// From and to, in seconds.
    pub clip: Option<[f64; 2]>,
    pub mute: bool,
    pub password: Option<String>,
    /// Convert what there is of a file that was cut short.
    pub accept_partial: bool,
}

/// One page of the PDFs being put together. File and page count from 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageRef {
    pub file: u32,
    pub page: u32,
    /// Clockwise, in degrees.
    pub turn: u16,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Job {
    pub options: Options,
    /// One for each input.
    pub own: Vec<Own>,
    /// The pages wanted, in order; empty means all of them as they are.
    pub order: Vec<PageRef>,
}

impl Job {
    pub fn own(&self, input: usize) -> Own {
        self.own.get(input).cloned().unwrap_or_default()
    }
}

impl From<Code> for Fault {
    fn from(why: Code) -> Self {
        Fault::Elsewhere { why }
    }
}

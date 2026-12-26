//! What the poster shows of a file.

use std::sync::Arc;

use formats::{Details, Engine, Job, Kind, Options, Own, PageRef, format};

use crate::engine::{self, Held, Source, Work};

/// An address for a file in memory, given back when nothing shows it.
#[derive(Debug)]
pub struct Url(String);

impl Url {
    pub fn of(file: &Held, mime: &str) -> Option<Self> {
        file.url(mime).map(Self)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Drop for Url {
    fn drop(&mut self) {
        let _ = web_sys::Url::revoke_object_url(&self.0);
    }
}

pub struct Shot {
    pub file: Held,
    pub url: Url,
    /// Width over height.
    pub ratio: f64,
}

pub enum Face {
    Picture(Shot),
    /// A picture on a page.
    Framed(Arc<Face>),
    /// Headings and paragraphs, as their HTML names and their text.
    Page(Vec<(String, String)>),
    Code(String),
    Rows(Vec<Vec<String>>),
    Wave {
        seconds: f64,
        bars: Vec<f64>,
        sound: Url,
    },
}

/// Faces are the same when they are the same one.
#[derive(Clone)]
pub struct Shown(pub Arc<Face>);

impl PartialEq for Shown {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Shown {
    pub fn shot(&self) -> Option<&Shot> {
        match &*self.0 {
            Face::Picture(shot) => Some(shot),
            _ => None,
        }
    }

    pub fn seconds(&self) -> Option<f64> {
        match &*self.0 {
            Face::Wave { seconds, .. } => Some(*seconds),
            _ => None,
        }
    }

    /// Its name in the stylesheet, and its shape.
    pub fn kind(&self) -> (&'static str, f64) {
        match &*self.0 {
            Face::Picture(shot) => ("photo", shot.ratio.clamp(0.5, 2.4)),
            Face::Page(_) | Face::Code(_) | Face::Framed(_) => ("page", 0.74),
            Face::Rows(_) => ("table", 1.6),
            Face::Wave { .. } => ("wave", 1.6),
        }
    }
}

pub const POSTER: u32 = 1500;
pub const THUMB: u32 = 640;
const LEAF: u32 = 360;
/// Larger files are shown by their name alone.
const MOST_SOUND: usize = 60_000_000;
const MOST_OPENED: usize = 60_000_000;
const MOST_TEXT: u32 = 1800;

/// Pictures every browser can open.
pub fn native(id: &str) -> bool {
    matches!(id, "jpg" | "png" | "webp" | "avif" | "gif" | "bmp" | "ico")
}

fn mime(id: &str) -> &'static str {
    format(id).map_or("application/octet-stream", |f| f.mime)
}

pub fn shot(file: Held, id: &str, [w, h]: [u32; 2]) -> Option<Shot> {
    Some(Shot {
        url: Url::of(&file, mime(id))?,
        file,
        ratio: f64::from(w.max(1)) / f64::from(h.max(1)),
    })
}

fn is_film(file: &Source) -> bool {
    cfg!(feature = "video")
        && engine::have().has(Engine::Media)
        && format(file.format).is_some_and(|f| f.kind == Kind::Video)
}

/// Has an engine make something the page can show.
async fn made(file: &Source, to: &str) -> Option<Held> {
    // A video is read a piece at a time.
    if file.file.size() > MOST_OPENED && !is_film(file) {
        return None;
    }
    let job = Job {
        options: Options {
            max_edge: Some(POSTER),
            quality: Some(85),
            details: Details::None,
            ..Options::default()
        },
        // As much as there is of a file that was cut off.
        own: vec![Own {
            accept_partial: true,
            ..Own::default()
        }],
        ..Job::default()
    };
    let files = std::slice::from_ref(file);
    let done = engine::convert(Work::aside(), files, to, job).await.ok()?;
    done.files.into_iter().next().map(|made| made.file)
}

/// A picture no longer than `edge`, and the size of the original.
pub async fn picture(file: &Source, edge: u32) -> Option<(Shot, Option<[u32; 2]>)> {
    if native(file.format)
        && let Some((size, copy)) = engine::copy(&file.file, edge).await
    {
        let (held, id) = match copy {
            Some(copy) => (copy, "webp"),
            None => (file.file.clone(), file.format),
        };
        return Some((shot(held, id, size)?, Some(size)));
    }
    let (drawn, id) = match file.format {
        "svg" => (engine::drawing(&file.file, POSTER).await?, "png"),
        _ => (made(file, "jpg").await?, "jpg"),
    };
    let (size, copy) = engine::copy(&drawn, edge).await?;
    let (held, id) = match copy {
        Some(copy) => (copy, "webp"),
        None => (drawn, id),
    };
    Some((shot(held, id, size)?, None))
}

/// What a document says, whatever it is written in.
pub async fn page(file: &Source) -> Option<Face> {
    let html = match file.format {
        "html" => file.file.clone(),
        _ => made(file, "html").await?,
    };
    let parts = engine::leaf(&html).await?;
    (!parts.is_empty()).then_some(Face::Page(parts))
}

/// Pages of a PDF as small pictures, in the order they were asked for.
pub async fn leaves(file: &Source, pages: &[u32]) -> Vec<Url> {
    let job = Job {
        options: Options {
            max_edge: Some(LEAF),
            quality: Some(75),
            ..Options::default()
        },
        order: pages
            .iter()
            .map(|page| PageRef {
                page: *page,
                ..PageRef::default()
            })
            .collect(),
        ..Job::default()
    };
    let files = std::slice::from_ref(file);
    let done = engine::convert(Work::aside(), files, "jpg", job).await;
    let made = done.map(|d| d.files).unwrap_or_default();
    made.iter()
        .filter_map(|made| Url::of(&made.file, mime("jpg")))
        .collect()
}

/// The picture on a poster, a page, rows or a waveform.
pub async fn face(file: &Source) -> Option<(Face, Option<[u32; 2]>)> {
    let kind = format(file.format)?.kind;
    let face = match (kind, file.format) {
        (Kind::Image, _) => {
            let (shot, size) = picture(file, POSTER).await?;
            return Some((Face::Picture(shot), size));
        }
        (Kind::Video, _) if is_film(file) => {
            let (shot, _) = picture(file, POSTER).await?;
            return Some((Face::Picture(shot), None));
        }
        (Kind::Audio | Kind::Video, _) => {
            if file.file.size() > MOST_SOUND {
                return None;
            }
            let (heard, wave, id) = match engine::wave(&file.file).await {
                Some(wave) => (file.file.clone(), wave, file.format),
                None => {
                    let wav = made(file, "wav").await?;
                    let wave = engine::wave(&wav).await?;
                    (wav, wave, "wav")
                }
            };
            Face::Wave {
                seconds: wave.0,
                bars: wave.1,
                sound: Url::of(&heard, mime(id))?,
            }
        }
        (_, "csv" | "tsv") => Face::Rows(engine::rows(&file.file).await?),
        (Kind::Table, _) => Face::Rows(engine::rows(&made(file, "csv").await?).await?),
        (_, "html") => Face::Page(engine::leaf(&file.file).await?),
        (Kind::Data | Kind::Wrapped, _) | (_, "md" | "txt") if file.format != "bin" => {
            Face::Code(engine::words(&file.file, MOST_TEXT).await?)
        }
        (Kind::Document, _) => Face::Page(engine::leaf(&made(file, "html").await?).await?),
        _ => return None,
    };
    let empty = match &face {
        Face::Page(parts) => parts.is_empty(),
        Face::Code(text) => text.trim().is_empty(),
        Face::Rows(rows) => rows.is_empty(),
        _ => false,
    };
    (!empty).then_some((face, None))
}

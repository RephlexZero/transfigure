//! The only Rust that talks to `js/page.js`, which hands files to the engines.

use std::cell::OnceCell;

use formats::{Code, Engine, Engines, Failure, Fault, HEAD, Id, Job, Report, Route, Sniffed, TAIL};
use send_wrapper::SendWrapper;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::js_sys::{Array, Function, JSON, Object, Reflect, Uint8Array};

mod js {
    use super::*;

    #[wasm_bindgen(js_namespace = transfigure)]
    extern "C" {
        pub fn have() -> Array;
        pub fn lanes() -> usize;
        pub fn cancel();
        #[wasm_bindgen(catch)]
        pub async fn run(task: &Object, hear: Option<&Function>) -> Result<JsValue, JsValue>;
        #[wasm_bindgen(catch)]
        pub async fn dropped(transfer: &web_sys::DataTransfer) -> Result<JsValue, JsValue>;
        pub async fn keep_offline();
        pub async fn quick_to_show(svg: &web_sys::Blob) -> JsValue;
    }
}

pub use js::{cancel, keep_offline, lanes};

/// A file in the browser's keeping. Copies are the same file.
#[derive(Clone)]
pub struct Held(SendWrapper<web_sys::Blob>);

impl PartialEq for Held {
    fn eq(&self, other: &Self) -> bool {
        **self.0 == **other.0
    }
}

impl From<web_sys::Blob> for Held {
    fn from(blob: web_sys::Blob) -> Self {
        Self(SendWrapper::new(blob))
    }
}

impl Held {
    pub fn blob(&self) -> &web_sys::Blob {
        &self.0
    }

    pub fn size(&self) -> usize {
        self.0.size() as usize
    }

    /// Bytes from one place to another, or nothing when the file has moved or
    /// can't be read any more.
    pub async fn part(&self, from: usize, to: usize) -> Option<Vec<u8>> {
        let slice = self
            .0
            .slice_with_f64_and_f64(from as f64, to.min(self.size()) as f64)
            .ok()?;
        let buffer = JsFuture::from(slice.array_buffer()).await.ok()?;
        Some(Uint8Array::new(&buffer).to_vec())
    }

    /// Made here from bytes, such as the samples.
    pub fn new(bytes: &[u8]) -> Option<Self> {
        let parts = Array::of1(&Uint8Array::from(bytes));
        web_sys::Blob::new_with_u8_array_sequence(&parts)
            .ok()
            .map(Self::from)
    }

    /// Whether showing it as a picture could freeze the page: a small SVG can
    /// ask for hours of drawing.
    pub async fn quick_to_show(&self, ext: &str) -> bool {
        !ext.starts_with("svg") || js::quick_to_show(&self.0).await.is_truthy()
    }

    /// An address for showing or saving it. The caller gives it back.
    pub fn url(&self, mime: &str) -> Option<String> {
        let typed = self
            .0
            .slice_with_f64_and_f64_and_content_type(0.0, self.0.size(), mime)
            .ok()?;
        web_sys::Url::create_object_url_with_blob(&typed).ok()
    }
}

/// What kind of file it is, from its first and last bytes and its name.
pub async fn look(name: &str, file: &Held) -> Option<Sniffed> {
    let head = file.part(0, HEAD).await?;
    let tail = file
        .part(file.size().saturating_sub(TAIL), file.size())
        .await?;
    Some(formats::sniff(&head, &tail, name))
}

/// The engines this build came with.
pub fn have() -> Engines {
    thread_local!(static HAVE: OnceCell<Engines> = const { OnceCell::new() });
    HAVE.with(|have| {
        *have.get_or_init(|| {
            js::have()
                .iter()
                .filter_map(|name| Engine::named(&name.as_string()?))
                .collect()
        })
    })
}

#[derive(Clone, PartialEq)]
pub struct Made {
    pub name: String,
    pub file: Held,
}

pub struct Done {
    pub files: Vec<Made>,
    pub report: Report,
}

/// A file on its way in.
#[derive(Clone)]
pub struct Source {
    pub name: String,
    pub format: Id,
    pub file: Held,
}

/// Converts files, one result for each or one from all of them.
pub async fn convert(id: usize, files: &[Source], to: &str, mut job: Job) -> Result<Done, Failure> {
    let text = |f: &Source| matches!(f.format, "txt" | "md" | "html") || to == "base64";
    if files.iter().any(|f| f.file.size() == 0 && !text(f)) && to != "zip" {
        return Err(Fault::Empty.into());
    }
    let have = have();
    let from: Vec<Id> = files.iter().map(|f| f.format).collect();
    let mut route = formats::route(&from, to, &job, &have)
        .ok_or_else(|| Fault::from("This can’t be converted here."))?;
    let (mut turned, mut partial) = (false, false);
    loop {
        let (fault, at) = match run(id, files, &route, &job).await {
            Ok(mut done) => {
                if let [_] = files
                    && done.report.has(Code::HighsLost)
                    && let Some(full) = in_full(id, files, &route, &job).await
                {
                    done = full;
                }
                for made in &mut done.files {
                    let name = std::mem::take(&mut made.name);
                    made.name = files
                        .iter()
                        .fold(name, |n, f| formats::names::beside(n, &f.name));
                }
                return Ok(done);
            }
            Err((Failure::Fault(fault), at)) => (fault, at),
            Err((other, _)) => return Err(other),
        };
        match formats::detour(&route, at, &fault, &have) {
            Some(other) if !turned => {
                turned = true;
                route = other;
            }
            // Most of a picture or a recording beats none of it, and a note
            // says what is missing.
            _ if matches!(fault, Fault::Truncated { kept } if kept > 0.0) && !partial => {
                partial = true;
                job.own.resize(files.len(), Default::default());
                job.own.iter_mut().for_each(|own| own.accept_partial = true);
            }
            _ => return Err(fault.into()),
        }
    }
}

/// HE-AAC again, with the pitches that our own decoder leaves out, where the
/// browser can read them.
async fn in_full(id: usize, files: &[Source], route: &Route, job: &Job) -> Option<Done> {
    let fault = Fault::Elsewhere {
        why: Code::HighsLost,
    };
    let route = formats::detour(route, 0, &fault, &have())?;
    run(id, files, &route, job).await.ok()
}

fn object<T: serde::Serialize>(value: &T) -> JsValue {
    serde_json::to_string(value)
        .ok()
        .and_then(|text| JSON::parse(&text).ok())
        .unwrap_or_default()
}

fn get(of: &JsValue, key: &str) -> JsValue {
    Reflect::get(of, &key.into()).unwrap_or_default()
}

fn set(of: &Object, key: &str, value: &JsValue) {
    // Setting a plain property on a fresh object can't fail.
    let _ = Reflect::set(of, &key.into(), value);
}

/// Fails with the file it was about, counted from 0.
async fn run(
    id: usize,
    files: &[Source],
    route: &Route,
    job: &Job,
) -> Result<Done, (Failure, usize)> {
    #[derive(serde::Serialize)]
    struct About<'a> {
        name: &'a str,
        id: Id,
    }
    let about: Vec<About> = files
        .iter()
        .map(|f| About {
            name: &f.name,
            id: f.format,
        })
        .collect();
    let task = Object::new();
    set(&task, "id", &(id as f64).into());
    let blobs: Array = files.iter().map(|f| JsValue::from(f.file.blob())).collect();
    set(&task, "files", &blobs);
    set(&task, "about", &object(&about));
    set(&task, "route", &object(route));
    set(&task, "job", &object(job));
    match js::run(&task, None).await {
        Ok(done) => Ok(received(&done)),
        Err(e) => Err(failure(&e)),
    }
}

fn received(done: &JsValue) -> Done {
    let files = Array::from(&get(done, "files"))
        .iter()
        .filter_map(|f| {
            Some(Made {
                name: get(&f, "name").as_string()?,
                file: get(&f, "blob").dyn_into::<web_sys::Blob>().ok()?.into(),
            })
        })
        .collect();
    let reports: Vec<Report> = JSON::stringify(&get(done, "reports"))
        .ok()
        .and_then(|text| serde_json::from_str(&String::from(text)).ok())
        .unwrap_or_default();
    Done {
        files,
        report: reports.into_iter().fold(Report::default(), Report::then),
    }
}

fn failure(e: &JsValue) -> (Failure, usize) {
    let at = get(e, "file").as_f64().unwrap_or(0.0) as usize;
    if let Some(text) = get(e, "fault").as_string() {
        let fault = serde_json::from_str(&text).unwrap_or(Fault::Other { message: text });
        return (fault.into(), at);
    }
    let why = match e.as_string().as_deref() {
        Some("missing") => Failure::Missing,
        Some("cancelled") => Failure::Cancelled,
        _ => Failure::Crashed,
    };
    (why, at)
}

/// Files in a drop, including those inside folders.
pub async fn dropped(transfer: &web_sys::DataTransfer) -> Vec<web_sys::File> {
    js::dropped(transfer)
        .await
        .map(|list| {
            Array::from(&list)
                .iter()
                .filter_map(|f| f.dyn_into().ok())
                .collect()
        })
        .unwrap_or_default()
}

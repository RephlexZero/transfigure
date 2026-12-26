//! The only Rust that talks to `js/page.js`, which hands files to the engines.

use std::cell::{Cell, OnceCell};
use std::rc::Rc;
use std::sync::Arc;

use crate::few::Map;
use formats::{
    ABOUT, Code, Engine, Engines, Failure, Fault, HEAD, Hop, Id, Job, Kind, Note, Report, Route,
    Sniffed, TAIL,
};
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
        pub fn working(on: bool);
        #[wasm_bindgen(catch)]
        pub async fn run(task: &Object, hear: Option<&Function>) -> Result<JsValue, JsValue>;
        pub async fn keep_offline();
        #[wasm_bindgen(catch)]
        pub async fn samples(which: &str) -> Result<JsValue, JsValue>;
        #[wasm_bindgen(catch)]
        pub async fn press(
            job: &str,
            blob: &web_sys::Blob,
            more: &JsValue,
        ) -> Result<JsValue, JsValue>;
        #[wasm_bindgen(catch)]
        pub async fn drawing(svg: &web_sys::Blob, edge: u32) -> Result<JsValue, JsValue>;
        #[wasm_bindgen(catch)]
        pub async fn wave(sound: &web_sys::Blob) -> Result<JsValue, JsValue>;
        #[wasm_bindgen(catch)]
        pub async fn words(text: &web_sys::Blob, most: u32) -> Result<JsValue, JsValue>;
        #[wasm_bindgen(catch)]
        pub async fn leaf(html: &web_sys::Blob) -> Result<JsValue, JsValue>;
        #[wasm_bindgen(catch)]
        pub async fn rows(table: &web_sys::Blob) -> Result<JsValue, JsValue>;
        #[wasm_bindgen(catch)]
        pub async fn halftone(
            blue: &web_sys::Element,
            red: &web_sys::Element,
            blob: &web_sys::Blob,
        ) -> Result<JsValue, JsValue>;
        pub fn seen(el: &web_sys::Element, then: &Function);
        pub fn plate(side: &str, word: &str) -> String;
        pub fn roll(plate: &web_sys::Element, word: &str, knock: bool);
    }
}

pub use js::{cancel, halftone, keep_offline, lanes, plate, roll, seen, working};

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
            let all = js::have();
            let all = all.iter().filter_map(|name| name.as_string());
            #[cfg(feature = "video")]
            let all = crate::film::able(all);
            all.filter_map(|name| Engine::named(&name)).collect()
        })
    })
}

#[cfg(feature = "video")]
pub use crate::film::ask as ask_films;

#[derive(Clone, PartialEq)]
pub struct Made {
    pub name: String,
    pub file: Held,
    #[cfg(feature = "video")]
    _kept: crate::film::Kept,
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
    pub password: Option<Arc<str>>,
}

/// Converts files, one result for each or one from all of them. Fails with
/// the file it was about, counted from 0.
pub async fn convert(
    work: Work,
    files: &[Source],
    to: &str,
    mut job: Job,
) -> Result<Done, (Failure, usize)> {
    let text = |f: &Source| matches!(f.format, "txt" | "md" | "html") || to == "base64";
    let empty = |f: &Source| f.file.size() == 0 && f.format != "bin" && !text(f);
    if let Some(at) = files.iter().position(empty) {
        return Err((Fault::Empty.into(), at));
    }
    let have = have();
    let from: Vec<Id> = files.iter().map(|f| f.format).collect();
    let mut route = formats::route(&from, to, &job, &have)
        .ok_or_else(|| (Fault::from("This can’t be converted here.").into(), 0))?;
    let (mut turned, mut partial) = (false, false);
    loop {
        let (fault, at) = match run(&work, files, &route, &job).await {
            Ok(mut done) => {
                if let [_] = files
                    && done.report.has(Code::HighsLost)
                    && let Some(full) = in_full(&work, files, &route, &job).await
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
            Err(other) => return Err(other),
        };
        match formats::detour(&route, at, &fault, &have) {
            Some(other) if !turned => {
                turned = true;
                route = other;
            }
            // Most of a recording beats none of it, and a note says what is
            // missing. For a picture that is the visitor's choice.
            _ if matches!(fault, Fault::Truncated { kept } if kept > 0.0)
                && !partial
                && !is_picture(files[at].format) =>
            {
                partial = true;
                job.own.resize(files.len(), Default::default());
                job.own.iter_mut().for_each(|own| own.accept_partial = true);
            }
            _ => return Err((fault.into(), at)),
        }
    }
}

/// HE-AAC again, with the pitches that our own decoder leaves out, where the
/// browser can read them.
async fn in_full(work: &Work, files: &[Source], route: &Route, job: &Job) -> Option<Done> {
    let fault = Fault::Elsewhere {
        why: Code::HighsLost,
    };
    let route = formats::detour(route, 0, &fault, &have())?;
    run(work, files, &route, job).await.ok()
}

/// The words kept under names in a JSON text.
pub fn pairs(text: &str) -> Map<String, String> {
    let kept = JSON::parse(text).ok().and_then(|v| v.dyn_into().ok());
    let all = kept
        .map(|v: Object| Object::entries(&v))
        .unwrap_or_default();
    list(&all, |pair| {
        <[String; 2]>::try_from(strings(&pair)).ok().map(Into::into)
    })
    .into_iter()
    .collect()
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
    work: &Work,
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
    set(&task, "id", &work.id.into());
    set(&task, "aside", &work.aside.into());
    let blobs: Array = files.iter().map(|f| JsValue::from(f.file.blob())).collect();
    set(&task, "files", &blobs);
    set(&task, "about", &object(&about));
    set(&task, "route", &object(route));
    let mut job = job.clone();
    job.own.resize(files.len(), Default::default());
    for (own, file) in job.own.iter_mut().zip(files) {
        own.password = file.password.as_deref().map(Into::into);
    }
    set(&task, "job", &object(&job));
    let hear = work.hear.as_ref().map(|hear| {
        let hear = hear.clone();
        Closure::<dyn Fn(f64, f64)>::new(move |done, total| hear(done, total))
    });
    let hear = hear.as_ref().map(|h| h.as_ref().unchecked_ref());
    match js::run(&task, hear).await {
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
                #[cfg(feature = "video")]
                _kept: crate::film::Kept::of(&get(&f, "blob")),
            })
        })
        .collect();
    let reports = list(&get(done, "reports"), |r| Some(report(&r)));
    Done {
        files,
        report: reports.into_iter().fold(Report::default(), Report::then),
    }
}

// What engines say is read value by value. Letting serde do it takes ten
// times the code, and everyone waits for that.

fn number(value: JsValue) -> Option<u32> {
    value.as_f64().map(|n| n as u32)
}

fn list<T>(value: &JsValue, one: impl FnMut(JsValue) -> Option<T>) -> Vec<T> {
    let all = value.dyn_ref::<Array>();
    all.map(|all| all.iter().filter_map(one).collect())
        .unwrap_or_default()
}

fn strings(value: &JsValue) -> Vec<String> {
    list(value, |v| v.as_string())
}

fn report(r: &JsValue) -> Report {
    Report {
        notes: list(&get(r, "notes"), |n| {
            Some(Note {
                code: Code::named(&get(&n, "code").as_string()?)?,
                count: number(get(&n, "count"))?,
                what: strings(&get(&n, "what")),
            })
        }),
        size: match list(&get(r, "size"), number)[..] {
            [w, h] => Some([w, h]),
            _ => None,
        },
        seconds: get(r, "seconds").as_f64(),
        pages: number(get(r, "pages")),
        sheets: strings(&get(r, "sheets")),
        untouched: get(r, "untouched").is_truthy(),
    }
}

fn fault(text: &str) -> Option<Fault> {
    let f = JSON::parse(text).ok()?;
    let word = |key| get(&f, key).as_string();
    Some(match &word("fault")?[..] {
        "Empty" => Fault::Empty,
        "Damaged" => Fault::Damaged,
        "NoText" => Fault::NoText,
        "Truncated" => Fault::Truncated {
            kept: get(&f, "kept").as_f64()? as f32,
        },
        "Locked" => Fault::Locked {
            tried: get(&f, "tried").is_truthy(),
        },
        "Refused" => Fault::Refused {
            what: word("what")?,
        },
        "OverLimit" => Fault::OverLimit {
            least: get(&f, "least").as_f64()? as u64,
        },
        "TooBig" => Fault::TooBig,
        "Needs" => Fault::Needs {
            packs: strings(&get(&f, "packs")),
        },
        "Elsewhere" => Fault::Elsewhere {
            why: Code::named(&word("why")?)?,
        },
        "Other" => Fault::Other {
            message: word("message")?,
        },
        _ => return None,
    })
}

fn failure(e: &JsValue) -> (Failure, usize) {
    let at = get(e, "file").as_f64().unwrap_or(0.0) as usize;
    if let Some(text) = get(e, "fault").as_string() {
        let fault = fault(&text).unwrap_or(Fault::Other { message: text });
        return (fault.into(), at);
    }
    let why = match e.as_string().as_deref() {
        Some("missing") => Failure::Missing,
        Some("cancelled") => Failure::Cancelled,
        _ => Failure::Crashed,
    };
    (why, at)
}

/// Who a conversion is for.
#[derive(Clone, Default)]
pub struct Work {
    pub id: u32,
    /// Not part of the run: a preview, or trying out a size.
    pub aside: bool,
    /// Told how far it is, where the engine knows.
    pub hear: Option<Rc<dyn Fn(f64, f64)>>,
}

impl Work {
    pub fn aside() -> Self {
        thread_local!(static LAST: Cell<u32> = const { Cell::new(1 << 30) });
        Self {
            id: LAST.replace(LAST.get() + 1),
            aside: true,
            hear: None,
        }
    }
}

pub fn is_picture(id: &str) -> bool {
    formats::format(id).is_some_and(|f| f.kind == Kind::Image)
}

/// What a file says about itself, without converting it.
pub async fn about(file: &Source) -> Result<Report, Failure> {
    let route = Route {
        each: vec![route_about(file.format)?],
        all: None,
    };
    run(
        &Work::aside(),
        std::slice::from_ref(file),
        &route,
        &Job::default(),
    )
    .await
    .map(|done| done.report)
    .map_err(|(failure, _)| failure)
}

fn route_about(from: Id) -> Result<Vec<Hop>, Fault> {
    formats::route(&[from], ABOUT, &Job::default(), &have())
        .and_then(|mut r| r.each.pop())
        .ok_or_else(|| Fault::from("Nothing here can read this."))
}

/// A picture's pixels, decoded once so that it can be written many times.
pub struct Pixels {
    from: Source,
    hops: Vec<Hop>,
}

/// Decodes a picture as far as its route to `to` allows.
pub async fn pixels(file: &Source, to: &str, job: &Job) -> Result<Pixels, Failure> {
    let have = have();
    let route = formats::route(&[file.format], to, job, &have)
        .and_then(|mut r| r.each.pop())
        .ok_or(Fault::Damaged)?;
    let decode = formats::route(&[file.format], "raw", job, &have)
        .and_then(|mut r| r.each.pop())
        .ok_or(Fault::Damaged)?;
    let whole = Route {
        each: vec![decode],
        all: None,
    };
    let done = run(&Work::aside(), std::slice::from_ref(file), &whole, job)
        .await
        .map_err(|(failure, _)| failure)?;
    let raw = done.files.into_iter().next().ok_or(Fault::Damaged)?;
    let last = route.last().ok_or(Fault::Damaged)?;
    Ok(Pixels {
        hops: vec![Hop {
            from: "raw".into(),
            ..last.clone()
        }],
        from: Source {
            format: "raw",
            file: raw.file,
            name: file.name.clone(),
            password: None,
        },
    })
}

impl Pixels {
    pub async fn write(&self, job: &Job) -> Result<Done, Failure> {
        let route = Route {
            each: vec![self.hops.clone()],
            all: None,
        };
        run(
            &Work::aside(),
            std::slice::from_ref(&self.from),
            &route,
            job,
        )
        .await
        .map_err(|(failure, _)| failure)
    }
}

// ── What a page can read of a file itself ───────────────

pub async fn samples(which: &str) -> Vec<web_sys::File> {
    js::samples(which)
        .await
        .map(|list| {
            Array::from(&list)
                .iter()
                .filter_map(|f| f.dyn_into().ok())
                .collect()
        })
        .unwrap_or_default()
}

fn blob(value: &JsValue) -> Option<Held> {
    value.dyn_ref::<web_sys::Blob>().cloned().map(Held::from)
}

/// A picture's width and height, and a copy no longer than `edge` when it is.
pub async fn copy(picture: &Held, edge: u32) -> Option<([u32; 2], Option<Held>)> {
    let more = Object::new();
    set(&more, "edge", &edge.into());
    set(&more, "type", &"image/webp".into());
    let made = js::press("copy", picture.blob(), &more).await.ok()?;
    let side = |key| get(&made, key).as_f64().map(|n| n as u32);
    Some(([side("w")?, side("h")?], blob(&get(&made, "blob"))))
}

/// How alike two pictures look, from 0 to 1.
pub async fn likeness(a: &Held, b: &Held) -> Option<f64> {
    let more = Object::new();
    set(&more, "other", b.blob());
    js::press("like", a.blob(), &more).await.ok()?.as_f64()
}

pub async fn drawing(svg: &Held, edge: u32) -> Option<Held> {
    blob(&js::drawing(svg.blob(), edge).await.ok()?)
}

pub async fn wave(sound: &Held) -> Option<(f64, Vec<f64>)> {
    let made = Array::from(&js::wave(sound.blob()).await.ok()?);
    Some((made.get(0).as_f64()?, list(&made.get(1), |v| v.as_f64())))
}

pub async fn words(text: &Held, most: u32) -> Option<String> {
    js::words(text.blob(), most).await.ok()?.as_string()
}

pub async fn leaf(html: &Held) -> Option<Vec<(String, String)>> {
    let made = js::leaf(html.blob()).await.ok()?;
    Some(list(&made, |pair| {
        <[String; 2]>::try_from(strings(&pair)).ok().map(Into::into)
    }))
}

pub async fn rows(table: &Held) -> Option<Vec<Vec<String>>> {
    let made = js::rows(table.blob()).await.ok()?;
    Some(list(&made, |row| Some(strings(&row))))
}

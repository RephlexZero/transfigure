//! Conversions off the main thread. The page's own wasm module is handed to
//! background workers (see `engine.js`); where workers
//! aren't available the same code runs here instead.

use converter::archive::{self, ArchiveEntry};
use converter::{Output, Part};
use wasm_bindgen::prelude::*;
use web_sys::js_sys::{Array, Object, Reflect, Uint8Array};

use crate::utils::next_tick;

mod js {
    use super::*;

    #[wasm_bindgen(js_namespace = transfigure)]
    extern "C" {
        pub fn lanes() -> usize;
        pub fn cancel();
        #[wasm_bindgen(catch)]
        pub async fn run(
            module: &JsValue,
            job: &JsValue,
            transfer: &Array,
        ) -> Result<JsValue, JsValue>;
        #[wasm_bindgen(catch)]
        pub async fn dropped(transfer: &web_sys::DataTransfer) -> Result<JsValue, JsValue>;
        pub async fn draw_svg(bytes: &Uint8Array, longest: u32) -> JsValue;
        pub async fn keep_offline();
    }
}

pub use js::{cancel, keep_offline, lanes};

#[derive(Debug)]
pub enum Failure {
    /// Stopped on request; not a problem with the file.
    Cancelled,
    Message(String),
}

const CRASH: &str =
    "The converter stopped on this file. It may be damaged, or too large for this device’s memory.";

/// `None` means workers can't run here.
async fn in_worker(job: &Object, transfer: &Array) -> Option<Result<JsValue, Failure>> {
    match js::run(&wasm_bindgen::module(), job, transfer).await {
        Ok(out) => Some(Ok(out)),
        Err(e) => {
            let e = e.as_string().unwrap_or_default();
            match e.as_str() {
                "unavailable" => None,
                "cancelled" => Some(Err(Failure::Cancelled)),
                _ => Some(Err(Failure::Message(
                    e.strip_prefix("error:").unwrap_or(CRASH).to_string(),
                ))),
            }
        }
    }
}

fn set(job: &Object, key: &str, value: &JsValue) {
    // Setting a plain property on a fresh object can't fail.
    let _ = Reflect::set(job, &key.into(), value);
}

/// Conversion results cross the worker boundary as plain objects, so the
/// files move instead of being copied.
fn to_js(output: Output) -> JsValue {
    let (files, notes) = (Array::new(), Array::new());
    for part in output.files {
        let file = Object::new();
        set(&file, "label", &part.label.into());
        set(&file, "data", &Uint8Array::from(part.data.as_slice()));
        files.push(&file);
    }
    for note in output.notes {
        notes.push(&note.into());
    }
    let out = Object::new();
    set(&out, "files", &files);
    set(&out, "notes", &notes);
    out.into()
}

fn from_js(out: &JsValue) -> Output {
    let get = |of: &JsValue, key: &str| Reflect::get(of, &key.into()).unwrap_or_default();
    Output {
        files: Array::from(&get(out, "files"))
            .iter()
            .map(|f| Part {
                label: get(&f, "label").as_string().unwrap_or_default(),
                data: Uint8Array::new(&get(&f, "data")).to_vec(),
            })
            .collect(),
        notes: Array::from(&get(out, "notes"))
            .iter()
            .filter_map(|n| n.as_string())
            .collect(),
    }
}

/// What to do with a file.
#[derive(Clone, serde::Serialize)]
pub struct Order {
    pub from: String,
    pub to: String,
    pub quality: u8,
    pub max_edge: Option<u32>,
    /// Set when `bytes` are plain RGBA pixels, already drawn by the browser.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pixels: Option<(u32, u32)>,
}

/// Only the browser has the fonts to draw an SVG's text, so it does that part.
async fn draw(bytes: &[u8], order: &Order) -> Option<(Uint8Array, (u32, u32), Vec<String>)> {
    let is_picture = order.from == "svg" && order.to != "base64";
    let drawn = match is_picture {
        true => js::draw_svg(&Uint8Array::from(bytes), order.max_edge.unwrap_or(0)).await,
        false => return None,
    };
    let get = |key: &str| Reflect::get(&drawn, &key.into()).unwrap_or_default();
    let side = |key: &str| get(key).as_f64().map(|n| n as u32);
    let size = (side("width")?, side("height")?);
    let notes = Array::from(&get("notes"))
        .iter()
        .filter_map(|n| n.as_string())
        .collect();
    Some((get("data").dyn_into().ok()?, size, notes))
}

pub async fn convert(bytes: &[u8], mut order: Order) -> Result<Output, Failure> {
    let (input, notes) = match draw(bytes, &order).await {
        Some((pixels, size, notes)) => {
            order.pixels = Some(size);
            (pixels, notes)
        }
        None => (Uint8Array::from(bytes), Vec::new()),
    };
    let config = serde_json::to_string(&order).unwrap_or_default();
    let job = Object::new();
    set(&job, "bytes", &input);
    set(&job, "config", &config.as_str().into());
    if let Some(result) = in_worker(&job, &Array::of1(&input.buffer())).await {
        return result.map(|out| from_js(&out).notes(notes));
    }
    next_tick().await;
    converter::convert_file(&input.to_vec(), &config)
        .map(|out| out.notes(notes))
        .map_err(Failure::Message)
}

pub async fn pack(entries: Vec<ArchiveEntry>, format: &str) -> Result<Vec<u8>, Failure> {
    let (job, names, files, transfer) = (Object::new(), Array::new(), Array::new(), Array::new());
    for e in &entries {
        let data = Uint8Array::from(e.data.as_slice());
        names.push(&e.name.as_str().into());
        transfer.push(&data.buffer());
        files.push(&data);
    }
    set(&job, "names", &names);
    set(&job, "files", &files);
    set(&job, "format", &format.into());
    if let Some(result) = in_worker(&job, &transfer).await {
        return result.map(|out| Uint8Array::new(&out).to_vec());
    }
    next_tick().await;
    build_archive(&entries, format).map_err(Failure::Message)
}

fn build_archive(entries: &[ArchiveEntry], format: &str) -> Result<Vec<u8>, String> {
    match format {
        "tar.gz" => archive::create_tar_gz(entries),
        "tar.xz" => archive::create_tar_xz(entries),
        "7z" => archive::create_7z(entries),
        _ => archive::create_zip(entries),
    }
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

// ── Called inside the workers ───────────────────────

#[wasm_bindgen]
pub fn worker_convert(bytes: Vec<u8>, config: String) -> Result<JsValue, String> {
    converter::convert_file(&bytes, &config).map(to_js)
}

#[wasm_bindgen]
pub fn worker_archive(
    names: Vec<String>,
    files: Vec<Uint8Array>,
    format: String,
) -> Result<Vec<u8>, String> {
    let entries: Vec<ArchiveEntry> = names
        .into_iter()
        .zip(files)
        .map(|(name, data)| ArchiveEntry {
            name,
            data: data.to_vec(),
        })
        .collect();
    build_archive(&entries, &format)
}

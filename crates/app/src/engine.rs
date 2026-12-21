//! Conversions off the main thread. The page's own wasm module is handed to
//! background workers (see `js/engine.js` and `worker.js`); where workers
//! aren't available the same code runs here instead.

use converter::archive::{self, ArchiveEntry};
use wasm_bindgen::prelude::*;
use web_sys::js_sys::{Array, Object, Reflect, Uint8Array};

use crate::utils::next_tick;

mod js {
    use super::*;

    #[wasm_bindgen(module = "/js/engine.js")]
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
async fn in_worker(job: &Object, transfer: &Array) -> Option<Result<Vec<u8>, Failure>> {
    match js::run(&wasm_bindgen::module(), job, transfer).await {
        Ok(out) => Some(Ok(Uint8Array::new(&out).to_vec())),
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

pub async fn convert(bytes: &[u8], config: &str) -> Result<Vec<u8>, Failure> {
    let job = Object::new();
    let input = Uint8Array::from(bytes);
    set(&job, "bytes", &input);
    set(&job, "config", &config.into());
    if let Some(result) = in_worker(&job, &Array::of1(&input.buffer())).await {
        return result;
    }
    next_tick().await;
    converter::convert(bytes, config).map_err(Failure::Message)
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
        return result;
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
pub fn worker_convert(bytes: Vec<u8>, config: String) -> Result<Vec<u8>, String> {
    converter::convert(&bytes, &config)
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

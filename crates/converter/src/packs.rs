//! Fonts and similar files that an engine asks for only when it meets text
//! that needs them. A conversion that lacks some fails with `Needs`, the page
//! fetches them, and it runs again.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use formats::Fault;

static PACKS: LazyLock<Mutex<HashMap<String, Arc<[u8]>>>> = LazyLock::new(Mutex::default);

pub fn provide(name: &str, bytes: Vec<u8>) {
    let mut packs = PACKS.lock().unwrap_or_else(PoisonError::into_inner);
    packs.insert(name.to_string(), bytes.into());
}

pub fn get(name: &str) -> Result<Arc<[u8]>, Fault> {
    let packs = PACKS.lock().unwrap_or_else(PoisonError::into_inner);
    packs.get(name).cloned().ok_or_else(|| Fault::Needs {
        packs: vec![name.to_string()],
    })
}

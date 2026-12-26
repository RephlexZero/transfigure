//! Choices, never files, remembered between visits. Storage can be blocked,
//! in which case nothing is remembered.

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok()?
}

pub fn load(key: &str) -> Option<String> {
    storage()?.get_item(&format!("transfigure.{key}")).ok()?
}

pub fn save(key: &str, value: &str) {
    if let Some(s) = storage() {
        let _ = s.set_item(&format!("transfigure.{key}"), value);
    }
}

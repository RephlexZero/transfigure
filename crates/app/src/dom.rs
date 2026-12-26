//! The page's own elements, which were there before the app.

use leptos::prelude::*;
use wasm_bindgen::{JsCast, JsValue, prelude::Closure};
use web_sys::{Element, HtmlElement};

pub fn el(id: &str) -> Option<HtmlElement> {
    document().get_element_by_id(id)?.dyn_into().ok()
}

pub fn find(selector: &str) -> Option<HtmlElement> {
    document().query_selector(selector).ok()??.dyn_into().ok()
}

pub fn set(of: &Element, name: &str, value: Option<&str>) {
    let _ = match value {
        Some(value) if of.get_attribute(name).as_deref() == Some(value) => Ok(()),
        Some(value) => of.set_attribute(name, value),
        None => of.remove_attribute(name),
    };
}

pub fn style(of: &HtmlElement, name: &str, value: &str) {
    let _ = of.style().set_property(name, value);
}

pub fn toggle(of: &Element, class: &str, on: bool) {
    let _ = of.class_list().toggle_with_force(class, on);
}

/// Focus without moving the page.
pub fn focus(of: &HtmlElement) {
    let quietly = web_sys::FocusOptions::new();
    quietly.set_prevent_scroll(true);
    let _ = of.focus_with_options(&quietly);
}

pub fn focus_main() {
    if let Some(button) = el("main-btn") {
        focus(&button);
    }
}

/// Text for `innerHTML`.
pub fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out += "&amp;",
            '<' => out += "&lt;",
            '>' => out += "&gt;",
            '"' => out += "&quot;",
            c => out.push(c),
        }
    }
    out
}

pub fn icon(name: &str) -> String {
    format!(r##"<svg aria-hidden="true"><use href="#i-{name}"/></svg>"##)
}

/// Follows a media query for as long as the page is open.
pub fn media(query: &str) -> ReadSignal<bool> {
    let list = window().match_media(query).ok().flatten();
    let (now, set) = signal(list.as_ref().is_some_and(|l| l.matches()));
    if let Some(list) = list {
        let watched = list.clone();
        let hear = Closure::<dyn Fn()>::new(move || set.set(watched.matches()));
        let hear: JsValue = hear.into_js_value();
        let _ = list.add_event_listener_with_callback("change", hear.unchecked_ref());
    }
    now
}

/// A memo that belongs to one part of the page. When that part is replaced,
/// something that listens to it may still run once more, and then it answers
/// with nothing at all instead of a panic.
pub struct Known<T: Send + Sync + 'static>(Memo<T>);

impl<T: Send + Sync + 'static> Clone for Known<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Send + Sync + 'static> Copy for Known<T> {}

pub fn known<T: PartialEq + Send + Sync + 'static>(
    f: impl Fn(Option<&T>) -> T + Send + Sync + 'static,
) -> Known<T> {
    Known(Memo::new(f))
}

impl<T: Send + Sync + 'static> Known<T> {
    pub fn with<R: Default>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.0.try_with(f).unwrap_or_default()
    }

    pub fn track(&self) {
        self.0.try_with(|_| ());
    }
}

impl<T: Clone + Default + Send + Sync + 'static> Known<T> {
    pub fn get(&self) -> T {
        self.0.try_get().unwrap_or_default()
    }

    pub fn get_untracked(&self) -> T {
        self.0.try_get_untracked().unwrap_or_default()
    }
}

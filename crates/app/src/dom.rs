//! The page's own elements, which were there before the app.

use std::any::Any;
use std::marker::PhantomData;
use std::sync::Arc;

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

/// Runs now, and again whenever something it read has changed.
pub fn effect(f: impl Fn() + 'static) {
    let f: Box<dyn Fn()> = Box::new(f);
    Effect::new(move |_| f());
}

/// Some value and how to compare it. Every memo has this one type inside, for
/// each type of memo takes 2 KB of code.
#[derive(Clone)]
struct Thing {
    value: Arc<dyn Any + Send + Sync>,
    same: fn(&dyn Any, &dyn Any) -> bool,
}

impl PartialEq for Thing {
    fn eq(&self, other: &Self) -> bool {
        (self.same)(&*self.value, &*other.value)
    }
}

/// A memo that belongs to one part of the page. When that part is replaced,
/// something that listens to it may still run once more, and then it answers
/// with nothing at all instead of a panic.
pub struct Known<T>(Memo<Thing>, PhantomData<fn() -> T>);

impl<T> Clone for Known<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Known<T> {}

pub fn known<T: PartialEq + Send + Sync + 'static>(
    f: impl Fn() -> T + Send + Sync + 'static,
) -> Known<T> {
    let same = |a: &dyn Any, b: &dyn Any| match (a.downcast_ref::<T>(), b.downcast_ref()) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    };
    let make = move || Thing {
        value: Arc::new(f()),
        same,
    };
    Known(remember(Box::new(make)), PhantomData)
}

fn remember(make: Box<dyn Fn() -> Thing + Send + Sync>) -> Memo<Thing> {
    Memo::new(move |_| make())
}

impl<T: 'static> Known<T> {
    pub fn with<R: Default>(&self, f: impl FnOnce(&T) -> R) -> R {
        let now = self.0.try_get();
        let now = now.as_ref().and_then(|t| t.value.downcast_ref());
        now.map(f).unwrap_or_default()
    }

    pub fn track(&self) {
        self.0.try_with(|_| ());
    }
}

impl<T: Clone + Default + 'static> Known<T> {
    pub fn get(&self) -> T {
        self.with(T::clone)
    }

    pub fn get_untracked(&self) -> T {
        let now = self.0.try_get_untracked();
        let now = now.as_ref().and_then(|t| t.value.downcast_ref());
        now.cloned().unwrap_or_default()
    }
}

use formats::Format;
use leptos::ev;
use leptos::html;
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use super::hero::{Header, Hero};
use super::icons::{Ic, Icon};
use super::queue::Queue;
use super::viewer::Viewer;
use crate::engine::{self, Held};
use crate::state::Batch;

/// Opens the hidden file input. Shared through context so any "choose
/// files" control can use it.
#[derive(Clone, Copy)]
pub struct Picker(NodeRef<html::Input>);

impl Picker {
    pub fn open(&self) {
        if let Some(input) = self.0.get_untracked() {
            let el: &web_sys::HtmlInputElement = &input;
            el.click();
        }
    }

    /// Open the file dialog showing only `from` files.
    pub fn open_for(&self, from: &str) {
        if let Some(input) = self.0.get_untracked() {
            let el: &web_sys::HtmlInputElement = &input;
            el.set_accept(&accept(|f| f.id == from));
            el.click();
            el.set_accept(&accept_all());
        }
    }
}

fn accept(wanted: impl Fn(&Format) -> bool) -> String {
    formats::FORMATS
        .iter()
        .filter(|f| wanted(f))
        .flat_map(|f| f.exts)
        .map(|ext| format!(".{ext}"))
        .collect::<Vec<_>>()
        .join(",")
}

fn accept_all() -> String {
    accept(|f| f.id == "base64" || formats::first(f.id, &engine::have()).is_some())
}

/// Look at files and queue them together, in the order given, so a dropped
/// batch lands in one update. Only a piece of each is read for now.
async fn read_files(files: Vec<web_sys::File>, batch: Batch) {
    let mut known = Vec::new();
    let mut unreadable = Vec::new();
    for file in files {
        let name = file.name();
        let held = Held::from(web_sys::Blob::from(file));
        match engine::look(&name, &held).await {
            Some(seen) => known.push((name, held, seen)),
            None => unreadable.push(name),
        }
    }
    batch.notice.set(match unreadable.as_slice() {
        [] => None,
        [one] => Some(format!(
            "{one} couldn’t be opened. It may be too large for this browser, or it may have moved."
        )),
        many => Some(format!(
            "{} files couldn’t be opened. They may be too large for this browser, or may have moved.",
            many.len()
        )),
    });
    batch.add(known);
}

fn list_files(list: &web_sys::FileList) -> Vec<web_sys::File> {
    (0..list.length()).filter_map(|i| list.get(i)).collect()
}

fn read_list(list: web_sys::FileList, batch: Batch) {
    wasm_bindgen_futures::spawn_local(read_files(list_files(&list), batch));
}

fn drag_has_files(ev: &web_sys::DragEvent) -> bool {
    ev.data_transfer()
        .is_some_and(|dt| dt.types().includes(&"Files".into(), 0))
}

/// The tool: an invitation while there are no files, then the list beside
/// the viewer. Also owns the page-wide drop target and paste handling, and
/// the rest of the page as children so its controls can open the picker.
#[component]
pub fn ConverterSection(children: Children) -> impl IntoView {
    let batch = expect_context::<Batch>();
    let input_ref = NodeRef::<html::Input>::new();
    provide_context(Picker(input_ref));

    let on_input_change = move |_ev: ev::Event| {
        if let Some(input) = input_ref.get_untracked() {
            let el: &web_sys::HtmlInputElement = &input;
            if let Some(list) = el.files() {
                let files = list_files(&list);
                wasm_bindgen_futures::spawn_local(read_files(files, batch));
            }
            el.set_value("");
        }
    };

    // Counter rather than bool: dragenter/dragleave fire for every element
    // crossed, and a bool flickers off mid-drag.
    let drag_depth = RwSignal::new(0i32);
    let dragging = Memo::new(move |_| drag_depth.get() > 0);

    let _ = window_event_listener(ev::dragenter, move |ev| {
        if drag_has_files(&ev) {
            ev.prevent_default();
            drag_depth.update(|d| *d += 1);
        }
    });
    let _ = window_event_listener(ev::dragover, move |ev| {
        if drag_has_files(&ev) {
            ev.prevent_default();
        }
    });
    let _ = window_event_listener(ev::dragleave, move |ev| {
        if drag_has_files(&ev) {
            drag_depth.update(|d| *d = (*d - 1).max(0));
        }
    });
    let _ = window_event_listener(ev::drop, move |ev| {
        drag_depth.set(0);
        if drag_has_files(&ev)
            && let Some(transfer) = ev.data_transfer()
        {
            ev.prevent_default();
            wasm_bindgen_futures::spawn_local(async move {
                read_files(engine::dropped(&transfer).await, batch).await;
            });
        }
    });
    let _ = window_event_listener_untyped("paste", move |ev| {
        let ev: web_sys::ClipboardEvent = ev.unchecked_into();
        if let Some(list) = ev.clipboard_data().and_then(|dt| dt.files())
            && list.length() > 0
        {
            ev.prevent_default();
            read_list(list, batch);
        }
    });

    let _ = window_event_listener(ev::beforeunload, move |ev| {
        if batch.has_unsaved() {
            ev.prevent_default();
            ev.set_return_value("unsaved");
        }
    });

    let empty = Memo::new(move |_| batch.is_empty());

    view! {
        <input
            node_ref=input_ref
            type="file"
            multiple=true
            accept=accept_all()
            class="hidden"
            tabindex="-1"
            aria-hidden="true"
            on:change=on_input_change
        />

        <Show when=move || dragging.get()>
            <div class="drag-overlay">
                <p class="giant" aria-hidden="true">".drop"</p>
                <p>"Let go to add your files. They stay on this device."</p>
            </div>
        </Show>

        <div class="field">
            <Header/>
            <main id="converter" class="wrap">
                <div class="notice" role="alert">
                    {move || batch.notice.get().map(|n| view! {
                        <p class="problem">
                            <Icon icon=Ic::Alert/>
                            <span>{n}</span>
                        </p>
                    })}
                </div>
                <Show when=move || empty.get() fallback=|| view! { <Workbench/> }>
                    <Hero/>
                </Show>
            </main>
        </div>
        {children()}
    }
}

#[component]
fn Workbench() -> impl IntoView {
    view! {
        <h1 class="sr-only">"Transfigure: convert files on your own device"</h1>
        <div class="bench">
            <Queue/>
            <Viewer/>
        </div>
    }
}

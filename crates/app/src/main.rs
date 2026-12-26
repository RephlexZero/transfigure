mod bench;
mod dom;
mod early;
mod engine;
mod face;
mod few;
#[cfg(feature = "video")]
mod film;
mod head;
mod list;
mod notes;
mod picker;
mod prefs;
mod stage;
mod state;
mod strip;
mod words;

use leptos::prelude::*;

fn main() {
    #[cfg(debug_assertions)]
    console_error_panic_hook::set_once();
    // Mounting would do this, but the first effects come before that.
    let _ = leptos::task::Executor::init_wasm_bindgen();
    #[cfg(feature = "video")]
    wasm_bindgen_futures::spawn_local(async {
        engine::ask_films().await;
        start();
    });
    #[cfg(not(feature = "video"))]
    start();
}

fn start() {
    let owner = Owner::new();
    owner.set();
    let bench = bench::Bench::new();

    let mount = |id: &str, view: fn(bench::Bench) -> AnyView| {
        if let Some(el) = dom::el(id) {
            leptos::mount::mount_to(el, move || view(bench)).forget();
        }
    };
    head::drive(bench);
    head::brand(bench);
    mount("list", |bench| view! { <list::List bench /> }.into_any());
    mount("notes", |bench| view! { <notes::Notes bench /> }.into_any());
    mount("stage", |bench| view! { <stage::Stage bench /> }.into_any());
    mount("status", |bench| {
        (move || bench.status.with(|(words, _)| words.clone())).into_any()
    });

    dom::effect(move || {
        let (count, picking) = bench.with(|s| (s.files.len(), s.picking));
        if let Some(body) = document().body() {
            dom::set(
                &body,
                "data-view",
                Some(if count == 0 { "start" } else { "bench" }),
            );
        }
        if let Some(sheet) = dom::el("start") {
            dom::toggle(&sheet, "one", count == 1);
            dom::toggle(&sheet, "many", count > 1);
            dom::toggle(&sheet, "picking", picking);
        }
        if let Some(list) = dom::el("list") {
            dom::set(&list, "hidden", (count < 2).then_some(""));
        }
    });
    dom::effect(move || {
        if let Some(status) = dom::el("status") {
            dom::toggle(&status, "sr", bench.status.with(|(_, quiet)| *quiet));
        }
    });
    let _ = window_event_listener(leptos::ev::beforeunload, move |e| {
        if bench.state.with_untracked(|s| s.unsaved()) {
            e.prevent_default();
            e.set_return_value("unsaved");
        }
    });

    early::take_over(bench);
    if let Some(body) = document().body() {
        dom::set(&body, "data-ready", Some(""));
    }
    std::mem::forget(owner);
    wasm_bindgen_futures::spawn_local(engine::keep_offline());
}

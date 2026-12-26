//! Every format a file can become, on the opened red plate.

use leptos::html;
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::bench::Bench;
use crate::dom::{self, icon};
use crate::state::Key;
use crate::words::counted;

pub fn close(bench: Bench) {
    bench.state.update(|s| s.picking = false);
    request_animation_frame(|| {
        if let Some(word) = dom::find(".pick .word") {
            dom::focus(&word);
        }
    });
}

#[component]
pub fn Picker(bench: Bench, key: Key) -> impl IntoView {
    let (from, formats, target, count) = bench.state.with_untracked(|s| {
        let files = s.members(key);
        let first = files.first();
        (
            first.and_then(|f| f.format),
            first.map(|f| f.formats.clone()).unwrap_or_default(),
            s.target(key),
            files.len(),
        )
    });
    let id = from.unwrap_or_default();
    let hint = RwSignal::new(target.map_or("", |t| formats::hint(id, t)).to_string());
    let heading = match count {
        1 => "Convert to".to_string(),
        n => format!("{} to", counted(n, formats::noun(id))),
    };
    let node = NodeRef::<html::Div>::new();
    let input = NodeRef::<html::Input>::new();
    let (common, rare): (Vec<_>, Vec<_>) = formats
        .into_iter()
        .partition(|f| !formats::rare(f) || from.is_none());
    let picture = from.is_some_and(crate::engine::is_picture);
    let example = match picture {
        true => "webp 200 KB".to_string(),
        false => common.first().copied().unwrap_or("base64").to_string(),
    };

    Effect::new(move |_| {
        if let Some(node) = node.get() {
            request_animation_frame(move || {
                let now = node.query_selector("[aria-pressed=true]").ok().flatten();
                let now = now.or_else(|| node.query_selector(".types button").ok().flatten());
                if let Some(now) = now.and_then(|n| n.dyn_into::<web_sys::HtmlElement>().ok()) {
                    dom::focus(&now);
                }
            });
        }
    });
    let outside = window_event_listener(leptos::ev::pointerdown, move |e| {
        let inside = e
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .and_then(|t| t.closest(".case-all").ok().flatten());
        if inside.is_none() {
            bench.state.update(|s| s.picking = false);
        }
    });
    on_cleanup(move || outside.remove());

    let choice = move |to: &'static str, small: bool| {
        let tell = move || hint.set(formats::hint(id, to).into());
        view! {
            <button
                type="button"
                class:rare=small
                aria-pressed=(target == Some(to)).to_string()
                on:pointerenter=move |_| tell()
                on:focus=move |_| tell()
                on:click=move |_| {
                    bench.choose(key, to);
                    close(bench);
                }
            >
                {if to == "bin" { "original" } else { to }}
            </button>
        }
    };

    view! {
        <div
            class="case-all"
            role="dialog"
            aria-label="Choose a format"
            node_ref=node
            on:keydown=move |e| {
                if e.key() == "Escape" {
                    e.stop_propagation();
                    close(bench);
                }
            }
        >
            <h2>
                <span>{heading}</span>
                <button
                    type="button"
                    class="icon-btn"
                    aria-label="Close"
                    on:click=move |_| close(bench)
                    inner_html=icon("x")
                ></button>
            </h2>
            <div class="types">
                {common.into_iter().map(|f| choice(f, false)).collect_view()}
                {(!rare.is_empty()).then(|| view! { <i class="break"></i> })}
                {rare.into_iter().map(|f| choice(f, true)).collect_view()}
            </div>
            <p class="hint" aria-live="polite">
                {move || hint.get()}
            </p>
            <form
                class="typed"
                on:submit=move |e| {
                    e.prevent_default();
                    let text = input.get_untracked().map(|i| i.value()).unwrap_or_default();
                    match bench.ask(key, &text) {
                        Ok(()) => close(bench),
                        Err(words) => hint.set(words),
                    }
                }
            >
                <label for="typed">"Or type it"</label>
                <input
                    id="typed"
                    node_ref=input
                    autocomplete="off"
                    autocapitalize="off"
                    spellcheck="false"
                    placeholder=example
                />
            </form>
        </div>
    }
}

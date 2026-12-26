//! The name, the one button and the links. The title, the facts and the
//! button are the page's own and stay the same elements throughout, so focus
//! never leaves the button.

use leptos::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;

use crate::bench::Bench;
use crate::dom::{self, el, escaped, icon, known, set, style};
use crate::state::{ARCHIVES, Look, Title};
use crate::words::fixed;

/// Lets a long name break after `_`, `-` and `.`.
fn soft(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        out += &escaped(&c.to_string());
        if matches!(c, '_' | '-' | '.') {
            out += "<wbr>";
        }
    }
    out
}

fn name(base: &str, end: &str, was: Option<&str>) -> String {
    let class = if was.is_some() { "get" } else { "have" };
    let old = was.map(|was| {
        format!(
            r#"<b class="was have" aria-hidden="true">{}</b>"#,
            escaped(was)
        )
    });
    let turn = if was.is_some() { " turn" } else { "" };
    format!(
        r#"<span>{}<span class="ending{turn}">{}<b class="{class}">{}</b></span></span>"#,
        soft(base),
        old.unwrap_or_default(),
        escaped(end)
    )
}

pub fn drive(bench: Bench) {
    let html = |id: &str| el(id).map(|e| e.inner_html()).unwrap_or_default();
    let (title0, facts0, main0) = (html("title"), html("facts"), html("main-btn"));
    // The loading state may have written over them.
    let first = |id: &str, now: String| {
        el(id)
            .and_then(|e| e.get_attribute("data-start"))
            .unwrap_or(now)
    };
    let (facts0, main0) = (first("facts", facts0), first("main-btn", main0));
    let head = known(move || bench.with(|s| s.head()));

    let title = known(move || head.with(|h| h.title.clone()));
    dom::effect(move || {
        let Some(t) = el("title") else { return };
        let (html, n) = match title.get() {
            Title::Start => (title0.clone(), 0),
            Title::Words(words) => (escaped(&words), 0),
            Title::Name { base, end, was } => {
                let n = base.chars().count() + end.chars().count();
                (name(&base, &end, was.as_deref()), n)
            }
        };
        t.set_class_name(if n > 0 { "title name" } else { "title" });
        style(&t, "--n", &n.max(1).to_string());
        t.set_inner_html(&html);
    });

    let facts = known(move || head.with(|h| h.facts.clone()));
    dom::effect(move || {
        if let Some(line) = el("facts") {
            line.set_inner_html(&facts.get().map_or(facts0.clone(), |f| escaped(&f)));
        }
    });

    let main =
        known(move || head.with(|h| (h.look, h.label.clone(), h.nth.clone(), h.aria.clone())));
    dom::effect(move || {
        let Some(b) = el("main-btn") else { return };
        let (look, label, nth, aria) = main.get();
        set(
            &b,
            "data-state",
            match look {
                Look::Act => None,
                Look::Busy => Some("busy"),
                Look::Save => Some("save"),
            },
        );
        set(&b, "aria-label", aria.as_deref());
        let words = label.map(|l| escaped(&l));
        let nth = nth.map(|n| format!(r#"<span class="nth">{}</span>"#, escaped(&n)));
        b.set_inner_html(&match (look, words) {
            (_, None) => main0.clone(),
            (Look::Act, Some(words)) => format!("<span>{words}</span>"),
            (Look::Busy, Some(words)) => format!(
                r#"<span>{words}{}</span><span class="stop">Stop</span>"#,
                nth.unwrap_or_default()
            ),
            (Look::Save, Some(words)) => format!("{}<span>{words}</span>", icon("down")),
        });
    });

    // How far it is: counted for several files, and for one either what its
    // engine says or a guess that waits at nine tenths.
    let far = known(move || {
        bench.with(|s| {
            let whole = s.alone() || s.binding();
            let est = s.files.first().map_or(1500, |f| f.est);
            (s.running, whole, s.step, s.run, est)
        })
    });
    Effect::new(move |was: Option<bool>| {
        let (running, whole, step, (done, all), est) = far.get();
        let Some(b) = el("main-btn") else {
            return running;
        };
        let to = |share: f64, time: String| {
            style(&b, "--t", &time);
            style(&b, "--p", &fixed(share, 1));
        };
        match (running, whole, step) {
            (false, ..) => to(0.0, "0s".into()),
            (_, true, Some(step)) => to((step * 100.0).max(2.0), ".3s".into()),
            (_, true, None) if was != Some(true) => {
                to(0.0, "0s".into());
                let b = b.clone();
                request_animation_frame(move || {
                    request_animation_frame(move || {
                        style(&b, "--t", &format!("{est}ms"));
                        style(&b, "--p", "90");
                    });
                });
            }
            (_, true, None) => {}
            (_, false, _) => to(
                (done as f64 / all.max(1) as f64 * 100.0).max(2.0),
                ".5s".into(),
            ),
        }
        running
    });

    if let Some(b) = el("main-btn") {
        let click = Closure::<dyn Fn()>::new(move || {
            let packing = bench.state.with_untracked(|s| s.packing);
            if !packing {
                bench.act(bench.state.with_untracked(|s| s.head().act));
            }
        });
        let _ = b.add_event_listener_with_callback("click", click.into_js_value().unchecked_ref());
    }

    if let Some(links) = el("links") {
        links.set_inner_html("");
        let folders = folders();
        let one = dom::find("body[data-samples=all]").is_none();
        let list = known(move || {
            head.with(|h| {
                let can = |l: &&(String, _)| folders || l.1 != crate::state::Act::Folder;
                let mut links: Vec<_> = h.links.iter().filter(can).cloned().collect();
                for (words, act) in &mut links {
                    if *act == crate::state::Act::Samples && one {
                        *words = "Try with a sample".into();
                    }
                }
                links
            })
        });
        let view = move || {
            view! {
                <For
                    each=move || list.get()
                    key=|(words, _)| words.clone()
                    children=move |(words, act)| {
                        view! {
                            <button type="button" class="link" on:click=move |_| bench.act(act)>
                                {words}
                            </button>
                        }
                    }
                />
            }
        };
        leptos::mount::mount_to(links, view).forget();
    }

    if let Some(go) = el("go") {
        let archives = known(move || head.with(|h| h.archives));
        let view = move || {
            view! {
                <Show when=move || archives.get()>
                    <div class="pack">
                        <select
                            aria-label="Save as"
                            prop:value=move || bench.with(|s| s.archive)
                            on:change=move |e| bench.set_archive(&event_target_value(&e))
                        >
                            {ARCHIVES
                                .iter()
                                .map(|(value, words)| {
                                    let on = bench.state.with_untracked(|s| s.archive == *value);
                                    view! { <option value=*value selected=on>{*words}</option> }
                                })
                                .collect_view()}
                        </select>
                    </div>
                </Show>
            }
        };
        leptos::mount::mount_to(go, view).forget();
    }
}

/// Whether this browser's chooser can take a whole folder.
fn folders() -> bool {
    let coarse = window().match_media("(pointer: coarse)").ok().flatten();
    el("picker").is_some_and(|p| {
        web_sys::js_sys::Reflect::has(&p, &"webkitdirectory".into()).unwrap_or(false)
    }) && !coarse.is_some_and(|m| m.matches())
}

/// Clicking the name of the site clears the bench, as leaving would.
pub fn brand(bench: Bench) {
    let Some(brand) = dom::find(".brand") else {
        return;
    };
    let click = Closure::<dyn Fn(web_sys::Event)>::new(move |e: web_sys::Event| {
        let home = web_sys::window().and_then(|w| w.location().pathname().ok());
        if home.as_deref() == Some("/") && !bench.state.with_untracked(|s| s.is_empty()) {
            e.prevent_default();
            bench.clear();
        }
    });
    let _ = brand.add_event_listener_with_callback("click", click.into_js_value().unchecked_ref());
}

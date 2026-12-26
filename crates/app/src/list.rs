//! The files, three and more of one format to a row.

use leptos::prelude::*;

use crate::bench::Bench;
use crate::dom::{self, icon, known};
use crate::engine::seen;
use crate::face::Face;
use crate::notes::Sentence;
use crate::state::{Act, FileId, Ink, Key, Offer, Row as Facts};

fn act_button(bench: Bench, (words, act): (String, Act)) -> impl IntoView {
    view! {
        <button type="button" on:click=move |_| bench.act(act)>
            {words}
        </button>
    }
}

/// A picture as small as a stamp, in ink until its file is done.
#[component]
fn Stamp(bench: Bench, id: FileId) -> impl IntoView {
    let node = NodeRef::<leptos::html::Span>::new();
    Effect::new(move |_| {
        if let Some(node) = node.get() {
            let ask = wasm_bindgen::closure::Closure::once_into_js(move || bench.want_thumb(id));
            seen(&node, wasm_bindgen::JsCast::unchecked_ref(&ask));
        }
    });
    let lit = move || bench.with(|s| s.phase(Key::File(id)) == "done");
    view! {
        <span node_ref=node class:lit=lit>
            {move || {
                bench
                    .thumb(id)
                    .and_then(|shown| shown.shot().map(|shot| shot.url.as_str().to_string()))
                    .map(|url| {
                        view! {
                            <img class="duo" src=url.clone() alt="" />
                            <img class="peek" src=url alt="" />
                        }
                    })
            }}
        </span>
    }
}

pub fn bars(heights: &[f64], every: usize) -> String {
    let some: Vec<f64> = heights.iter().step_by(every).copied().collect();
    let mut out = format!(
        r#"<svg viewBox="0 0 {} 100" preserveAspectRatio="none" aria-hidden="true">"#,
        some.len() * 10
    );
    for (i, v) in some.iter().enumerate() {
        let h = (v * 98.0).max(3.0);
        let (x, y) = (i as f64 * 10.0 + 1.5, 50.0 - h / 2.0);
        out += &format!(r#"<rect x="{x}" y="{y:.1}" width="6.4" height="{h:.1}"/>"#);
    }
    out + "</svg>"
}

#[component]
fn Thumb(bench: Bench, key: Key, row: dom::Known<Option<Facts>>, nested: bool) -> impl IntoView {
    let four = known(move |_| {
        bench.with(|s| {
            let files = s.members(key);
            files.iter().take(4).map(|f| f.id).collect::<Vec<_>>()
        })
    });
    let group = matches!(key, Key::Group(_));
    let phase = move || {
        row.with(|r| match r.as_ref().map(|r| r.phase) {
            // The stamps of a group turn one by one.
            Some("converting") if group => "ready",
            Some(phase) => phase,
            None => "ready",
        })
    };
    let first = four.get_untracked().first().copied();
    let wave = move || {
        let shown = bench.thumb(first?)?;
        match &*shown.0 {
            Face::Wave { bars: heights, .. } => Some(bars(heights, 7)),
            _ => None,
        }
    };
    let pictured = known(move |_| {
        bench.with(|s| {
            let id = s.members(key).first().and_then(|f| f.format);
            id.is_some_and(crate::engine::is_picture)
        }) && first.is_some_and(|id| bench.thumb(id).is_some() || group)
    });
    view! {
        <div
            class="thumb"
            aria-hidden="true"
            data-phase=phase
            style=("--est", move || row.with(|r| format!("{}ms", r.as_ref().map_or(0, |r| r.est))))
            style=("--tc", move || if four.with(Vec::len) > 1 { "2" } else { "1" })
        >
            <For
                each=move || four.get()
                key=|id| *id
                children=move |id| view! { <Stamp bench id /> }
            />
            {move || {
                if pictured.get() {
                    return None;
                }
                if let Some(wave) = wave() {
                    return Some(view! { <div class="wave" inner_html=wave></div> }.into_any());
                }
                let end = row.with(|r| {
                    r.as_ref().map(|r| r.end.to_lowercase()).unwrap_or_default()
                });
                (!nested).then(|| view! { <b>{end}</b> }.into_any())
            }}
        </div>
    }
}

#[component]
fn Row(bench: Bench, key: Key, #[prop(optional)] nested: bool, at: usize) -> impl IntoView {
    let row = known(move |_| bench.with(|s| s.row(key, nested)));
    let part = move |f: fn(&Facts) -> String| {
        known(move |_| row.with(|r| r.as_ref().map(f).unwrap_or_default()))
    };
    let base = part(|r| r.base.clone());
    let end = part(|r| r.end.clone());
    let title = part(|r| r.title.clone());
    let called = part(|r| r.called.clone());
    let meta = known(move |_| row.with(|r| r.as_ref().map(|r| r.meta.clone()).unwrap_or_default()));
    let offer = known(move |_| row.with(|r| r.as_ref().map_or(Offer::Nothing, |r| r.offer)));
    let formats =
        known(move |_| row.with(|r| r.as_ref().map(|r| r.formats.clone()).unwrap_or_default()));
    let target = known(move |_| row.with(|r| r.as_ref().and_then(|r| r.target)));
    let fixes =
        known(move |_| row.with(|r| r.as_ref().map(|r| r.fixes.clone()).unwrap_or_default()));
    let phase = known(move |_| row.with(|r| r.as_ref().map_or("ready", |r| r.phase)));
    let running = known(move |_| bench.with(|s| s.running));
    let current = known(move |_| bench.with(|s| s.shown == Some(key)).then_some("true"));
    let share = move |f: fn(&Facts) -> f64| {
        move || row.with(|r| format!("{:.4}", r.as_ref().map_or(1.0, f)))
    };
    let est = move || row.with(|r| format!("{}ms", r.as_ref().map_or(0, |r| r.est)));
    let fresh = RwSignal::new(!nested);
    set_timeout(
        move || {
            fresh.try_set(false);
        },
        std::time::Duration::from_millis(700 + at as u64 * 40),
    );
    let group = match key {
        Key::Group(id) => Some(id),
        Key::File(_) => None,
    };
    let open = known(move |_| group.is_some_and(|id| bench.with(|s| s.open.contains(id))));
    let id = match key {
        Key::File(id) => id.to_string(),
        Key::Group(id) => id.to_string(),
    };

    view! {
        <div
            class="row"
            class:new=move || fresh.get()
            class:failed=move || phase.get() == "failed"
            data-row=id
            data-phase=move || phase.get()
            aria-current=move || current.get()
            style=("--est", est)
            style=("--g", share(|r| r.share))
            style=("--i", at.min(12).to_string())
        >
            <Thumb bench key row nested />
            <div class="txt">
                <button
                    type="button"
                    class="row-open"
                    title=move || title.get()
                    aria-current=move || current.get()
                    on:click=move |_| {
                        bench.show(key);
                        look_up(bench);
                    }
                >
                    <span class="name">
                        <span>{move || base.get()}</span>
                        <b class=move || {
                            if row.with(|r| r.as_ref().is_some_and(|r| r.got)) { "get" } else { "have" }
                        }>{move || end.get()}</b>
                    </span>
                </button>
                <div class="meta">
                    {move || {
                        meta.get()
                            .into_iter()
                            .map(|(ink, words)| match ink {
                                Ink::Plain => words.into_any(),
                                Ink::Strong => view! { <b>{words}</b> }.into_any(),
                                Ink::Have => view! { <b class="have">{words}</b> }.into_any(),
                            })
                            .collect_view()
                    }}
                    {group
                        .map(|id| {
                            view! {
                                ". "
                                <button
                                    type="button"
                                    aria-expanded=move || open.get().to_string()
                                    on:click=move |_| {
                                        bench
                                            .state
                                            .update(|s| {
                                                if !s.open.remove(id) {
                                                    s.open.insert(id);
                                                }
                                            });
                                    }
                                >
                                    {move || if open.get() { "Show less" } else { "Show all" }}
                                </button>
                            }
                        })}
                </div>
            </div>
            <div class="act">
                {move || match offer.get() {
                    Offer::Nothing => ().into_any(),
                    Offer::Take => {
                        view! {
                            <button
                                type="button"
                                class="take"
                                aria-label=move || format!("Save {}", called.get())
                                on:click=move |_| bench.save(key)
                            >
                                <span class="mark" inner_html=icon("down")></span>
                                <span>"Save"</span>
                            </button>
                        }
                            .into_any()
                    }
                    Offer::Choose => {
                        view! {
                            <select
                                aria-label=move || format!("Convert {} to", called.get())
                                prop:value=move || {
                                    formats.track();
                                    target.get().unwrap_or_default()
                                }
                                prop:disabled=move || running.get()
                                on:change=move |e| {
                                    let to = event_target_value(&e);
                                    if let Some(f) = formats::format(&to) {
                                        bench.choose(key, f.id);
                                    }
                                }
                            >
                                <option value="" hidden selected=move || target.get().is_none()>
                                    {move || if group.is_some() { "mixed" } else { "choose" }}
                                </option>
                                {move || {
                                    formats
                                        .get()
                                        .into_iter()
                                        .map(|f| {
                                            view! {
                                                <option value=f selected=move || target.get() == Some(f)>
                                                    {if f == "bin" { "the original".into() } else { format!(".{f}") }}
                                                </option>
                                            }
                                        })
                                        .collect_view()
                                }}
                            </select>
                        }
                            .into_any()
                    }
                }}
            </div>
            <div>
                <button
                    type="button"
                    class="icon-btn"
                    aria-label=move || format!("Remove {}", called.get())
                    style:visibility=move || if running.get() { "hidden" } else { "" }
                    on:click=move |_| bench.remove(key)
                    inner_html=icon("x")
                ></button>
            </div>
            <Show when=move || !fixes.with(Vec::is_empty) && !running.get()>
                <div class="mend">
                    {move || fixes.get().into_iter().map(|f| act_button(bench, f)).collect_view()}
                </div>
            </Show>
            <i class="track">
                <i style=("--x", share(|r| r.was))></i>
                <i style=("--y", share(|r| r.now))></i>
            </i>
        </div>
    }
}

/// On a narrow screen the poster is above the list, perhaps out of sight.
fn look_up(bench: Bench) {
    let hidden = dom::el("stage").is_some_and(|s| s.get_bounding_client_rect().bottom() < 90.0);
    if bench.narrow.get_untracked() && hidden {
        let up = web_sys::ScrollToOptions::new();
        up.set_top(0.0);
        up.set_behavior(match bench.still.get_untracked() {
            true => web_sys::ScrollBehavior::Auto,
            false => web_sys::ScrollBehavior::Smooth,
        });
        window().scroll_to_with_scroll_to_options(&up);
    }
}

#[component]
fn Line(bench: Bench, key: Key, at: usize) -> impl IntoView {
    let nested = known(move |_| match key {
        Key::Group(id) => bench.with(|s| match s.open.contains(id) {
            true => s.members(key).iter().map(|f| f.id).collect::<Vec<_>>(),
            false => Vec::new(),
        }),
        Key::File(_) => Vec::new(),
    });
    let suggestion = known(move |_| {
        let (of, words) = bench.with(|s| s.suggested())?;
        (of == key).then_some(words)
    });
    view! {
        <li>
            <Row bench key at />
            <Show when=move || suggestion.with(Option::is_some)>
                <div class="also-row">
                    <button type="button" on:click=move |_| bench.follow_suggestion()>
                        {move || suggestion.get()}
                    </button>
                </div>
            </Show>
            <Show when=move || !nested.with(Vec::is_empty)>
                <ul class="sub">
                    <For
                        each=move || nested.get()
                        key=|id| *id
                        children=move |id| {
                            view! {
                                <li>
                                    <Row bench key=Key::File(id) nested=true at=0 />
                                </li>
                            }
                        }
                    />
                </ul>
            </Show>
        </li>
    }
}

#[component]
fn Everything(bench: Bench) -> impl IntoView {
    let all = known(move |_| bench.with(|s| s.everything()));
    let choices = known(move |_| all.get().map(|(can, _)| can).unwrap_or_default());
    let same = known(move |_| all.get().and_then(|(_, same)| same));
    let count = known(move |_| bench.with(|s| s.files.len()));
    view! {
        <Show when=move || !choices.with(Vec::is_empty)>
            <label class="all">
                <span>"Convert everything to"</span>
                <select
                    aria-label="Convert everything to"
                    class:mixed=move || same.get().is_none()
                    prop:value=move || {
                        choices.track();
                        same.get().unwrap_or_default()
                    }
                    prop:disabled=move || bench.with(|s| s.running)
                    on:change=move |e| {
                        if let Some(f) = formats::format(&event_target_value(&e)) {
                            bench.everything_to(f.id);
                        }
                    }
                >
                    <option value="" hidden selected=move || same.get().is_none()>
                        "mixed"
                    </option>
                    {move || {
                        choices
                            .get()
                            .into_iter()
                            .map(|(f, n)| {
                                let all = count.get();
                                let words = match n < all {
                                    true => format!(".{f} ({n} of {all})"),
                                    false => format!(".{f}"),
                                };
                                view! {
                                    <option value=f selected=move || same.get() == Some(f)>
                                        {words}
                                    </option>
                                }
                            })
                            .collect_view()
                    }}
                </select>
            </label>
        </Show>
    }
}

#[component]
pub fn List(bench: Bench) -> impl IntoView {
    let keys = known(move |_| {
        bench.with(|s| {
            let items = s.items();
            items
                .into_iter()
                .map(|i| i.key)
                .enumerate()
                .collect::<Vec<_>>()
        })
    });
    let several = known(move |_| bench.with(|s| s.files.len() > 1));
    view! {
        <Show when=move || several.get()>
            <div class="tools">
                <Everything bench />
                <Sentence bench />
            </div>
            <ul class="rows" aria-label="Files">
                <For
                    each=move || keys.get()
                    key=|(_, key)| *key
                    children=move |(at, key)| view! { <Line bench key at /> }
                />
            </ul>
        </Show>
    }
}

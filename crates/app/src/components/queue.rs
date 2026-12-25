use formats::names;
use leptos::prelude::*;

use super::converter::Picker;
use super::icons::{Ic, Icon};
use crate::state::{ARCHIVE_FORMATS, Batch, EDGE_SIZES};
use crate::types::{FileView, Phase};
use crate::utils::{ext_label, format_size, format_size_delta};

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// What the foot of the list offers.
#[derive(Clone, PartialEq)]
enum Action {
    /// Files present but nothing to convert or save.
    Idle,
    Ready {
        n: usize,
        some_done: bool,
    },
    Converting,
    /// Everything converted. `single` is the output name when there is one.
    Finished {
        single: Option<String>,
    },
}

/// The batch as a list beside the viewer.
#[component]
pub fn Queue() -> impl IntoView {
    let batch = expect_context::<Batch>();
    let picker = expect_context::<Picker>();
    let show_common = Memo::new(move |_| batch.common_formats.with(|c| !c.is_empty()));

    let summary = move || {
        batch.stats.with(|s| {
            format!(
                "{}, {}",
                plural(s.count, "file", "files"),
                format_size(s.total_size)
            )
        })
    };

    view! {
        <section class="queue" aria-labelledby="queue-title">
            <div class="queue-head">
                <h2 id="queue-title">{summary}</h2>
                <button type="button" class="btn-text" on:click=move |_| picker.open()>
                    <Icon icon=Ic::Plus/>
                    "Add"
                </button>
                <button type="button" class="btn-text" on:click=move |_| batch.clear()>
                    "Clear"
                </button>
            </div>

            <Show when=move || show_common.get()>
                <SetAll/>
            </Show>
            <ul class="rows" aria-label="Files">
                <For each=move || batch.ids() key=|id| *id let:id>
                    <Row id=id/>
                </For>
            </ul>

            <div class="queue-foot">
                <Options/>
                <ActionArea/>
            </div>
        </section>
    }
}

/// One output for every file, when they have some in common.
#[component]
fn SetAll() -> impl IntoView {
    let batch = expect_context::<Batch>();
    view! {
        <label class="set-all">
            <span>"Convert all to"</span>
            <select
                class="select"
                prop:disabled=move || batch.converting.get()
                on:change=move |ev| {
                    let value = event_target_value(&ev);
                    if !value.is_empty() {
                        batch.set_all_targets(value);
                    }
                }
            >
                <option value="" disabled=true prop:selected=move || batch.uniform_target.get().is_none()>
                    "Mixed"
                </option>
                {move || {
                    batch
                        .common_formats
                        .get()
                        .into_iter()
                        .map(|fmt| view! {
                            <option
                                value=fmt
                                prop:selected=move || batch.uniform_target.get().as_deref() == Some(fmt)
                            >
                                {ext_label(fmt)}
                            </option>
                        })
                        .collect::<Vec<_>>()
                }}
            </select>
        </label>
    }
}

/// Quality and image size, each shown only when some file uses it.
#[component]
fn Options() -> impl IntoView {
    let batch = expect_context::<Batch>();
    let lossy = Memo::new(move |_| batch.stats.with(|s| s.lossy));
    let resizable = Memo::new(move |_| batch.stats.with(|s| s.resizable));
    // Follows the thumb; the setting itself changes when it is let go.
    let dragged = RwSignal::new(batch.settings.get_untracked().quality);
    let parse = |ev: &leptos::ev::Event| event_target_value(ev).parse::<u8>().ok();

    view! {
        <Show when=move || resizable.get()>
            <label class="option">
                <span>"Longest side"</span>
                <select
                    class="select"
                    prop:disabled=move || batch.converting.get()
                    on:change=move |ev| batch.set_max_edge(event_target_value(&ev).parse().unwrap_or(0))
                >
                    {EDGE_SIZES
                        .iter()
                        .map(|&(px, label)| view! {
                            <option value=px prop:selected=move || batch.settings.get().max_edge == px>
                                {label}
                            </option>
                        })
                        .collect::<Vec<_>>()}
                </select>
            </label>
        </Show>
        <Show when=move || lossy.get()>
            <label class="option">
                <span>"Quality"</span>
                <input
                    type="range"
                    min="10"
                    max="100"
                    step="5"
                    aria-label="Quality for JPG, WebP, AVIF and MP3"
                    prop:value=move || dragged.get().to_string()
                    prop:disabled=move || batch.converting.get()
                    on:input=move |ev| if let Some(v) = parse(&ev) { dragged.set(v) }
                    on:change=move |ev| if let Some(v) = parse(&ev) { batch.set_quality(v) }
                />
                <output>{move || dragged.get()}</output>
            </label>
        </Show>
    }
}

/// One file. Selecting it shows it in the viewer.
#[component]
fn Row(id: usize) -> impl IntoView {
    let batch = expect_context::<Batch>();
    let Some(initial) = batch
        .views
        .with_untracked(|v| v.iter().find(|f| f.id == id).cloned())
    else {
        return ().into_any();
    };
    let FileView {
        name,
        ext,
        formats,
        size,
        ..
    } = initial;

    let file = Memo::new(move |_| batch.view_of(id));
    let phase = Memo::new(move |_| file.with(|f| f.as_ref().map(|f| f.phase.clone())));
    let target = Memo::new(move |_| file.with(|f| f.as_ref().and_then(|f| f.target.clone())));
    let busy = Memo::new(move |_| phase.get() == Some(Phase::Converting));
    let is_done = Memo::new(move |_| matches!(phase.get(), Some(Phase::Done { .. })));

    let meta = move || match phase.get() {
        Some(Phase::Converting) => "Converting…".to_string(),
        Some(Phase::Done {
            out_size, notes, ..
        }) => {
            let delta = format_size_delta(size, out_size)
                .map(|d| format!(", {d}"))
                .unwrap_or_default();
            let see = match notes.len() {
                0 => String::new(),
                n => format!(". {}", plural(n, "note", "notes")),
            };
            format!(
                "{} to {}{delta}{see}",
                format_size(size),
                format_size(out_size)
            )
        }
        Some(Phase::Failed(_)) => "Didn’t convert".to_string(),
        _ => format_size(size),
    };
    let current_ext = {
        let ext = ext.clone();
        Signal::derive(move || match target.get() {
            Some(t) if busy.get() || is_done.get() => t,
            _ => ext.clone(),
        })
    };
    let output_name = {
        let name = name.clone();
        Memo::new(move |_| {
            let made = names::output(&name, target.get().as_deref().unwrap_or("bin"));
            names::beside(made, &name)
        })
    };
    let select_label = format!("Output format for {name}");
    let remove_label = format!("Remove {name}");

    view! {
        <li
            class="row"
            class:is-busy=move || busy.get()
            class:is-failed=move || matches!(phase.get(), Some(Phase::Failed(_)))
            aria-current=move || (batch.shown_id() == Some(id)).then_some("true")
        >
            <button type="button" class="row-file" title=name.clone() on:click=move |_| batch.focus(id)>
                <span class="row-ext" class:is-result=move || busy.get() || is_done.get()>
                    {move || current_ext.with(|e| ext_label(e))}
                </span>
                <span class="row-text">
                    <span class="row-name">{name.clone()}</span>
                    <span class="row-meta">{meta}</span>
                </span>
            </button>
            <select
                class="select"
                aria-label=select_label
                prop:disabled=move || batch.converting.get()
                on:change=move |ev| batch.set_target(id, event_target_value(&ev))
            >
                {formats
                    .into_iter()
                    .map(|fmt| view! {
                        <option value=fmt prop:selected=move || target.get().as_deref() == Some(fmt)>
                            {ext_label(fmt)}
                        </option>
                    })
                    .collect::<Vec<_>>()}
            </select>
            <Show when=move || is_done.get()>
                <button
                    type="button"
                    class="icon-btn"
                    aria-label=move || format!("Save {}", output_name.get())
                    title="Save"
                    on:click=move |_| batch.save(id)
                >
                    <Icon icon=Ic::Download/>
                </button>
            </Show>
            <button
                type="button"
                class="icon-btn"
                prop:disabled=move || busy.get()
                aria-label=remove_label
                title="Remove"
                on:click=move |_| batch.remove(id)
            >
                <Icon icon=Ic::X/>
            </button>
        </li>
    }
    .into_any()
}

/// The main button and a live status line.
#[component]
fn ActionArea() -> impl IntoView {
    let batch = expect_context::<Batch>();

    let action = Memo::new(move |_| {
        let s = batch.stats.get();
        if batch.converting.get() {
            Action::Converting
        } else if s.ready > 0 {
            Action::Ready {
                n: s.ready,
                some_done: s.done > 0,
            }
        } else if s.done > 0 {
            Action::Finished {
                single: batch
                    .single_done()
                    .map(|f| names::output(&f.name, f.target.as_deref().unwrap_or("bin"))),
            }
        } else {
            Action::Idle
        }
    });

    let status = move || {
        let s = batch.stats.get();
        if batch.converting.get() {
            let (done, total) = batch.progress.get();
            return format!("{done} of {total} done");
        }
        let mut parts = Vec::new();
        if s.done > 0 {
            parts.push(format!(
                "{} converted, {}",
                plural(s.done, "file", "files"),
                format_size(s.output_size)
            ));
        }
        if s.failed > 0 {
            parts.push(format!("{} didn’t convert", s.failed));
        }
        parts.join(". ")
    };
    let percent = move || {
        let (done, total) = batch.progress.get();
        format!("width:{:.1}%", done as f64 / total.max(1) as f64 * 100.0)
    };

    view! {
        {move || match action.get() {
            Action::Idle => ().into_any(),
            Action::Ready { n, some_done } => view! {
                <div class="action-row">
                    <button type="button" class="btn btn-main grow" on:click=move |_| batch.convert_all()>
                        {format!("Convert {}", plural(n, "file", "files"))}
                        <Icon icon=Ic::ArrowRight/>
                    </button>
                    {some_done.then(|| view! {
                        <button type="button" class="btn btn-line" on:click=move |_| batch.save_all()>
                            "Save finished"
                        </button>
                    })}
                </div>
            }
            .into_any(),
            Action::Converting => view! {
                <div class="action-row">
                    <div class="progress grow" aria-hidden="true">
                        <i style=percent></i>
                        <span>"Converting…"</span>
                    </div>
                    <button type="button" class="btn btn-line" on:click=move |_| batch.cancel()>
                        "Cancel"
                    </button>
                </div>
            }
            .into_any(),
            Action::Finished { single: Some(name) } => view! {
                <button
                    type="button"
                    class="btn btn-accent wide"
                    on:click=move |_| if let Some(f) = batch.single_done() { batch.save(f.id) }
                >
                    <Icon icon=Ic::Download/>
                    <span class="truncate">{format!("Save {name}")}</span>
                </button>
            }
            .into_any(),
            Action::Finished { single: None } => view! {
                <div class="action-row">
                    <button
                        type="button"
                        class="btn btn-accent grow"
                        prop:disabled=move || batch.packing.get()
                        on:click=move |_| batch.save_all()
                    >
                        <Icon icon=Ic::Download/>
                        {move || if batch.packing.get() { "Packing…" } else { "Save all" }}
                    </button>
                    <select
                        class="select select-tall"
                        aria-label="Archive format"
                        on:change=move |ev| batch.set_archive(&event_target_value(&ev))
                    >
                        {ARCHIVE_FORMATS
                            .iter()
                            .map(|(fmt, label)| view! {
                                <option value=*fmt prop:selected=move || batch.archive.get() == *fmt>{*label}</option>
                            })
                            .collect::<Vec<_>>()}
                    </select>
                </div>
            }
            .into_any(),
        }}
        <p class="status" role="status" aria-live="polite">{status}</p>
    }
}

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use formats::names;
use leptos::prelude::*;

use super::icons::{Ic, Icon};
use crate::state::Batch;
use crate::types::Phase;
use crate::utils::{
    Category, PreviewKind, category_of, ext_label, format_elapsed, format_size, format_size_delta,
    mime_type_for, preview_kind, text_excerpt,
};

/// How much of a text file the viewer shows.
const EXCERPT: usize = 6000;

/// What the stage draws. Only a change here rebuilds the preview.
#[derive(Clone, PartialEq)]
struct Scene {
    id: usize,
    name: String,
    ext: String,
    kind: PreviewKind,
    result: bool,
    /// Tells two results for the same target apart (quality, size).
    version: (usize, u32),
}

/// What the emblem shows. These signals belong to the viewer, not to the
/// emblem: a preview being replaced can still react once more, and must not
/// find its signals disposed.
#[derive(Clone, Copy)]
struct Turning {
    ext: Signal<String>,
    result: Memo<bool>,
    busy: Memo<bool>,
}

impl Turning {
    fn new(batch: Batch) -> Self {
        let phase_is = move |test: fn(&Phase) -> bool| {
            Memo::new(move |_| {
                batch
                    .shown
                    .with(|f| f.as_ref().is_some_and(|f| test(&f.phase)))
            })
        };
        let result = phase_is(|p| matches!(p, Phase::Done { .. } | Phase::Converting));
        let ext = Signal::derive(move || {
            batch.shown.with(|f| {
                f.as_ref()
                    .map(|f| match &f.target {
                        Some(t) if result.get() => t.clone(),
                        _ => f.ext.clone(),
                    })
                    .unwrap_or_default()
            })
        });
        Self {
            ext,
            result,
            busy: phase_is(|p| *p == Phase::Converting),
        }
    }
}

/// The selected file: what it looks like, what it can become, what changed.
#[component]
pub fn Viewer() -> impl IntoView {
    let batch = expect_context::<Batch>();
    let show_original = RwSignal::new(false);
    let shown = batch.shown;
    let turning = Turning::new(batch);
    // A picture the browser turned out not to be able to draw.
    let undrawable = RwSignal::new(None::<Scene>);

    let done = Memo::new(move |_| {
        shown.with(|f| matches!(f.as_ref().map(|f| &f.phase), Some(Phase::Done { .. })))
    });
    let on_result = Memo::new(move |_| done.get() && !show_original.get());
    // Selecting another file goes back to showing its result.
    let shown_id = Memo::new(move |_| batch.shown_id());
    Effect::new(move |_| {
        shown_id.track();
        show_original.set(false);
    });

    let scene = Memo::new(move |_| {
        let result = on_result.get();
        shown.with(|f| {
            let f = f.as_ref()?;
            let ext = if result {
                f.target.clone().unwrap_or_default()
            } else {
                f.ext.clone()
            };
            let version = match f.phase {
                Phase::Done {
                    out_size,
                    elapsed_ms,
                    ..
                } if result => (out_size, elapsed_ms),
                _ => (0, 0),
            };
            Some(Scene {
                id: f.id,
                name: f.name.clone(),
                kind: preview_kind(&ext),
                ext,
                result,
                version,
            })
        })
    });

    view! {
        <section class="viewer" aria-label="Selected file">
            <div class="viewer-head">
                <p class="viewer-name">
                    {move || shown.with(|f| f.as_ref().map(|f| {
                        if on_result.get() {
                            names::output(&f.name, f.target.as_deref().unwrap_or("bin"))
                        } else {
                            f.name.clone()
                        }
                    }))}
                </p>
                <Show when=move || done.get()>
                    <div class="toggle" role="group" aria-label="Preview">
                        <button
                            type="button"
                            aria-pressed=move || (!on_result.get()).to_string()
                            on:click=move |_| show_original.set(true)
                        >
                            "Original"
                        </button>
                        <button
                            type="button"
                            aria-pressed=move || on_result.get().to_string()
                            on:click=move |_| show_original.set(false)
                        >
                            "Result"
                        </button>
                    </div>
                </Show>
            </div>
            <div class="stage">
                {move || scene.get().map(|mut s| {
                    if undrawable.with(|u| u.as_ref() == Some(&s)) {
                        s.kind = PreviewKind::None;
                    }
                    render_scene(batch, s, turning, undrawable)
                })}
            </div>
            <Outcome/>
            <Targets/>
        </section>
    }
}

fn render_scene(
    batch: Batch,
    s: Scene,
    turning: Turning,
    undrawable: RwSignal<Option<Scene>>,
) -> AnyView {
    let held = match s.kind {
        PreviewKind::None => None,
        _ => batch.held(s.id, s.result),
    };
    let Some(held) = held else {
        return view! { <Emblem turning=turning/> }.into_any();
    };
    if s.kind == PreviewKind::Text {
        let text = RwSignal::new(String::new());
        wasm_bindgen_futures::spawn_local(async move {
            if let Some(start) = held.part(0, EXCERPT).await {
                let _ = text.try_set(text_excerpt(&start, held.size() <= EXCERPT));
            }
        });
        return view! { <pre class="excerpt" tabindex="0">{text}</pre> }.into_any();
    }
    let Some(url) = held.url(mime_type_for(&s.ext)) else {
        return view! { <Emblem turning=turning/> }.into_any();
    };
    let gone = Arc::new(AtomicBool::new(false));
    on_cleanup({
        let (url, gone) = (url.clone(), gone.clone());
        move || {
            gone.store(true, Ordering::Relaxed);
            let _ = web_sys::Url::revoke_object_url(&url);
        }
    });
    if s.kind == PreviewKind::Audio {
        return view! {
            <Emblem turning=turning/>
            <audio controls src=url aria-label=format!("Play {}", s.name)></audio>
        }
        .into_any();
    }
    // Asked for as a promise rather than an `error` event, which can arrive
    // after the picture and its handler have been replaced.
    let src = RwSignal::new(None::<String>);
    if let Ok(probe) = web_sys::HtmlImageElement::new() {
        let s = s.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let quick = held.quick_to_show(&s.ext).await;
            if quick {
                probe.set_src(&url);
                let _ = src.try_set(Some(url));
            }
            let ok = quick
                && wasm_bindgen_futures::JsFuture::from(probe.decode())
                    .await
                    .is_ok();
            if !ok && !gone.load(Ordering::Relaxed) {
                let _ = undrawable.try_set(Some(s));
            }
        });
    }
    let alt = if s.result {
        "Converted image"
    } else {
        "Original image"
    };
    view! { <img src=src alt=alt/> }.into_any()
}

/// The file's format set large, for anything without a picture. It becomes
/// the target, in the result colour, as the file converts.
#[component]
fn Emblem(turning: Turning) -> impl IntoView {
    let Turning { ext, result, busy } = turning;
    view! {
        <div
            class="emblem"
            class:is-busy=move || busy.get()
            class:is-result=move || result.get()
            aria-hidden="true"
        >
            <span class="giant">{move || ext.with(|e| ext_label(e))}</span>
        </div>
    }
}

/// What converting did to the file, or why it couldn't.
#[component]
fn Outcome() -> impl IntoView {
    let batch = expect_context::<Batch>();
    let phase = Memo::new(move |_| {
        batch.shown.with(|f| {
            f.as_ref().map(|f| {
                (
                    f.id,
                    f.size,
                    f.ext.clone(),
                    f.target.clone(),
                    f.phase.clone(),
                )
            })
        })
    });
    move || {
        phase.get().map(|(id, size, ext, target, phase)| match phase {
            Phase::Done {
                out_size,
                elapsed_ms,
                parts,
                notes,
            } => {
                let target = target.unwrap_or_default();
                let most = size.max(out_size).max(1) as f64;
                let width = move |n: usize| format!("width:{:.1}%", n as f64 / most * 100.0);
                let change = format_size_delta(size, out_size).unwrap_or_else(|| "same size".into());
                let can_copy = preview_kind(&target) == PreviewKind::Text;
                view! {
                    <div class="sizes">
                        <div class="size-row">
                            <span>{ext_label(&ext)}</span>
                            <span class="bar"><i class="was" style=width(size)></i></span>
                            <span>{format_size(size)}</span>
                        </div>
                        <div class="size-row">
                            <span>{ext_label(&target)}</span>
                            <span class="bar"><i class="now" style=width(out_size)></i></span>
                            <span>{format_size(out_size)}</span>
                        </div>
                        <p>
                            {(parts > 1).then(|| format!("{parts} files, "))}
                            {format!("{change}, converted in {}", format_elapsed(elapsed_ms))}
                        </p>
                        {(!notes.is_empty()).then(|| view! {
                            <ul class="notes" aria-label="About this result">
                                {notes.into_iter().map(|n| view! { <li>{n}</li> }).collect::<Vec<_>>()}
                            </ul>
                        })}
                        <div class="viewer-actions">
                            <button type="button" class="btn btn-accent" on:click=move |_| batch.save(id)>
                                <Icon icon=Ic::Download/>
                                {if parts > 1 { "Save all as .zip" } else { "Save" }}
                            </button>
                            {can_copy.then(|| view! { <CopyText id=id/> })}
                        </div>
                    </div>
                }
                .into_any()
            }
            Phase::Failed(e) => view! {
                <p class="problem" role="alert">
                    <Icon icon=Ic::Alert/>
                    <span><b>"This file didn’t convert. "</b>{e.words}</span>
                </p>
                {e.again.then(|| view! {
                    <div class="viewer-actions">
                        <button type="button" class="btn btn-accent" on:click=move |_| batch.try_again(id)>
                            "Try again"
                        </button>
                    </div>
                })}
            }
            .into_any(),
            Phase::Converting | Phase::Pending => ().into_any(),
        })
    }
}

/// Copies a text result to the clipboard.
#[component]
fn CopyText(id: usize) -> impl IntoView {
    let batch = expect_context::<Batch>();
    let copied = RwSignal::new(None::<bool>);
    let copy = move |_| {
        let Some(held) = batch.held(id, true) else {
            return;
        };
        let Some(window) = web_sys::window() else {
            return;
        };
        wasm_bindgen_futures::spawn_local(async move {
            let bytes = held.part(0, held.size()).await.unwrap_or_default();
            let text = String::from_utf8_lossy(&bytes);
            let write = window.navigator().clipboard().write_text(&text);
            let ok = wasm_bindgen_futures::JsFuture::from(write).await.is_ok();
            // The button may be gone by the time the browser answers.
            let _ = copied.try_set(Some(ok));
        });
    };
    view! {
        <button type="button" class="btn btn-line" on:click=copy>
            {move || view! {
                <Icon icon=if copied.get() == Some(true) { Ic::Check } else { Ic::Copy }/>
            }}
            <span aria-live="polite">
                {move || match copied.get() {
                    None => "Copy text",
                    Some(true) => "Copied",
                    Some(false) => "Copying was blocked",
                }}
            </span>
        </button>
    }
}

/// Every format the selected file can become.
#[component]
fn Targets() -> impl IntoView {
    let batch = expect_context::<Batch>();
    // Rebuild the buttons only for a different file, so choosing a format
    // keeps focus on the button just pressed.
    let key = Memo::new(move |_| {
        batch.shown.with(|f| {
            f.as_ref().map(|f| {
                (
                    f.id,
                    f.name.clone(),
                    f.ext.clone(),
                    f.formats.clone(),
                    f.refused,
                )
            })
        })
    });
    let target = Memo::new(move |_| {
        batch
            .shown
            .with(|f| f.as_ref().and_then(|f| f.target.clone()))
    });
    move || {
        key.get().map(|(id, name, ext, formats, refused)| {
            let unknown = (category_of(&ext) == Category::Other).then(|| view! {
                <p class="hint">
                    {match refused {
                        Some(what) => format!(
                            "This is {what}, which Transfigure can’t read. It can only wrap it as Base64 text.",
                        ),
                        None => format!(
                            "Transfigure doesn’t read {} files, so it can only wrap this one as Base64 text.",
                            ext_label(&ext),
                        ),
                    }}
                </p>
            });
            view! {
                <div class="targets">
                    <h2>"Convert to"</h2>
                    {unknown}
                    <div class="chips" role="group" aria-label=format!("Output format for {name}")>
                        {formats
                            .into_iter()
                            .map(|fmt| view! {
                                <button
                                    type="button"
                                    class="chip"
                                    aria-pressed=move || (target.get().as_deref() == Some(fmt)).to_string()
                                    prop:disabled=move || batch.converting.get()
                                    on:click=move |_| batch.set_target(id, fmt.to_string())
                                >
                                    {ext_label(fmt)}
                                </button>
                            })
                            .collect::<Vec<_>>()}
                    </div>
                </div>
            }
        })
    }
}

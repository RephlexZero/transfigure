use std::time::Duration;

use leptos::prelude::*;

use super::Shape;
use super::converter::Picker;
use super::icons::{GithubMark, Ic, Icon};
use crate::state::Batch;

#[component]
pub fn Header() -> impl IntoView {
    view! {
        <header class="site-head wrap">
            <a href="/" class="brand" aria-label="Transfigure home">
                <span class="mark" aria-hidden="true"></span>
                "Transfigure"
            </a>
            <nav aria-label="Main">
                <a href="#formats">"Formats"</a>
                <a href="#privacy">"Privacy"</a>
                <a href="#faq">"Questions"</a>
                <a
                    href="https://github.com/RephlexZero/transfigure"
                    target="_blank"
                    rel="noopener noreferrer"
                    class="always"
                    aria-label="Source code on GitHub"
                    title="Source code on GitHub"
                >
                    <GithubMark/>
                </a>
            </nav>
        </header>
    }
}

/// What the big shape cycles through: each input turns into its output.
const DEMO: [&str; 10] = [
    "heic", "jpg", "m4a", "mp3", "docx", "pdf", "xlsx", "csv", "json", "yaml",
];

/// One-click routes to the most wanted conversions.
const POPULAR: [(&str, &str); 6] = [
    ("heic", "jpg"),
    ("jpg", "pdf"),
    ("png", "webp"),
    ("m4a", "mp3"),
    ("docx", "pdf"),
    ("xlsx", "csv"),
];

const SAMPLE_SVG: &str = include_str!("../../sample/flower.svg");
const SAMPLE_CSV: &str = include_str!("../../sample/plants.csv");
const SAMPLE_MD: &str = include_str!("../../sample/notes.md");

fn prefers_stillness() -> bool {
    web_sys::window()
        .and_then(|w| {
            w.match_media("(prefers-reduced-motion: reduce)")
                .ok()
                .flatten()
        })
        .is_some_and(|m| m.matches())
}

/// The first screen, before any files are added.
#[component]
pub fn Hero() -> impl IntoView {
    let batch = expect_context::<Batch>();
    let picker = expect_context::<Picker>();

    let step = RwSignal::new(0usize);
    let playing = RwSignal::new(!prefers_stillness());
    if let Ok(timer) = set_interval_with_handle(
        move || {
            if playing.get_untracked() {
                step.update(|s| *s = (*s + 1) % DEMO.len());
            }
        },
        Duration::from_millis(1700),
    ) {
        on_cleanup(move || timer.clear());
    }
    let current = move || DEMO[step.get()];
    let is_result = move || step.get() % 2 == 1;

    let try_samples = move |_| {
        batch.add(vec![
            ("flower.svg".into(), SAMPLE_SVG.into()),
            ("plants.csv".into(), SAMPLE_CSV.into()),
            ("notes.md".into(), SAMPLE_MD.into()),
        ]);
    };

    view! {
        <div class="hero">
            <div class="hero-text">
                <h1>"Convert files without an upload"</h1>
                <p class="lede">
                    "Photos, audio, documents, spreadsheets and data. The converting happens "
                    "in this tab, on your own device."
                </p>
                <div class="hero-actions">
                    <button type="button" class="btn btn-main" on:click=move |_| picker.open()>
                        "Choose files"
                    </button>
                    <button type="button" class="btn btn-line" on:click=try_samples>
                        "Try with samples"
                    </button>
                </div>
                <p class="hint">"You can also paste, or drop files and folders anywhere on the page."</p>
                <div class="popular" role="group" aria-label="Popular conversions">
                    {POPULAR
                        .iter()
                        .map(|&(from, to)| view! {
                            <button
                                type="button"
                                on:click=move |_| {
                                    batch.prefer(from, to);
                                    picker.open_for(from);
                                }
                            >
                                {format!("{} to {}", from.to_uppercase(), to.to_uppercase())}
                            </button>
                        })
                        .collect::<Vec<_>>()}
                </div>
            </div>

            <div class="hero-art">
                <button
                    type="button"
                    class="morph"
                    class:is-result=is_result
                    aria-label="Choose files to convert"
                    on:click=move |_| picker.open()
                >
                    <Shape
                        ext=Signal::derive(move || current().to_string())
                        class=Signal::derive(move || {
                            if is_result() { "shape-accent" } else { "shape-ink" }.to_string()
                        })
                    />
                    <span class="morph-label" aria-hidden="true">{current}</span>
                </button>
                <button
                    type="button"
                    class="pause"
                    aria-label=move || if playing.get() { "Pause animation" } else { "Play animation" }
                    on:click=move |_| playing.update(|p| *p = !*p)
                >
                    {move || view! { <Icon icon=if playing.get() { Ic::Pause } else { Ic::Play }/> }}
                </button>
            </div>
        </div>
    }
}

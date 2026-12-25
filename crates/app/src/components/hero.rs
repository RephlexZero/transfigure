use std::time::Duration;

use leptos::prelude::*;

use super::converter::Picker;
use super::icons::{GithubMark, Ic, Icon, Logo};
use crate::engine::Held;
use crate::state::Batch;
use crate::utils::ext_label;

#[component]
pub fn Header() -> impl IntoView {
    view! {
        <header class="site-head wrap">
            <a href="/" class="brand" aria-label="Transfigure home">
                <Logo/>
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

/// Conversions the big type cycles through.
const DEMO: [(&str, &str); 5] = [
    ("heic", "jpg"),
    ("m4a", "mp3"),
    ("docx", "pdf"),
    ("xlsx", "csv"),
    ("json", "yaml"),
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
        Duration::from_millis(3200),
    ) {
        on_cleanup(move || timer.clear());
    }
    // Two copies of one animation, swapped each step so it plays again.
    let odd = move || step.get() % 2 == 1;

    let try_samples = move |_| {
        let samples = [
            ("flower.svg", SAMPLE_SVG),
            ("plants.csv", SAMPLE_CSV),
            ("notes.md", SAMPLE_MD),
        ];
        let files = samples.into_iter().filter_map(|(name, text)| {
            let seen = formats::sniff(text.as_bytes(), text.as_bytes(), name);
            Some((name.to_string(), Held::new(text.as_bytes())?, seen))
        });
        batch.add(files.collect());
    };

    view! {
        <div class="hero">
            <div class="press">
                <button
                    type="button"
                    class="giant pair"
                    class:odd=odd
                    aria-label="Choose files to convert"
                    on:click=move |_| picker.open()
                >
                    <span class="in">{move || ext_label(DEMO[step.get()].0)}</span>
                    <Icon icon=Ic::ArrowRight class="pair-arrow"/>
                    <span class="out">{move || ext_label(DEMO[step.get()].1)}</span>
                </button>
                <button
                    type="button"
                    class="icon-btn pause"
                    aria-label=move || if playing.get() { "Pause animation" } else { "Play animation" }
                    on:click=move |_| playing.update(|p| *p = !*p)
                >
                    {move || view! { <Icon icon=if playing.get() { Ic::Pause } else { Ic::Play }/> }}
                </button>
            </div>
            <div class="hero-text">
                <div>
                    <h1>"Convert files without an upload"</h1>
                    <p class="lede">
                        "Images, audio, documents, spreadsheets and data. The converting happens "
                        "in this tab, on your own device."
                    </p>
                </div>
                <div>
                    <div class="hero-actions">
                        <button type="button" class="btn btn-main" on:click=move |_| picker.open()>
                            "Choose files"
                        </button>
                        <button type="button" class="btn btn-line" on:click=try_samples>
                            "Try with samples"
                        </button>
                    </div>
                    <p class="hint">"Or paste, or drop files and folders anywhere on the page."</p>
                </div>
            </div>
            <div class="popular" role="group" aria-label="Popular conversions">
                {POPULAR
                    .iter()
                    .map(|&(from, to)| view! {
                        <button
                            type="button"
                            aria-label=format!("Convert {from} to {to}")
                            on:click=move |_| {
                                batch.prefer(from, to);
                                picker.open_for(from);
                            }
                        >
                            <span class="in">{ext_label(from)}</span>
                            " → "
                            <span class="out">{ext_label(to)}</span>
                        </button>
                    })
                    .collect::<Vec<_>>()}
            </div>
        </div>
    }
}

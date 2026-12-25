use leptos::prelude::*;

use super::converter::Picker;
use super::icons::{GithubMark, Logo};
use crate::engine;
use crate::state::Batch;
use crate::utils::ext_label;

struct Family {
    name: &'static str,
    note: &'static str,
    reads: &'static [&'static str],
}

const FAMILIES: [Family; 6] = [
    Family {
        name: "Images",
        note: "Photos stay the right way up, and any image can become a PDF.",
        reads: &[
            "heic", "jpg", "png", "webp", "gif", "svg", "bmp", "tiff", "ico", "qoi", "tga", "dds",
            "hdr", "exr",
        ],
    },
    Family {
        name: "Audio",
        note: "Apple M4A works, both AAC and ALAC. Lossless sources keep their bit depth, and titles and covers come along.",
        reads: &[
            "mp3", "m4a", "aac", "wav", "flac", "ogg", "opus", "aiff", "caf",
        ],
    },
    Family {
        name: "Documents",
        note: "Headings, lists, links, tables, pictures and footnotes survive, in any alphabet. PDFs are written in full, but read as text only.",
        reads: &["docx", "odt", "rtf", "epub", "pdf", "md", "html", "txt"],
    },
    Family {
        name: "Spreadsheets",
        note: "Every sheet is converted. Column order and leading zeros survive.",
        reads: &["xlsx", "xls", "ods", "csv", "tsv"],
    },
    Family {
        name: "Data",
        note: "Nested structures included. Lists of records can also become spreadsheets.",
        reads: &["json", "yaml", "toml", "xml"],
    },
    Family {
        name: "Encoding",
        note: "Unwraps Base64 back into the original file. Any file can be wrapped as Base64.",
        reads: &["base64"],
    },
];

fn output_label(fmt: &str) -> String {
    if fmt == "bin" {
        "Original file".into()
    } else {
        ext_label(fmt)
    }
}

/// Pick what you have, see what it can become, and start from there.
#[component]
pub fn FormatFinder() -> impl IntoView {
    let batch = expect_context::<Batch>();
    let picker = expect_context::<Picker>();
    let from = RwSignal::new("heic");
    let note = move || {
        FAMILIES
            .iter()
            .find(|f| f.reads.contains(&from.get()))
            .map(|f| f.note)
    };

    view! {
        <section id="formats" class="band finder" aria-labelledby="formats-title">
            <div class="wrap">
                <h2 id="formats-title">"What have you got?"</h2>
                <div class="finder-grid">
                    <div class="families">
                        {FAMILIES
                            .iter()
                            .map(|f| view! {
                                <div class="family" role="group" aria-label=f.name>
                                    <h3>{f.name}</h3>
                                    <div class="tiles">
                                        {f.reads
                                            .iter()
                                            .map(|&ext| view! {
                                                <button
                                                    type="button"
                                                    class="tile"
                                                    aria-pressed=move || (from.get() == ext).to_string()
                                                    on:click=move |_| from.set(ext)
                                                >
                                                    {ext}
                                                </button>
                                            })
                                            .collect::<Vec<_>>()}
                                    </div>
                                </div>
                            })
                            .collect::<Vec<_>>()}
                    </div>
                    <div class="becomes" aria-live="polite">
                        <h3>
                            <span class="giant in">{move || ext_label(from.get())}</span>
                            " can become"
                        </h3>
                        <div class="chips">
                            {move || {
                                let ext = from.get();
                                formats::outputs(ext, &engine::have())
                                    .into_iter()
                                    .map(|to| view! {
                                        <button
                                            type="button"
                                            class="chip"
                                            title=format!("Choose {} files to convert", ext_label(ext))
                                            on:click=move |_| {
                                                batch.prefer(ext, to);
                                                picker.open_for(ext);
                                            }
                                        >
                                            {output_label(to)}
                                        </button>
                                    })
                                    .collect::<Vec<_>>()
                            }}
                        </div>
                        <p>{note}</p>
                        <p>"Pick one to choose files and start."</p>
                    </div>
                </div>
            </div>
        </section>
    }
}

#[component]
pub fn Privacy() -> impl IntoView {
    view! {
        <section id="privacy" class="band privacy" aria-labelledby="privacy-title">
            <div class="wrap privacy-grid">
                <div>
                    <h2 id="privacy-title">"Pull the plug and it still works"</h2>
                    <p>
                        "Most converters send your file to a server. Transfigure is only a web page: "
                        "the converter, written in Rust, comes with it and runs on your own processor. "
                        "There is no server to send a file to."
                    </p>
                    <p>
                        "To check, turn off your Wi-Fi and convert something. After your first visit "
                        "the page opens without a connection too."
                    </p>
                </div>
                <div class="laptop" aria-hidden="true">
                    <svg class="cable" viewBox="0 0 220 120" fill="none">
                        <path d="M220 78C150 78 170 26 112 30" stroke="currentColor" stroke-width="9"/>
                        <path d="M66 14h34q12 0 12 16t-12 16H66z" fill="currentColor"/>
                        <path d="M66 22H46M66 38H46" stroke="currentColor" stroke-width="7"/>
                    </svg>
                    <div class="lid">
                        <div class="screen">
                            <span class="giant in">".heic"</span>
                            <span class="giant out">".pdf"</span>
                        </div>
                    </div>
                    <div class="deck"></div>
                </div>
            </div>
        </section>
    }
}

const QUESTIONS: [(&str, &str); 7] = [
    (
        "Is there a file size limit?",
        "Transfigure sets none, but browsers stop at about 2 GB a file, and phones sooner, because files are held in memory while they convert.",
    ),
    (
        "What is kept when I close the tab?",
        "Your files and results are gone. The browser keeps the app itself, so it opens offline, and your last quality and format choices.",
    ),
    (
        "Can it convert iPhone photos?",
        "Yes. HEIC and HEIF photos become JPG, PNG, WebP or PDF, the right way up. You can drop in a whole folder at once.",
    ),
    (
        "Do photos keep their hidden details?",
        "The date, camera and exposure stay in JPG, PNG, WebP and AVIF results. The location, owner’s name, serial numbers and built-in thumbnail are left out.",
    ),
    (
        "Can it make images smaller?",
        "Yes. Set a longest side to scale images down, and lower the quality for JPG, AVIF, and photos saved as WebP. The viewer shows the size before and after.",
    ),
    (
        "What can’t it do?",
        "Video isn’t supported. PDFs are read as text, so layout and pictures aren’t kept, and scanned pages have no text to read. A document made into a PDF is laid out afresh, so its pages won’t match Word’s exactly.",
    ),
    (
        "What does it cost?",
        "Nothing. There are no accounts, ads, tracking or usage caps, and the source is open under the AGPL-3.0 licence.",
    ),
];

#[component]
pub fn Faq() -> impl IntoView {
    view! {
        <section id="faq" class="band" aria-labelledby="faq-title">
            <div class="wrap">
                <h2 id="faq-title">"Questions"</h2>
                <div class="faq">
                    {QUESTIONS
                        .iter()
                        .map(|(q, a)| view! {
                            <div>
                                <h3>{*q}</h3>
                                <p>{*a}</p>
                            </div>
                        })
                        .collect::<Vec<_>>()}
                </div>
            </div>
        </section>
    }
}

#[component]
pub fn Footer() -> impl IntoView {
    view! {
        <footer class="band foot">
            <div class="wrap">
                <div class="support">
                    <div>
                        <h2>"Saved you some time?"</h2>
                        <p>"Transfigure is free and open source. Donations help keep it going."</p>
                    </div>
                    <div class="hero-actions">
                        <a href="https://ko-fi.com/rephlexzero" target="_blank" rel="noopener noreferrer" class="btn btn-main">
                            "Support on Ko-fi"
                        </a>
                        <a href="https://github.com/sponsors/RephlexZero" target="_blank" rel="noopener noreferrer" class="btn btn-line">
                            <GithubMark/>
                            "GitHub Sponsors"
                        </a>
                    </div>
                </div>
                <p class="small">
                    <Logo/>
                    "Transfigure, AGPL-3.0"
                    <a href="https://github.com/RephlexZero/transfigure" target="_blank" rel="noopener noreferrer">
                        "Source code"
                    </a>
                    <a href="/licences.txt" target="_blank" rel="noopener">
                        "Licences"
                    </a>
                </p>
            </div>
        </footer>
    }
}

//! Bottom left: the settings, then the sizes and what changed, or what went
//! wrong.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use leptos::html;
use leptos::prelude::*;
use send_wrapper::SendWrapper;
use wasm_bindgen_futures::spawn_local;

use crate::bench::Bench;
use crate::dom::{self, known};
use crate::engine::{self, Done};
use crate::state::{Act, FileId, Key, Pick, Piece, changes, takes_limit, uses_quality};
use crate::words::{self, Fix, capital, fixed, size, typed};

const MOST_CHANGES: usize = 3;

fn label(pick: Pick) -> &'static str {
    match pick {
        Pick::Edge => "Picture size",
        Pick::Quality => "Quality",
        Pick::Details => "Hidden details",
        Pick::Bind => "One PDF or several",
        Pick::Paper => "Paper",
        Pick::Turn => "Which way round",
        Pick::Margin => "Margins",
        Pick::Pictures => "Pictures in the PDF",
        #[cfg(feature = "video")]
        Pick::Film(pick) => pick.label(),
    }
}

#[component]
fn Choice(bench: Bench, pick: Pick) -> impl IntoView {
    let choices = known(move || bench.with(|s| s.choices(pick)));
    let now = known(move || bench.with(|s| s.choice(pick)));
    view! {
        <select
            aria-label=label(pick)
            prop:value=move || {
                choices.track();
                now.get()
            }
            prop:disabled=move || bench.with(|s| s.running)
            on:change=move |e| bench.set_choice(pick, &event_target_value(&e))
        >
            {move || {
                choices
                    .get()
                    .into_iter()
                    .map(|(value, words)| {
                        let mine = value.clone();
                        view! {
                            <option value=value selected=move || now.get() == mine>
                                {words}
                            </option>
                        }
                    })
                    .collect_view()
            }}
        </select>
    }
}

/// The settings that make a difference to these files, said as a sentence.
#[component]
pub fn Sentence(bench: Bench) -> impl IntoView {
    let pieces = known(move || bench.with(|s| s.sentence()));
    let limit = known(move || bench.with(|s| size(s.set.limit as usize)));
    view! {
        <Show when=move || !pieces.with(Vec::is_empty)>
            <p class="say">
                {move || {
                    pieces
                        .get()
                        .into_iter()
                        .map(|piece| match piece {
                            Piece::Text(text) => text.into_any(),
                            Piece::Pick(pick) => view! { <Choice bench pick /> }.into_any(),
                            Piece::Limit => {
                                view! {
                                    <input
                                        aria-label="Largest size for each file"
                                        prop:value=move || limit.get()
                                        prop:disabled=move || bench.with(|s| s.running)
                                        on:change=move |e| {
                                            let asked = typed(&event_target_value(&e));
                                            match asked.and_then(|t| t.limit) {
                                                Some(limit) => bench.set_limit(limit),
                                                None => {
                                                    event_target::<
                                                        web_sys::HtmlInputElement,
                                                    >(&e)
                                                        .set_value(&limit.get_untracked());
                                                }
                                            }
                                        }
                                    />
                                }
                                    .into_any()
                            }
                            Piece::NoLimit => {
                                view! {
                                    <button
                                        type="button"
                                        class="link"
                                        prop:disabled=move || bench.with(|s| s.running)
                                        on:click=move |_| bench.act(Act::NoLimit)
                                    >
                                        "No limit"
                                    </button>
                                }
                                    .into_any()
                            }
                        })
                        .collect_view()
                }}
            </p>
        </Show>
    }
}

/// Encodes one picture again and again, always ending with the last quality
/// asked for.
struct Dial {
    bench: Bench,
    id: FileId,
    pixels: engine::Pixels,
    job: formats::Job,
    busy: Cell<bool>,
    next: Cell<Option<u8>>,
    /// Sizes already known, by quality.
    ends: RefCell<Vec<(u8, usize)>>,
}

const TRIALS: [u8; 7] = [50, 85, 10, 100, 30, 70, 95];

impl Dial {
    async fn write(&self, quality: u8) -> Option<Done> {
        let mut job = self.job.clone();
        job.options.quality = Some(quality);
        job.options.max_bytes = None;
        self.pixels.write(&job).await.ok()
    }

    fn knows(&self, quality: u8, done: &Done) {
        let bytes = done.files.iter().map(|f| f.file.size()).sum();
        let mut ends = self.ends.borrow_mut();
        ends.retain(|(q, _)| *q != quality);
        ends.push((quality, bytes));
        crate::few::arrange(&mut ends, |end| *end);
    }

    fn turn(self: Rc<Self>, quality: u8) {
        self.next.set(Some(quality));
        if self.busy.replace(true) {
            return;
        }
        spawn_local(async move {
            while let Some(quality) = self.next.take() {
                if let Some(done) = self.write(quality).await {
                    self.knows(quality, &done);
                    self.bench.adjusted(self.id, quality, done);
                }
            }
            self.busy.set(false);
        });
    }

    async fn try_all(&self) {
        for quality in TRIALS {
            if let Some(done) = self.write(quality).await {
                self.knows(quality, &done);
            }
        }
    }

    /// The quality that comes out at about so many bytes.
    fn quality_for(&self, bytes: f64) -> Option<u8> {
        let ends = self.ends.borrow();
        let mut quality = ends.first()?.0;
        for pair in ends.windows(2) {
            let [(q0, b0), (q1, b1)] = [pair[0], pair[1]];
            if bytes >= b0 as f64 {
                let along = (bytes - b0 as f64) / (b1 as f64 - b0 as f64).max(1.0);
                quality = q0 + (along.clamp(0.0, 1.0) * f64::from(q1 - q0)).round() as u8;
            }
        }
        Some(quality)
    }
}

/// Whether the size of a finished picture can be moved while watching it.
/// An .avif takes seconds to write, so only small ones.
fn adjustable(bench: Bench, id: FileId) -> bool {
    bench.with(|s| {
        let Some(file) = s.file(id) else { return false };
        let (Some(from), Some(to), Some(done)) = (file.format, file.target, file.done()) else {
            return false;
        };
        let pixels = file
            .dim
            .map_or(f64::MAX, |[w, h]| f64::from(w) * f64::from(h));
        let written = uses_quality(from, to) || to == "webp";
        let animated = done.names.len() != 1 || from == "gif";
        takes_limit(from, to)
            && to != "pdf"
            && written
            && !animated
            && !s.running
            && (to != "avif" || pixels <= 2e6)
    })
}

#[component]
fn Weigh(bench: Bench, key: Key) -> impl IntoView {
    let weighed =
        known(move || bench.with(|s| s.weigh(key).map(|(a, b, report)| (a, b, changes(&report)))));
    let before = move || weighed.with(|w| w.as_ref().map_or(0, |w| w.0));
    let after = move || weighed.with(|w| w.as_ref().map_or(0, |w| w.1));
    let top = move || before().max(after()).max(1) as f64;
    let share = move |n: usize| fixed((n as f64 / top()).max(0.006), 4);
    let alone = match key {
        Key::File(id) => Some(id),
        Key::Group(_) => None,
    };
    let like = known(move || {
        let like = bench.with(|s| s.file(alone?)?.like)?;
        Some(words::verdict(like))
    });
    let adjusting = known(move || bench.with(|s| s.adjusting));
    let can = known(move || alone.is_some_and(|id| adjustable(bench, id)));
    let struck = move || bench.struck.get() == Some(key) && !bench.still.get_untracked();

    let bars = NodeRef::<html::Div>::new();
    let slider = NodeRef::<html::Input>::new();
    let link = NodeRef::<html::Button>::new();
    let dial: StoredValue<Option<SendWrapper<Rc<Dial>>>> = StoredValue::new(None);
    let quality = known(move || {
        bench.with(|s| {
            let q = alone.and_then(|id| s.file(id)?.done()?.quality);
            q.unwrap_or(s.set.quality)
        })
    });
    let begin = move || {
        let Some(id) = alone else { return };
        if dial.with_value(Option::is_some) {
            return;
        }
        spawn_local(async move {
            if let Some((pixels, job)) = bench.pixels(id).await {
                let made = Rc::new(Dial {
                    bench,
                    id,
                    pixels,
                    job,
                    busy: Cell::new(false),
                    next: Cell::new(None),
                    ends: RefCell::default(),
                });
                let trials = made.clone();
                if dial.try_set_value(Some(SendWrapper::new(made))).is_none() {
                    trials.try_all().await;
                }
            }
        });
    };
    let turn = move |quality: u8| {
        dial.with_value(|d| {
            if let Some(d) = d {
                (**d).clone().turn(quality);
            }
        });
    };
    let held = RwSignal::new(false);
    // The pointer sets a size, not a quality.
    let point = move |x: f64| {
        let Some(bars) = bars.get_untracked() else {
            return;
        };
        let rect = bars.get_bounding_client_rect();
        let share = ((x - rect.left()) / rect.width()).clamp(0.0, 1.0);
        let top = untrack(top);
        let asked = dial.with_value(|d| d.as_ref()?.quality_for(share * top));
        if let Some(quality) = asked {
            turn(quality);
        }
    };
    let every = RwSignal::new(false);

    view! {
        <div class="sizes" class:fresh=struck>
            <div class="nums">
                <span class="have">{move || size(before())}</span>
                " "
                <span class="get">{move || size(after())}</span>
            </div>
            <div class="bars" node_ref=bars>
                <i class="was" style=("--x", move || share(before()))></i>
                <i class="now" style=("--x", move || share(after()))></i>
                <Show when=move || adjusting.get() && can.get()>
                    <input
                        type="range"
                        min="10"
                        max="100"
                        aria-label="Quality"
                        node_ref=slider
                        prop:value=move || quality.get().to_string()
                        aria-valuetext=move || {
                            format!(
                                "Quality {}, {}. {}",
                                quality.get(),
                                size(after()),
                                like.get().unwrap_or_default(),
                            )
                        }
                        on:input=move |e| {
                            if let Ok(quality) = event_target_value(&e).parse() {
                                turn(quality);
                            }
                        }
                        on:pointerdown=move |e| {
                            e.prevent_default();
                            let input = event_target::<web_sys::HtmlElement>(&e);
                            dom::focus(&input);
                            let _ = input.set_pointer_capture(e.pointer_id());
                            held.set(true);
                            point(e.client_x().into());
                        }
                        on:pointermove=move |e| {
                            if held.get_untracked() {
                                point(e.client_x().into());
                            }
                        }
                        on:pointerup=move |_| held.set(false)
                        on:pointercancel=move |_| held.set(false)
                    />
                    <i class="grip" style=("--x", move || share(after()))></i>
                </Show>
            </div>
            <p class="verdict" aria-live="polite">
                {move || capital(&words::change(before(), after()))}
                ". "
                <b>{move || like.get()}</b>
            </p>
            <Show when=move || can.get()>
                <button
                    type="button"
                    class="link"
                    node_ref=link
                    on:click=move |_| {
                        let on = !adjusting.get_untracked();
                        bench.struck.set(None);
                        bench.state.update(|s| s.adjusting = on);
                        if on {
                            begin();
                        } else {
                            dial.set_value(None);
                        }
                        request_animation_frame(move || {
                            if on && let Some(slider) = slider.get_untracked() {
                                dom::focus(&slider);
                            } else if let Some(link) = link.get_untracked() {
                                dom::focus(&link);
                            }
                        });
                    }
                >
                    {move || if adjusting.get() { "Done" } else { "Adjust the size" }}
                </button>
            </Show>
        </div>
        <Show when=move || {
            !adjusting.get() && weighed.with(|w| w.as_ref().is_some_and(|w| !w.2.is_empty()))
        }>
            <ul class="changes" aria-label="What changed">
                {move || {
                    let lines = weighed.with(|w| w.as_ref().map(|w| w.2.clone()).unwrap_or_default());
                    let more = lines.len().saturating_sub(MOST_CHANGES);
                    let most = if every.get() { usize::MAX } else { MOST_CHANGES };
                    let shown = lines.into_iter().take(most).map(|l| view! { <li>{l}</li> });
                    let rest = (more > 0 && !every.get())
                        .then(|| {
                            view! {
                                <li>
                                    <button
                                        type="button"
                                        class="link"
                                        on:click=move |_| every.set(true)
                                    >
                                        {format!("{more} more")}
                                    </button>
                                </li>
                            }
                        });
                    (shown.collect_view(), rest)
                }}
            </ul>
        </Show>
    }
}

#[component]
fn Fault(bench: Bench, id: FileId) -> impl IntoView {
    let trouble = known(move || bench.with(|s| s.file(id)?.trouble()));
    // With one file the main button already offers these.
    let fixes = known(move || {
        bench.with(|s| {
            let all = s.row(Key::File(id), false).map(|r| r.fixes);
            let mut all = all.unwrap_or_default();
            if s.alone() {
                all.retain(|(_, act)| matches!(act, Act::Again(_)));
            }
            all.retain(|(_, act)| !matches!(act, Act::Unlock(_)));
            all
        })
    });
    let locked =
        known(move || trouble.with(|t| t.as_ref().is_some_and(|t| t.fixes == [Fix::Unlock])));
    let password = NodeRef::<html::Input>::new();
    view! {
        <div class="fault" role="alert">
            <h2>{move || trouble.get().map(|t| t.title)}</h2>
            <p>{move || trouble.get().map(|t| t.body)}</p>
            <Show when=move || locked.get()>
                <form
                    class="unlock"
                    on:submit=move |e| {
                        e.prevent_default();
                        if let Some(field) = password.get_untracked() {
                            bench.unlock(id, field.value());
                        }
                    }
                >
                    <input
                        id="password"
                        type="password"
                        aria-label="Password"
                        autocomplete="off"
                        spellcheck="false"
                        required
                        node_ref=password
                    />
                    <button type="submit">"Open it"</button>
                </form>
            </Show>
            <Show when=move || !fixes.with(Vec::is_empty)>
                <div class="fix">
                    {move || {
                        fixes
                            .get()
                            .into_iter()
                            .map(|(words, act)| {
                                view! {
                                    <button type="button" on:click=move |_| bench.act(act)>
                                        {words}
                                    </button>
                                }
                            })
                            .collect_view()
                    }}
                </div>
            </Show>
        </div>
    }
}

/// What the poster shows, by name, when there are several files.
#[component]
fn About(bench: Bench, key: Key) -> impl IntoView {
    let row = known(move || bench.with(|s| s.row(key, false)));
    let bound = known(move || bench.with(|s| s.bound.is_some()));
    let facts = known(move || {
        bench.with(|s| match key {
            Key::File(id) => s.file(id).map(|f| f.facts()).unwrap_or_default(),
            Key::Group(_) => {
                let total = s.members(key).iter().map(|f| f.size).sum();
                format!("{}. Pick one to see it alone.", size(total))
            }
        })
    });
    let done = known(move || bench.with(|s| s.phase(key) == "done"));
    view! {
        <Show when=move || !bound.get()>
            <p class="about name">
                <span>
                    {move || row.with(|r| r.as_ref().map(|r| r.base.clone()))}
                    <b class=move || {
                        if row.with(|r| r.as_ref().is_some_and(|r| r.got)) { "get" } else { "have" }
                    }>{move || row.with(|r| r.as_ref().map(|r| r.end.clone()))}</b>
                </span>
            </p>
        </Show>
        <Show when=move || !done.get()>
            <p>{move || facts.get()}</p>
        </Show>
    }
}

#[cfg(feature = "video")]
fn clip(bench: Bench) -> impl IntoView {
    view! { <crate::film::Clip bench /> }
}

#[cfg(not(feature = "video"))]
fn clip(_: Bench) -> impl IntoView {}

#[component]
pub fn Notes(bench: Bench) -> impl IntoView {
    #[derive(Clone, Copy, PartialEq, Default)]
    enum Say {
        #[default]
        Nothing,
        Fault(FileId),
        Weigh(Key),
        Ready(Key),
    }
    let say = known(move || {
        bench.with(|s| {
            let Some(key) = s.shown else {
                return Say::Nothing;
            };
            match (key, s.phase(key)) {
                (Key::File(id), "failed") => Say::Fault(id),
                (_, "done") => Say::Weigh(key),
                _ => Say::Ready(key),
            }
        })
    });
    dom::effect(move || {
        if let Some(notes) = dom::el("notes") {
            dom::toggle(&notes, "bad", matches!(say.get(), Say::Fault(_)));
        }
    });
    let alone = known(move || bench.with(|s| s.alone()));
    let running = known(move || bench.with(|s| s.running));
    let set = known(move || bench.with(|s| !s.sentence().is_empty()));
    view! {
        {move || match say.get() {
            Say::Nothing => ().into_any(),
            Say::Fault(id) => view! { <Fault bench id /> }.into_any(),
            Say::Weigh(key) => {
                view! {
                    <Show when=move || !alone.get()>
                        <About bench key />
                    </Show>
                    <Weigh bench key />
                }
                    .into_any()
            }
            Say::Ready(key) => {
                view! {
                    <Show when=move || alone.get() fallback=move || view! { <About bench key /> }>
                        <Show when=move || set.get() && !running.get()>
                            <Sentence bench />
                        </Show>
                        {clip(bench)}
                        <Show when=move || !set.get()>
                            <p class="say">{move || bench.with(|s| s.tip())}</p>
                        </Show>
                    </Show>
                }
                    .into_any()
            }
        }}
    }
}

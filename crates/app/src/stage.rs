//! The poster: the file as a blue plate, what it becomes as a red one, and
//! the result once the two have met.

use std::time::Duration;

use formats::{Failure, Fault, Id};
use leptos::html;
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;

use crate::bench::Bench;
use crate::dom::{self, icon, known, style};
use crate::engine::{self, plate, roll, seen};
use crate::face::{Face, Shown};
use crate::list::bars;
use crate::picker::Picker;
use crate::state::{FileId, Key};
use crate::strip::Strip;
use crate::words::fixed;

const MOST_BESIDE: usize = 5;

/// Page, rows, code or waveform, printed in whatever ink is around it.
fn content(shown: &Shown) -> AnyView {
    match &*shown.0 {
        Face::Picture(_) => ().into_any(),
        Face::Framed(inner) => {
            let url = match &**inner {
                Face::Picture(shot) => shot.url.as_str().to_string(),
                _ => String::new(),
            };
            view! { <img class="framed" src=url alt="" /> }.into_any()
        }
        Face::Page(parts) => {
            let parts = parts
                .iter()
                .cloned()
                .map(|(kind, text)| match kind.as_str() {
                    "h4" => view! { <h4>{text}</h4> }.into_any(),
                    "h5" => view! { <h5>{text}</h5> }.into_any(),
                    _ => view! { <p>{text}</p> }.into_any(),
                });
            view! { <div class="leaf">{parts.collect_view()}</div> }.into_any()
        }
        Face::Code(text) => view! {
            <div class="leaf">
                <pre>{text.clone()}</pre>
            </div>
        }
        .into_any(),
        Face::Rows(rows) => {
            let mut rows = rows.iter().cloned();
            let first = rows.next().unwrap_or_default();
            view! {
                <div class="leaf">
                    <table>
                        <thead>
                            <tr>
                                {first.into_iter().map(|c| view! { <th>{c}</th> }).collect_view()}
                            </tr>
                        </thead>
                        <tbody>
                            {rows
                                .map(|row| {
                                    view! {
                                        <tr>
                                            {row
                                                .into_iter()
                                                .map(|c| view! { <td>{c}</td> })
                                                .collect_view()}
                                        </tr>
                                    }
                                })
                                .collect_view()}
                        </tbody>
                    </table>
                </div>
            }
            .into_any()
        }
        Face::Wave { bars: heights, .. } => {
            view! { <div class="wave" inner_html=bars(heights, 1)></div> }.into_any()
        }
    }
}

fn url(shown: &Shown) -> String {
    let shot = shown.shot().map(|s| s.url.as_str().to_string());
    shot.unwrap_or_default()
}

/// Two buttons to hear the difference, and a line that follows along.
#[component]
fn Listen(
    before: Shown,
    after: Shown,
    ends: [String; 2],
    playing: RwSignal<Option<usize>>,
) -> impl IntoView {
    let sounds = [&before, &after].map(|shown| match &*shown.0 {
        Face::Wave { sound, .. } => sound.as_str().to_string(),
        _ => String::new(),
    });
    let nodes = [NodeRef::<html::Audio>::new(), NodeRef::<html::Audio>::new()];
    let head = NodeRef::<html::I>::new();
    fn follow(
        node: NodeRef<html::Audio>,
        head: NodeRef<html::I>,
        playing: RwSignal<Option<usize>>,
        me: usize,
    ) {
        request_animation_frame(move || {
            if playing.try_get_untracked().flatten() != Some(me) {
                return;
            }
            if let (Some(node), Some(head)) = (node.get_untracked(), head.get_untracked()) {
                let whole = node.duration();
                let share = if whole > 0.0 {
                    node.current_time() / whole
                } else {
                    0.0
                };
                style(&head, "left", &(fixed(share * 100.0, 3) + "%"));
            }
            follow(node, head, playing, me);
        });
    }
    let press = move |me: usize| {
        let was = playing.get_untracked() == Some(me);
        for node in nodes {
            if let Some(node) = node.get_untracked() {
                let _ = node.pause();
            }
        }
        playing.set(None);
        if was {
            return;
        }
        if let Some(node) = nodes[me].get_untracked() {
            node.set_current_time(0.0);
            // The browser rejects this when it can't play the file; the
            // button then simply comes back.
            if let Ok(started) = node.play() {
                playing.set(Some(me));
                spawn_local(async move {
                    if wasm_bindgen_futures::JsFuture::from(started).await.is_err() {
                        playing.try_set(None);
                    }
                });
                follow(nodes[me], head, playing, me);
            }
        }
    };
    let names = ["Play the original", "Play the result"];
    view! {
        <i class="playhead" node_ref=head></i>
        <div class="listen">
            {sounds
                .into_iter()
                .zip(ends)
                .enumerate()
                .map(|(me, (src, end))| {
                    let on = move || playing.get() == Some(me);
                    view! {
                        <button
                            type="button"
                            aria-label=names[me]
                            aria-pressed=move || on().to_string()
                            on:click=move |_| press(me)
                        >
                            <span
                                class="mark"
                                inner_html=move || icon(if on() { "pause" } else { "play" })
                            ></span>
                            {end}
                        </button>
                        <audio
                            node_ref=nodes[me]
                            src=src
                            preload="none"
                            on:ended=move |_| playing.set(None)
                        ></audio>
                    }
                })
                .collect_view()}
        </div>
    }
}

/// The result, behind a line that slides between it and the original.
#[component]
fn Print(bench: Bench, id: FileId, before: Option<Shown>, after: Option<Shown>) -> impl IntoView {
    let (from, to, name) = bench.state.with_untracked(|s| {
        let file = s.file(id);
        (
            file.map(|f| f.end()).unwrap_or_default(),
            file.and_then(|f| f.target).unwrap_or_default(),
            file.and_then(|f| f.done()?.names.first().cloned())
                .unwrap_or_default(),
        )
    });
    #[cfg(feature = "video")]
    let before = before.filter(|_| bench.state.with_untracked(|s| crate::film::compares(s, id)));
    let node = NodeRef::<html::Div>::new();
    let held = RwSignal::new(false);
    let seam = RwSignal::new(26u8);
    let moved = RwSignal::new(false);
    let playing = RwSignal::new(None);
    let both =
        |f: fn(&Shown) -> bool| before.as_ref().is_some_and(f) && after.as_ref().is_some_and(f);
    let pictures = both(|s| s.shot().is_some());
    let sounds = both(|s| s.seconds().is_some());
    let word = after.is_none();
    let shows = match (&before, &after) {
        (Some(before), Some(after)) if pictures => {
            let result = url(after);
            view! {
                <img class="result" src=result alt=name.clone() />
                <img class="orig" src=url(before) alt="" />
            }
            .into_any()
        }
        (_, Some(after)) => {
            let picture = after.shot().is_some().then(|| {
                view! { <img class="result" src=url(after) alt=name.clone() /> }
            });
            let framed = matches!(&*after.0, Face::Framed(_));
            view! {
                <div class="after result" class:paper=framed role="img" aria-label=name>
                    {picture}
                    {content(after)}
                </div>
            }
            .into_any()
        }
        (_, None) => {
            let made = plate("in", &format!(".{to}"));
            view! { <div class="after result bare" inner_html=made></div> }.into_any()
        }
    };
    let ends = [from.clone(), format!(".{to}")];
    let listen = match (before, after) {
        (Some(before), Some(after)) if sounds => {
            Some(view! { <Listen before after ends=ends.clone() playing /> })
        }
        _ => None,
    };
    let tabs = (!word && !sounds).then(|| {
        let [from, to] = ends;
        view! {
            <span class="tab tab-in">{from}</span>
            <span class="tab tab-out">{to}</span>
        }
    });
    view! {
        <div
            class="spot print"
            node_ref=node
            class:held=move || held.get()
            class:moved=move || moved.get()
            class:playing=move || playing.get().is_some()
            style=("--seam", move || if moved.get() { format!("{}%", seam.get()) } else { String::new() })
        >
            {shows}
            <input
                type="range"
                min="0"
                max="100"
                prop:value="26"
                aria-label="Compare: slide between the original and the result"
                aria-valuetext=move || format!("{}% original", seam.get())
                on:input=move |e| {
                    held.set(true);
                    moved.set(true);
                    seam.set(event_target_value(&e).parse().unwrap_or(26));
                }
                on:pointerdown=move |_| held.set(true)
                on:focus=move |e| {
                    let input = event_target::<web_sys::Element>(&e);
                    if input.matches(":focus-visible").unwrap_or(false) {
                        held.set(true);
                    }
                }
                on:blur=move |_| held.set(false)
            />
            <div class="seam">
                <span class="mark" inner_html=icon("reg")></span>
                {tabs}
            </div>
            {listen}
        </div>
    }
}

/// One file as the blue plate, with the red one that prints over it.
#[component]
fn Plates(bench: Bench, id: FileId, face: Option<Shown>) -> impl IntoView {
    let pic = NodeRef::<html::Div>::new();
    let pass = NodeRef::<html::Div>::new();
    let (end, name) = bench.state.with_untracked(|s| {
        let file = s.file(id);
        (
            file.map(|f| f.end()).unwrap_or_default(),
            file.map(|f| format!("{}{}", f.base(), f.ending()))
                .unwrap_or_default(),
        )
    });
    // A picture that stops partway is printed only as far as it goes.
    let kept = known(move || {
        bench.with(|s| match s.file(id)?.failure()? {
            Failure::Fault(Fault::Truncated { kept }) if *kept > 0.0 => Some(format!(
                "inset(0 -20% {}% -20%)",
                fixed(f64::from(100.0 - kept * 100.0), 2)
            )),
            _ => None,
        })
    });
    let shot = face.as_ref().and_then(|f| Some(f.shot()?.file.clone()));
    if let Some(file) = shot {
        let file = StoredValue::new(file);
        let again = RwSignal::new(0u32);
        let width = StoredValue::new(window().inner_width().ok());
        let resized = window_event_listener(leptos::ev::resize, move |_| {
            set_timeout(
                move || {
                    let now = window().inner_width().ok();
                    if width.try_get_value().is_some_and(|w| w != now) {
                        width.set_value(now);
                        again.update(|n| *n += 1);
                    }
                },
                Duration::from_millis(200),
            );
        });
        on_cleanup(move || resized.remove());
        dom::effect(move || {
            bench.dark.track();
            again.track();
            let (Some(pic), Some(pass)) = (pic.get(), pass.get()) else {
                return;
            };
            let Some(file) = file.try_get_value() else {
                return;
            };
            spawn_local(async move {
                // Where it can't be printed, the plain duotone stays.
                let _ = engine::halftone(&pic, &pass, file.blob()).await;
            });
        });
    }
    let printed = match &face {
        Some(face) if face.shot().is_some() => {
            let src = url(face);
            let look = RwSignal::new(false);
            view! {
                <img class="duo" src=src.clone() alt=name />
                <img class="peek" src=src alt="" />
                <button
                    type="button"
                    class="look"
                    aria-label="Show it in colour"
                    aria-pressed=move || look.get().to_string()
                    on:click=move |_| look.update(|on| *on = !*on)
                ></button>
            }
            .into_any()
        }
        Some(face) => view! { <div class="knock">{content(face)}</div> }.into_any(),
        None => view! { <div class="whole" inner_html=plate("in", &end)></div> }.into_any(),
    };
    let over = face.as_ref().filter(|f| f.shot().is_none()).map(content);
    let done = known(move || bench.with(|s| s.file(id).is_some_and(|f| f.done().is_some())));
    let result = known(move || done.get().then(|| bench.result(id)).flatten());
    // While it is being made again the last one stays, so nothing flickers.
    let shown_before = face.clone();
    let clip = move || kept.get().unwrap_or_default();
    view! {
        <div class="band"></div>
        <div class="spot pic" node_ref=pic style:clip-path=clip>
            {printed}
        </div>
        <Reds bench key=Key::File(id)>
            <div class="spot pass" node_ref=pass aria-hidden="true" style:clip-path=clip>
                <div class="knock">{over}</div>
            </div>
        </Reds>
        {move || {
            let after = result.get();
            let settled = bench.settled(id);
            (done.get() && (after.is_some() || settled))
                .then(|| view! { <Print bench id before=shown_before.clone() after /> })
        }}
    }
}

/// The red plate, with the new ending cut out of it.
#[component]
fn Reds(bench: Bench, key: Key, #[prop(optional)] children: Option<Children>) -> impl IntoView {
    let word =
        known(move || bench.with(|s| s.target(key).map_or(".?".to_string(), |t| format!(".{t}"))));
    let node = NodeRef::<html::Div>::new();
    let first = plate("out", &word.get_untracked());
    dom::effect(move || {
        let word = match bench.trying.get() {
            Some(trying) => format!(".{trying}"),
            None => word.get(),
        };
        let svg = node
            .get()
            .and_then(|n| n.query_selector("svg").ok().flatten());
        if let Some(svg) = svg {
            roll(&svg, &word, bench.trying.with_untracked(Option::is_none));
        }
    });
    view! {
        <div class="reds">
            {children.map(|c| c())} <div class="whole" node_ref=node inner_html=first></div>
        </div>
    }
}

/// Up to twenty files of one format, each a stamp that turns to colour.
#[component]
fn Sheet(bench: Bench, key: Key) -> impl IntoView {
    let ids =
        known(move || bench.with(|s| s.members(key).iter().map(|f| f.id).collect::<Vec<_>>()));
    let end = bench.state.with_untracked(|s| {
        let files = s.members(key);
        files.first().map(|f| f.end()).unwrap_or_default()
    });
    let pictured = matches!(key, Key::Group(id) if engine::is_picture(id));
    view! {
        <div class="band"></div>
        <div class="spot pic">
            <div
                class="frames"
                style=("--fc", move || columns(ids.with(Vec::len)).to_string())
                prop:inert=move || bench.narrow.get()
            >
                {move || {
                    let ids = ids.get();
                    let (all, end) = (ids.len(), end.clone());
                    let most = columns(all) * columns(all).min(4).min(all.div_ceil(columns(all)));
                    ids.into_iter()
                        .take(most)
                        .enumerate()
                        .map(move |(i, id)| {
                            let more = (i + 1 == most && all > most).then(|| all - most + 1);
                            view! { <Frame bench key id more pictured end=end.clone() /> }
                        })
                        .collect_view()
                }}
            </div>
        </div>
        <Reds bench key />
    }
}

pub fn columns(files: usize) -> usize {
    match files {
        0..=4 => 2,
        5..=9 => 3,
        10..=12 => 4,
        _ => 5,
    }
}

#[component]
fn Frame(
    bench: Bench,
    key: Key,
    id: FileId,
    more: Option<usize>,
    pictured: bool,
    end: String,
) -> impl IntoView {
    let node = NodeRef::<html::Button>::new();
    dom::effect(move || {
        if let Some(node) = node.get() {
            let ask = wasm_bindgen::closure::Closure::once_into_js(move || bench.want_thumb(id));
            seen(&node, ask.unchecked_ref());
        }
    });
    let phase = known(move || bench.with(|s| s.phase(Key::File(id))));
    let est = move || bench.with(|s| format!("{}ms", s.file(id).map_or(2000, |f| f.est)));
    let label = bench.state.with_untracked(|s| match more {
        Some(_) => format!("Show all {}", s.members(key).len()),
        None => s
            .file(id)
            .map(|f| format!("Look at {}{}", f.base(), f.ending()))
            .unwrap_or_default(),
    });
    view! {
        <button
            type="button"
            class="frame"
            class:more=more.is_some()
            node_ref=node
            data-phase=move || phase.get()
            style=("--est", est)
            aria-label=label
            on:click=move |_| match (more, key) {
                (Some(_), Key::Group(format)) => {
                    bench.state.update(|s| {
                        s.open.add(format);
                    });
                }
                _ => bench.show(Key::File(id)),
            }
        >
            {move || {
                let shown = bench.thumb(id);
                match shown.as_ref().map(|s| (s.shot().is_some(), s)) {
                    Some((true, shown)) => {
                        let src = url(shown);
                        view! {
                            <img class="duo" src=src.clone() alt="" />
                            <img class="peek" src=src alt="" />
                        }
                            .into_any()
                    }
                    Some((false, shown)) => content(shown),
                    None if pictured => ().into_any(),
                    None => view! { <b class="end">{end.clone()}</b> }.into_any(),
                }
            }}
            {more.map(|n| view! { <b>{format!("+{n}")}</b> })}
        </button>
    }
}

/// The controls printed on the red plate.
#[component]
fn Controls(bench: Bench, key: Key) -> impl IntoView {
    let target = known(move || bench.with(|s| s.target(key)));
    let formats = known(move || {
        bench.with(|s| {
            let files = s.members(key);
            files.first().map(|f| f.formats.clone()).unwrap_or_default()
        })
    });
    let beside = known(move || {
        let known = bench.with(|s| s.members(key).first().is_some_and(|f| f.format.is_some()));
        let own = matches!(key, Key::Group(id) if !id.is_empty()).then_some(key);
        let own: Option<Id> = match (own, key) {
            (Some(Key::Group(id)), _) => Some(id),
            (_, Key::File(id)) => bench.with(|s| s.file(id).and_then(|f| f.format)),
            _ => None,
        };
        formats
            .get()
            .into_iter()
            .filter(|f| Some(*f) != target.get() && Some(*f) != own)
            .filter(|f| !known || !formats::rare(f))
            .take(MOST_BESIDE)
            .collect::<Vec<_>>()
    });
    let turn = StoredValue::new(0u32);
    let try_on = move |to: Option<Id>| {
        turn.update_value(|n| *n += 1);
        let mine = turn.get_value();
        set_timeout(
            move || {
                if turn.try_get_value() == Some(mine) {
                    bench.trying.set(to);
                }
            },
            Duration::from_millis(if to.is_some() { 90 } else { 160 }),
        );
    };
    on_cleanup(move || bench.trying.set(None));
    let open = move |_| {
        if !bench.state.with_untracked(|s| s.running) {
            bench.state.update(|s| s.picking = true);
        }
    };
    let running = known(move || bench.with(|s| s.running));
    view! {
        <div class="pick">
            <button
                type="button"
                class="word"
                aria-haspopup="dialog"
                aria-label=move || match target.get() {
                    Some("bin") => "Converting to the original file".to_string(),
                    Some(to) => format!("Converting to .{to}. Choose another format"),
                    None => "Choose a format".to_string(),
                }
                prop:disabled=move || running.get()
                on:click=open
            ></button>
            <Show when=move || !running.get()>
                <div class="also" role="group" aria-label="Or convert to">
                    <div>
                        <For
                            each=move || beside.get()
                            key=|f| *f
                            children=move |f| {
                                view! {
                                    <button
                                        type="button"
                                        on:pointerenter=move |_| try_on(Some(f))
                                        on:pointerleave=move |_| try_on(None)
                                        on:click=move |_| {
                                            bench.trying.set(None);
                                            bench.choose(key, f);
                                            dom::focus_main();
                                        }
                                    >
                                        {f}
                                    </button>
                                }
                            }
                        />
                    </div>
                    <Show when=move || { formats.with(Vec::len) > 2 }>
                        <button type="button" class="all-of" on:click=open>
                            {move || format!("All {}", formats.with(Vec::len))}
                        </button>
                    </Show>
                </div>
            </Show>
        </div>
        <Show when=move || bench.with(|s| s.picking)>
            <Picker bench key />
        </Show>
    }
}

#[component]
pub fn Stage(bench: Bench) -> impl IntoView {
    let key = known(move || bench.with(|s| s.shown));
    let strip = known(move || bench.with(|s| !s.sources().is_empty()));
    dom::effect(move || bench.count_pages());
    let face = known(move || match key.get()? {
        _ if strip.get() => None,
        Key::File(id) => bench.poster(id),
        Key::Group(_) => None,
    });
    let count = known(move || {
        bench.with(|s| match s.shown {
            Some(key @ Key::Group(_)) => s.members(key).len(),
            _ => 0,
        })
    });

    // The poster's shape, which the small print and the picker need too.
    dom::effect(move || {
        let (Some(sheet), Some(stage)) = (dom::el("start"), dom::el("stage")) else {
            return;
        };
        let (kind, ratio) = match (key.get(), face.get()) {
            _ if strip.get() => ("sheet", 1.6),
            (Some(Key::Group(_)), _) => {
                let across = columns(count.get());
                let down = count.get().div_ceil(across).clamp(1, 4);
                ("sheet", across as f64 * 1.3 / down as f64)
            }
            (_, Some(face)) => face.kind(),
            _ => ("word", 1.6),
        };
        for el in [&sheet, &stage] {
            dom::set(el, "data-kind", Some(kind));
            dom::toggle(el, "tall", ratio < 0.95);
            dom::toggle(el, "leaves", strip.get());
        }
        style(&sheet, "--ar", &fixed(ratio, 4));
    });
    dom::effect(move || {
        let Some(stage) = dom::el("stage") else {
            return;
        };
        let (phase, est, busy) = bench.with(|s| {
            let phase = s.shown.map_or("ready", |key| match (key, s.phase(key)) {
                (Key::Group(_), "done") => "done",
                (Key::Group(_), _) => "ready",
                (_, phase) => phase,
            });
            let est = match s.shown {
                Some(Key::File(id)) => s.file(id).map_or(2000, |f| f.est),
                _ => 2000,
            };
            (phase, est, s.running)
        });
        style(&stage, "--est", &format!("{est}ms"));
        dom::toggle(&stage, "hit", bench.struck.get().is_some());
        dom::set(&stage, "data-phase", Some(phase));
        dom::set(&stage, "data-busy", busy.then_some(""));
    });
    dom::effect(move || {
        if let Some(stage) = dom::el("stage") {
            dom::toggle(&stage, "fresh", bench.fresh.get());
        }
    });

    view! {
        {move || {
            let key = key.get()?;
            let plates = match key {
                _ if strip.get() => view! {
                    <Strip bench />
                    <Reds bench key />
                }
                .into_any(),
                Key::File(id) => view! { <Plates bench id face=face.get() /> }.into_any(),
                Key::Group(_) => view! { <Sheet bench key /> }.into_any(),
            };
            Some(view! {
                {plates}
                <Controls bench key />
            })
        }}
    }
}

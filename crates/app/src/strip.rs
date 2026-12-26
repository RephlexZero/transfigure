//! The pages on their way into a PDF: to look at, move, turn and leave out.

use leptos::html;
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::bench::Bench;
use crate::dom::{self, known};
use crate::engine::seen;
use crate::few::Map;
use crate::state::{FileId, Leaf};

/// Pages drawn at first, and how many more when the last comes into view.
const FIRST: usize = 120;
const MORE: usize = 240;

/// Pages side by side, so that as many as fit are seen without scrolling.
fn columns(pages: usize, narrow: bool) -> usize {
    let (most, room) = if narrow { (5, 84) } else { (8, 74) };
    let fits = |across: &usize| across * room >= pages.div_ceil(*across) * 160;
    (3..most).find(fits).unwrap_or(most)
}

#[derive(Clone, Copy)]
enum Do {
    Move(isize),
    Turn,
    Drop,
}

fn turned(turn: u16) -> &'static str {
    match turn {
        90 => ", turned right",
        180 => ", upside down",
        270 => ", turned left",
        _ => "",
    }
}

/// The list has the focus throughout and says which page is meant: a page that
/// moves would lose it, and with it the next key.
fn show_page(at: usize) {
    if let Some(list) = dom::find(".pages") {
        dom::focus(&list);
    }
    request_animation_frame(move || {
        if let Some(page) = dom::el(&format!("leaf-{at}")) {
            let near = web_sys::ScrollIntoViewOptions::new();
            near.set_block(web_sys::ScrollLogicalPosition::Nearest);
            page.scroll_into_view_with_scroll_into_view_options(&near);
        }
    });
}

#[component]
fn Page(
    bench: Bench,
    file: FileId,
    page: u32,
    places: dom::Known<Map<(FileId, u32), (usize, u16)>>,
    several: dom::Known<bool>,
    dragged: RwSignal<Option<usize>>,
    pick: Callback<usize>,
) -> impl IntoView {
    let place = known(move || places.with(|p| p.get(&(file, page)).copied().unwrap_or_default()));
    let at = move || place.get().0;
    let chosen = known(move || bench.with(|s| s.leaf) == Some(at()));
    let node = NodeRef::<html::Div>::new();
    let over = RwSignal::new(false);
    dom::effect(move || {
        if let (Some(node), true) = (node.get(), bench.leafing()) {
            let ask = move || bench.want_leaf(file, page);
            let ask = wasm_bindgen::closure::Closure::once_into_js(ask);
            seen(&node, ask.unchecked_ref());
        }
    });
    let name = bench.state.with_untracked(|s| {
        s.file(file)
            .map(|f| format!("{}{}", f.base(), f.ending()))
            .unwrap_or_default()
    });
    let label = {
        let name = name.clone();
        move || {
            let of = several.get().then(|| format!(" of {name}"));
            format!(
                "Page {}{}{}",
                page + 1,
                of.unwrap_or_default(),
                turned(place.get().1)
            )
        }
    };
    view! {
        <div
            id=move || format!("leaf-{}", at())
            role="option"
            class="page"
            class:over=move || over.get()
            node_ref=node
            draggable="true"
            data-turn=move || place.get().1.to_string()
            aria-label=label
            aria-selected=move || chosen.get().to_string()
            aria-posinset=move || (at() + 1).to_string()
            aria-setsize=move || places.with(|p| p.len()).to_string()
            on:click=move |_| pick.run(at())
            on:dragstart=move |e| {
                dragged.set(Some(place.get_untracked().0));
                if let Some(data) = e.data_transfer() {
                    let _ = data.set_data("text/plain", &(page + 1).to_string());
                    data.set_effect_allowed("move");
                }
            }
            on:dragend=move |_| dragged.set(None)
            on:dragover=move |e| {
                if dragged.get_untracked().is_some() {
                    e.prevent_default();
                    over.set(true);
                }
            }
            on:dragleave=move |_| over.set(false)
            on:drop=move |e| {
                over.set(false);
                if let Some(from) = dragged.get_untracked() {
                    e.prevent_default();
                    dragged.set(None);
                    bench.state.update(|s| s.move_leaf(from, place.get_untracked().0));
                }
            }
        >
            {move || {
                bench
                    .leaf(file, page)
                    .map(|url| {
                        let src = url.as_str().to_string();
                        view! {
                            <img class="duo" src=src.clone() alt="" draggable="false" />
                            <img class="peek" src=src alt="" draggable="false" />
                        }
                    })
            }}
            <Show when=move || several.get() && page == 0>
                <span class="from">{name.clone()}</span>
            </Show>
            <b>{page + 1}</b>
        </div>
    }
}

#[component]
pub fn Strip(bench: Bench) -> impl IntoView {
    let leaves = known(move || bench.with(|s| s.leaves()));
    let count = known(move || leaves.with(Vec::len));
    let places = known(move || {
        leaves.with(|all| {
            let place = |(at, l): (usize, &Leaf)| ((l.file, l.page), (at, l.turn));
            all.iter().enumerate().map(place).collect::<Map<_, _>>()
        })
    });
    let several = known(move || bench.with(|s| s.sources().len() > 1));
    let chosen = known(move || bench.with(|s| s.leaf));
    let edited = known(move || bench.with(|s| s.order.is_some()));
    let running = known(move || bench.with(|s| s.running));
    let across = known(move || columns(count.get(), bench.narrow.get()));
    let most = RwSignal::new(FIRST);
    let dragged = RwSignal::new(None);
    let drawn = known(move || {
        let most = most.get();
        leaves.with(|all| {
            all.iter()
                .take(most)
                .map(|l| (l.file, l.page))
                .collect::<Vec<_>>()
        })
    });

    let pick = move |at: usize| {
        bench.leaf_through();
        most.update(|most| *most = (*most).max(at + MORE / 4));
        bench.state.update(|s| s.pick_leaf(at));
        show_page(at);
    };
    let tell = move || {
        let words = bench.state.with_untracked(|s| {
            let at = s.leaf?;
            let leaves = s.leaves();
            let leaf = leaves.get(at)?;
            Some(format!(
                "Page {}{} is number {} of {}.",
                leaf.page + 1,
                turned(leaf.turn),
                at + 1,
                leaves.len()
            ))
        });
        if let Some(words) = words {
            bench.announce(words);
        }
    };
    let act = move |what: Do| {
        let Some(at) = chosen.get_untracked() else {
            return;
        };
        let last = count.get_untracked().saturating_sub(1);
        bench.state.update(|s| match what {
            Do::Move(by) => s.move_leaf(at, at.saturating_add_signed(by).min(last)),
            Do::Turn => s.turn_leaf(at),
            Do::Drop => s.drop_leaf(at),
        });
        match what {
            Do::Drop => bench.announce("Left out."),
            _ => tell(),
        }
    };
    let press = move |e: web_sys::KeyboardEvent| {
        if e.ctrl_key() || e.meta_key() || e.alt_key() || running.get_untracked() {
            return;
        }
        let across = across.get_untracked() as isize;
        let far = count.get_untracked() as isize;
        let by = match &e.key()[..] {
            "ArrowLeft" => -1,
            "ArrowRight" => 1,
            "ArrowUp" => -across,
            "ArrowDown" => across,
            "Home" => -far,
            "End" => far,
            "r" | "R" => {
                act(Do::Turn);
                0
            }
            "Delete" | "Backspace" => {
                act(Do::Drop);
                0
            }
            _ => return,
        };
        e.prevent_default();
        let at = chosen.get_untracked().unwrap_or(0);
        if by != 0 && e.shift_key() {
            act(Do::Move(by));
        } else if by != 0 {
            pick(at.saturating_add_signed(by).min(far.max(1) as usize - 1));
        }
        if let Some(at) = chosen.get_untracked() {
            show_page(at);
        }
    };
    let more = NodeRef::<html::I>::new();
    dom::effect(move || {
        let left = count.get() > most.get();
        if let (Some(more), true) = (more.get(), left) {
            let grow = move || {
                most.try_update(|most| *most += MORE);
            };
            let grow = wasm_bindgen::closure::Closure::once_into_js(grow);
            seen(&more, grow.unchecked_ref());
        }
    });
    let button = move |words: &'static str, what: Do| {
        let stuck = move || match (what, chosen.get()) {
            _ if running.get() => true,
            (Do::Move(by), Some(at)) if by < 0 => at == 0,
            (Do::Move(_), Some(at)) => at + 1 >= count.get(),
            (Do::Drop, _) => count.get() < 2,
            _ => false,
        };
        view! {
            <button type="button" prop:disabled=stuck on:click=move |_| act(what)>
                {words}
            </button>
        }
    };
    view! {
        <div class="band"></div>
        <div class="spot pic">
            <div class="strip">
                <div
                    class="pages"
                    role="listbox"
                    aria-label="Pages, in order"
                    tabindex="0"
                    aria-activedescendant=move || chosen.get().map(|at| format!("leaf-{at}"))
                    style=("--fc", move || across.get().to_string())
                    on:keydown=press
                >
                    <For
                        each=move || drawn.get()
                        key=|leaf| *leaf
                        children=move |(file, page)| {
                            view! { <Page bench file page places several dragged pick=Callback::new(pick) /> }
                        }
                    />
                    {move || {
                        (count.get() > most.get())
                            .then(|| view! { <i class="more-pages" node_ref=more aria-hidden="true"></i> })
                    }}
                </div>
                <div class="hold">
                    <Show
                        when=move || chosen.get().is_some()
                        fallback=move || {
                            view! {
                                <span>"Pick a page to move it, turn it or leave it out."</span>
                                <Show when=move || !bench.leafing()>
                                    <button type="button" on:click=move |_| bench.leaf_through()>
                                        "Show the pages"
                                    </button>
                                </Show>
                            }
                        }
                    >
                        <label>
                            <span>"Number "</span>
                            <input
                                type="number"
                                min="1"
                                prop:max=move || count.get().to_string()
                                prop:value=move || (chosen.get().unwrap_or(0) + 1).to_string()
                                prop:disabled=move || running.get()
                                on:change=move |e| {
                                    let at = chosen.get_untracked().unwrap_or(0);
                                    match event_target_value(&e).parse::<usize>() {
                                        Ok(to) if (1..=count.get_untracked()).contains(&to) => {
                                            act(Do::Move(to as isize - 1 - at as isize));
                                        }
                                        _ => {
                                            event_target::<web_sys::HtmlInputElement>(&e)
                                                .set_value(&(at + 1).to_string());
                                        }
                                    }
                                }
                            />
                            {move || format!(" of {}", count.get())}
                        </label>
                        {button("Earlier", Do::Move(-1))}
                        {button("Later", Do::Move(1))}
                        {button("Turn", Do::Turn)}
                        {button("Leave out", Do::Drop)}
                    </Show>
                    <Show when=move || edited.get() && !running.get()>
                        <button
                            type="button"
                            on:click=move |_| {
                                bench.state.update(|s| s.put_back());
                                bench.announce("The pages are as they were.");
                                show_page(0);
                            }
                        >
                            "Put them back"
                        </button>
                    </Show>
                </div>
            </div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::columns;

    #[test]
    fn pages_fill_the_plate_before_they_scroll() {
        assert_eq!(columns(1, false), 3);
        assert_eq!(columns(12, false), 6);
        assert_eq!(columns(400, false), 8);
        assert_eq!(columns(6, true), 4);
        assert_eq!(columns(400, true), 5);
    }
}

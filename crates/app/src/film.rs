//! Everything about videos: their settings, the part to keep, and what the
//! browser can write. Only in the build that is tried on real devices.

use std::cell::RefCell;
use std::sync::Arc;

use formats::{Engine, Id, Kind, Options, Own, format};
use leptos::prelude::*;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::js_sys::{Array, Promise};

use crate::bench::Bench;
use crate::dom::known;
use crate::state::{File, FileId, Phase, Piece, State};
use crate::words::fixed;

mod js {
    use super::*;

    #[wasm_bindgen(js_namespace = films)]
    extern "C" {
        pub fn able() -> Promise;
        pub fn keep(file: &JsValue) -> Option<String>;
        #[wasm_bindgen(js_name = letGo)]
        pub fn let_go(name: &str);
        pub fn sweep();
    }
}

pub use js::sweep;

// ── What this browser can do ────────────────────────────

thread_local!(static ABLE: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) });

/// Asks which videos can be written. Nothing is on offer before that is known.
pub async fn ask() {
    let answer = JsFuture::from(js::able()).await;
    let names = Array::from(&answer.unwrap_or_default());
    ABLE.set(names.iter().filter_map(|n| n.as_string()).collect());
}

/// The engines that came with this build, less what can't work here.
pub fn able(all: impl Iterator<Item = String>) -> impl Iterator<Item = String> {
    let able = ABLE.with_borrow(Vec::clone);
    all.filter(|name| name != Engine::Media.name()).chain(able)
}

/// A result on the browser's disk, deleted once nothing shows it any more.
#[derive(Clone)]
pub struct Kept(#[allow(dead_code)] Option<Arc<OnDisk>>);

struct OnDisk(String);

impl Drop for OnDisk {
    fn drop(&mut self) {
        js::let_go(&self.0);
    }
}

impl PartialEq for Kept {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Kept {
    pub fn of(file: &JsValue) -> Self {
        Self(js::keep(file).map(|name| Arc::new(OnDisk(name))))
    }
}

// ── Settings ────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Settings {
    /// The shorter side; 0 keeps the size.
    pub side: u32,
    /// Nothing until someone chose; 0 is as good as it gets.
    pub quality: Option<u8>,
    pub mute: bool,
    /// How wide a GIF gets.
    pub wide: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            side: 0,
            quality: None,
            mute: false,
            wide: 480,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pick {
    Side,
    Quality,
    Sound,
    Wide,
}

const SMALLER: u8 = 60;

impl Pick {
    pub fn label(self) -> &'static str {
        match self {
            Pick::Side => "Picture size",
            Pick::Quality => "Picture quality",
            Pick::Sound => "Sound",
            Pick::Wide => "Width",
        }
    }

    pub fn choices(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Pick::Side => &[
                ("0", "at full size"),
                ("1080", "at 1080p"),
                ("720", "at 720p"),
                ("480", "at 480p"),
            ],
            Pick::Quality => &[
                ("0", "the best"),
                ("85", "high"),
                ("60", "medium"),
                ("35", "low"),
            ],
            Pick::Sound => &[("on", "with sound"), ("off", "without sound")],
            Pick::Wide => &[
                ("320", "320 px"),
                ("480", "480 px"),
                ("640", "640 px"),
                ("800", "800 px"),
            ],
        }
    }
}

impl Settings {
    pub fn choose(&mut self, pick: Pick, value: &str) {
        match pick {
            Pick::Side => self.side = value.parse().unwrap_or(0),
            Pick::Quality => self.quality = value.parse().ok(),
            Pick::Sound => self.mute = value == "off",
            Pick::Wide => self.wide = value.parse().unwrap_or(480),
        }
    }
}

pub fn is_video(id: Id) -> bool {
    format(id).is_some_and(|f| f.kind == Kind::Video)
}

/// A video that becomes a video or a GIF, and not only its sound.
pub fn is_film(file: &File) -> bool {
    let pictures = |to| is_video(to) || to == "gif";
    file.format.is_some_and(is_video) && file.target.is_some_and(pictures)
}

pub fn takes_limit(from: Id, to: Id) -> bool {
    is_video(from) && is_video(to)
}

/// As good as it gets, unless nothing else would change: then a smaller file
/// is all that can be wanted.
fn quality(state: &State) -> u8 {
    let set = &state.set;
    let same = |f: &File| f.format == f.target && f.clip.is_none();
    let films: Vec<&File> = state.files.iter().filter(|f| is_film(f)).collect();
    let smaller = !set.film.mute && set.film.side == 0 && set.limit == 0;
    let smaller = smaller && !films.is_empty() && films.into_iter().all(same);
    set.film
        .quality
        .unwrap_or(if smaller { SMALLER } else { 0 })
}

pub fn choice(state: &State, pick: Pick) -> String {
    let set = &state.set.film;
    match pick {
        Pick::Side => set.side.to_string(),
        Pick::Quality => quality(state).to_string(),
        Pick::Sound => if set.mute { "off" } else { "on" }.into(),
        Pick::Wide => set.wide.to_string(),
    }
}

pub fn job(state: &State, file: &File, options: Options, own: Own) -> (Options, Own) {
    if !is_film(file) {
        return (options, own);
    }
    let set = &state.set.film;
    let gif = file.target == Some("gif");
    let edge = if gif { set.wide } else { set.side };
    let options = Options {
        max_edge: (edge > 0).then_some(edge),
        quality: Some(quality(state)).filter(|q| *q > 0 && !gif),
        ..options
    };
    let own = Own {
        clip: file.clip,
        mute: set.mute,
        ..own
    };
    (options, own)
}

pub fn sentence(state: &State, limited: bool) -> Vec<Piece> {
    use Piece::{Limit, Text};
    let films: Vec<&File> = state.files.iter().filter(|f| is_film(f)).collect();
    let pick = |pick| Piece::Pick(crate::state::Pick::Film(pick));
    if films.is_empty() {
        return Vec::new();
    }
    if films.iter().all(|f| f.target == Some("gif")) {
        return vec![Text("Make it "), pick(Pick::Wide), Text(" wide.")];
    }
    let one = state.alone();
    let mut said = vec![
        Text(if one {
            "Keep the picture "
        } else {
            "Keep pictures "
        }),
        pick(Pick::Side),
    ];
    if limited {
        said.extend([Text(if one { ", under " } else { ", each under " }), Limit]);
    } else {
        said.extend([Text(" in "), pick(Pick::Quality), Text(" quality")]);
    }
    said.extend([Text(", "), pick(Pick::Sound), Text(".")]);
    said
}

/// Whether the same moment of both can be laid side by side.
pub fn compares(state: &State, id: FileId) -> bool {
    let film = state.file(id).filter(|f| f.format.is_some_and(is_video));
    film.is_none_or(|f| f.clip.is_none() && f.target.is_some_and(is_video))
}

// ── The part to keep ────────────────────────────────────

/// 1:04.5
pub fn clock(seconds: f64) -> String {
    let tenths = (seconds * 10.0).round() as u64;
    let (whole, tenth) = (tenths / 10, tenths % 10);
    let rest = match tenth {
        0 => String::new(),
        n => format!(".{n}"),
    };
    match whole / 3600 {
        0 => format!("{}:{:02}{rest}", whole / 60, whole % 60),
        h => format!("{h}:{:02}:{:02}{rest}", whole / 60 % 60, whole % 60),
    }
}

/// What someone means by `1:04.5`, `64.5` or `64,5`.
pub fn moment(text: &str) -> Option<f64> {
    let text = text.trim().replace(',', ".");
    let parts: Vec<&str> = text.split(':').collect();
    if parts.len() > 3 {
        return None;
    }
    let mut seconds = 0.0;
    for part in parts {
        let number: f64 = part.parse().ok()?;
        if !(0.0..1e6).contains(&number) || part.starts_with('+') {
            return None;
        }
        seconds = seconds * 60.0 + number;
    }
    Some(seconds)
}

const SHORTEST: f64 = 0.1;

/// Moves one end, 0 or 1, and keeps something between the two.
pub fn trimmed(now: Option<[f64; 2]>, whole: f64, end: usize, to: f64) -> Option<[f64; 2]> {
    let mut clip = now.unwrap_or([0.0, whole]);
    clip[end] = match end {
        0 => to.clamp(0.0, (clip[1] - SHORTEST).max(0.0)),
        _ => to.clamp((clip[0] + SHORTEST).min(whole), whole),
    };
    let all = clip[0] <= 0.0 && clip[1] >= whole;
    (!all).then_some(clip)
}

#[component]
pub fn Clip(bench: Bench) -> impl IntoView {
    let whole = known(move || {
        bench.with(|s| {
            let file = s.files.first().filter(|f| is_film(f) && !s.running)?;
            Some((file.id, file.seconds?)).filter(|(_, seconds)| *seconds > 1.0)
        })
    });
    view! {
        {move || whole.get().map(|(id, seconds)| view! { <Ends bench id whole=seconds /> })}
    }
}

#[component]
fn Ends(bench: Bench, id: FileId, whole: f64) -> impl IntoView {
    let clip = known(move || bench.with(|s| s.file(id)?.clip));
    let at = move |end: usize| clip.get().unwrap_or([0.0, whole])[end];
    let set = move |end: usize, to: f64| {
        bench.state.update(|s| {
            if let Some(file) = s.file_mut(id) {
                file.clip = trimmed(file.clip, whole, end, to);
                file.phase = Phase::Ready;
            }
        });
    };
    let share = move |end| fixed(at(end) / whole, 4);
    let slider = move |end: usize, label: &'static str| {
        view! {
            <input
                type="range"
                min="0"
                max=fixed(whole, 1)
                step="0.1"
                aria-label=label
                aria-valuetext=move || clock(at(end))
                prop:value=move || fixed(at(end), 1)
                on:input=move |e| {
                    if let Ok(to) = event_target_value(&e).parse() {
                        set(end, to);
                        event_target::<web_sys::HtmlInputElement>(&e)
                            .set_value(&fixed(untrack(|| at(end)), 1));
                    }
                }
            />
        }
    };
    let field = move |end: usize, label: &'static str| {
        view! {
            <input
                aria-label=label
                inputmode="text"
                prop:value=move || clock(at(end))
                on:change=move |e| {
                    if let Some(to) = moment(&event_target_value(&e)) {
                        set(end, to);
                    }
                    event_target::<web_sys::HtmlInputElement>(&e)
                        .set_value(&clock(untrack(|| at(end))));
                }
            />
        }
    };
    view! {
        <div class="clip" role="group" aria-label="The part to keep">
            <div class="strip2" style=("--a", move || share(0)) style=("--b", move || share(1))>
                <i class="kept"></i>
                {slider(0, "Start")}
                {slider(1, "End")}
            </div>
            <p class="say">
                "Keep " {field(0, "Start time")} " to " {field(1, "End time")} "."
            </p>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use formats::{Engines, Sniffed};

    fn with(format: Id, to: &str) -> State {
        let have: Engines = Engine::ALL.into_iter().collect();
        let mut state = State::default();
        let seen = Sniffed {
            id: Some(format),
            ..Sniffed::default()
        };
        state.add(1, &format!("a.{format}"), 9_000_000, seen, Some(to), &have);
        state
    }

    fn said(state: &State) -> String {
        let one = |piece| match piece {
            Piece::Text(text) => text.to_string(),
            Piece::Pick(pick) => {
                let now = state.choice(pick);
                let all = state.choices(pick);
                all.into_iter().find(|c| c.0 == now).unwrap().1
            }
            Piece::Limit => format!("{} bytes", state.set.limit),
            Piece::NoLimit => "No limit".into(),
        };
        state.sentence().into_iter().map(one).collect()
    }

    fn job(state: &State) -> formats::Job {
        state.job(&state.files[0])
    }

    #[test]
    fn a_video_is_only_made_anew_when_it_has_to_be() {
        let mov = with("mov", "mp4");
        let words = "Keep the picture at full size in the best quality, with sound.";
        assert_eq!(said(&mov), words);
        assert_eq!(job(&mov).options.quality, None);
        assert_eq!(job(&mov).options.max_edge, None);

        let mut same = with("mp4", "mp4");
        assert_eq!(job(&same).options.quality, Some(SMALLER));
        same.files[0].clip = Some([1.0, 2.0]);
        assert_eq!(job(&same).options.quality, None);
        assert_eq!(job(&same).own[0].clip, Some([1.0, 2.0]));
        same.choose(crate::state::Pick::Film(Pick::Sound), "off");
        assert!(job(&same).own[0].mute);
    }

    #[test]
    fn a_limit_takes_the_place_of_a_quality() {
        let mut state = with("mov", "mp4");
        state.hold_to(8_000_000);
        let words = "Keep the picture at full size, under 8000000 bytes, with sound. No limit";
        assert_eq!(said(&state), words);
        assert_eq!(job(&state).options.max_bytes, Some(8_000_000));
    }

    #[test]
    fn a_gif_has_a_width_and_sound_has_no_picture_settings() {
        assert_eq!(said(&with("mp4", "gif")), "Make it 480 px wide.");
        assert_eq!(job(&with("mp4", "gif")).options.max_edge, Some(480));
        let sound = with("mp4", "mp3");
        assert_eq!(said(&sound), "Save the sound in high quality.");
        assert_eq!(job(&sound).options.max_edge, None);
    }

    #[test]
    fn times_are_read_as_they_are_written() {
        for (seconds, text) in [(0.0, "0:00"), (64.5, "1:04.5"), (3725.0, "1:02:05")] {
            assert_eq!(clock(seconds), text);
            assert_eq!(moment(text), Some(seconds));
        }
        assert_eq!(moment(" 64,5 "), Some(64.5));
        for odd in ["", "a", "-1", "1:2:3:4", "NaN", "inf", "1e9"] {
            assert_eq!(moment(odd), None, "{odd}");
        }
    }

    #[test]
    fn the_ends_never_cross_and_all_of_it_is_no_clip() {
        assert_eq!(trimmed(None, 60.0, 0, 4.0), Some([4.0, 60.0]));
        assert_eq!(trimmed(Some([4.0, 60.0]), 60.0, 1, 2.0), Some([4.0, 4.1]));
        assert_eq!(
            trimmed(Some([4.0, 60.0]), 60.0, 0, 99.0),
            Some([59.9, 60.0])
        );
        assert_eq!(trimmed(Some([4.0, 60.0]), 60.0, 0, 0.0), None);
    }
}

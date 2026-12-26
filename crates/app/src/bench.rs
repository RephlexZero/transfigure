//! Everything that happens: files in, conversions, results out.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use formats::{Failure, Id, Job, Kind, format};
use futures::{FutureExt, StreamExt, stream};
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys::js_sys;

use crate::dom::{self, focus_main};
use crate::engine::{self, Held, Made, Source, Work};
use crate::face::{self, Face, Shown, Url};
use crate::few::{self, Bag, Map};
use crate::state::{ARCHIVES, Act, FileId, Key, Outcome, Phase, State};
use crate::words::{Typed, counted, split, typed};
use crate::{early, prefs};

/// What was on the bench before it was cleared, to be put back.
type Cleared = (State, Map<FileId, Blobs>, Vec<Made>);
type Look = ArcRwSignal<Option<Shown>>;
type Sheet = ArcRwSignal<Option<Arc<Url>>>;

/// What belongs to a file and can't be compared or copied cheaply.
#[derive(Clone)]
struct Blobs {
    original: Held,
    made: Vec<Made>,
    thumb: Look,
    poster: Look,
    result: Look,
    asked: [bool; 3],
}

#[derive(Clone, Copy)]
enum Which {
    Thumb = 0,
    Poster = 1,
    Result = 2,
}

#[derive(Clone, Copy)]
pub struct Bench {
    pub state: RwSignal<State>,
    blobs: StoredValue<Map<FileId, Blobs>>,
    bound: StoredValue<Vec<Made>>,
    next: StoredValue<FileId>,
    /// Goes up with every start and stop, so that late work can tell.
    run: StoredValue<u32>,
    /// Milliseconds a byte for each pair, from files already finished.
    rates: StoredValue<Map<(Id, Id), f64>>,
    /// The output last chosen for each format.
    outputs: StoredValue<Map<String, String>>,
    back: StoredValue<Option<Cleared>>,
    /// One line for everyone, or only for screen readers.
    pub status: RwSignal<(String, bool)>,
    /// What has just finished while it was on the poster.
    pub struck: RwSignal<Option<Key>>,
    /// A format the pointer rests on, shown but not chosen.
    pub trying: RwSignal<Option<Id>>,
    /// Files whose result has no picture of itself.
    plain: RwSignal<Bag<FileId>>,
    /// PDFs whose pages are being counted, or were.
    counted: StoredValue<Bag<FileId>>,
    /// Small pictures of pages, and those still to be drawn.
    leaves: StoredValue<Map<(FileId, u32), Sheet>>,
    undrawn: StoredValue<Vec<(FileId, u32)>>,
    drawing: StoredValue<bool>,
    /// Someone wants to see the pages, not just their numbers.
    leafing: RwSignal<bool>,
    /// Files have just arrived.
    pub fresh: RwSignal<bool>,
    pub still: ReadSignal<bool>,
    pub dark: ReadSignal<bool>,
    pub narrow: ReadSignal<bool>,
}

const FLOOD_MS: u64 = 310;
const LOOK_MS: u64 = 900;
const READERS: usize = 16;
const LEAVES_AT_ONCE: usize = 8;

fn ask_password() {
    request_animation_frame(|| {
        if let Some(field) = dom::el("password") {
            dom::focus(&field);
        }
    });
}

pub fn wait(ms: u64) -> impl Future<Output = ()> {
    let (done, waited) = futures::channel::oneshot::channel();
    set_timeout(
        move || {
            let _ = done.send(());
        },
        Duration::from_millis(ms),
    );
    waited.map(|_| ())
}

fn flood(how: &str) {
    if let Some(el) = dom::el("flood") {
        el.set_class_name(&format!("flood {how}"));
    }
}

fn write(id: &str, text: &str) {
    if let Some(el) = dom::el(id) {
        el.set_text_content(Some(text));
    }
}

fn apart() -> bool {
    dom::find("body[data-samples=compress-pdf]").is_some()
}

impl Bench {
    pub fn new() -> Self {
        let mut state = State {
            apart: apart(),
            ..State::default()
        };
        if let Some(quality) = prefs::load("quality").and_then(|v| v.parse().ok())
            && (10..=100).contains(&quality)
        {
            state.set.quality = quality;
        }
        if let Some(kept) = prefs::load("archive")
            && let Some((value, _)) = ARCHIVES.iter().find(|(v, _)| *v == kept)
        {
            state.archive = value;
        }
        Self {
            state: RwSignal::new(state),
            blobs: StoredValue::default(),
            bound: StoredValue::default(),
            next: StoredValue::new(1),
            run: StoredValue::new(0),
            rates: StoredValue::default(),
            outputs: StoredValue::new(
                prefs::load("outputs")
                    .map(|v| engine::pairs(&v))
                    .unwrap_or_default(),
            ),
            back: StoredValue::new(None),
            status: RwSignal::default(),
            struck: RwSignal::new(None),
            trying: RwSignal::new(None),
            plain: RwSignal::default(),
            counted: StoredValue::default(),
            leaves: StoredValue::default(),
            undrawn: StoredValue::default(),
            drawing: StoredValue::new(false),
            leafing: RwSignal::new(false),
            fresh: RwSignal::new(false),
            still: dom::media("(prefers-reduced-motion: reduce)"),
            dark: dom::media("(prefers-color-scheme: dark)"),
            narrow: dom::media("(max-width: 899px)"),
        }
    }

    pub fn with<T>(self, read: impl FnOnce(&State) -> T) -> T {
        self.state.with(read)
    }

    pub fn say(self, words: impl Into<String>) {
        self.status.set((words.into(), false));
    }

    pub fn announce(self, words: impl Into<String>) {
        self.status.set((words.into(), true));
    }

    // ── Files in ────────────────────────────────────────

    /// Files from the chooser, a drop or a paste. `to` is what a shortcut
    /// asked for; it isn't remembered.
    pub fn take(self, files: Vec<web_sys::File>, how: &str, to: Option<String>) {
        let files: Vec<_> = files
            .into_iter()
            .filter(|f| !f.name().starts_with('.'))
            .collect();
        if files.is_empty() {
            return flood("");
        }
        let first = self.state.with_untracked(State::is_empty);
        let dropped = how == "drop";
        let covers = !self.still.get_untracked() && (first || dropped);
        if covers && !dropped {
            flood("cover");
        }
        engine::working(true);
        let count = files.len();
        let reading = Rc::new(Cell::new(true));
        let still_reading = reading.clone();
        set_timeout(
            move || {
                if covers && still_reading.get() {
                    write("flood-n", &counted(count, "file"));
                    write("flood-what", "");
                    write("flood-how", "Reading them.");
                    flood("over");
                }
            },
            Duration::from_millis(120),
        );
        spawn_local(async move {
            let seen = stream::iter(files.into_iter().map(|file| async move {
                // With its folders: early.js knows a dropped file's, and the
                // browser a chosen one's.
                let path = ["path", "webkitRelativePath"].into_iter().find_map(|key| {
                    let path = js_sys::Reflect::get(&file, &key.into()).ok()?;
                    path.as_string().filter(|p| !p.is_empty())
                });
                let path = path.unwrap_or_else(|| file.name());
                let held = Held::from(web_sys::Blob::from(file));
                let seen = engine::look(&path, &held).await;
                (path, held, seen)
            }))
            .buffered(READERS)
            .collect::<Vec<_>>();
            let seen = seen.await;
            reading.set(false);

            let mut lost = Vec::new();
            let have = engine::have();
            let mut found = Vec::new();
            for (path, held, seen) in seen {
                match seen {
                    Some(seen) => found.push((self.fresh_id(), path, held, seen)),
                    None => lost.push(path),
                }
            }
            for (id, _, held, _) in &found {
                self.blobs.update_value(|all| {
                    all.insert(
                        *id,
                        Blobs {
                            original: held.clone(),
                            made: Vec::new(),
                            thumb: Look::new(None),
                            poster: Look::new(None),
                            result: Look::new(None),
                            asked: [false; 3],
                        },
                    );
                });
            }
            // One file waits a moment for its picture, so that the poster
            // doesn't change under the visitor's eyes.
            let wanted = |format: Id| {
                to.clone()
                    .or_else(|| self.outputs.with_value(|o| o.get(format).cloned()))
            };
            // A PDF that stays one is shown as its pages.
            let pages = |format| format == "pdf" && wanted(format).as_deref() == Some("pdf");
            if let ([(id, path, held, seen)], true) = (found.as_slice(), first)
                && let Some(format) = seen.id.filter(|id| seen.refuse.is_none() && !pages(id))
            {
                let source = Source {
                    name: path.clone(),
                    format,
                    file: held.clone(),
                    password: None,
                };
                let ready = self.fetch_poster(*id, source);
                futures::select! {
                    () = ready.fuse() => {}
                    () = wait(LOOK_MS).fuse() => {}
                }
            } else if covers && !dropped {
                wait(FLOOD_MS).await;
            }

            self.back.set_value(None);
            self.state.update(|s| {
                for (id, path, held, seen) in found {
                    let wanted = seen.id.map_or(to.clone(), wanted);
                    s.add(id, &path, held.size(), seen, wanted.as_deref(), &have);
                }
                s.cleared = 0;
                s.suggestion = None;
                s.picking = false;
                s.settle();
            });
            self.fresh.set(!self.still.get_untracked());
            set_timeout(move || self.fresh.set(false), Duration::from_millis(700));
            if first {
                let top = web_sys::ScrollToOptions::new();
                top.set_top(0.0);
                top.set_behavior(web_sys::ScrollBehavior::Instant);
                window().scroll_to_with_scroll_to_options(&top);
            }
            match lost.as_slice() {
                [] => self.say(""),
                [one] => self.say(format!(
                    "{one} couldn’t be opened. It may have moved, or be too large for this browser."
                )),
                many => self.say(format!(
                    "{} couldn’t be opened. They may have moved, or be too large for this browser.",
                    counted(many.len(), "file")
                )),
            }
            if covers {
                flood("out");
                wait(FLOOD_MS).await;
            }
            flood("");
        });
    }

    fn fresh_id(self) -> FileId {
        let id = self.next.get_value();
        self.next.set_value(id + 1);
        id
    }

    fn edit(self, id: FileId, change: impl FnOnce(&mut crate::state::File)) {
        if self.state.with_untracked(|s| s.file(id).is_some()) {
            self.state.update(|s| {
                if let Some(file) = s.file_mut(id) {
                    change(file);
                }
            });
        }
    }

    // ── What files look like ────────────────────────────

    fn look(self, id: FileId, which: Which) -> Option<Look> {
        self.blobs.with_value(|all| {
            all.get(&id).map(|b| match which {
                Which::Thumb => b.thumb.clone(),
                Which::Poster => b.poster.clone(),
                Which::Result => b.result.clone(),
            })
        })
    }

    /// True the first time.
    fn asks(self, id: FileId, which: Which) -> bool {
        let mut new = false;
        self.blobs.update_value(|all| {
            if let Some(b) = all.get_mut(&id) {
                new = !std::mem::replace(&mut b.asked[which as usize], true);
            }
        });
        new
    }

    fn source(self, id: FileId) -> Option<Source> {
        let (name, format, password) = self.state.with_untracked(|s| {
            let file = s.file(id)?;
            // Any file can be written as text, whatever it is.
            let format = file.format.unwrap_or("bin");
            Some((file.path.to_string(), format, file.password.clone()))
        })?;
        let file = self
            .blobs
            .with_value(|all| all.get(&id).map(|b| b.original.clone()))?;
        Some(Source {
            name,
            format,
            file,
            password,
        })
    }

    async fn fetch_poster(self, id: FileId, source: Source) {
        if !self.asks(id, Which::Poster) {
            return;
        }
        #[cfg(feature = "video")]
        if crate::film::is_video(source.format)
            && let Ok(report) = engine::about(&source).await
        {
            self.note(id, report.size, report.seconds);
        }
        let Some((made, dim)) = face::face(&source).await else {
            return;
        };
        let shown = Shown(Arc::new(made));
        let seconds = shown.seconds();
        if let Some(look) = self.look(id, Which::Poster) {
            look.set(Some(shown));
        }
        if dim.is_some() || seconds.is_some() {
            self.note(id, dim, seconds);
        }
        let unsized_picture =
            dim.is_none() && format(source.format).is_some_and(|f| f.kind == Kind::Image);
        if unsized_picture
            && source.format != "svg"
            && let Ok(report) = engine::about(&source).await
        {
            self.note(id, report.size, None);
        }
    }

    /// Notes the size or length of a file, which may still be on its way into
    /// the list, behind the sweep that covers a first arrival.
    fn note(self, id: FileId, dim: Option<[u32; 2]>, seconds: Option<f64>) {
        spawn_local(async move {
            for _ in 0..40 {
                if self.state.with_untracked(|s| s.file(id).is_some()) {
                    return self.edit(id, |f| {
                        f.dim = dim.or(f.dim);
                        f.seconds = seconds.or(f.seconds);
                    });
                }
                wait(50).await;
            }
        });
    }

    /// The file as the poster shows it.
    pub fn poster(self, id: FileId) -> Option<Shown> {
        let look = self.look(id, Which::Poster)?;
        if let Some(source) = untrack(|| self.source(id)) {
            spawn_local(self.fetch_poster(id, source));
        }
        look.get()
    }

    /// A small picture of it, or its waveform.
    pub fn thumb(self, id: FileId) -> Option<Shown> {
        self.look(id, Which::Thumb)?.get()
    }

    pub fn want_thumb(self, id: FileId) {
        let Some(source) = self.source(id) else {
            return;
        };
        let kind = format(source.format).map(|f| f.kind);
        let sound = kind == Some(Kind::Audio);
        if !(sound || kind == Some(Kind::Image)) || !self.asks(id, Which::Thumb) {
            return;
        }
        spawn_local(async move {
            let made = if sound || !face::native(source.format) {
                // Opened once, by an engine, for the poster and this.
                self.fetch_poster(id, source).await;
                let Some(look) = self.look(id, Which::Poster) else {
                    return;
                };
                let whole = match look.get_untracked() {
                    Some(whole) => whole,
                    // Someone else is on it.
                    None => match self.arrival(look).await {
                        Some(whole) => whole,
                        None => return,
                    },
                };
                match whole.shot() {
                    Some(shot) => match engine::copy(&shot.file, face::THUMB).await {
                        Some((size, Some(small))) => face::shot(small, "webp", size)
                            .map(|s| Shown(Arc::new(Face::Picture(s)))),
                        _ => Some(whole),
                    },
                    None => Some(whole),
                }
            } else {
                let small = face::picture(&source, face::THUMB).await;
                small.map(|(shot, dim)| {
                    self.note(id, dim, None);
                    Shown(Arc::new(Face::Picture(shot)))
                })
            };
            if let (Some(made), Some(look)) = (made, self.look(id, Which::Thumb)) {
                look.set(Some(made));
            }
        });
    }

    async fn arrival(self, look: Look) -> Option<Shown> {
        for _ in 0..200 {
            wait(100).await;
            if let Some(shown) = look.get_untracked() {
                return Some(shown);
            }
        }
        None
    }

    /// The result as the poster shows it, made from the result itself.
    pub fn result(self, id: FileId) -> Option<Shown> {
        let look = self.look(id, Which::Result)?;
        if self.asks(id, Which::Result) {
            spawn_local(self.fetch_result(id));
        }
        look.get()
    }

    /// There is nothing more to come: a result that can't be shown is a word.
    pub fn settled(self, id: FileId) -> bool {
        self.plain.with(|plain| plain.contains(&id))
    }

    fn first_made(self, id: FileId) -> Option<Source> {
        let made = self
            .blobs
            .with_value(|all| all.get(&id)?.made.first().cloned())?;
        let to = self.state.with_untracked(|s| s.file(id)?.target)?;
        Some(Source {
            name: made.name,
            format: to,
            file: made.file,
            password: None,
        })
    }

    async fn fetch_result(self, id: FileId) {
        let Some(made) = self.first_made(id) else {
            return;
        };
        let picture = self
            .state
            .with_untracked(|s| s.file(id).and_then(|f| f.kind()) == Some(Kind::Image));
        let poster = self.look(id, Which::Poster).and_then(|l| l.get_untracked());
        let words = self.source(id).filter(|s| {
            s.format != "pdf" && format(s.format).is_some_and(|f| f.kind == Kind::Document)
        });
        let shown = if made.format == "pdf" && picture {
            poster.clone().map(|p| Shown(Arc::new(Face::Framed(p.0))))
        } else if made.format == "pdf"
            && let Some(source) = words
        {
            // The headings and paragraphs that were laid out on its pages.
            face::page(&source).await.map(|f| Shown(Arc::new(f)))
        } else {
            let face = face::face(&made).await;
            face.map(|(face, _)| Shown(Arc::new(face)))
        };
        let Some(shown) = shown else {
            return self.plain.update(|plain| {
                plain.add(id);
            });
        };
        // It may have been converted again meanwhile.
        let same = |now: Source| now.file == made.file;
        if !self.first_made(id).is_some_and(same) {
            return;
        }
        if let Some(look) = self.look(id, Which::Result) {
            look.set(Some(shown.clone()));
        }
        // Two moments of a video say little about all the others.
        #[cfg(feature = "video")]
        if self
            .source(id)
            .is_some_and(|s| crate::film::is_video(s.format))
        {
            return;
        }
        if let (Some(before), Some(after)) = (poster.as_ref().and_then(Shown::shot), shown.shot())
            && let Some(like) = engine::likeness(&before.file, &after.file).await
            && self.first_made(id).is_some_and(same)
        {
            self.edit(id, |f| f.like = Some(like));
        }
    }

    // ── Pages ───────────────────────────────────────────

    /// Counts the pages of PDFs that are to be shown as pages.
    pub fn count_pages(self) {
        let new: Vec<FileId> = self.state.with(|s| {
            let sources = s.sources().into_iter().filter(|f| f.pages.is_none());
            sources.map(|f| f.id).collect()
        });
        for id in new {
            if self.counted.with_value(|c| c.contains(&id)) {
                continue;
            }
            self.counted.update_value(|c| {
                c.add(id);
            });
            spawn_local(self.count(id));
        }
    }

    async fn count(self, id: FileId) {
        let Some(source) = untrack(|| self.source(id)) else {
            return;
        };
        let said = engine::about(&source).await;
        self.edit(id, |f| match said {
            Ok(report) => f.pages = report.pages,
            Err(why) if f.phase == Phase::Ready => f.phase = Phase::Failed(why),
            Err(_) => {}
        });
    }

    /// Tries a password. It is kept with the file for as long as the file is
    /// on the bench.
    pub fn unlock(self, id: FileId, password: String) {
        self.edit(id, |f| {
            f.password = Some(password.into());
            f.pages = None;
        });
        self.counted.update_value(|c| {
            c.add(id);
        });
        spawn_local(async move {
            let Some(source) = self.source(id) else {
                return;
            };
            let said = engine::about(&source).await;
            let opened = said.is_ok();
            self.state.update(|s| {
                s.unbind();
                if let Some(f) = s.file_mut(id) {
                    f.phase = match said {
                        Ok(report) => {
                            f.pages = report.pages;
                            Phase::Ready
                        }
                        Err(why) => Phase::Failed(why),
                    };
                }
            });
            if opened {
                self.blobs.update_value(|all| {
                    if let Some(b) = all.get_mut(&id) {
                        b.asked[Which::Poster as usize] = false;
                    }
                });
                self.announce("It’s open.");
                focus_main();
            } else {
                ask_password();
            }
        });
    }

    /// Whether pages are shown as they look. Where the renderer is needed
    /// anyway they always are; for putting PDFs together it is only fetched
    /// when someone wants to see them.
    pub fn leafing(self) -> bool {
        self.leafing.get() || self.with(|s| s.files.iter().any(|f| f.target != Some("pdf")))
    }

    pub fn leaf_through(self) {
        if !self.leafing.get_untracked() {
            self.leafing.set(true);
        }
    }

    pub fn leaf(self, file: FileId, page: u32) -> Option<Arc<Url>> {
        self.sheet(file, page).get()
    }

    fn sheet(self, file: FileId, page: u32) -> Sheet {
        let made = self
            .leaves
            .try_update_value(|all| all.or_default((file, page)).clone());
        made.unwrap_or_default()
    }

    pub fn want_leaf(self, file: FileId, page: u32) {
        let new = self.sheet(file, page).with_untracked(Option::is_none);
        if !new || self.undrawn.with_value(|u| u.contains(&(file, page))) {
            return;
        }
        self.undrawn.update_value(|u| u.push((file, page)));
        if self.drawing.get_value() {
            return;
        }
        self.drawing.set_value(true);
        spawn_local(async move {
            // Those that come into view together are drawn together.
            wait(40).await;
            while let Some((file, pages)) = self.next_leaves() {
                self.draw(file, &pages).await;
            }
            self.drawing.set_value(false);
        });
    }

    fn next_leaves(self) -> Option<(FileId, Vec<u32>)> {
        let mut next = None;
        self.undrawn.update_value(|undrawn| {
            let Some((file, _)) = undrawn.first().copied() else {
                return;
            };
            let mut pages = Vec::new();
            undrawn.retain(|(f, page)| {
                let now = *f == file && pages.len() < LEAVES_AT_ONCE;
                if now {
                    pages.push(*page);
                }
                !now
            });
            next = Some((file, pages));
        });
        next
    }

    async fn draw(self, file: FileId, pages: &[u32]) {
        let Some(source) = self.source(file) else {
            return;
        };
        let made = face::leaves(&source, pages).await;
        if made.len() == pages.len() {
            for (page, url) in pages.iter().zip(made) {
                self.sheet(file, *page).set(Some(Arc::new(url)));
            }
        } else if pages.len() > 1 {
            // One that can't be drawn keeps its number, the others show.
            for page in pages {
                let made = face::leaves(&source, &[*page]).await;
                if let Some(url) = made.into_iter().next() {
                    self.sheet(file, *page).set(Some(Arc::new(url)));
                }
            }
        }
    }

    fn forget_result(self, id: FileId) {
        self.blobs.update_value(|all| {
            if let Some(b) = all.get_mut(&id) {
                b.asked[Which::Result as usize] = false;
                b.made.clear();
                b.result.set(None);
            }
        });
    }

    // ── Choices ─────────────────────────────────────────

    pub fn show(self, key: Key) {
        self.struck.set(None);
        self.state.update(|s| {
            s.chosen = true;
            s.adjusting = false;
            s.picking = false;
            s.shown = Some(key);
        });
    }

    /// A choice for a file or a group, remembered for the next one.
    pub fn choose(self, key: Key, to: Id) {
        let ids = self.ids(key);
        let kept = self.state.with_untracked(|s| {
            let id = s.members(key).first()?.format?;
            Some(id.to_string())
        });
        if let Some(from) = kept {
            self.outputs.update_value(|o| {
                o.insert(from, to.to_string());
            });
            let json = self
                .outputs
                .with_value(|o| serde_json::to_string(o).unwrap_or_default());
            prefs::save("outputs", &json);
        }
        self.retarget(&ids, to);
        self.state.update(|s| {
            if !s.alone() && !s.followers(key, to).is_empty() {
                s.suggestion = Some((key, to));
            }
        });
    }

    fn retarget(self, ids: &[FileId], to: Id) -> usize {
        self.struck.set(None);
        let mut changed = 0;
        self.state.update(|s| changed = s.retarget(ids, to));
        changed
    }

    fn ids(self, key: Key) -> Vec<FileId> {
        self.state
            .with_untracked(|s| s.members(key).iter().map(|f| f.id).collect())
    }

    pub fn everything_to(self, to: Id) {
        let ids: Vec<FileId> = self
            .state
            .with_untracked(|s| s.files.iter().map(|f| f.id).collect());
        let changed = self.retarget(&ids, to);
        let rest = ids.len() - changed;
        self.say(match rest {
            0 => String::new(),
            _ => format!(
                "{} will become .{to}. The other {rest} can’t, so they keep their own.",
                counted(changed, "file")
            ),
        });
    }

    pub fn follow_suggestion(self) {
        let rest = self.state.with_untracked(|s| {
            let (key, to) = s.suggestion?;
            Some((s.followers(key, to), to))
        });
        if let Some((ids, to)) = rest {
            self.retarget(&ids, to);
            focus_main();
        }
    }

    /// What was typed into the picker, or what is wrong with it.
    pub fn ask(self, key: Key, text: &str) -> Result<(), String> {
        let hint = "Type a format, or a format and a size, such as webp 200 KB.";
        let Typed { to, limit } = typed(text).ok_or(hint)?;
        let (from, formats, now) = self
            .state
            .with_untracked(|s| {
                let file = *s.members(key).first()?;
                Some((file.format, file.formats.clone(), file.target))
            })
            .ok_or(hint)?;
        let to = match to {
            None => now.ok_or(hint)?,
            Some(to) => *formats.iter().find(|f| **f == to).ok_or_else(|| {
                let from = from.unwrap_or("file");
                format!("A .{from} can’t become .{to}. Choose one from the list.")
            })?,
        };
        if let Some(limit) = limit {
            let picture = from.and_then(format).is_some_and(|f| f.kind == Kind::Image);
            if !crate::state::takes_limit(from.unwrap_or_default(), to) {
                return Err(match (picture, to) {
                    (_, "mp3") => {
                        "A .mp3 can’t be held to a size yet. Pick a lower quality instead.".into()
                    }
                    (true, _) => format!(
                        "A .{to} keeps everything, so it can’t be held to a size. Try .webp or \
                         .jpg."
                    ),
                    _ => format!("A .{to} can’t be held to a size. Only pictures can."),
                });
            }
            self.choose(key, to);
            self.state.update(|s| s.hold_to(limit));
        } else {
            self.choose(key, to);
        }
        Ok(())
    }

    pub fn set_choice(self, pick: crate::state::Pick, value: &str) {
        self.struck.set(None);
        self.state.update(|s| s.choose(pick, value));
        if pick == crate::state::Pick::Quality {
            prefs::save("quality", value);
        }
    }

    pub fn set_limit(self, limit: u64) {
        self.state.update(|s| s.hold_to(limit));
    }

    pub fn set_archive(self, value: &str) {
        if let Some((value, _)) = ARCHIVES.iter().find(|(v, _)| *v == value) {
            self.state.update(|s| s.archive = value);
            prefs::save("archive", value);
        }
    }

    pub fn remove(self, key: Key) {
        let ids = self.ids(key);
        if self.state.with_untracked(|s| s.files.len() == ids.len()) {
            return self.clear();
        }
        self.state.update(|s| {
            s.remove(&ids);
        });
        self.blobs
            .update_value(|all| all.retain(|id| !ids.contains(id)));
        self.leaves
            .update_value(|all| all.retain(|(id, _)| !ids.contains(id)));
        focus_main();
    }

    /// Clears the bench. It can be undone until new files come.
    pub fn clear(self) {
        self.halt();
        self.struck.set(None);
        let old = self.state.get_untracked();
        let count = old.files.len();
        if count == 0 {
            return;
        }
        self.leaves.update_value(few::Map::clear);
        self.undrawn.update_value(Vec::clear);
        self.leafing.set(false);
        let blobs = self.blobs.try_update_value(std::mem::take);
        let bound = self.bound.try_update_value(std::mem::take);
        self.state.set(State {
            set: crate::state::Settings {
                quality: old.set.quality,
                ..Default::default()
            },
            archive: old.archive,
            cleared: count,
            apart: old.apart,
            ..State::default()
        });
        self.back.set_value(Some((
            old,
            blobs.unwrap_or_default(),
            bound.unwrap_or_default(),
        )));
        self.announce("Cleared.");
        engine::working(false);
        focus_main();
    }

    fn bring_back(self) {
        let Some((state, blobs, bound)) = self.back.try_update_value(Option::take).flatten() else {
            return;
        };
        self.blobs.set_value(blobs);
        self.bound.set_value(bound);
        self.state.set(state);
        self.say("");
        engine::working(true);
        focus_main();
    }

    // ── Converting ──────────────────────────────────────

    pub fn act(self, act: Act) {
        match act {
            Act::Choose => {
                let empty = self.state.with_untracked(State::is_empty);
                let home = document().body().and_then(|b| b.get_attribute("data-home"));
                let home = home.filter(|_| empty).unwrap_or_default();
                let (from, to) = home.split_once(' ').unwrap_or_default();
                early::pick(from, to, false);
            }
            Act::Folder => early::pick("", "", true),
            Act::Samples => self.samples(),
            Act::Convert => self.convert_all(),
            Act::Stop => self.stop(),
            Act::Save(id) => self.save(Key::File(id)),
            Act::SaveDone => self.save_files(self.state.with_untracked(|s| {
                s.files
                    .iter()
                    .filter(|f| f.done().is_some())
                    .map(|f| f.id)
                    .collect()
            })),
            Act::SaveBound => self.save_bound(),
            Act::StartAgain => self.clear(),
            Act::BringBack => self.bring_back(),
            Act::ShowFailed => self.show_failed(),
            Act::KeepTop(id) => {
                self.edit(id, |f| f.partial = true);
                self.again(id);
            }
            Act::Again(id) => self.again(id),
            Act::Unlock(id) => {
                self.show(Key::File(id));
                ask_password();
            }
            Act::NoLimit => self.set_limit(0),
        }
    }

    pub fn samples(self) {
        let said = |name: &str| document().body().and_then(|b| b.get_attribute(name));
        let which = said("data-samples").unwrap_or_else(|| "all".into());
        // A conversion page's sample becomes what the page is about.
        let to = said("data-home").and_then(|h| Some(h.split_once(' ')?.1.to_string()));
        spawn_local(async move {
            let files = engine::samples(&which).await;
            if files.is_empty() {
                self.say("The samples didn’t load. Check your connection.");
            } else {
                self.take(files, "pick", to);
            }
        });
    }

    fn show_failed(self) {
        let found = self.state.with_untracked(|s| {
            let bad = s.files.iter().find(|f| f.failure().is_some())?;
            let group = s
                .items()
                .into_iter()
                .find(|i| i.files.contains(&bad.id) && matches!(i.key, Key::Group(_)));
            Some((bad.id, group.map(|g| g.key)))
        });
        let Some((id, group)) = found else { return };
        self.show(Key::File(id));
        if let Some(Key::Group(format)) = group {
            self.state.update(|s| {
                s.open.add(format);
            });
        }
        let smooth = !self.still.get_untracked();
        request_animation_frame(move || {
            let Some(row) = dom::find(&format!("[data-row=\"{id}\"]")) else {
                return;
            };
            let how = web_sys::ScrollIntoViewOptions::new();
            how.set_block(web_sys::ScrollLogicalPosition::Center);
            how.set_behavior(match smooth {
                true => web_sys::ScrollBehavior::Smooth,
                false => web_sys::ScrollBehavior::Auto,
            });
            row.scroll_into_view_with_scroll_into_view_options(&how);
        });
    }

    fn again(self, id: FileId) {
        focus_main();
        self.edit(id, |f| f.phase = Phase::Ready);
        self.counted.update_value(|c| {
            c.remove(&id);
        });
        if self.state.with_untracked(State::binding) {
            self.state.update(State::unbind);
            self.convert_all();
        } else {
            self.convert(vec![id]);
        }
    }

    pub fn convert_all(self) {
        let binding = self.state.with_untracked(State::binding);
        let queue = self.state.with_untracked(State::waiting);
        match binding {
            true => self.bind(queue),
            false => self.convert(queue),
        }
    }

    fn estimate(self, id: FileId) -> u32 {
        let known = self.state.with_untracked(|s| {
            let f = s.file(id)?;
            Some((f.size as f64, f.format?, f.target?))
        });
        let Some((bytes, from, to)) = known else {
            return 700;
        };
        let rate = self.rates.with_value(|r| r.get(&(from, to)).copied());
        let ms = rate.map_or(700.0 + bytes / 9000.0, |rate| 300.0 + bytes * rate);
        ms.clamp(400.0, 20_000.0) as u32
    }

    fn begin(self, queue: &[FileId]) -> Option<u32> {
        if queue.is_empty() || self.state.with_untracked(|s| s.running) {
            return None;
        }
        let run = self.run.get_value() + 1;
        self.run.set_value(run);
        self.struck.set(None);
        let ests: Vec<u32> = queue.iter().map(|id| self.estimate(*id)).collect();
        self.state.update(|s| {
            s.running = true;
            s.slow = false;
            s.step = None;
            s.run = (0, queue.len());
            s.suggestion = None;
            s.adjusting = false;
            s.picking = false;
            for (id, est) in queue.iter().zip(ests) {
                if let Some(file) = s.file_mut(*id) {
                    file.est = est;
                }
            }
            if !s.alone() {
                s.chosen = false;
                s.shown = s.lead();
            }
        });
        self.say("");
        Some(run)
    }

    fn convert(self, queue: Vec<FileId>) {
        let Some(run) = self.begin(&queue) else {
            return;
        };
        let lanes = engine::lanes().min(queue.len());
        let queue = Rc::new(RefCell::new(VecDeque::from(queue)));
        let open = Rc::new(Cell::new(lanes));
        for _ in 0..lanes {
            let (queue, open) = (queue.clone(), open.clone());
            spawn_local(async move {
                loop {
                    let next = queue.borrow_mut().pop_front();
                    let Some(id) = next else { break };
                    self.convert_one(id, run).await;
                    if self.run.get_value() != run {
                        return;
                    }
                    self.state.update(|s| {
                        s.run.0 += 1;
                        s.slow = false;
                    });
                    self.follow(run);
                }
                open.set(open.get() - 1);
                if open.get() == 0 {
                    self.finish(run);
                }
            });
        }
    }

    fn work(self, id: FileId, est: u32, run: u32) -> Work {
        let still_on = move || {
            self.run.get_value() == run
                && self
                    .state
                    .with_untracked(|s| s.file(id).is_some_and(|f| f.phase == Phase::Converting))
        };
        set_timeout(
            move || {
                if still_on() {
                    self.state.update(|s| s.slow = true);
                }
            },
            Duration::from_millis(u64::from(est) * 2),
        );
        let hear = move |done: f64, total: f64| {
            if total > 0.0 && self.state.with_untracked(|s| s.alone() || s.binding()) {
                self.state
                    .update(|s| s.step = Some((done / total).clamp(0.0, 1.0)));
            }
        };
        Work {
            id,
            aside: false,
            hear: Some(Rc::new(hear)),
        }
    }

    async fn convert_one(self, id: FileId, run: u32) {
        let Some(source) = self.source(id) else {
            return; // removed meanwhile
        };
        let Some((to, job, est)) = self.state.with_untracked(|s| {
            let f = s.file(id)?;
            Some((f.target?, s.job(f), f.est))
        }) else {
            return;
        };
        self.forget_result(id);
        if self.plain.with_untracked(|p| p.contains(&id)) {
            self.plain.update(|plain| {
                plain.remove(&id);
            });
        }
        self.edit(id, |f| {
            f.phase = Phase::Converting;
            f.like = None;
            f.saved = false;
        });
        let started = js_sys::Date::now();
        let result = engine::convert(self.work(id, est, run), &[source], to, job).await;
        if self.run.get_value() != run {
            return;
        }
        let ms = (js_sys::Date::now() - started).max(0.0) as u32;
        let phase = match result {
            Ok(done) => {
                self.learn(id, ms);
                Phase::Done(Arc::new(self.keep(id, done, ms, None)))
            }
            Err((Failure::Cancelled, _)) => Phase::Ready,
            Err((why, _)) => Phase::Failed(why),
        };
        let struck = matches!(phase, Phase::Done(_));
        self.edit(id, |f| f.phase = phase);
        let shown = self.state.with_untracked(|s| s.shown);
        if struck && shown == Some(Key::File(id)) {
            self.struck.set(shown);
        }
    }

    fn learn(self, id: FileId, ms: u32) {
        let pair = self.state.with_untracked(|s| {
            let f = s.file(id)?;
            Some(((f.format?, f.target?), f.size))
        });
        if let Some((pair, bytes)) = pair {
            let rate = (f64::from(ms) - 300.0).max(0.0) / bytes.max(1) as f64;
            self.rates.update_value(|r| {
                r.insert(pair, rate);
            });
        }
    }

    /// Holds on to results; the state only knows their names and sizes.
    fn keep(self, id: FileId, done: engine::Done, ms: u32, quality: Option<u8>) -> Outcome {
        let outcome = outcome(&done, ms, quality);
        self.blobs.update_value(|all| {
            if let Some(b) = all.get_mut(&id) {
                b.made = done.files;
            }
        });
        outcome
    }

    /// One PDF from every file. One that can't be read is left out, and says
    /// why.
    fn bind(self, mut queue: Vec<FileId>) {
        let Some(run) = self.begin(&queue) else {
            return;
        };
        spawn_local(async move {
            let started = js_sys::Date::now();
            while let Some(first) = queue.first().copied() {
                let est: u32 = self.state.with_untracked(|s| {
                    queue
                        .iter()
                        .filter_map(|id| s.file(*id))
                        .map(|f| f.est)
                        .sum()
                });
                self.state.update(|s| {
                    for id in &queue {
                        if let Some(f) = s.file_mut(*id) {
                            f.phase = Phase::Converting;
                            f.est = est.min(20_000);
                        }
                    }
                });
                let sources: Vec<Source> = queue.iter().filter_map(|id| self.source(*id)).collect();
                let job = self.state.with_untracked(|s| s.joint(&queue));
                let work = self.work(first, est, run);
                let result = engine::convert(work, &sources, "pdf", job).await;
                if self.run.get_value() != run {
                    return;
                }
                match result {
                    Ok(done) => {
                        let ms = (js_sys::Date::now() - started).max(0.0) as u32;
                        let outcome = Arc::new(outcome(&done, ms, None));
                        self.bound.set_value(done.files);
                        self.state.update(|s| {
                            for id in &queue {
                                if let Some(f) = s.file_mut(*id) {
                                    f.phase = Phase::Bound;
                                    f.saved = false;
                                }
                            }
                            s.bound = Some(outcome);
                        });
                        break;
                    }
                    Err((why, at)) => {
                        let bad = queue.remove(at.min(queue.len() - 1));
                        let ready = why == Failure::Cancelled;
                        self.edit(bad, |f| {
                            f.phase = match ready {
                                true => Phase::Ready,
                                false => Phase::Failed(why),
                            }
                        });
                    }
                }
            }
            self.finish(run);
        });
    }

    fn finish(self, run: u32) {
        self.state.update(|s| {
            s.running = false;
            s.slow = false;
            s.step = None;
        });
        let words = self.state.with_untracked(|s| {
            let head = s.head();
            let file = s.files.first()?;
            match (s.alone(), file.done()) {
                (true, Some(o)) => Some(format!("{} is ready.", o.names.first()?)),
                // The panel says what went wrong.
                (true, None) => None,
                _ => {
                    let title = match head.title {
                        crate::state::Title::Words(words) => words,
                        crate::state::Title::Name { base, end, .. } => format!("{base}{end}"),
                        crate::state::Title::Start => return None,
                    };
                    Some(format!("{title}. {}", head.facts.unwrap_or_default()))
                }
            }
        });
        if let Some(words) = words {
            self.announce(words);
        }
        set_timeout(
            move || {
                let settled = self.run.get_value() == run;
                let free = self
                    .state
                    .with_untracked(|s| !s.chosen && !s.alone() && !s.is_empty());
                let lead = self.state.with_untracked(State::lead);
                if settled && free && self.state.with_untracked(|s| s.shown) != lead {
                    self.state.update(|s| s.shown = lead);
                }
            },
            Duration::from_millis(1300),
        );
    }

    /// While nobody has picked a file, the poster goes where the work is.
    fn follow(self, run: u32) {
        let idle = move || {
            self.run.get_value() == run
                && self.state.with_untracked(|s| {
                    let over = |key| matches!(s.phase(key), "done" | "failed");
                    s.running && !s.chosen && !s.alone() && s.shown.is_none_or(over)
                })
        };
        if !idle() {
            return;
        }
        set_timeout(
            move || {
                if !idle() {
                    return;
                }
                let busy = self.state.with_untracked(|s| {
                    let mut keys = s.items().into_iter().map(|i| i.key);
                    keys.find(|key| s.phase(*key) == "converting")
                });
                if busy.is_some() {
                    self.struck.set(None);
                    self.state.update(|s| s.shown = busy);
                }
            },
            Duration::from_millis(900),
        );
    }

    fn halt(self) {
        if !self.state.with_untracked(|s| s.running) {
            return;
        }
        self.run.update_value(|r| *r += 1);
        engine::cancel();
        #[cfg(feature = "video")]
        crate::film::sweep();
        self.state.update(|s| {
            s.running = false;
            s.slow = false;
            s.step = None;
            for file in &mut s.files {
                if file.phase == Phase::Converting {
                    file.phase = Phase::Ready;
                }
            }
        });
    }

    fn stop(self) {
        let done = self.state.with_untracked(|s| s.run.0);
        self.halt();
        self.say(match done {
            0 => "Stopped.".into(),
            n => format!("Stopped. {} finished.", counted(n, "file")),
        });
    }

    // ── Another quality for a finished picture ──────────

    pub async fn pixels(self, id: FileId) -> Option<(engine::Pixels, Job)> {
        let source = self.source(id)?;
        let (to, job) = self
            .state
            .with_untracked(|s| Some((s.file(id)?.target?, s.job(s.file(id)?))))?;
        let pixels = engine::pixels(&source, to, &job).await.ok()?;
        Some((pixels, job))
    }

    pub fn adjusted(self, id: FileId, quality: u8, done: engine::Done) {
        let Some(ms) = self.state.with_untracked(|s| Some(s.file(id)?.done()?.ms)) else {
            return;
        };
        let outcome = self.keep(id, done, ms, Some(quality));
        self.edit(id, |f| {
            f.phase = Phase::Done(Arc::new(outcome));
            f.saved = false;
        });
        self.blobs.update_value(|all| {
            if let Some(b) = all.get_mut(&id) {
                b.asked[Which::Result as usize] = true;
            }
        });
        spawn_local(self.fetch_result(id));
    }

    // ── Results out ─────────────────────────────────────

    fn made(self, ids: &[FileId]) -> Vec<Made> {
        self.blobs.with_value(|all| {
            ids.iter()
                .filter_map(|id| all.get(id))
                .flat_map(|b| b.made.clone())
                .collect()
        })
    }

    fn mark_saved(self, ids: &[FileId]) {
        self.state.update(|s| {
            for id in ids {
                if let Some(file) = s.file_mut(*id) {
                    file.saved = true;
                }
            }
        });
    }

    pub fn save(self, key: Key) {
        let ids: Vec<FileId> = self.state.with_untracked(|s| {
            let done = s.members(key).into_iter().filter(|f| f.done().is_some());
            done.map(|f| f.id).collect()
        });
        self.save_files(ids);
    }

    fn save_files(self, ids: Vec<FileId>) {
        let made = self.made(&ids);
        match (made.as_slice(), ids.len()) {
            ([], _) => {}
            ([one], _) => {
                download(&one.file, &one.name);
                self.say(format!("Saved {}", leaf(&one.name)));
                self.mark_saved(&ids);
            }
            // Several files from one, such as a sheet each.
            (_, 1) => {
                let name = self
                    .state
                    .with_untracked(|s| s.file(ids[0]).map(|f| f.base().to_string()))
                    .unwrap_or_default();
                self.pack(made, "zip", format!("{name}.zip"), ids);
            }
            _ => match self.state.with_untracked(|s| s.archive) {
                "files" => self.save_apart(made, ids),
                kind => self.pack(made, kind, format!("transfigure.{kind}"), ids),
            },
        }
    }

    fn save_bound(self) {
        if let Some(one) = self.bound.with_value(|b| b.first().cloned()) {
            download(&one.file, &one.name);
            self.say(format!("Saved {}", leaf(&one.name)));
            let ids: Vec<FileId> = self
                .state
                .with_untracked(|s| s.files.iter().map(|f| f.id).collect());
            self.mark_saved(&ids);
        }
    }

    fn save_apart(self, made: Vec<Made>, ids: Vec<FileId>) {
        spawn_local(async move {
            for one in &made {
                download(&one.file, &one.name);
                // Browsers drop downloads that come all at once.
                wait(250).await;
            }
            self.say(format!(
                "Saved {}. Your browser may ask to allow several downloads.",
                counted(made.len(), "file")
            ));
            self.mark_saved(&ids);
        });
    }

    fn pack(self, made: Vec<Made>, kind: &'static str, name: String, ids: Vec<FileId>) {
        if self.state.with_untracked(|s| s.packing) {
            return;
        }
        self.state.update(|s| s.packing = true);
        self.say(format!("Packing {}.", counted(made.len(), "file")));
        let count = made.len();
        let entries: Vec<Source> = made
            .into_iter()
            .map(|made| Source {
                name: made.name,
                format: "bin",
                file: made.file,
                password: None,
            })
            .collect();
        spawn_local(async move {
            let work = Work {
                id: u32::MAX,
                ..Work::default()
            };
            match engine::convert(work, &entries, kind, Job::default()).await {
                Ok(done) => {
                    for made in &done.files {
                        download(&made.file, &name);
                    }
                    self.say(format!("Saved {name} with {}", counted(count, "file")));
                    self.mark_saved(&ids);
                }
                Err((Failure::Cancelled, _)) => {}
                Err(_) => self.say(format!(
                    "The .{kind} couldn’t be made. Save files one at a time, or try another kind."
                )),
            }
            self.state.update(|s| s.packing = false);
        });
    }
}

fn outcome(done: &engine::Done, ms: u32, quality: Option<u8>) -> Outcome {
    Outcome {
        names: done.files.iter().map(|f| leaf(&f.name).into()).collect(),
        size: done.files.iter().map(|f| f.file.size()).sum(),
        report: done.report.clone(),
        ms,
        quality,
    }
}

fn leaf(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}

fn download(file: &Held, name: &str) {
    let name = leaf(name);
    let ending = split(name).1.trim_start_matches('.');
    let mime = formats::find(ending).map_or("application/octet-stream", |f| f.mime);
    let Some(url) = file.url(mime) else { return };
    let link = document().create_element("a").ok();
    if let Some(link) = link.and_then(|a| a.dyn_into::<web_sys::HtmlAnchorElement>().ok()) {
        link.set_href(&url);
        link.set_download(name);
        link.click();
    }
    // Some browsers read it a little later.
    set_timeout(
        move || {
            let _ = web_sys::Url::revoke_object_url(&url);
        },
        Duration::from_secs(10),
    );
}

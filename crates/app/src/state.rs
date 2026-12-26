//! What the page knows, and what follows from it. The files themselves are
//! elsewhere, so nothing here needs a browser and all of it can be tested.

use std::sync::Arc;

use crate::few::{Bag, Map, arrange};
use formats::{
    Details, Engines, Failure, Fault, Id, Job, Kind, Options, Own, PageRef, Paper, PaperSize,
    PaperTurn, PdfPictures, Report, Shape, Sniffed, format,
};

use crate::words::{self, Fix, counted, fixed, size, split};

pub type FileId = u32;
/// Formats and how many files can become each, and the one all of them have.
pub type Common = (Vec<(Id, usize)>, Option<Id>);

#[derive(Clone, PartialEq, Debug)]
pub struct Outcome {
    /// Without folders.
    pub names: Vec<String>,
    pub size: usize,
    pub report: Report,
    pub ms: u32,
    /// What it was encoded with, once that was adjusted by hand.
    pub quality: Option<u8>,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Phase {
    Ready,
    Converting,
    Done(Arc<Outcome>),
    /// It is part of the one PDF.
    Bound,
    Failed(Failure),
}

#[derive(Clone, PartialEq, Debug)]
pub struct File {
    pub id: FileId,
    /// With the folders it came in.
    pub path: Arc<str>,
    pub size: usize,
    pub format: Option<Id>,
    /// What it was recognised as, when that can't be read.
    pub refused: Option<&'static str>,
    pub formats: Vec<Id>,
    pub target: Option<Id>,
    pub phase: Phase,
    /// Convert what there is of a file that was cut short.
    pub partial: bool,
    pub saved: bool,
    /// How long it will probably take, in milliseconds.
    pub est: u32,
    /// Width and height, or length in seconds, once known.
    pub dim: Option<[u32; 2]>,
    pub seconds: Option<f64>,
    /// How alike the original and the result look, once compared.
    pub like: Option<f64>,
    /// How many pages a PDF has, once counted.
    pub pages: Option<u32>,
    /// What opens it. Only ever kept here.
    pub password: Option<Arc<str>>,
    /// The part of a video to keep, in seconds, when it isn't all of it.
    #[cfg(feature = "video")]
    pub clip: Option<[f64; 2]>,
}

impl File {
    pub fn base(&self) -> &str {
        split(&self.path).0
    }

    /// The ending it came with, `.heic`.
    pub fn ending(&self) -> &str {
        split(&self.path).1
    }

    /// The ending as this page writes it: `.jpg` for a `.jpeg` too.
    pub fn end(&self) -> String {
        match (self.format, self.ending()) {
            (Some(id), _) => format!(".{id}"),
            (None, "") => ".?".into(),
            (None, end) => end.to_lowercase(),
        }
    }

    pub fn done(&self) -> Option<&Arc<Outcome>> {
        match &self.phase {
            Phase::Done(outcome) => Some(outcome),
            _ => None,
        }
    }

    fn is_ready(&self) -> bool {
        self.phase == Phase::Ready && self.target.is_some()
    }

    fn waits(&self) -> bool {
        matches!(self.phase, Phase::Ready | Phase::Converting)
    }

    pub fn failure(&self) -> Option<&Failure> {
        match &self.phase {
            Phase::Failed(why) => Some(why),
            _ => None,
        }
    }

    pub fn trouble(&self) -> Option<words::Trouble> {
        let why = self.failure()?;
        Some(words::explain(
            why,
            &self.ending().to_lowercase(),
            self.target.unwrap_or_default(),
        ))
    }

    pub fn kind(&self) -> Option<Kind> {
        format(self.format?).map(|f| f.kind)
    }

    fn is_picture(&self) -> bool {
        self.kind() == Some(Kind::Image)
    }

    fn own(&self) -> Own {
        Own {
            accept_partial: self.partial,
            ..Own::default()
        }
    }

    /// The facts under its name: 2.3 MB, 4032 by 3024.
    pub fn facts(&self) -> String {
        let mut facts = size(self.size);
        if let Some([w, h]) = self.dim {
            facts += &format!(", {w} by {h}");
        }
        if let Some(seconds) = self.seconds {
            facts += &format!(", {}", words::lasting(seconds));
        }
        if let Some(pages) = self.pages {
            facts += &format!(", {}", counted(pages as usize, "page"));
        }
        facts
    }
}

/// Files that share a row: one, or three and more of a format.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub enum Key {
    File(FileId),
    Group(Id),
}

#[derive(Clone, PartialEq, Debug)]
pub struct Item {
    pub key: Key,
    pub files: Vec<FileId>,
}

/// One page on its way into a PDF. The page is counted from 0.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Leaf {
    pub file: FileId,
    pub page: u32,
    /// Clockwise, in degrees.
    pub turn: u16,
}

/// Pages put in an order by hand, and the files they came from. The pages of
/// other files follow as they are.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Order {
    leaves: Vec<Leaf>,
    of: Bag<FileId>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Settings {
    pub quality: u8,
    /// Longest side in pixels; 0 keeps the size.
    pub edge: u32,
    /// Most bytes for each file; 0 is no limit.
    pub limit: u64,
    pub details: Details,
    /// Nothing until someone chose.
    pub shape: Option<Shape>,
    pub paper: Paper,
    pub pictures: Option<PdfPictures>,
    #[cfg(feature = "video")]
    pub film: crate::film::Settings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            quality: 85,
            edge: 0,
            limit: 0,
            details: Details::Useful,
            shape: None,
            paper: Paper::default(),
            pictures: None,
            #[cfg(feature = "video")]
            film: Default::default(),
        }
    }
}

pub const ARCHIVES: [(&str, &str); 5] = [
    ("zip", ".zip"),
    ("tar.gz", ".tar.gz"),
    ("tar.xz", ".tar.xz"),
    ("7z", ".7z"),
    ("files", "Separate files"),
];

#[derive(Clone, PartialEq, Debug)]
pub struct State {
    pub files: Vec<File>,
    pub shown: Option<Key>,
    /// Someone picked what is on the poster, so it stays.
    pub chosen: bool,
    pub running: bool,
    /// Finished and all, for the run in progress.
    pub run: (usize, usize),
    /// It is taking twice as long as it should.
    pub slow: bool,
    /// How far the one file is, where its engine says.
    pub step: Option<f64>,
    pub set: Settings,
    pub suggestion: Option<(Key, Id)>,
    pub open: Bag<Id>,
    pub adjusting: bool,
    pub picking: bool,
    pub order: Option<Order>,
    /// The page is about one PDF at a time, so several aren't joined.
    pub apart: bool,
    /// The page picked from those on the poster, by its place.
    pub leaf: Option<usize>,
    /// The one PDF made from every file.
    pub bound: Option<Arc<Outcome>>,
    pub archive: &'static str,
    pub packing: bool,
    /// How many files could be brought back after clearing.
    pub cleared: usize,
}

impl Default for State {
    fn default() -> Self {
        Self {
            files: Vec::new(),
            shown: None,
            chosen: false,
            running: false,
            run: (0, 0),
            slow: false,
            step: None,
            set: Settings::default(),
            suggestion: None,
            open: Bag::default(),
            adjusting: false,
            picking: false,
            order: None,
            apart: false,
            leaf: None,
            bound: None,
            archive: "zip",
            packing: false,
            cleared: 0,
        }
    }
}

/// Things a button or a link does.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act {
    Choose,
    Folder,
    Samples,
    Convert,
    Stop,
    Save(FileId),
    SaveDone,
    SaveBound,
    StartAgain,
    BringBack,
    ShowFailed,
    KeepTop(FileId),
    Again(FileId),
    /// Ask for its password.
    Unlock(FileId),
    NoLimit,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub enum Title {
    /// As the page came.
    #[default]
    Start,
    Name {
        base: String,
        end: String,
        /// The ending it had, once it has a new one.
        was: Option<String>,
    },
    Words(String),
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Look {
    #[default]
    Act,
    Busy,
    Save,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Head {
    pub title: Title,
    /// Nothing on the first screen, where the page has its own.
    pub facts: Option<String>,
    pub look: Look,
    pub label: Option<String>,
    /// The part of the label that only a narrow screen has room for.
    pub nth: Option<String>,
    pub aria: Option<String>,
    pub act: Act,
    pub links: Vec<(String, Act)>,
    pub archives: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ink {
    Plain,
    Strong,
    Have,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Offer {
    Choose,
    Take,
    #[default]
    Nothing,
}

/// One row of the list.
#[derive(Clone, PartialEq, Debug)]
pub struct Row {
    pub base: String,
    pub end: String,
    /// The ending is the new one.
    pub got: bool,
    pub title: String,
    /// What it is called in the names of its controls.
    pub called: String,
    pub phase: &'static str,
    pub meta: Vec<(Ink, String)>,
    pub offer: Offer,
    pub target: Option<Id>,
    pub formats: Vec<Id>,
    /// Size before and after as shares of the larger, and files finished.
    pub was: f64,
    pub now: f64,
    pub share: f64,
    pub est: u32,
    pub fixes: Vec<(String, Act)>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pick {
    Edge,
    Quality,
    Details,
    Bind,
    Paper,
    Turn,
    Margin,
    Pictures,
    #[cfg(feature = "video")]
    Film(crate::film::Pick),
}

#[derive(Clone, PartialEq, Debug)]
pub enum Piece {
    Text(&'static str),
    Pick(Pick),
    Limit,
    NoLimit,
}

/// Formats that take a quality. A .webp made from exact pixels stays exact.
pub fn uses_quality(from: Id, to: Id) -> bool {
    match to {
        "webp" => matches!(from, "jpg" | "heic" | "avif" | "webp" | "pdf"),
        _ => matches!(to, "jpg" | "avif" | "mp3"),
    }
}

/// Formats that can be held to a size.
pub fn takes_limit(from: Id, to: Id) -> bool {
    #[cfg(feature = "video")]
    if crate::film::takes_limit(from, to) {
        return true;
    }
    let picture = format(from).is_some_and(|f| f.kind == Kind::Image);
    (picture && matches!(to, "jpg" | "webp" | "avif" | "pdf")) || (from, to) == ("pdf", "pdf")
}

fn keeps_details(from: Id, to: Id) -> bool {
    matches!(from, "jpg" | "heic" | "webp" | "png" | "tiff")
        && matches!(to, "jpg" | "webp" | "png" | "avif")
}

impl State {
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn alone(&self) -> bool {
        self.files.len() == 1
    }

    pub fn file(&self, id: FileId) -> Option<&File> {
        let at = self.files.binary_search_by_key(&id, |f| f.id).ok()?;
        self.files.get(at)
    }

    pub fn file_mut(&mut self, id: FileId) -> Option<&mut File> {
        let at = self.files.binary_search_by_key(&id, |f| f.id).ok()?;
        self.files.get_mut(at)
    }

    /// Adds a file with the output it most likely needs. A file that can't be
    /// read has none: writing it as text is a choice, never assumed.
    pub fn add(
        &mut self,
        id: FileId,
        path: &str,
        bytes: usize,
        seen: Sniffed,
        wanted: Option<&str>,
        have: &Engines,
    ) {
        let format = seen.id.filter(|_| seen.refuse.is_none());
        let formats = formats::outputs(format.unwrap_or_default(), have);
        let target = format.and_then(|id| {
            let wanted = formats.iter().find(|f| Some(**f) == wanted);
            wanted.copied().or_else(|| formats::first(id, have))
        });
        let failed = bytes == 0 && !matches!(format, Some("txt" | "md" | "html"));
        self.files.push(File {
            id,
            path: path.into(),
            size: bytes,
            format,
            refused: seen.refuse,
            formats,
            target,
            phase: match failed {
                true => Phase::Failed(Fault::Empty.into()),
                false => Phase::Ready,
            },
            partial: false,
            saved: false,
            est: 0,
            dim: None,
            seconds: None,
            like: None,
            pages: None,
            password: None,
            #[cfg(feature = "video")]
            clip: None,
        });
        self.unbind();
    }

    /// Back to separate files, because something about them changed.
    pub fn unbind(&mut self) {
        self.bound = None;
        for file in &mut self.files {
            if file.phase == Phase::Bound {
                file.phase = Phase::Ready;
            }
        }
    }

    pub fn remove(&mut self, ids: &[FileId]) {
        self.files.retain(|f| !ids.contains(&f.id));
        self.leaf = None;
        self.unbind();
        self.settle();
    }

    pub fn items(&self) -> Vec<Item> {
        let mut by: Map<Id, Vec<FileId>> = Map::default();
        for file in &self.files {
            by.or_default(file.format.unwrap_or_default()).push(file.id);
        }
        let mut items = Vec::new();
        for file in &self.files {
            let id = file.format.unwrap_or_default();
            match by.get_mut(id) {
                Some(all) if all.len() >= 3 => items.push(Item {
                    key: Key::Group(id),
                    files: std::mem::take(all),
                }),
                // The group has its row already.
                Some(all) if all.is_empty() => {}
                _ => items.push(Item {
                    key: Key::File(file.id),
                    files: vec![file.id],
                }),
            }
        }
        items
    }

    /// The files behind a row or on the poster.
    pub fn members(&self, key: Key) -> Vec<&File> {
        match key {
            Key::File(id) => self.file(id).into_iter().collect(),
            Key::Group(id) => self
                .files
                .iter()
                .filter(|f| f.format.unwrap_or_default() == id)
                .collect(),
        }
    }

    /// What the poster starts with: the most pictures, else the first file.
    pub fn lead(&self) -> Option<Key> {
        let items = self.items();
        let pictures = |i: &&Item| matches!(i.key, Key::Group(id) if format(id).is_some_and(|f| f.kind == Kind::Image));
        let most = items
            .iter()
            .filter(pictures)
            .rev()
            .max_by_key(|i| i.files.len());
        most.or(items.first()).map(|i| i.key)
    }

    /// Keeps the poster on something that is still there.
    pub fn settle(&mut self) {
        let there = |key: Key| match key {
            Key::File(id) => self.file(id).is_some(),
            Key::Group(_) => self.items().iter().any(|i| i.key == key),
        };
        let kept = self.shown.is_some_and(there);
        let follows = self.suggestion.is_some_and(|(key, _)| there(key));
        if !kept {
            self.shown = self.lead();
            self.chosen = false;
        }
        if !follows {
            self.suggestion = None;
        }
    }

    /// Every file becomes one PDF.
    pub fn binding(&self) -> bool {
        self.shape() == Shape::One && self.files.len() > 1 && self.all_pdf()
    }

    fn all_pdf(&self) -> bool {
        self.files.iter().all(|f| f.target == Some("pdf"))
    }

    fn has_pdfs(&self) -> bool {
        self.files.iter().any(|f| f.format == Some("pdf"))
    }

    /// Pictures and PDFs most often go together, documents seldom do.
    fn shape(&self) -> Shape {
        let together = self.has_pdfs() || self.files.iter().all(File::is_picture);
        match self.set.shape {
            Some(Shape::EveryPage) if !self.has_pdfs() => Shape::Each,
            Some(shape) => shape,
            None if together && !self.apart => Shape::One,
            None => Shape::Each,
        }
    }

    /// A PDF by itself is made smaller unless it is taken apart or put in
    /// another order. Pages from several files stay as they were.
    fn pictures(&self) -> PdfPictures {
        let smaller = self.shape() != Shape::EveryPage && !self.binding() && self.order.is_none();
        self.set.pictures.unwrap_or(match smaller {
            true => PdfPictures::Dpi150,
            false => PdfPictures::AsTheyAre,
        })
    }

    // ── Pages ───────────────────────────────────────────

    /// The PDFs whose pages can be moved about: one, or all that become one.
    pub fn sources(&self) -> Vec<&File> {
        let to = |f: &File| matches!(f.target, Some("pdf" | "jpg" | "png" | "webp"));
        let fits = |f: &&File| f.format == Some("pdf") && to(f);
        let fit: Vec<&File> = self
            .files
            .iter()
            .filter(|f| f.failure().is_none())
            .collect();
        match (self.alone() || self.binding()) && fit.iter().all(fits) {
            true => fit,
            false => Vec::new(),
        }
    }

    /// Those pages, in order. None until all of them are counted.
    pub fn leaves(&self) -> Vec<Leaf> {
        let sources = self.sources();
        if sources.iter().any(|f| f.pages.is_none()) {
            return Vec::new();
        }
        let there = |id: FileId| sources.iter().any(|f| f.id == id);
        let order = self.order.as_ref();
        let kept = order.into_iter().flat_map(|o| &o.leaves);
        let mut leaves: Vec<Leaf> = kept.filter(|l| there(l.file)).copied().collect();
        for file in &sources {
            if !order.is_some_and(|o| o.of.contains(&file.id)) {
                leaves.extend((0..file.pages.unwrap_or(0)).map(|page| Leaf {
                    file: file.id,
                    page,
                    turn: 0,
                }));
            }
        }
        leaves
    }

    fn arrange(&mut self, change: impl FnOnce(&mut Vec<Leaf>)) {
        let mut leaves = self.leaves();
        if leaves.is_empty() || self.running {
            return;
        }
        change(&mut leaves);
        let of: Bag<FileId> = self.sources().iter().map(|f| (f.id, ())).collect();
        self.order = Some(Order { leaves, of });
        // The same as it came is no order at all.
        let now = self.leaves();
        let order = self.order.take();
        if self.leaves() != now {
            self.order = order;
        }
        self.redo(|f| f.format == Some("pdf"));
    }

    /// Puts the page at one place in another, and keeps hold of it.
    pub fn move_leaf(&mut self, from: usize, to: usize) {
        self.arrange(|leaves| {
            if from < leaves.len() {
                let leaf = leaves.remove(from);
                leaves.insert(to.min(leaves.len()), leaf);
            }
        });
        self.pick_leaf(to);
    }

    pub fn turn_leaf(&mut self, at: usize) {
        self.arrange(|leaves| {
            if let Some(leaf) = leaves.get_mut(at) {
                leaf.turn = (leaf.turn + 90) % 360;
            }
        });
    }

    /// The last page stays: a PDF needs one.
    pub fn drop_leaf(&mut self, at: usize) {
        self.arrange(|leaves| {
            if leaves.len() > 1 && at < leaves.len() {
                leaves.remove(at);
            }
        });
        self.pick_leaf(at);
    }

    pub fn pick_leaf(&mut self, at: usize) {
        self.leaf = self.leaves().len().checked_sub(1).map(|last| at.min(last));
    }

    pub fn put_back(&mut self) {
        self.order = None;
        self.leaf = None;
        self.redo(|f| f.format == Some("pdf"));
    }

    /// The order for an engine that was given these files.
    fn pages_of(&self, files: &[FileId]) -> Vec<PageRef> {
        if self.order.is_none() {
            return Vec::new();
        }
        let place = |id| files.iter().position(|f| *f == id);
        let leaves = self.leaves().into_iter();
        let refs = leaves.filter_map(|l| {
            Some(PageRef {
                file: place(l.file)? as u32,
                page: l.page,
                turn: l.turn,
            })
        });
        refs.collect()
    }

    /// Makes finished files that `touched` names wait again.
    pub fn redo(&mut self, touched: impl Fn(&File) -> bool) {
        for file in &mut self.files {
            if matches!(file.phase, Phase::Done(_) | Phase::Bound) && touched(file) {
                file.phase = Phase::Ready;
                file.like = None;
                file.saved = false;
            }
        }
        if self.files.iter().any(|f| f.phase == Phase::Ready) {
            self.unbind();
        }
        self.adjusting = false;
    }

    /// Gives files a format; those that can't become it keep theirs.
    pub fn retarget(&mut self, ids: &[FileId], to: Id) -> usize {
        let mut changed = 0;
        for id in ids {
            let Some(file) = self.file_mut(*id) else {
                continue;
            };
            if !file.formats.contains(&to) {
                continue;
            }
            changed += 1;
            let failed = matches!(&file.phase, Phase::Failed(why) if *why != Fault::Empty.into());
            if file.target != Some(to) || failed {
                file.target = Some(to);
                if !matches!(file.phase, Phase::Failed(_)) || failed {
                    file.phase = Phase::Ready;
                }
                file.like = None;
                file.saved = false;
            }
        }
        if changed > 0 {
            self.unbind();
        }
        self.adjusting = false;
        self.suggestion = None;
        changed
    }

    /// Other files that could follow after one row was given `to`.
    pub fn followers(&self, key: Key, to: Id) -> Vec<FileId> {
        let mine = self.members(key);
        let Some(kind) = mine.first().and_then(|f| f.kind()) else {
            return Vec::new();
        };
        self.files
            .iter()
            .filter(|f| f.kind() == Some(kind) && f.target != Some(to))
            .filter(|f| f.formats.contains(&to) && !mine.iter().any(|m| m.id == f.id))
            .map(|f| f.id)
            .collect()
    }

    pub fn suggested(&self) -> Option<(Key, String)> {
        let (key, to) = self.suggestion?;
        let rest = self.followers(key, to);
        let noun = formats::noun(self.members(key).first()?.format?);
        (!rest.is_empty()).then(|| {
            let others = counted(rest.len(), noun);
            (key, format!("Use .{to} for the other {others}"))
        })
    }

    /// What a file is converted with.
    pub fn job(&self, file: &File) -> Job {
        let (from, Some(to)) = (file.format.unwrap_or("bin"), file.target) else {
            return Job::default();
        };
        let set = &self.set;
        let picture = file.is_picture() && !matches!(to, "base64" | "bin");
        let options = Options {
            quality: uses_quality(from, to).then_some(set.quality),
            max_edge: (picture && to != "pdf" && set.edge > 0).then_some(set.edge),
            max_bytes: (set.limit > 0 && takes_limit(from, to)).then_some(set.limit),
            details: set.details,
            paper: set.paper.clone(),
            shape: match (from, to, self.shape()) {
                ("pdf", "pdf", Shape::EveryPage) => Shape::EveryPage,
                _ => Shape::Each,
            },
            pictures: self.pictures(),
        };
        #[cfg(feature = "video")]
        let (options, own) = crate::film::job(self, file, options, file.own());
        #[cfg(not(feature = "video"))]
        let own = file.own();
        Job {
            options,
            own: vec![own],
            order: match self.alone() {
                true => self.pages_of(&[file.id]),
                false => Vec::new(),
            },
        }
    }

    /// What several files become one PDF with.
    pub fn joint(&self, ids: &[FileId]) -> Job {
        let files: Vec<&File> = ids.iter().filter_map(|id| self.file(*id)).collect();
        let limited = files
            .iter()
            .any(|f| takes_limit(f.format.unwrap_or_default(), "pdf"));
        Job {
            options: Options {
                max_bytes: (self.set.limit > 0 && limited).then_some(self.set.limit),
                details: self.set.details,
                paper: self.set.paper.clone(),
                shape: Shape::One,
                pictures: self.pictures(),
                ..Options::default()
            },
            own: files.iter().map(|f| f.own()).collect(),
            order: self.pages_of(ids),
        }
    }

    pub fn waiting(&self) -> Vec<FileId> {
        let ready = self.files.iter().filter(|f| f.is_ready());
        ready.map(|f| f.id).collect()
    }

    fn done_files(&self) -> impl Iterator<Item = &File> {
        self.files.iter().filter(|f| f.done().is_some())
    }

    /// Whether leaving the page now would lose work.
    pub fn unsaved(&self) -> bool {
        let made = |f: &File| matches!(f.phase, Phase::Done(_) | Phase::Bound) && !f.saved;
        self.running || self.files.iter().any(made)
    }

    // ── The title, the button and the links ─────────────

    pub fn head(&self) -> Head {
        let again = || ("Start again".to_string(), Act::StartAgain);
        let more = || ("Add files".to_string(), Act::Choose);
        let mut head = Head {
            title: Title::Start,
            facts: None,
            look: Look::Act,
            label: None,
            nth: None,
            aria: None,
            act: Act::Choose,
            links: Vec::new(),
            archives: false,
        };
        let Some(first) = self.files.first() else {
            head.links = vec![
                ("Try with samples".into(), Act::Samples),
                ("Choose a folder".into(), Act::Folder),
            ];
            match self.cleared {
                0 => {}
                1 => head
                    .links
                    .push(("Bring the file back".into(), Act::BringBack)),
                n => head
                    .links
                    .push((format!("Bring back {n} files"), Act::BringBack)),
            }
            return head;
        };
        let alone = self.alone();
        let count = self.files.len();
        let total: usize = self.files.iter().map(|f| f.size).sum();
        let ready = self.waiting().len();
        let done: Vec<&File> = self.done_files().collect();
        let failed = self.files.iter().filter(|f| f.failure().is_some()).count();
        let bound = self.bound.as_deref();

        head.title = match (alone, first.done(), bound) {
            (true, Some(made), _) => {
                let (base, end) = split(made.names.first().map_or("", String::as_str));
                Title::Name {
                    base: base.into(),
                    end: end.into(),
                    was: Some(first.end()),
                }
            }
            (true, None, _) => Title::Name {
                base: first.base().into(),
                end: first.ending().into(),
                was: None,
            },
            (_, _, Some(made)) => {
                let (base, end) = split(made.names.first().map_or("", String::as_str));
                Title::Name {
                    base: base.into(),
                    end: end.into(),
                    was: Some(first.end()),
                }
            }
            _ if self.running && !self.binding() => {
                Title::Words(format!("{} of {} done", self.run.0, self.run.1))
            }
            _ if !done.is_empty() && ready == 0 && !self.running => {
                Title::Words(match done.len() == count {
                    true => format!("{} done", counted(count, "file")),
                    false => format!("{} of {count} done", done.len()),
                })
            }
            _ => Title::Words(counted(count, "file")),
        };

        if self.running {
            head.facts = Some(
                match self.slow {
                    true => "Still going. Large files can take a while.",
                    false => "On this device. You can use other tabs.",
                }
                .into(),
            );
            head.look = Look::Busy;
            head.label = Some("Converting".into());
            head.nth = (!alone && !self.binding())
                .then(|| format!(" {} of {}", (self.run.0 + 1).min(self.run.1), self.run.1));
            head.aria = Some("Stop converting".into());
            head.act = Act::Stop;
            return head;
        }

        head.links = vec![more(), again()];
        if let Some(made) = bound {
            let pages = made.report.pages.unwrap_or(0) as usize;
            head.facts = Some(format!(
                "{} in one PDF, {} is now {}",
                counted(pages.max(1), "page"),
                size(total),
                size(made.size)
            ));
            head.look = Look::Save;
            head.label = Some("Save .pdf".into());
            head.aria = made.names.first().map(|n| format!("Save {n}"));
            head.act = Act::SaveBound;
        } else if ready > 0 || done.is_empty() {
            head.facts = Some(match alone {
                true => first.facts(),
                false if ready == 0 && failed == count => {
                    format!("{}. None of them could be converted.", size(total))
                }
                false => size(total),
            });
            if ready == 0 {
                // Nothing left to press but choosing something else.
                let fixes = first.trouble().map(|t| t.fixes).unwrap_or_default();
                let fix = |f: Fix| alone && fixes.contains(&f);
                head.links = vec![again()];
                if fix(Fix::KeepTop) {
                    head.label = Some(self.keep_words(first));
                    head.act = Act::KeepTop(first.id);
                    head.links
                        .insert(0, ("Choose another file".into(), Act::Choose));
                } else {
                    let what = if alone { "another file" } else { "other files" };
                    head.label = Some(format!("Choose {what}"));
                }
                return head;
            }
            let mut targets = self.files.iter().filter(|f| f.is_ready()).map(|f| f.target);
            let to = targets.next().flatten().unwrap_or_default();
            let same = targets.all(|t| t == Some(to));
            head.label = Some(match (alone, done.is_empty(), same) {
                (true, ..) if to == "bin" => "Unwrap the file".into(),
                (true, ..) if to == "pdf" && first.format == Some("pdf") => {
                    match (self.shape(), self.leaves().len()) {
                        (Shape::EveryPage, 0) => "Split the pages".into(),
                        (Shape::EveryPage, n) => format!("Split into {}", counted(n, "file")),
                        _ if self.pictures() == PdfPictures::Dpi150 => "Make it smaller".into(),
                        _ => "Make the .pdf".into(),
                    }
                }
                (true, ..) => format!("Convert to .{to}"),
                _ if self.binding() => "Make one .pdf".into(),
                (_, false, _) => match ready {
                    1 => "Convert 1 more file".into(),
                    n => format!("Convert {n} more files"),
                },
                (_, _, true) => format!("Convert {ready} to .{to}"),
                _ => format!("Convert {}", counted(ready, "file")),
            });
            head.act = Act::Convert;
            if !done.is_empty() {
                let words = format!("Save the {} done", done.len());
                head.links.insert(0, (words, Act::SaveDone));
            }
            return head;
        } else {
            let made: usize = done.iter().filter_map(|f| f.done()).map(|o| o.size).sum();
            head.look = Look::Save;
            let one = done.first().filter(|_| done.len() == 1);
            head.act = one.map_or(Act::SaveDone, |f| Act::Save(f.id));
            if let (true, Some(outcome)) = (alone, first.done()) {
                head.facts = Some(format!(
                    "Done in {}, on this device.",
                    words::took(outcome.ms)
                ));
                let end = split(outcome.names.first().map_or("", String::as_str)).1;
                head.label = Some(match outcome.names.len() {
                    0 | 1 if end.is_empty() => "Save the file".into(),
                    0 | 1 => format!("Save {end}"),
                    n => format!("Save {n} files"),
                });
                head.aria = match outcome.names.as_slice() {
                    [name] => Some(format!("Save {name}")),
                    _ => None,
                };
            } else {
                let before: usize = done.iter().map(|f| f.size).sum();
                head.facts = Some(format!("{} is now {}", size(before), size(made)));
                head.label = Some(match done.len() {
                    1 => "Save 1 file".into(),
                    n => format!("Save all {n}"),
                });
                head.archives = done.len() > 1;
            }
        }
        if failed > 0 && !alone {
            let words = format!("{failed} didn’t convert");
            head.links.insert(0, (words, Act::ShowFailed));
        }
        head
    }

    fn keep_words(&self, file: &File) -> String {
        match file.failure() {
            Some(Failure::Fault(Fault::Truncated { kept })) => {
                format!("Convert the top {}%", fixed(f64::from(*kept) * 100.0, 0))
            }
            _ => "Convert what is there".into(),
        }
    }

    fn fixes(&self, file: &File) -> Vec<(String, Act)> {
        let fixes = file.trouble().map(|t| t.fixes).unwrap_or_default();
        fixes
            .into_iter()
            .map(|fix| match fix {
                Fix::KeepTop => (self.keep_words(file), Act::KeepTop(file.id)),
                Fix::Again => ("Try again".into(), Act::Again(file.id)),
                Fix::Unlock => ("Type its password".into(), Act::Unlock(file.id)),
            })
            .collect()
    }

    // ── The list ────────────────────────────────────────

    pub fn phase(&self, key: Key) -> &'static str {
        let files = self.members(key);
        let any = |is: fn(&Phase) -> bool| files.iter().any(|f| is(&f.phase));
        let finished = any(|p| matches!(p, Phase::Done(_) | Phase::Bound));
        if any(|p| *p == Phase::Converting) {
            "converting"
        } else if any(|p| *p == Phase::Ready) {
            match self.running && finished {
                true => "converting",
                false => "ready",
            }
        } else if finished {
            "done"
        } else {
            "failed"
        }
    }

    /// The one format every file behind a row will become.
    pub fn target(&self, key: Key) -> Option<Id> {
        let files = self.members(key);
        let to = files.first()?.target;
        to.filter(|to| files.iter().all(|f| f.target == Some(*to)))
    }

    /// 12 photos
    pub fn group_words(&self, key: Key) -> String {
        let files = self.members(key);
        let id = files.first().and_then(|f| f.format).unwrap_or_default();
        counted(files.len(), formats::noun(id))
    }

    pub fn row(&self, key: Key, nested: bool) -> Option<Row> {
        let files = self.members(key);
        let first = *files.first()?;
        let group = matches!(key, Key::Group(_));
        let phase = self.phase(key);
        let done = phase == "done";
        let made: Vec<(&File, &Arc<Outcome>)> =
            files.iter().filter_map(|f| Some((*f, f.done()?))).collect();
        let before: usize = made.iter().map(|(f, _)| f.size).sum();
        let after: usize = made.iter().map(|(_, o)| o.size).sum();
        let bad = files.iter().filter(|f| f.failure().is_some()).count();
        let finished = files.iter().filter(|f| !f.waits()).count();
        let got = done && !made.is_empty();
        let target = self.target(key);
        let outcome_end = || {
            let name = made.first().and_then(|(_, o)| o.names.first());
            name.map(|n| split(n).1.to_string()).unwrap_or_default()
        };
        let end = match (got, group) {
            (true, true) => target.map_or(".mixed".into(), |t| format!(".{t}")),
            (true, false) => outcome_end(),
            (false, true) if first.format.is_none() => String::new(),
            (false, true) => first.end(),
            (false, false) => first.ending().to_string(),
        };
        let base = match (group, got) {
            (true, _) => self.group_words(key),
            (false, true) => {
                let name = made.first().and_then(|(_, o)| o.names.first());
                name.map(|n| split(n).0.to_string()).unwrap_or_default()
            }
            (false, false) => first.base().to_string(),
        };

        let mut meta = Vec::new();
        let mut say = |ink, words: String| meta.push((ink, words));
        let sizes: usize = files.iter().map(|f| f.size).sum();
        if let (false, Some(trouble)) = (group, first.trouble()) {
            say(Ink::Strong, trouble.short);
        } else if done && self.bound.is_some() {
            say(Ink::Plain, format!("In the PDF, {}", size(sizes)));
        } else if done {
            say(Ink::Have, first.end()[1..].to_uppercase());
            let mut words = format!(" {}", words::span(before, after));
            if !nested {
                words += &format!(", {}", words::change(before, after));
            }
            if let [(_, one)] = made.as_slice()
                && one.names.len() > 1
            {
                words += &format!(", {} files", one.names.len());
            }
            if bad > 0 {
                words += ". ";
            }
            say(Ink::Plain, words);
            if bad > 0 {
                say(Ink::Strong, format!("{bad} didn’t convert"));
            }
        } else if phase == "failed" {
            say(Ink::Strong, "None of them could be converted".into());
        } else if self.running && group && !self.binding() {
            say(Ink::Plain, format!("{finished} of {} done", files.len()));
        } else if phase == "converting" {
            say(Ink::Plain, "Converting".into());
        } else if self.running && first.target.is_some() {
            say(Ink::Plain, "Next".into());
        } else {
            if first.format.is_none() {
                say(Ink::Strong, "Can’t be read, only wrapped as text.".into());
                say(Ink::Plain, format!(" {}", size(sizes)));
            } else {
                say(Ink::Plain, size(sizes));
            }
        }

        let top = before.max(after).max(1) as f64;
        let share = |n: usize| {
            if done {
                (n as f64 / top).max(0.01)
            } else {
                1.0
            }
        };
        Some(Row {
            title: if group {
                String::new()
            } else {
                first.path.to_string()
            },
            called: match (group, got) {
                (true, _) => self.group_words(key),
                (false, true) => made
                    .first()
                    .and_then(|(_, o)| o.names.first().cloned())
                    .unwrap_or_default(),
                (false, false) => format!("{}{}", first.base(), first.ending()),
            },
            base,
            end,
            got,
            phase,
            meta,
            offer: match phase {
                "done" if self.bound.is_some() => Offer::Nothing,
                "done" => Offer::Take,
                "failed" => Offer::Nothing,
                _ => Offer::Choose,
            },
            target,
            formats: first.formats.clone(),
            was: share(before),
            now: share(after),
            share: match group {
                true => finished as f64 / files.len() as f64,
                false => 0.92,
            },
            est: if group { 400 } else { first.est.max(400) },
            fixes: if group || first.failure().is_none() {
                Vec::new()
            } else {
                self.fixes(first)
            },
        })
    }

    /// Formats that several files can become, with how many can, and the one
    /// they all have.
    pub fn everything(&self) -> Option<Common> {
        if self.items().len() < 2 {
            return None;
        }
        let mut can: Vec<(Id, usize)> = Vec::new();
        for id in self.files.iter().flat_map(|f| &f.formats) {
            if matches!(*id, "base64" | "bin") {
                continue;
            }
            match can.iter_mut().find(|(have, _)| have == id) {
                Some((_, n)) => *n += 1,
                None => can.push((id, 1)),
            }
        }
        can.retain(|(_, n)| *n > 1);
        arrange(&mut can, |(_, n)| std::cmp::Reverse(*n));
        let to = self.files.first()?.target;
        let same = to.filter(|_| self.files.iter().all(|f| f.target == to));
        (!can.is_empty()).then_some((can, same))
    }

    // ── The settings, as a sentence ─────────────────────

    pub fn sentence(&self) -> Vec<Piece> {
        use Piece::{Limit, NoLimit, Text};
        let alone = self.alone();
        let pairs: Vec<(Id, Id)> = self
            .files
            .iter()
            .filter(|f| f.failure().is_none())
            .filter_map(|f| Some((f.format?, f.target?)))
            .collect();
        let pictures: Vec<&(Id, Id)> = pairs
            .iter()
            .filter(|(from, to)| {
                format(from).is_some_and(|f| f.kind == Kind::Image) && *to != "base64"
            })
            .collect();
        let sound = pairs.iter().any(|(_, to)| *to == "mp3");
        let limited = self.set.limit > 0 && pairs.iter().any(|(f, t)| takes_limit(f, t));
        let drawn = |(from, to): &&(Id, Id)| *from == "pdf" && matches!(*to, "jpg" | "webp");
        let mut said = Vec::new();
        let whole = self.all_pdf() && !pairs.is_empty() && (!alone || self.has_pdfs());
        if whole || (!pictures.is_empty() && pictures.iter().all(|(_, to)| *to == "pdf")) {
            if alone && !whole {
                said.extend([Text("Put it on "), Piece::Pick(Pick::Paper)]);
            } else {
                said.push(Text("Make "));
                // One PDF from everything, so not beside other results.
                said.push(match whole {
                    true => Piece::Pick(Pick::Bind),
                    false => Text("a PDF each"),
                });
                if !pictures.is_empty() {
                    let only = pictures.len() == pairs.len();
                    said.push(Text(if only { ", on " } else { ", pictures on " }));
                    said.push(Piece::Pick(Pick::Paper));
                }
            }
            if !pictures.is_empty() && self.set.paper.size != PaperSize::Picture {
                said.extend([Text(", "), Piece::Pick(Pick::Turn)]);
                said.extend([Text(", with "), Piece::Pick(Pick::Margin)]);
            }
            if limited {
                let one = alone || self.binding();
                said.extend([Text(if one { ", under " } else { ", each under " }), Limit]);
            }
            said.push(Text("."));
            if whole && self.has_pdfs() && !limited {
                said.extend([
                    Text(" Keep the pictures "),
                    Piece::Pick(Pick::Pictures),
                    Text("."),
                ]);
            }
        } else if !pictures.is_empty() {
            let lossy = pictures.iter().any(|(f, t)| uses_quality(f, t));
            said.extend([
                Text(if alone {
                    "Keep the picture "
                } else {
                    "Keep pictures "
                }),
                Piece::Pick(Pick::Edge),
            ]);
            if limited {
                said.extend([
                    Text(if alone { ", under " } else { ", each under " }),
                    Limit,
                ]);
            } else if lossy && !sound {
                said.extend([Text(" in "), Piece::Pick(Pick::Quality), Text(" quality")]);
            }
            if pictures.iter().any(|(f, t)| keeps_details(f, t)) {
                said.extend([Text(", "), Piece::Pick(Pick::Details)]);
            }
            said.push(Text("."));
        }
        #[cfg(feature = "video")]
        if pictures.is_empty() {
            said.extend(crate::film::sentence(self, limited));
        }
        if limited {
            said.extend([Text(" "), NoLimit]);
        }
        if sound {
            said.push(Text(match (pictures.is_empty(), limited) {
                (true, _) if alone => "Save the sound in ",
                (true, _) => "Save sound in ",
                (false, true) => " Save sound in ",
                (false, false) => " Save it all in ",
            }));
            said.extend([Piece::Pick(Pick::Quality), Text(" quality.")]);
        }
        if said.is_empty() && pairs.iter().any(|p| drawn(&p)) {
            said.extend([
                Text("Make a picture of every page, in "),
                Piece::Pick(Pick::Quality),
                Text(" quality."),
            ]);
        }
        said
    }

    /// For one file with nothing to set.
    pub fn tip(&self) -> String {
        let Some(file) = self.files.first() else {
            return String::new();
        };
        match (file.format, file.refused) {
            (Some(id), _) => formats::tip(id).into(),
            (None, Some(what)) => format!(
                "This is {what}, which Transfigure can’t read. It can wrap any file as Base64 \
                 text."
            ),
            (None, None) if file.ending().is_empty() => {
                "Transfigure can’t tell what this file is. It can wrap any file as Base64 text."
                    .into()
            }
            (None, None) => format!(
                "Transfigure can’t read {} files. It can wrap any file as Base64 text.",
                file.end()
            ),
        }
    }

    pub fn choices(&self, pick: Pick) -> Vec<(String, String)> {
        let of = |list: &[(&str, &str)]| {
            list.iter()
                .map(|(value, words)| (value.to_string(), words.to_string()))
                .collect()
        };
        match pick {
            Pick::Edge => of(&[
                ("0", "at full size"),
                ("3840", "within 3840 px"),
                ("2560", "within 2560 px"),
                ("1920", "within 1920 px"),
                ("1280", "within 1280 px"),
                ("640", "within 640 px"),
            ]),
            Pick::Quality => {
                let grades = [
                    ("95", "the best"),
                    ("85", "high"),
                    ("70", "medium"),
                    ("50", "low"),
                ];
                let mut all: Vec<_> = of(&grades);
                let now = self.set.quality.to_string();
                if !all.iter().any(|(value, _)| *value == now) {
                    all.insert(0, (now.clone(), now));
                }
                all
            }
            Pick::Details => of(&[
                ("useful", "with the date and camera"),
                ("all", "with everything about it"),
                ("none", "with nothing extra"),
            ]),
            Pick::Bind => {
                let mut all: Vec<_> = of(&[
                    ("one", "one PDF"),
                    ("each", "a PDF each"),
                    ("pages", "a PDF for every page"),
                ]);
                if self.alone() {
                    all.remove(1);
                }
                if !self.has_pdfs() {
                    all.pop();
                }
                all
            }
            Pick::Pictures => of(&[("150", "at 150 dots an inch"), ("keep", "as they are")]),
            Pick::Paper if self.alone() => of(&[
                ("a4", "an A4 page"),
                ("letter", "a Letter page"),
                ("picture", "a page its own size"),
            ]),
            Pick::Paper => of(&[
                ("a4", "A4 pages"),
                ("letter", "Letter pages"),
                ("picture", "pages the size of the pictures"),
            ]),
            Pick::Turn => of(&[
                ("fit", "turned to fit"),
                ("portrait", "upright"),
                ("landscape", "on its side"),
            ]),
            Pick::Margin => of(&[
                ("36", "small margins"),
                ("72", "wide margins"),
                ("0", "no margins"),
            ]),
            #[cfg(feature = "video")]
            Pick::Film(pick) => of(pick.choices()),
        }
    }

    pub fn choice(&self, pick: Pick) -> String {
        let set = &self.set;
        match pick {
            Pick::Edge => set.edge.to_string(),
            Pick::Quality => set.quality.to_string(),
            Pick::Details => match set.details {
                Details::Useful => "useful",
                Details::All => "all",
                Details::None => "none",
            }
            .into(),
            Pick::Bind => match self.shape() {
                Shape::One => "one",
                Shape::EveryPage => "pages",
                Shape::Each if self.alone() => "one",
                Shape::Each => "each",
            }
            .into(),
            Pick::Pictures => match self.pictures() {
                PdfPictures::Dpi150 => "150",
                PdfPictures::AsTheyAre => "keep",
            }
            .into(),
            Pick::Paper => match set.paper.size {
                PaperSize::A4 => "a4",
                PaperSize::Letter => "letter",
                PaperSize::Picture => "picture",
            }
            .into(),
            Pick::Turn => match set.paper.turn {
                PaperTurn::Fit => "fit",
                PaperTurn::Portrait => "portrait",
                PaperTurn::Landscape => "landscape",
            }
            .into(),
            Pick::Margin => fixed(f64::from(set.paper.margin), 0),
            #[cfg(feature = "video")]
            Pick::Film(pick) => crate::film::choice(self, pick),
        }
    }

    pub fn choose(&mut self, pick: Pick, value: &str) {
        let set = &mut self.set;
        match pick {
            Pick::Edge => set.edge = value.parse().unwrap_or(0),
            Pick::Quality => set.quality = value.parse().unwrap_or(85),
            Pick::Details => {
                set.details = match value {
                    "all" => Details::All,
                    "none" => Details::None,
                    _ => Details::Useful,
                }
            }
            Pick::Bind => {
                set.shape = Some(match value {
                    "one" => Shape::One,
                    "pages" => Shape::EveryPage,
                    _ => Shape::Each,
                });
            }
            Pick::Pictures => {
                set.pictures = Some(match value {
                    "150" => PdfPictures::Dpi150,
                    _ => PdfPictures::AsTheyAre,
                });
            }
            Pick::Paper => {
                set.paper.size = match value {
                    "letter" => PaperSize::Letter,
                    "picture" => PaperSize::Picture,
                    _ => PaperSize::A4,
                }
            }
            Pick::Turn => {
                set.paper.turn = match value {
                    "portrait" => PaperTurn::Portrait,
                    "landscape" => PaperTurn::Landscape,
                    _ => PaperTurn::Fit,
                }
            }
            Pick::Margin => set.paper.margin = value.parse::<u16>().map_or(36.0, f32::from),
            #[cfg(feature = "video")]
            Pick::Film(pick) => set.film.choose(pick, value),
        }
        self.redo(|f| {
            let pair = (f.format.unwrap_or_default(), f.target.unwrap_or_default());
            match pick {
                Pick::Edge => f.is_picture() && !matches!(pair.1, "pdf" | "base64"),
                Pick::Quality => uses_quality(pair.0, pair.1),
                Pick::Details => keeps_details(pair.0, pair.1),
                Pick::Bind => pair.1 == "pdf",
                Pick::Pictures => pair == ("pdf", "pdf"),
                #[cfg(feature = "video")]
                Pick::Film(_) => crate::film::is_film(f),
                _ => f.is_picture() && pair.1 == "pdf",
            }
        });
    }

    pub fn hold_to(&mut self, limit: u64) {
        if self.set.limit != limit {
            self.set.limit = limit;
            self.redo(|f| takes_limit(f.format.unwrap_or_default(), f.target.unwrap_or_default()));
        }
        // A limit that was too small may now do.
        for file in &mut self.files {
            if matches!(
                file.phase,
                Phase::Failed(Failure::Fault(Fault::OverLimit { .. }))
            ) {
                file.phase = Phase::Ready;
            }
        }
    }

    // ── What the poster and the small print are about ───

    /// Sizes before and after and everything there is to say, for what is on
    /// the poster.
    pub fn weigh(&self, key: Key) -> Option<(usize, usize, Report)> {
        if let Some(made) = &self.bound {
            let before = self.files.iter().filter(|f| f.phase == Phase::Bound);
            return Some((before.map(|f| f.size).sum(), made.size, made.report.clone()));
        }
        let files = self.members(key);
        let made: Vec<_> = files.iter().filter_map(|f| Some((f, f.done()?))).collect();
        let mut report = Report::default();
        for note in made.iter().flat_map(|(_, o)| &o.report.notes) {
            report.note(note.clone());
        }
        (!made.is_empty()).then(|| {
            let before = made.iter().map(|(f, _)| f.size).sum();
            (before, made.iter().map(|(_, o)| o.size).sum(), report)
        })
    }
}

/// What to say about losses: those first, then the rest.
pub fn changes(report: &Report) -> Vec<String> {
    let mut notes: Vec<_> = report.notes.iter().collect();
    arrange(&mut notes, |n| match n.code.tone() {
        formats::Tone::Loss => 0,
        formats::Tone::Plain => 1,
        formats::Tone::Good => 2,
    });
    notes.into_iter().map(|n| n.words()).collect()
}

#[cfg(test)]
mod tests {
    use formats::Engine;

    use super::*;

    fn have() -> Engines {
        Engine::ALL
            .into_iter()
            .filter(|e| !matches!(e, Engine::AudioMore | Engine::Media))
            .collect()
    }

    fn with(names: &[&str]) -> State {
        let mut state = State::default();
        for (i, name) in names.iter().enumerate() {
            let id = name.rsplit_once('.').and_then(|(_, e)| formats::find(e));
            let seen = Sniffed {
                id: id.map(|f| f.id),
                named: id.map(|f| f.id),
                refuse: None,
            };
            state.add(i as u32 + 1, name, 1_000_000, seen, None, &have());
        }
        state.settle();
        state
    }

    fn finish(state: &mut State, id: FileId, bytes: usize) {
        let file = state.file_mut(id).expect("a file");
        let name = formats::names::output(&file.path, file.target.expect("a target"));
        file.phase = Phase::Done(Arc::new(Outcome {
            names: vec![name],
            size: bytes,
            report: Report::default(),
            ms: 1800,
            quality: None,
        }));
    }

    fn label(state: &State) -> String {
        state.head().label.unwrap_or_default()
    }

    const TWELVE: [&str; 13] = [
        "a.heic",
        "b.heic",
        "c.heic",
        "d.heic",
        "e.heic",
        "f.heic",
        "g.heic",
        "h.heic",
        "i.heic",
        "j.heic",
        "k.heic",
        "l.heic",
        "choir.m4a",
    ];

    #[test]
    fn the_button_says_what_happens_next() {
        assert_eq!(State::default().head().label, None);
        let mut one = with(&["Red boat.heic"]);
        assert_eq!(label(&one), "Convert to .jpg");
        assert_eq!(one.head().facts.as_deref(), Some("1.0 MB"));
        finish(&mut one, 1, 2_600_000);
        let head = one.head();
        assert_eq!(head.label.as_deref(), Some("Save .jpg"));
        assert_eq!(head.act, Act::Save(1));
        assert_eq!(
            head.facts.as_deref(),
            Some("Done in 1.8 seconds, on this device.")
        );

        let mut many = with(&TWELVE);
        assert_eq!(label(&many), "Convert 13 files");
        finish(&mut many, 1, 500);
        assert_eq!(label(&many), "Convert 12 more files");
        assert_eq!(many.head().links[0].0, "Save the 1 done");
        for id in 2..13 {
            finish(&mut many, id, 500);
        }
        many.file_mut(13).expect("a file").phase = Phase::Failed(Failure::Crashed);
        let head = many.head();
        assert_eq!(head.title, Title::Words("12 of 13 done".into()));
        assert_eq!(head.label.as_deref(), Some("Save all 12"));
        assert_eq!(head.links[0], ("1 didn’t convert".into(), Act::ShowFailed));
    }

    #[test]
    fn a_file_nobody_can_read_converts_to_nothing_until_asked() {
        let mut state = with(&["clip.xyz", "a.png"]);
        assert_eq!(state.waiting(), [2]);
        assert_eq!(state.retarget(&[1], "base64"), 1);
        assert_eq!(state.waiting(), [1, 2]);
        let alone = with(&["clip.xyz"]);
        assert_eq!(label(&alone), "Choose another file");
        assert!(alone.tip().contains(".xyz"));
    }

    #[test]
    fn three_of_a_format_share_a_row() {
        let state = with(&TWELVE);
        let items = state.items();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].key, Key::Group("heic"));
        assert_eq!(items[0].files.len(), 12);
        assert_eq!(state.shown, Some(Key::Group("heic")));
        let row = state.row(items[0].key, false).expect("a row");
        assert_eq!(
            (row.base.as_str(), row.end.as_str()),
            ("12 photos", ".heic")
        );
        assert_eq!(with(&["a.heic", "b.heic"]).items().len(), 2);
    }

    #[test]
    fn a_cut_picture_offers_what_is_there() {
        let mut state = with(&["pier.jpg"]);
        state.file_mut(1).expect("a file").phase =
            Phase::Failed(Fault::Truncated { kept: 0.4375 }.into());
        let head = state.head();
        assert_eq!(head.label.as_deref(), Some("Convert the top 44%"));
        assert_eq!(head.act, Act::KeepTop(1));
        assert_eq!(head.links[0].0, "Choose another file");
    }

    #[test]
    fn pictures_for_pdf_become_one() {
        let mut state = with(&["a.jpg", "b.png"]);
        assert!(!state.binding());
        state.retarget(&[1, 2], "pdf");
        assert!(state.binding());
        assert_eq!(label(&state), "Make one .pdf");
        state.choose(Pick::Bind, "each");
        assert_eq!(label(&state), "Convert 2 to .pdf");
        let mixed = with(&["a.jpg", "b.docx"]);
        assert!(!mixed.binding());
    }

    #[test]
    fn pdfs_become_one_too() {
        let mut state = with(&["a.pdf", "b.pdf"]);
        assert!(!state.binding(), "a PDF turns into a document first");
        state.retarget(&[1, 2], "pdf");
        assert_eq!(label(&state), "Make one .pdf");
        assert_eq!(read(&state), "Make one PDF. Keep the pictures as they are.");
        assert!(state.leaves().is_empty(), "nobody has counted yet");
        state.file_mut(1).expect("a file").pages = Some(2);
        state.file_mut(2).expect("a file").pages = Some(1);
        assert_eq!(state.leaves().len(), 3);
        assert_eq!(state.joint(&[1, 2]).order, []);
        state.choose(Pick::Bind, "pages");
        assert_eq!(
            state.job(state.file(2).expect("a file")).options.shape,
            Shape::EveryPage
        );
        assert!(state.sources().is_empty());

        let mut mixed = with(&["a.pdf", "b.docx", "c.jpg"]);
        mixed.retarget(&[1, 2, 3], "pdf");
        assert!(mixed.binding());
        assert_eq!(
            read(&mixed),
            "Make one PDF, pictures on A4 pages, turned to fit, with small margins. \
             Keep the pictures as they are."
        );
        let mut letters = with(&["a.docx", "b.md"]);
        letters.retarget(&[1, 2], "pdf");
        assert_eq!(read(&letters), "Make a PDF each.");
        assert_eq!(letters.choices(Pick::Bind).len(), 2);
    }

    fn places(state: &State) -> Vec<(FileId, u32, u16)> {
        state
            .leaves()
            .iter()
            .map(|l| (l.file, l.page, l.turn))
            .collect()
    }

    #[test]
    fn pages_move_turn_and_leave() {
        let mut state = with(&["a.pdf"]);
        state.retarget(&[1], "pdf");
        state.file_mut(1).expect("a file").pages = Some(3);
        assert_eq!(
            read(&state),
            "Make one PDF. Keep the pictures at 150 dots an inch."
        );
        assert_eq!(label(&state), "Make it smaller");
        state.set.shape = Some(Shape::EveryPage);
        assert_eq!(label(&state), "Split into 3 files");
        state.set.shape = None;
        finish(&mut state, 1, 10);
        state.move_leaf(0, 2);
        assert_eq!(label(&state), "Make the .pdf");
        assert_eq!(places(&state), [(1, 1, 0), (1, 2, 0), (1, 0, 0)]);
        assert_eq!((state.leaf, state.waiting()), (Some(2), vec![1]));
        assert_eq!(state.choice(Pick::Pictures), "keep");
        state.turn_leaf(2);
        state.drop_leaf(0);
        assert_eq!(places(&state), [(1, 2, 0), (1, 0, 90)]);
        let order = state.job(state.file(1).expect("a file")).order;
        assert_eq!(
            order
                .iter()
                .map(|p| (p.file, p.page, p.turn))
                .collect::<Vec<_>>(),
            [(0, 2, 0), (0, 0, 90)]
        );
        state.drop_leaf(0);
        state.drop_leaf(0);
        assert_eq!(places(&state), [(1, 0, 90)], "one page always stays");
        state.put_back();
        assert_eq!(places(&state).len(), 3);
        assert_eq!(state.choice(Pick::Pictures), "150");
        state.move_leaf(0, 1);
        state.move_leaf(1, 0);
        assert!(state.order.is_none(), "back where it was is no order");
    }

    #[test]
    fn where_one_pdf_is_the_point_several_stay_apart() {
        let mut state = with(&["a.pdf", "b.pdf"]);
        state.retarget(&[1, 2], "pdf");
        assert!(state.binding());
        state.apart = true;
        assert!(!state.binding());
        assert_eq!(state.choice(Pick::Pictures), "150");
        state.set.shape = Some(Shape::One);
        assert!(state.binding(), "until someone asks for one");
    }

    #[test]
    fn a_file_added_later_follows_the_pages_there_were() {
        let mut state = with(&["a.pdf", "b.pdf"]);
        state.retarget(&[1, 2], "pdf");
        for id in 1..=2 {
            state.file_mut(id).expect("a file").pages = Some(2);
        }
        state.move_leaf(3, 0);
        state.drop_leaf(1);
        let seen = Sniffed {
            id: Some("pdf"),
            named: Some("pdf"),
            refuse: None,
        };
        state.add(3, "c.pdf", 10, seen, Some("pdf"), &have());
        state.file_mut(3).expect("a file").pages = Some(1);
        assert_eq!(places(&state), [(2, 1, 0), (1, 1, 0), (2, 0, 0), (3, 0, 0)]);
        // The engine counts the files it was given.
        let files: Vec<u32> = state.joint(&[2, 3]).order.iter().map(|p| p.file).collect();
        assert_eq!(files, [0, 0, 1]);
        state.remove(&[2]);
        assert_eq!(places(&state), [(1, 1, 0), (3, 0, 0)]);
    }

    #[test]
    fn a_locked_pdf_asks_for_its_password() {
        let mut state = with(&["a.pdf"]);
        state.file_mut(1).expect("a file").phase =
            Phase::Failed(Fault::Locked { tried: false }.into());
        let row = state.row(Key::File(1), false).expect("a row");
        assert_eq!(row.fixes, [("Type its password".into(), Act::Unlock(1))]);
    }

    #[test]
    fn a_setting_only_redoes_what_it_changes() {
        let mut state = with(&["a.jpg", "b.wav", "c.csv"]);
        for id in 1..=3 {
            finish(&mut state, id, 10);
        }
        state.choose(Pick::Edge, "1920");
        assert_eq!(state.waiting(), [1]);
        finish(&mut state, 1, 10);
        state.choose(Pick::Quality, "70");
        assert_eq!(state.waiting(), [1, 2]);
        assert_eq!(state.choices(Pick::Quality).len(), 4);
        state.set.quality = 63;
        assert_eq!(state.choices(Pick::Quality)[0].0, "63");
    }

    fn read(state: &State) -> String {
        let words = |pick: Pick| {
            let now = state.choice(pick);
            let all = state.choices(pick);
            all.into_iter()
                .find(|(v, _)| *v == now)
                .expect("a choice")
                .1
        };
        let said = state.sentence().into_iter().map(|piece| match piece {
            Piece::Text(text) => text.to_string(),
            Piece::Pick(pick) => words(pick),
            Piece::Limit => size(state.set.limit as usize),
            Piece::NoLimit => "No limit".into(),
        });
        said.collect()
    }

    #[test]
    fn settings_read_as_a_sentence() {
        let mut one = with(&["a.heic"]);
        assert_eq!(
            read(&one),
            "Keep the picture at full size in high quality, with the date and camera."
        );
        one.hold_to(400_000);
        assert_eq!(
            read(&one),
            "Keep the picture at full size, under 400 KB, with the date and camera. No limit"
        );
        assert_eq!(read(&with(&["a.m4a"])), "Save the sound in high quality.");
        assert_eq!(
            read(&with(&TWELVE)),
            "Keep pictures at full size, with the date and camera. Save it all in high quality."
        );
        let mut pages = with(&["a.jpg", "b.jpg"]);
        pages.retarget(&[1, 2], "pdf");
        assert_eq!(
            read(&pages),
            "Make one PDF, on A4 pages, turned to fit, with small margins."
        );
        assert_eq!(read(&with(&["a.docx"])), "");
    }

    #[test]
    fn a_choice_can_spread_to_the_others() {
        let mut state = with(&["a.heic", "b.heic", "c.heic", "d.png", "e.wav"]);
        state.retarget(&[4], "avif");
        state.suggestion = Some((Key::File(4), "avif"));
        assert_eq!(
            state.suggested().map(|s| s.1).as_deref(),
            Some("Use .avif for the other 3 pictures")
        );
        let (can, same) = state.everything().expect("a choice for all");
        assert_eq!(can[0].1, 4);
        assert_eq!(same, None);
    }

    #[test]
    fn leaving_loses_only_what_was_not_saved() {
        let mut state = with(&["a.png"]);
        assert!(!state.unsaved());
        finish(&mut state, 1, 10);
        assert!(state.unsaved());
        state.file_mut(1).expect("a file").saved = true;
        assert!(!state.unsaved());
    }

    #[test]
    fn an_empty_file_says_so_at_once() {
        let mut state = State::default();
        let seen = Sniffed {
            id: Some("jpg"),
            named: Some("jpg"),
            refuse: None,
        };
        state.add(1, "a.jpg", 0, seen, None, &have());
        assert_eq!(state.phase(Key::File(1)), "failed");
        state.retarget(&[1], "png");
        assert_eq!(state.phase(Key::File(1)), "failed");
        assert!(state.waiting().is_empty());
    }
}

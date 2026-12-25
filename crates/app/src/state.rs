use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::Rc;
use std::sync::Arc;

use leptos::prelude::*;
use web_sys::js_sys;

use crate::engine::{self, Failure};
use crate::types::{BatchFile, FileStatus, FileView, Phase, SavedFile};
use crate::utils::{
    Category, category_of, download_blob, load_pref, make_output_name, mime_type_for, part_name,
    save_pref,
};

/// Archive formats for saving a batch: (value, label).
pub const ARCHIVE_FORMATS: [(&str, &str); 4] = [
    ("zip", ".zip"),
    ("tar.gz", ".tar.gz"),
    ("tar.xz", ".tar.xz"),
    ("7z", ".7z"),
];

/// Conversions that take a quality setting (for MP3 it sets the bitrate).
/// WebP is lossless unless the picture was already a lossy photo.
fn uses_quality(ext: &str, target: &str) -> bool {
    match target {
        "webp" => matches!(converter::canonical(ext), "jpg" | "heic"),
        _ => matches!(target, "jpg" | "jpeg" | "avif" | "mp3"),
    }
}

/// Longest side offered when resizing images: (pixels, label). 0 keeps size.
pub const EDGE_SIZES: [(u32, &str); 6] = [
    (0, "Original size"),
    (3840, "3840 px"),
    (2560, "2560 px"),
    (1920, "1920 px"),
    (1280, "1280 px"),
    (640, "640 px"),
];

/// Whether the longest-side limit does anything for this conversion.
fn is_resizable(ext: &str, target: &str) -> bool {
    category_of(ext) == Category::Image && target != "base64"
}

/// Conversion settings shared by the whole batch.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Settings {
    pub quality: u8,
    pub max_edge: u32,
}

/// Totals for the whole batch, recomputed once per change.
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub struct Stats {
    pub count: usize,
    pub total_size: usize,
    /// Files with a target that haven't been converted yet.
    pub ready: usize,
    pub done: usize,
    pub failed: usize,
    pub output_size: usize,
    /// Some file targets a lossy format, so the quality control matters.
    pub lossy: bool,
    /// Some file becomes an image, so the size control matters.
    pub resizable: bool,
}

/// The file batch and everything done to it. Copyable handle shared through
/// context, so the list, viewer and format finder all see one state.
#[derive(Clone, Copy)]
pub struct Batch {
    files: RwSignal<Vec<BatchFile>>,
    next_id: StoredValue<usize>,
    focused: RwSignal<Option<usize>>,
    pub converting: RwSignal<bool>,
    /// (finished, total) for the run in progress.
    pub progress: RwSignal<(usize, usize)>,
    pub settings: RwSignal<Settings>,
    /// Last output chosen for each input format, used for new files.
    preferred: StoredValue<BTreeMap<String, String>>,
    /// Bumped by every start and cancel, so stale work can tell it is stale.
    run: StoredValue<u32>,
    /// An archive is being built.
    pub packing: RwSignal<bool>,
    /// Finished files that have been saved, so leaving can warn about others.
    saved: StoredValue<BTreeSet<usize>>,
    pub notice: RwSignal<Option<String>>,
    pub archive: RwSignal<&'static str>,
    pub views: Memo<Vec<FileView>>,
    /// The file the viewer shows: the focused one, else the first.
    pub shown: Memo<Option<FileView>>,
    pub stats: Memo<Stats>,
    /// Output formats every file supports, for "set all to". Empty for a
    /// single file, where it would duplicate the file's own picker.
    pub common_formats: Memo<Vec<&'static str>>,
    /// The target every file shares, if they all agree.
    pub uniform_target: Memo<Option<String>>,
}

impl Batch {
    pub fn new() -> Self {
        let files = RwSignal::new(Vec::<BatchFile>::new());
        let focused = RwSignal::new(None::<usize>);

        let views = Memo::new(move |_| {
            files.with(|list| {
                list.iter()
                    .enumerate()
                    .map(|(i, f)| FileView::from_file(i + 1, f))
                    .collect::<Vec<_>>()
            })
        });
        let shown = Memo::new(move |_| {
            views.with(|v| {
                focused
                    .get()
                    .and_then(|id| v.iter().find(|f| f.id == id))
                    .or_else(|| v.first())
                    .cloned()
            })
        });
        let stats = Memo::new(move |_| {
            views.with(|v| {
                let mut s = Stats {
                    count: v.len(),
                    ..Stats::default()
                };
                for f in v {
                    s.total_size += f.size;
                    if let Some(t) = f.target.as_deref() {
                        s.lossy |= uses_quality(&f.ext, t);
                        s.resizable |= is_resizable(&f.ext, t);
                    }
                    match &f.phase {
                        Phase::Pending if f.target.is_some() => s.ready += 1,
                        Phase::Done { out_size, .. } => {
                            s.done += 1;
                            s.output_size += out_size;
                        }
                        Phase::Failed(_) => s.failed += 1,
                        _ => {}
                    }
                }
                s
            })
        });
        let common_formats = Memo::new(move |_| {
            views.with(|v| {
                if v.len() < 2 {
                    return Vec::new();
                }
                let mut common = v[0].formats.clone();
                for f in &v[1..] {
                    common.retain(|c| f.formats.contains(c));
                }
                common
            })
        });
        let uniform_target = Memo::new(move |_| {
            views.with(|v| {
                let first = v.first()?.target.clone()?;
                v.iter()
                    .all(|f| f.target.as_deref() == Some(first.as_str()))
                    .then_some(first)
            })
        });

        Self {
            files,
            next_id: StoredValue::new(0),
            focused,
            converting: RwSignal::new(false),
            progress: RwSignal::new((0, 0)),
            settings: RwSignal::new(Settings {
                quality: load_pref("quality")
                    .and_then(|v| v.parse().ok())
                    .filter(|q| (10..=100).contains(q))
                    .unwrap_or(85),
                max_edge: 0,
            }),
            preferred: StoredValue::new(
                load_pref("outputs")
                    .and_then(|v| serde_json::from_str(&v).ok())
                    .unwrap_or_default(),
            ),
            run: StoredValue::new(0),
            packing: RwSignal::new(false),
            saved: StoredValue::new(BTreeSet::new()),
            notice: RwSignal::new(None),
            archive: RwSignal::new(
                load_pref("archive")
                    .and_then(|v| ARCHIVE_FORMATS.iter().find(|(f, _)| *f == v))
                    .map_or("zip", |(f, _)| f),
            ),
            views,
            shown,
            stats,
            common_formats,
            uniform_target,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.stats.with(|s| s.count == 0)
    }

    /// Ids in queue order, for keyed lists.
    pub fn ids(&self) -> Vec<usize> {
        self.views.with(|v| v.iter().map(|f| f.id).collect())
    }

    pub fn view_of(&self, id: usize) -> Option<FileView> {
        self.views.with(|v| v.iter().find(|f| f.id == id).cloned())
    }

    pub fn shown_id(&self) -> Option<usize> {
        self.shown.with(|s| s.as_ref().map(|f| f.id))
    }

    pub fn focus(&self, id: usize) {
        self.focused.set(Some(id));
    }

    /// The output to start `ext` with: the last one chosen for it, else its
    /// most useful one.
    fn default_target(&self, ext: &str, formats: &[&'static str]) -> Option<String> {
        let chosen = self
            .preferred
            .with_value(|p| p.get(converter::canonical(ext)).cloned());
        chosen
            .filter(|c| formats.contains(&c.as_str()))
            .or_else(|| formats.first().map(|s| s.to_string()))
            // Wrapping a file nobody can read is a choice, not a default.
            .filter(|f| f != "base64" || category_of(ext) != Category::Other)
    }

    /// Remember an output choice for files of this type.
    pub fn prefer(&self, ext: &str, target: &str) {
        // Files of unknown types only ever have the one choice.
        if ext.is_empty() {
            return;
        }
        self.preferred.update_value(|p| {
            p.insert(converter::canonical(ext).to_string(), target.to_string());
        });
        let json = self
            .preferred
            .with_value(|p| serde_json::to_string(p).unwrap_or_default());
        save_pref("outputs", &json);
    }

    pub fn set_archive(&self, format: &str) {
        if let Some((fmt, _)) = ARCHIVE_FORMATS.iter().find(|(f, _)| *f == format) {
            self.archive.set(fmt);
            save_pref("archive", fmt);
        }
    }

    /// Change quality; finished files it affects go back in the queue.
    pub fn set_quality(&self, quality: u8) {
        self.settings.update(|s| s.quality = quality);
        save_pref("quality", &quality.to_string());
        self.requeue(uses_quality);
    }

    /// Change the size limit; finished images go back in the queue.
    pub fn set_max_edge(&self, max_edge: u32) {
        self.settings.update(|s| s.max_edge = max_edge);
        self.requeue(is_resizable);
    }

    fn requeue(&self, affected: impl Fn(&str, &str) -> bool) {
        self.files.update(|list| {
            for f in list.iter_mut() {
                if f.status.is_finished()
                    && f.target
                        .as_deref()
                        .is_some_and(|t| affected(&f.extension, t))
                {
                    f.status = FileStatus::Pending;
                }
            }
        });
    }

    /// Queue new files, each defaulting to its most useful output, and
    /// show the first of them.
    pub fn add(&self, new_files: Vec<(String, Vec<u8>)>) {
        let mut first_new = None;
        self.files.update(|list| {
            for (name, bytes) in new_files {
                let extension = converter::detect(&name, &bytes).unwrap_or_default();
                let formats = converter::get_output_formats(&extension);
                let id = self.next_id.get_value();
                self.next_id.set_value(id + 1);
                first_new.get_or_insert(id);
                list.push(BatchFile {
                    id,
                    size: bytes.len(),
                    bytes: Arc::from(bytes),
                    target: self.default_target(&extension, &formats),
                    formats,
                    extension,
                    name,
                    status: FileStatus::Pending,
                });
            }
        });
        if first_new.is_some() {
            self.focused.set(first_new);
        }
    }

    pub fn remove(&self, id: usize) {
        self.files.update(|list| list.retain(|f| f.id != id));
        if self.focused.get_untracked() == Some(id) {
            self.focused.set(None);
        }
    }

    pub fn clear(&self) {
        self.cancel();
        self.notice.set(None);
        self.files.set(Vec::new());
        self.focused.set(None);
    }

    pub fn set_target(&self, id: usize, target: String) {
        self.files.update(|list| {
            if let Some(f) = list.iter_mut().find(|f| f.id == id) {
                self.prefer(&f.extension, &target);
                f.target = Some(target);
                // A finished file goes back to pending so it can be redone.
                if f.status.is_finished() {
                    f.status = FileStatus::Pending;
                }
            }
        });
    }

    pub fn set_all_targets(&self, target: String) {
        self.files.update(|list| {
            for f in list.iter_mut() {
                if f.formats.contains(&target.as_str()) {
                    self.prefer(&f.extension, &target);
                    f.target = Some(target.clone());
                    if f.status.is_finished() {
                        f.status = FileStatus::Pending;
                    }
                }
            }
        });
    }

    /// Convert everything queued, several files at once where the device has
    /// the cores for it.
    pub fn convert_all(&self) {
        if self.converting.get_untracked() {
            return;
        }
        let queue: Vec<usize> = self.files.with_untracked(|list| {
            list.iter()
                .filter(|f| f.target.is_some() && f.status == FileStatus::Pending)
                .map(|f| f.id)
                .collect()
        });
        if queue.is_empty() {
            return;
        }
        let run = self.run.get_value() + 1;
        self.run.set_value(run);
        self.converting.set(true);
        self.progress.set((0, queue.len()));

        let batch = *self;
        let settings = self.settings.get_untracked();
        let lanes = engine::lanes().min(queue.len());
        let queue = Rc::new(RefCell::new(VecDeque::from(queue)));
        let open_lanes = Rc::new(Cell::new(lanes));

        for _ in 0..lanes {
            let (queue, open_lanes) = (queue.clone(), open_lanes.clone());
            wasm_bindgen_futures::spawn_local(async move {
                loop {
                    let next = queue.borrow_mut().pop_front();
                    let Some(id) = next else { break };
                    batch.convert_one(id, settings, run).await;
                    if batch.run.get_value() != run {
                        return; // cancelled
                    }
                    batch.progress.update(|p| p.0 += 1);
                }
                open_lanes.set(open_lanes.get() - 1);
                if open_lanes.get() == 0 {
                    batch.converting.set(false);
                }
            });
        }
    }

    async fn convert_one(&self, id: usize, settings: Settings, run: u32) {
        let Some((bytes, from, to)) = self.files.with_untracked(|list| {
            let f = list.iter().find(|f| f.id == id)?;
            Some((f.bytes.clone(), f.extension.clone(), f.target.clone()?))
        }) else {
            return; // removed while the batch was running
        };
        self.set_status(id, FileStatus::Converting);

        let order = engine::Order {
            from,
            to,
            quality: settings.quality,
            max_edge: (settings.max_edge > 0).then_some(settings.max_edge),
            pixels: None,
        };
        let started = js_sys::Date::now();
        let result = engine::convert(&bytes, order).await;
        if self.run.get_value() != run {
            return;
        }
        let elapsed_ms = (js_sys::Date::now() - started).max(0.0) as u32;
        let status = match result {
            Ok(output) => FileStatus::Done {
                files: output
                    .files
                    .into_iter()
                    .map(|part| SavedFile {
                        label: part.label,
                        data: Arc::from(part.data),
                    })
                    .collect(),
                notes: output.notes,
                elapsed_ms,
            },
            Err(Failure::Cancelled) => FileStatus::Pending,
            Err(Failure::Message(e)) => FileStatus::Error(e),
        };
        self.set_status(id, status);
    }

    /// Stop the run in progress. Finished files keep their results.
    pub fn cancel(&self) {
        self.run.update_value(|r| *r += 1);
        engine::cancel();
        self.files.update(|list| {
            for f in list.iter_mut() {
                if f.status == FileStatus::Converting {
                    f.status = FileStatus::Pending;
                }
            }
        });
        self.converting.set(false);
    }

    /// Whether leaving the page now would lose work.
    pub fn has_unsaved(&self) -> bool {
        self.converting.get_untracked()
            || self.files.with_untracked(|list| {
                list.iter().any(|f| {
                    matches!(f.status, FileStatus::Done { .. })
                        && !self.saved.with_value(|s| s.contains(&f.id))
                })
            })
    }

    fn set_status(&self, id: usize, status: FileStatus) {
        self.saved.update_value(|s| {
            s.remove(&id);
        });
        self.files.update(|list| {
            if let Some(f) = list.iter_mut().find(|f| f.id == id) {
                f.status = status;
            }
        });
    }

    /// Finished files with the names they are saved under: those of one
    /// source, or of the whole batch.
    fn finished(&self, only: Option<usize>) -> Vec<(String, Arc<[u8]>)> {
        self.files.with_untracked(|list| {
            list.iter()
                .filter(|f| only.is_none_or(|id| f.id == id))
                .filter_map(|f| match &f.status {
                    FileStatus::Done { files, .. } => {
                        let name = make_output_name(&f.name, f.target.as_deref().unwrap_or("bin"));
                        Some(
                            files
                                .iter()
                                .map(|part| (part_name(&name, &part.label), part.data.clone()))
                                .collect::<Vec<_>>(),
                        )
                    }
                    _ => None,
                })
                .flatten()
                .collect()
        })
    }

    /// Save one source's result: the file itself, or a ZIP when it became
    /// several.
    pub fn save(&self, id: usize) {
        self.saved.update_value(|s| {
            s.insert(id);
        });
        let files = self.finished(Some(id));
        match files.as_slice() {
            [] => {}
            [(name, data)] => {
                let ext = name.rsplit('.').next().unwrap_or_default().to_lowercase();
                download_blob(data, name, mime_type_for(&ext));
            }
            _ => {
                let name = self
                    .files
                    .with_untracked(|list| list.iter().find(|f| f.id == id).map(|f| f.name.clone()))
                    .unwrap_or_default();
                self.pack(files, "zip", make_output_name(&name, "zip"));
            }
        }
    }

    /// The only finished file, when exactly one is done.
    pub fn single_done(&self) -> Option<FileView> {
        self.views.with(|v| {
            let mut done = v.iter().filter(|f| matches!(f.phase, Phase::Done { .. }));
            let first = done.next()?;
            done.next().is_none().then(|| first.clone())
        })
    }

    pub fn save_all(&self) {
        let format = self.archive.get_untracked();
        let ids = self.ids();
        self.saved.update_value(|s| s.extend(ids));
        self.pack(self.finished(None), format, format!("transfigure.{format}"));
    }

    fn pack(&self, files: Vec<(String, Arc<[u8]>)>, format: &'static str, name: String) {
        if files.is_empty() || self.packing.get_untracked() {
            return;
        }
        let entries = files
            .into_iter()
            .map(|(name, data)| converter::archive::ArchiveEntry {
                name,
                data: data.to_vec(),
            })
            .collect();
        self.packing.set(true);
        self.notice.set(None);

        let batch = *self;
        let mime = match format {
            "tar.gz" => "application/gzip",
            "tar.xz" => "application/x-xz",
            "7z" => "application/x-7z-compressed",
            _ => "application/zip",
        };
        wasm_bindgen_futures::spawn_local(async move {
            match engine::pack(entries, format).await {
                Ok(data) => {
                    download_blob(&data, &name, mime);
                }
                Err(Failure::Cancelled) => {}
                Err(Failure::Message(_)) => batch.notice.set(Some(format!(
                    "Couldn’t build the .{format} file. Save files one at a time, or try .zip."
                ))),
            }
            batch.packing.set(false);
        });
    }

    /// Bytes behind the viewer's preview: the result, or the original.
    pub fn bytes_of(&self, id: usize, result: bool) -> Option<Arc<[u8]>> {
        self.files.with_untracked(|list| {
            let f = list.iter().find(|f| f.id == id)?;
            match (&f.status, result) {
                (FileStatus::Done { files, .. }, true) => files.first().map(|p| p.data.clone()),
                (_, true) => None,
                _ => Some(f.bytes.clone()),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::uses_quality;

    #[test]
    fn quality_is_offered_only_where_it_changes_the_result() {
        for (from, to) in [
            ("png", "jpg"),
            ("wav", "mp3"),
            ("jpeg", "webp"),
            ("heif", "webp"),
        ] {
            assert!(uses_quality(from, to), "{from} to {to}");
        }
        for (from, to) in [("png", "webp"), ("jpg", "png"), ("mp3", "flac")] {
            assert!(!uses_quality(from, to), "{from} to {to}");
        }
    }
}

use std::sync::Arc;

use formats::Id;

use crate::engine::{Held, Made};

#[derive(Clone, PartialEq)]
pub enum FileStatus {
    Pending,
    Converting,
    Done {
        files: Arc<[Made]>,
        notes: Vec<String>,
        elapsed_ms: u32,
    },
    Error(Trouble),
}

/// Why a file didn't convert.
#[derive(Clone, PartialEq, Debug)]
pub struct Trouble {
    pub words: String,
    /// The file may be fine, so the same again can work.
    pub again: bool,
}

impl FileStatus {
    pub fn is_finished(&self) -> bool {
        matches!(self, FileStatus::Done { .. } | FileStatus::Error(_))
    }
}

#[derive(Clone, PartialEq)]
pub struct BatchFile {
    pub id: usize,
    pub name: String,
    pub file: Held,
    /// Nothing for a file that isn't recognised.
    pub format: Option<Id>,
    /// What it was recognised as, when it can't be read: "an AVI video".
    pub refused: Option<&'static str>,
    /// Output formats this file can become, most useful first.
    pub formats: Vec<&'static str>,
    pub size: usize,
    pub target: Option<String>,
    pub status: FileStatus,
}

/// Where a file is in its conversion, without the output bytes, so views
/// can be compared and cloned cheaply.
#[derive(Clone, PartialEq, Debug)]
pub enum Phase {
    Pending,
    Converting,
    Done {
        out_size: usize,
        elapsed_ms: u32,
        /// How many files it became.
        parts: usize,
        /// What was lost, guessed or left out.
        notes: Vec<String>,
    },
    Failed(Trouble),
}

impl From<&FileStatus> for Phase {
    fn from(status: &FileStatus) -> Self {
        match status {
            FileStatus::Pending => Phase::Pending,
            FileStatus::Converting => Phase::Converting,
            FileStatus::Done {
                files,
                notes,
                elapsed_ms,
            } => Phase::Done {
                out_size: files.iter().map(|f| f.file.size()).sum(),
                elapsed_ms: *elapsed_ms,
                parts: files.len(),
                notes: notes.clone(),
            },
            FileStatus::Error(e) => Phase::Failed(e.clone()),
        }
    }
}

/// What the interface shows for one file.
#[derive(Clone, PartialEq, Debug)]
pub struct FileView {
    pub id: usize,
    /// 1-based position in the queue.
    pub number: usize,
    pub name: String,
    pub ext: String,
    pub size: usize,
    pub formats: Vec<&'static str>,
    pub refused: Option<&'static str>,
    pub target: Option<String>,
    pub phase: Phase,
}

impl FileView {
    pub fn from_file(number: usize, f: &BatchFile) -> Self {
        // Formats the converter doesn't know still show their own extension.
        let ext = match f.format {
            Some(id) => id.to_string(),
            None => f
                .name
                .rsplit_once('.')
                .filter(|(stem, _)| !stem.is_empty())
                .map(|(_, ext)| ext.to_lowercase())
                .unwrap_or_default(),
        };
        Self {
            id: f.id,
            number,
            name: f.name.clone(),
            ext,
            size: f.size,
            formats: f.formats.clone(),
            refused: f.refused,
            target: f.target.clone(),
            phase: Phase::from(&f.status),
        }
    }
}

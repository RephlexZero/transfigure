//! What a conversion hands back: one file or several, and what to say about
//! anything that could not be carried over.

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// Tells several files from one source apart (`Costs`, `page 2`). Empty
    /// when there is only one.
    pub label: String,
    pub data: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Output {
    pub files: Vec<Part>,
    /// Plain sentences for the person: what was lost, guessed or left out.
    pub notes: Vec<String>,
}

impl From<Vec<u8>> for Output {
    fn from(data: Vec<u8>) -> Self {
        Self {
            files: vec![Part {
                label: String::new(),
                data,
            }],
            notes: Vec::new(),
        }
    }
}

impl Output {
    pub fn note(mut self, note: impl Into<String>) -> Self {
        self.notes.push(note.into());
        self
    }

    pub fn notes(mut self, notes: Vec<String>) -> Self {
        self.notes.extend(notes);
        self
    }
}

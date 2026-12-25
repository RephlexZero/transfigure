//! Where a conversion reads from and writes to. Files are read in slices and
//! written in chunks, so an hour of sound need not fit in memory.

use std::io::{Cursor, Read, Seek, SeekFrom};

use formats::Fault;

pub trait Source: Read + Seek + Send + Sync {
    fn len(&self) -> u64;

    fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Source for Cursor<Vec<u8>> {
    fn len(&self) -> u64 {
        self.get_ref().len() as u64
    }
}

/// The whole file, for formats that can only be read at once.
pub fn all(source: &mut dyn Source) -> Result<Vec<u8>, Fault> {
    let length = usize::try_from(source.len()).map_err(|_| Fault::TooBig)?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(length).map_err(|_| Fault::TooBig)?;
    source.seek(SeekFrom::Start(0)).map_err(unreadable)?;
    source.read_to_end(&mut bytes).map_err(unreadable)?;
    Ok(bytes)
}

pub(crate) fn unreadable(e: std::io::Error) -> Fault {
    Fault::from(format!("This file couldn’t be read: {e}"))
}

pub trait Sink {
    /// Starts the next output file.
    fn begin(&mut self, name: &str) -> Result<(), Fault>;
    fn write(&mut self, chunk: &[u8]) -> Result<(), Fault>;
    /// The part that `patch` may still change ends here.
    fn body(&mut self) -> Result<(), Fault>;
    fn patch(&mut self, at: u64, bytes: &[u8]) -> Result<(), Fault>;
    /// How far it has come, when both are known.
    fn step(&mut self, done: u64, total: u64);
}

impl dyn Sink + '_ {
    /// One finished file.
    pub fn file(&mut self, name: &str, data: &[u8]) -> Result<(), Fault> {
        self.begin(name)?;
        self.write(data)
    }
}

/// Lets anything that writes bytes write into an output file.
#[cfg(any(feature = "image", feature = "heic"))]
pub(crate) struct Pipe<'a>(pub &'a mut dyn Sink);

#[cfg(any(feature = "image", feature = "heic"))]
impl std::io::Write for Pipe<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0
            .write(bytes)
            .map(|()| bytes.len())
            .map_err(|fault| std::io::Error::other(fault.words()))
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub struct Input {
    pub name: String,
    pub id: String,
    pub data: Box<dyn Source>,
}

impl Input {
    pub fn new(name: impl Into<String>, id: impl Into<String>, data: Vec<u8>) -> Self {
        Self {
            name: name.into(),
            id: id.into(),
            data: Box::new(Cursor::new(data)),
        }
    }
}

/// The input of a conversion that takes only one.
pub fn only(inputs: Vec<Input>) -> Result<Input, Fault> {
    inputs
        .into_iter()
        .next()
        .ok_or_else(|| Fault::from("Nothing to convert."))
}

/// Output files kept in memory.
#[derive(Default)]
pub struct Files {
    pub files: Vec<(String, Vec<u8>)>,
    /// Where the changeable part of the last file ends.
    body: Option<usize>,
}

impl Files {
    fn last(&mut self) -> Result<&mut Vec<u8>, Fault> {
        self.files
            .last_mut()
            .map(|(_, data)| data)
            .ok_or_else(|| Fault::from("Written before a file was begun."))
    }
}

impl Sink for Files {
    fn begin(&mut self, name: &str) -> Result<(), Fault> {
        self.files.push((name.to_string(), Vec::new()));
        self.body = None;
        Ok(())
    }

    fn write(&mut self, chunk: &[u8]) -> Result<(), Fault> {
        self.last()?.extend_from_slice(chunk);
        Ok(())
    }

    fn body(&mut self) -> Result<(), Fault> {
        self.body = Some(self.last()?.len());
        Ok(())
    }

    fn patch(&mut self, at: u64, bytes: &[u8]) -> Result<(), Fault> {
        let limit = self.body;
        let data = self.last()?;
        let end = at as usize + bytes.len();
        if end > limit.unwrap_or(data.len()) {
            return Err(Fault::from("Changed after it was written."));
        }
        data[at as usize..end].copy_from_slice(bytes);
        Ok(())
    }

    fn step(&mut self, _: u64, _: u64) {}
}

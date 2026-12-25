//! An office file is a zip of parts. Reading them as text or as bytes, with
//! a ceiling on what one part may unpack to.

use std::cell::RefCell;
use std::io::{Cursor, Read};

use formats::Fault;

const MOST_PART: u64 = 256 << 20;

pub struct Package<'a> {
    zip: RefCell<zip::ZipArchive<Cursor<&'a [u8]>>>,
    /// Bytes of pictures handed out so far, against the memory a browser has.
    spent: RefCell<u64>,
}

const MOST_PICTURES: u64 = 192 << 20;

impl<'a> Package<'a> {
    pub fn open(input: &'a [u8]) -> Result<Self, Fault> {
        let zip = zip::ZipArchive::new(Cursor::new(input)).map_err(|_| Fault::Damaged)?;
        Ok(Package {
            zip: RefCell::new(zip),
            spent: RefCell::new(0),
        })
    }

    pub fn bytes(&self, path: &str) -> Result<Option<Vec<u8>>, Fault> {
        let mut zip = self.zip.borrow_mut();
        let Ok(file) = zip.by_name(path.trim_start_matches('/')) else {
            return Ok(None);
        };
        let mut data = Vec::new();
        file.take(MOST_PART + 1)
            .read_to_end(&mut data)
            .map_err(|_| Fault::Damaged)?;
        if data.len() as u64 > MOST_PART {
            return Err(Fault::refused("a part of this file unpacks to too much"));
        }
        Ok(Some(data))
    }

    pub fn text(&self, path: &str) -> Result<Option<String>, Fault> {
        Ok(self
            .bytes(path)?
            .map(|b| String::from_utf8_lossy(&b).into_owned()))
    }

    /// A picture's bytes, unless the file's pictures already add up to more
    /// than a device can hold.
    pub fn picture(&self, path: &str) -> Option<Vec<u8>> {
        let data = self.bytes(path).ok().flatten()?;
        let mut spent = self.spent.borrow_mut();
        *spent += data.len() as u64;
        (*spent <= MOST_PICTURES).then_some(data)
    }

    pub fn names(&self) -> Vec<String> {
        self.zip
            .borrow()
            .file_names()
            .filter_map(Result::ok)
            .map(|n| n.into_owned())
            .collect()
    }
}

/// A part's path from where a relationship's target is relative to.
pub fn resolve(base_dir: &str, target: &str) -> String {
    let mut parts: Vec<&str> = if target.starts_with('/') {
        Vec::new()
    } else {
        base_dir.split('/').filter(|p| !p.is_empty()).collect()
    };
    for part in target.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

/// A zip of parts, for writing an office file.
pub fn write(parts: &[(String, Vec<u8>)]) -> Result<Vec<u8>, Fault> {
    use std::io::Write;
    let failed = |e: String| Fault::from(format!("The file couldn’t be put together: {e}"));
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in parts {
        zip.start_file(name.as_str(), options)
            .map_err(|e| failed(e.to_string()))?;
        zip.write_all(data).map_err(|e| failed(e.to_string()))?;
    }
    let done = zip.finish().map_err(|e| failed(e.to_string()))?;
    Ok(done.into_inner())
}

#[cfg(test)]
mod tests {
    use super::resolve;

    #[test]
    fn targets_are_resolved_against_their_folder() {
        assert_eq!(resolve("word", "media/a.png"), "word/media/a.png");
        assert_eq!(resolve("word", "../x/a.png"), "x/a.png");
        assert_eq!(resolve("word", "/media/a.png"), "media/a.png");
    }
}

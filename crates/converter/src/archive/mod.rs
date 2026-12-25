//! Several files in one, and any file as Base64 text.

use std::cell::Cell;
use std::io::{self, Cursor, Read, Seek, SeekFrom, Write};
use std::rc::Rc;

use formats::{Code, Fault, Hop, Job, Note, Report, names};

use crate::io::{Input, Sink, Source, all, only, unreadable};
use crate::text;

/// How much of a file is read at once.
const CHUNK: usize = 256 * 1024;

/// Pictures, sound, documents and archives are compressed already, and
/// deflating them again costs minutes and saves nothing.
const PACKED: [&str; 41] = [
    "jpg", "jpeg", "png", "webp", "avif", "heic", "heif", "gif", "jxl", "mp3", "m4a", "aac", "ogg",
    "oga", "opus", "flac", "mp4", "m4v", "mov", "webm", "mkv", "docx", "xlsx", "pptx", "odt",
    "ods", "odp", "epub", "zip", "7z", "gz", "xz", "bz2", "zst", "rar", "jar", "apk", "pdf",
    "woff2", "tgz", "txz",
];

fn is_packed(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, ext)| PACKED.contains(&ext.to_ascii_lowercase().as_str()))
}

/// Writes whatever an archive format produces on to the sink, and says how
/// far the work has come.
struct SinkWriter<'a> {
    out: &'a mut dyn Sink,
    /// Bytes of input read so far, counted where the files are read.
    done: Rc<Cell<u64>>,
    total: u64,
    told: u64,
}

impl<'a> SinkWriter<'a> {
    fn new(out: &'a mut dyn Sink, done: &Rc<Cell<u64>>, total: u64) -> Self {
        Self {
            out,
            done: done.clone(),
            total,
            told: 0,
        }
    }
}

impl Write for SinkWriter<'_> {
    fn write(&mut self, chunk: &[u8]) -> io::Result<usize> {
        self.out.write(chunk).map_err(io::Error::other)?;
        let done = self.done.get();
        if done - self.told >= 1 << 20 {
            self.told = done;
            self.out.step(done, self.total);
        }
        Ok(chunk.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A file in slices, so that a gigabyte need not be in memory at once.
fn feed(source: &mut dyn Source, into: &mut impl Write, done: &Cell<u64>) -> Result<(), Fault> {
    source.seek(SeekFrom::Start(0)).map_err(unreadable)?;
    let mut buffer = vec![0; CHUNK];
    loop {
        let n = source.read(&mut buffer).map_err(unreadable)?;
        if n == 0 {
            return Ok(());
        }
        into.write_all(&buffer[..n]).map_err(unwritten)?;
        done.set(done.get() + n as u64);
    }
}

fn unwritten(e: io::Error) -> Fault {
    Fault::from(format!("The archive couldn’t be written: {e}"))
}

pub fn run(inputs: Vec<Input>, hop: &Hop, _job: &Job, out: &mut dyn Sink) -> Result<Report, Fault> {
    let mut report = Report::default();
    if hop.to == "base64" || hop.to == "bin" {
        let mut input = only(inputs)?;
        let data = all(&mut *input.data)?;
        let made = if hop.to == "base64" {
            base64_encode(&data)
        } else {
            base64_decode(&text::decode(&data, None)?.0)?
        };
        out.file(&names::output(&input.name, &hop.to), &made)?;
        return Ok(report);
    }

    let mut paths: Vec<String> = inputs.iter().map(|i| names::safe(&i.name)).collect();
    names::unique(&mut paths);
    let changed: Vec<&str> = inputs
        .iter()
        .zip(&paths)
        .filter(|(i, path)| i.name != **path)
        .map(|(_, path)| path.as_str())
        .collect();
    if !changed.is_empty() {
        report.note(Note::of(Code::NamesChanged, changed.len(), changed));
    }
    let name = format!("Transfigure.{}", hop.to);
    let total: u64 = inputs.iter().map(|i| i.data.len()).sum();
    let done = Rc::new(Cell::new(0));
    let mut files: Vec<(String, Box<dyn Source>)> = paths
        .into_iter()
        .zip(inputs)
        .map(|(path, input)| (path, input.data))
        .collect();
    match hop.to.as_str() {
        "zip" => {
            out.begin(&name)?;
            write_zip(&mut files, SinkWriter::new(out, &done, total), &done)?;
        }
        "tar.gz" => {
            out.begin(&name)?;
            let packed = flate2::write::GzEncoder::new(
                SinkWriter::new(out, &done, total),
                flate2::Compression::default(),
            );
            let packed = write_tar(&mut files, packed, &done)?;
            packed.finish().map_err(unwritten)?;
        }
        "tar.xz" => {
            out.begin(&name)?;
            let options = lzma_rust2::XzOptions::with_preset(6);
            let packed = lzma_rust2::XzWriter::new(SinkWriter::new(out, &done, total), options)
                .map_err(unwritten)?;
            write_tar(&mut files, packed, &done)?
                .finish()
                .map_err(unwritten)?;
        }
        "7z" => {
            let made = create_7z(&mut files)?;
            out.file(&name, &made)?;
        }
        other => return Err(format!("Unsupported archive: {other}").into()),
    }
    Ok(report)
}

fn base64_encode(input: &[u8]) -> Vec<u8> {
    use base64::Engine;
    let mut out = base64::engine::general_purpose::STANDARD
        .encode(input)
        .into_bytes();
    out.push(b'\n');
    out
}

fn base64_decode(text: &str) -> Result<Vec<u8>, Fault> {
    use base64::Engine;
    // Accept wrapped lines, whitespace and the URL-safe alphabet.
    let cleaned: String = text
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            '-' => '+',
            '_' => '/',
            c => c,
        })
        .collect();
    base64::engine::general_purpose::STANDARD_NO_PAD
        .decode(cleaned.trim_end_matches('='))
        .map_err(|_| "This isn’t valid Base64 text.".into())
}

/// A ZIP written straight through: each file gets a descriptor after its
/// data for the size and checksum, so nothing has to be changed once written.
fn write_zip(
    files: &mut [(String, Box<dyn Source>)],
    mut sink: SinkWriter,
    done: &Cell<u64>,
) -> Result<(), Fault> {
    let failed =
        |e: zip::result::ZipError| Fault::from(format!("The ZIP couldn’t be written: {e}"));
    // Written through a reference, so that progress can be told on the way.
    let mut zip = zip::ZipWriter::new_stream(&mut sink);
    for (name, source) in files.iter_mut() {
        let packed = is_packed(name);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(if packed {
                zip::CompressionMethod::Stored
            } else {
                zip::CompressionMethod::Deflated
            })
            // Without a mode the writer would not use descriptors.
            .unix_permissions(0o644)
            .large_file(source.len() >= u64::from(u32::MAX));
        zip.start_file(name.as_str(), options).map_err(failed)?;
        feed(source.as_mut(), &mut zip, done)?;
    }
    zip.finish().map_err(failed)?;
    Ok(())
}

/// A file being read for a tar, which counts what it gives.
struct Counted<'a> {
    inner: &'a mut dyn Source,
    done: &'a Cell<u64>,
}

impl Read for Counted<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buffer)?;
        self.done.set(self.done.get() + n as u64);
        Ok(n)
    }
}

/// A tar written straight through whatever compresses it. Gives the
/// compressor back to be finished.
fn write_tar<W: Write>(
    files: &mut [(String, Box<dyn Source>)],
    into: W,
    done: &Cell<u64>,
) -> Result<W, Fault> {
    let mut tar = tar::Builder::new(into);
    for (name, source) in files.iter_mut() {
        let mut header = tar::Header::new_gnu();
        header.set_size(source.len());
        header.set_mode(0o644);
        header.set_cksum();
        source.seek(SeekFrom::Start(0)).map_err(unreadable)?;
        let mut counted = Counted {
            inner: source.as_mut(),
            done,
        };
        tar.append_data(&mut header, name, &mut counted)
            .map_err(unwritten)?;
    }
    tar.into_inner().map_err(unwritten)
}

/// A 7z, which is built in memory. Files that are packed already are copied.
fn create_7z(files: &mut [(String, Box<dyn Source>)]) -> Result<Vec<u8>, Fault> {
    use sevenz_rust2::{ArchiveEntry, ArchiveWriter, EncoderMethod};
    let failed = |e: sevenz_rust2::Error| Fault::from(format!("The 7z couldn’t be written: {e}"));
    let mut writer = ArchiveWriter::new(Cursor::new(Vec::new())).map_err(failed)?;
    for (name, source) in files.iter_mut() {
        let method = if is_packed(name) {
            EncoderMethod::COPY
        } else {
            EncoderMethod::LZMA2
        };
        writer.set_content_methods(vec![method.into()]);
        let data = all(source.as_mut())?;
        writer
            .push_archive_entry(ArchiveEntry::new_file(name), Some(Cursor::new(data)))
            .map_err(failed)?;
    }
    Ok(writer.finish().map_err(unwritten)?.into_inner())
}

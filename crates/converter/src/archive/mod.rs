//! Several files in one, and any file as Base64 text.

use std::io::{Cursor, Write};

use formats::{Code, Fault, Hop, Job, Note, Report, names};

use crate::io::{Input, Sink, all, only};
use crate::text;

struct Entry {
    name: String,
    data: Vec<u8>,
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
    let entries = inputs
        .into_iter()
        .zip(&paths)
        .map(|(mut input, name)| {
            Ok(Entry {
                name: name.clone(),
                data: all(&mut *input.data)?,
            })
        })
        .collect::<Result<Vec<_>, Fault>>()?;
    let made = match hop.to.as_str() {
        "zip" => create_zip(&entries),
        "tar.gz" => create_tar_gz(&entries),
        "tar.xz" => create_tar_xz(&entries),
        "7z" => create_7z(&entries),
        other => Err(format!("Unsupported archive: {other}").into()),
    }?;
    out.file(&format!("Transfigure.{}", hop.to), &made)?;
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

/// Create a ZIP archive from the given entries.
fn create_zip(entries: &[Entry]) -> Result<Vec<u8>, Fault> {
    let buf = Cursor::new(Vec::new());
    let mut zip = zip::ZipWriter::new(buf);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);

    for entry in entries {
        zip.start_file(entry.name.as_str(), options)
            .map_err(|e| format!("zip error: {e}"))?;
        zip.write_all(&entry.data)
            .map_err(|e| format!("zip write error: {e}"))?;
    }

    let cursor = zip.finish().map_err(|e| format!("zip finish error: {e}"))?;
    Ok(cursor.into_inner())
}

/// Create a tar.gz archive from the given entries.
fn create_tar_gz(entries: &[Entry]) -> Result<Vec<u8>, Fault> {
    let buf = Vec::new();
    let encoder = flate2::write::GzEncoder::new(buf, flate2::Compression::default());
    let mut tar = tar::Builder::new(encoder);

    for entry in entries {
        let mut header = tar::Header::new_gnu();
        header.set_size(entry.data.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        tar.append_data(&mut header, &entry.name, &*entry.data)
            .map_err(|e| format!("tar error: {e}"))?;
    }

    let encoder = tar
        .into_inner()
        .map_err(|e| format!("tar finish error: {e}"))?;
    let compressed = encoder
        .finish()
        .map_err(|e| format!("gzip finish error: {e}"))?;
    Ok(compressed)
}

/// Create a tar.xz archive from the given entries.
fn create_tar_xz(entries: &[Entry]) -> Result<Vec<u8>, Fault> {
    let failed = |e: std::io::Error| Fault::from(format!("tar.xz error: {e}"));
    let options = lzma_rust2::XzOptions::with_preset(6);
    let packed = lzma_rust2::XzWriter::new(Vec::new(), options).map_err(failed)?;
    let mut tar = tar::Builder::new(packed);
    for entry in entries {
        let mut header = tar::Header::new_gnu();
        header.set_size(entry.data.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        tar.append_data(&mut header, &entry.name, &*entry.data)
            .map_err(failed)?;
    }
    tar.into_inner().map_err(failed)?.finish().map_err(failed)
}

/// Create a 7z archive from the given entries.
fn create_7z(entries: &[Entry]) -> Result<Vec<u8>, Fault> {
    let buf = Cursor::new(Vec::new());
    let mut writer =
        sevenz_rust2::ArchiveWriter::new(buf).map_err(|e| format!("7z create error: {e}"))?;

    for entry in entries {
        let archive_entry = sevenz_rust2::ArchiveEntry::new_file(&entry.name);
        let reader = Cursor::new(&entry.data);
        writer
            .push_archive_entry(archive_entry, Some(reader))
            .map_err(|e| format!("7z entry error: {e}"))?;
    }

    let cursor = writer
        .finish()
        .map_err(|e| format!("7z finish error: {e}"))?;
    Ok(cursor.into_inner())
}

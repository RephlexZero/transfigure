//! Office files are zips of XML. Reading one part and writing a set of them.

use std::io::{Cursor, Read, Write};

use formats::Fault;

/// One part as text, or nothing when the file doesn't have it.
pub fn part(input: &[u8], path: &str) -> Result<Option<String>, Fault> {
    let mut zip = zip::ZipArchive::new(Cursor::new(input)).map_err(|_| Fault::Damaged)?;
    let Ok(mut file) = zip.by_name(path) else {
        return Ok(None);
    };
    let mut text = String::new();
    file.read_to_string(&mut text).map_err(|_| Fault::Damaged)?;
    Ok(Some(text))
}

pub fn write(parts: &[(&str, String)]) -> Result<Vec<u8>, Fault> {
    let failed = |e: String| Fault::from(format!("The file couldn’t be put together: {e}"));
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in parts {
        zip.start_file(*name, options)
            .map_err(|e| failed(e.to_string()))?;
        zip.write_all(data.as_bytes())
            .map_err(|e| failed(e.to_string()))?;
    }
    let done = zip.finish().map_err(|e| failed(e.to_string()))?;
    Ok(done.into_inner())
}

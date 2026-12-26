//! Finding the objects of a PDF whose own list of them is wrong or gone.

use std::collections::BTreeMap;

use formats::Fault;
use lopdf::{Dictionary, Document, Object, ObjectId};

/// Digits in the number of an object.
const LONGEST_NUMBER: usize = 10;

/// The document again, from a list made by looking for `12 0 obj` in the file.
pub fn mended(bytes: &[u8]) -> Option<Document> {
    if find(bytes, 0, b"/Encrypt").is_some() {
        return None;
    }
    let (objects, root) = look(bytes);
    let root = root?;
    let head = b"%PDF-1.7\n";
    let mut file = Vec::with_capacity(bytes.len() + objects.len() * 40 + 200);
    file.extend_from_slice(head);
    file.extend_from_slice(bytes);
    let list = file.len() + 1;
    file.extend_from_slice(b"\nxref\n0 1\n0000000000 65535 f \n");
    let most = objects.keys().next_back()?.0;
    for ((number, generation), at) in &objects {
        let at = at + head.len();
        file.extend(format!("{number} 1\n{at:010} {generation:05} n \n").bytes());
    }
    let (number, generation) = root;
    let end = format!(
        "trailer\n<< /Size {} /Root {number} {generation} R >>\nstartxref\n{list}\n%%EOF\n",
        most.checked_add(1)?
    );
    file.extend(end.bytes());
    Document::load_mem(&file).ok()
}

/// Puts back what other objects ask for and the file does hold, although its
/// list doesn't say so. Fails when something is there and can't be read, for
/// the pages would come out without it.
pub fn fill(doc: &mut Document, bytes: &[u8]) -> Result<(), Fault> {
    let start = find(bytes, 0, b"%PDF-").unwrap_or(0);
    for stream in doc
        .objects
        .values_mut()
        .filter_map(|o| o.as_stream_mut().ok())
    {
        if stream.content.is_empty()
            && !stream.dict.has(b"Length")
            && let Some(from) = stream.start_position.map(|at| at + start)
            && let Some(to) = find(bytes, from, b"endstream")
        {
            stream.set_content(bytes[from..to].to_vec());
        }
    }
    let mut missing = Vec::new();
    for object in doc.objects.values() {
        asks(object, &mut |id| {
            if !doc.objects.contains_key(&id) {
                missing.push(id);
            }
        });
    }
    if missing.is_empty() {
        return Ok(());
    }
    let (there, _) = look(bytes);
    if missing.iter().any(|id| there.contains_key(id))
        && let Some(other) = mended(bytes)
    {
        for (id, object) in other.objects {
            doc.objects.entry(id).or_insert(object);
        }
    }
    let lost = |id: &ObjectId| there.contains_key(id) && !doc.objects.contains_key(id);
    match missing.iter().any(lost) {
        true => Err(Fault::Damaged),
        false => Ok(()),
    }
}

fn asks(object: &Object, ask: &mut impl FnMut(ObjectId)) {
    let inside = |d: &Dictionary, ask: &mut _| d.iter().for_each(|(_, o)| asks(o, ask));
    match object {
        Object::Reference(id) => ask(*id),
        Object::Array(all) => all.iter().for_each(|o| asks(o, ask)),
        Object::Dictionary(d) => inside(d, ask),
        Object::Stream(s) => inside(&s.dict, ask),
        _ => {}
    }
}

/// Where each object begins, the last one where there are several, and which
/// of them is the catalog.
fn look(bytes: &[u8]) -> (BTreeMap<ObjectId, usize>, Option<ObjectId>) {
    let mut found = BTreeMap::new();
    let (mut root, mut catalog) = (None, None);
    let mut last = None;
    let mut i = 0;
    while i < bytes.len() {
        let rest = &bytes[i..];
        if rest.starts_with(b"obj") {
            if let Some((id, at)) = number_before(bytes, i) {
                found.insert(id, at);
                last = Some(id);
            }
            i += 3;
        } else if rest.starts_with(b"endstream") {
            i += 9;
        } else if rest.starts_with(b"stream") {
            // Whatever is in there, it isn't an object of this file.
            i = find(bytes, i, b"endstream").unwrap_or(i + 6);
        } else if rest.starts_with(b"/Root") {
            root = reference(&rest[5..]).or(root);
            i += 5;
        } else if rest.starts_with(b"/Catalog") {
            catalog = last;
            i += 8;
        } else {
            i += 1;
        }
    }
    (found, root.or(catalog))
}

fn find(bytes: &[u8], from: usize, what: &[u8]) -> Option<usize> {
    let first = what[0];
    let mut at = from;
    loop {
        at += bytes.get(at..)?.iter().position(|b| *b == first)?;
        if bytes[at..].starts_with(what) {
            return Some(at);
        }
        at += 1;
    }
}

/// `12 0 ` that ends here, and where it begins.
fn number_before(bytes: &[u8], end: usize) -> Option<(ObjectId, usize)> {
    let blank = |mut at: usize| {
        let from = at;
        while at > 0 && bytes[at - 1].is_ascii_whitespace() {
            at -= 1;
        }
        (at < from).then_some(at)
    };
    let number = |mut at: usize| {
        let to = at;
        while at > 0 && to - at < LONGEST_NUMBER && bytes[at - 1].is_ascii_digit() {
            at -= 1;
        }
        let digits = std::str::from_utf8(&bytes[at..to]).ok()?;
        Some((digits.parse::<u32>().ok()?, at))
    };
    let (generation, at) = number(blank(end)?)?;
    let (id, at) = number(blank(at)?)?;
    Some(((id, u16::try_from(generation).ok()?), at))
}

/// `12 0 R`
fn reference(text: &[u8]) -> Option<ObjectId> {
    let text = String::from_utf8_lossy(&text[..text.len().min(40)]);
    let mut words = text.split_ascii_whitespace();
    let id = (words.next()?.parse().ok()?, words.next()?.parse().ok()?);
    words.next()?.starts_with('R').then_some(id)
}

/// The file with its lock as an object of its own, for one that has it inside
/// the trailer, where the reader of PDFs doesn't look for it.
pub fn lock_apart(doc: &Document, bytes: &[u8]) -> Option<Vec<u8>> {
    let Ok(Object::Dictionary(lock)) = doc.trailer.get(b"Encrypt") else {
        return None;
    };
    let start = find(bytes, 0, b"%PDF-")?;
    let bytes = &bytes[start..];
    let last = bytes.windows(9).rposition(|w| w == b"startxref")?;
    let before: usize = std::str::from_utf8(
        bytes[last + 9..]
            .trim_ascii()
            .split(|b| !b.is_ascii_digit())
            .next()?,
    )
    .ok()?
    .parse()
    .ok()?;
    let most = doc.reference_table.entries.keys().next_back()?;
    let id = most.checked_add(1)?;
    let mut trailer = doc.trailer.clone();
    trailer.set("Encrypt", (id, 0));
    trailer.set("Prev", i64::try_from(before).ok()?);
    trailer.set("Size", i64::from(id) + 1);
    // What only a list packed as a stream has.
    for key in [
        &b"W"[..],
        b"Index",
        b"Filter",
        b"DecodeParms",
        b"Length",
        b"Type",
        b"XRefStm",
    ] {
        trailer.remove(key);
    }
    let mut file = bytes.to_vec();
    file.push(b'\n');
    let at = file.len();
    file.extend(format!("{id} 0 obj\n").bytes());
    write(&Object::Dictionary(lock.clone()), &mut file);
    file.extend_from_slice(b"\nendobj\n");
    let list = file.len();
    file.extend(format!("xref\n{id} 1\n{at:010} 00000 n \ntrailer\n").bytes());
    write(&Object::Dictionary(trailer), &mut file);
    file.extend(format!("\nstartxref\n{list}\n%%EOF\n").bytes());
    Some(file)
}

fn write(object: &Object, out: &mut Vec<u8>) {
    let name = |name: &[u8], out: &mut Vec<u8>| {
        out.push(b'/');
        for b in name {
            match b.is_ascii_alphanumeric() {
                true => out.push(*b),
                false => out.extend(format!("#{b:02X}").bytes()),
            }
        }
    };
    match object {
        Object::Null | Object::Stream(_) => out.extend_from_slice(b"null"),
        Object::Boolean(b) => out.extend(b.to_string().bytes()),
        Object::Integer(n) => out.extend(n.to_string().bytes()),
        Object::Real(n) => out.extend(n.to_string().bytes()),
        Object::Name(n) => name(n, out),
        Object::String(s, _) => {
            out.push(b'<');
            out.extend(s.iter().flat_map(|b| format!("{b:02X}").into_bytes()));
            out.push(b'>');
        }
        Object::Array(all) => {
            out.push(b'[');
            for one in all {
                write(one, out);
                out.push(b' ');
            }
            out.push(b']');
        }
        Object::Dictionary(d) => {
            out.extend_from_slice(b"<<");
            for (key, value) in d.iter() {
                name(key, out);
                out.push(b' ');
                write(value, out);
            }
            out.extend_from_slice(b">>");
        }
        Object::Reference((n, g)) => out.extend(format!("{n} {g} R").bytes()),
    }
}

//! Reading a PDF as far as its pages.

use std::collections::HashMap;

use formats::Fault;
use lopdf::{Dictionary, Document, Error, LoadOptions, Object, ObjectId};

use crate::mend;

/// What a page may have from the folders of pages that it is in.
const INHERITED: [&[u8]; 4] = [b"Resources", b"MediaBox", b"CropBox", b"Rotate"];
pub const DEEPEST: usize = 64;

pub fn broken(_: Error) -> Fault {
    Fault::Damaged
}

pub struct Source {
    pub doc: Document,
    pub pages: Vec<ObjectId>,
    /// Where each name in a link leads.
    pub places: HashMap<Vec<u8>, Object>,
    /// It took a password to open.
    pub locked: bool,
    /// Signatures were taken off.
    pub signed: bool,
}

impl Source {
    pub fn open(bytes: &[u8], password: Option<&str>) -> Result<Self, Fault> {
        if bytes.is_empty() {
            return Err(Fault::Empty);
        }
        let locked = |tried| Fault::Locked { tried };
        let load = |bytes: &[u8]| {
            Document::load_mem(bytes).map_err(|e| match e {
                Error::InvalidPassword | Error::Decryption(_) => locked(false),
                _ => Fault::Damaged,
            })
        };
        let mut doc = load(bytes);
        let apart = doc
            .as_ref()
            .ok()
            .and_then(|doc| mend::lock_apart(doc, bytes));
        let bytes = apart.as_deref().unwrap_or(bytes);
        if apart.is_some() {
            doc = load(bytes);
        }
        let mut opened = false;
        let waits = match &doc {
            Ok(doc) => shut(doc),
            Err(fault) => matches!(fault, Fault::Locked { .. }),
        };
        if waits {
            let password = password.ok_or(locked(false))?;
            let options = LoadOptions::with_password(password);
            doc = Document::load_mem_with_options(bytes, options).map_err(|_| locked(true));
            opened = true;
        }
        let mut doc = match doc {
            Err(Fault::Damaged) => mend::mended(bytes).ok_or(Fault::Damaged),
            doc => doc,
        }?;
        if shut(&doc) {
            return Err(locked(opened));
        }
        // It would be written locked again.
        if doc.encryption_state.take().is_some() {
            unlocked(&mut doc)?;
        } else {
            mend::fill(&mut doc, bytes)?;
        }
        let mut pages: Vec<ObjectId> = doc.page_iter().collect();
        if pages.is_empty()
            && let Some(other) = mend::mended(bytes)
        {
            doc = other;
            pages = doc.page_iter().collect();
        }
        if pages.is_empty() {
            // No folder leads to them, but there they are.
            let page =
                |(_, o): &(&ObjectId, &Object)| o.as_dict().is_ok_and(|d| d.has_type(b"Page"));
            pages = doc.objects.iter().filter(page).map(|(id, _)| *id).collect();
        }
        if pages.is_empty() {
            return Err(Fault::Damaged);
        }
        let places = places(&doc);
        Ok(Self {
            doc,
            pages,
            places,
            locked: opened,
            signed: false,
        })
    }
}

/// Whether it has a lock that nothing opened.
fn shut(doc: &Document) -> bool {
    doc.trailer.has(b"Encrypt") && doc.encryption_state.is_none()
}

/// Streams that named their own lock have none now.
fn unlocked(doc: &mut Document) -> Result<(), Fault> {
    let odd = || Fault::from("This PDF is locked in a way that can’t be opened.");
    let packed = doc
        .objects
        .values()
        .filter_map(|o| o.as_stream().ok())
        .filter(|s| {
            let first = s.filters().ok().and_then(|f| f.first().copied());
            s.content.len() > 2 && first == Some(b"FlateDecode")
        });
    // Two bytes that say so begin anything packed this way.
    let sound = |s: &&lopdf::Stream| {
        s.content[0] & 15 == 8
            && (usize::from(s.content[0]) * 256 + usize::from(s.content[1])).is_multiple_of(31)
    };
    let (all, good) = packed.fold((0, 0), |(all, good), s| {
        (all + 1, good + usize::from(sound(&s)))
    });
    if all > 0 && good == 0 {
        return Err(odd());
    }
    for stream in doc
        .objects
        .values_mut()
        .filter_map(|o| o.as_stream_mut().ok())
    {
        let of = &mut stream.dict;
        let own = |o: &Object| o.as_name().is_ok_and(|name| name == b"Crypt");
        let at = match of.get(b"Filter") {
            Ok(Object::Array(all)) => all.iter().position(own),
            Ok(one) if own(one) => Some(0),
            _ => None,
        };
        let Some(at) = at else { continue };
        let how = match of.get(b"DecodeParms") {
            Ok(Object::Array(all)) => all.get(at).and_then(|o| o.as_dict().ok()),
            Ok(one) => one.as_dict().ok(),
            Err(_) => None,
        };
        let name = how.and_then(|d| d.get(b"Name").ok()?.as_name().ok());
        if name.is_some_and(|name| name != b"Identity") {
            return Err(odd());
        }
        if of.get(b"Filter").is_ok_and(own) {
            of.remove(b"Filter");
            of.remove(b"DecodeParms");
            continue;
        }
        for key in [&b"Filter"[..], b"DecodeParms"] {
            if let Ok(all) = of.get_mut(key).and_then(Object::as_array_mut)
                && at < all.len()
            {
                all.remove(at);
            }
        }
    }
    Ok(())
}

pub fn dict<'a>(doc: &'a Document, of: &'a Dictionary, key: &[u8]) -> Option<&'a Dictionary> {
    value(doc, of, key)?.as_dict().ok()
}

pub fn list<'a>(doc: &'a Document, of: &'a Dictionary, key: &[u8]) -> Option<&'a Vec<Object>> {
    value(doc, of, key)?.as_array().ok()
}

pub fn value<'a>(doc: &'a Document, of: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
    Some(doc.dereference(of.get(key).ok()?).ok()?.1)
}

/// A page with everything it had from the folders above it.
pub fn whole(doc: &Document, page: ObjectId) -> Result<Dictionary, Fault> {
    let mut whole = doc.get_dictionary(page).map_err(broken)?.clone();
    let parent = |d: &Dictionary| d.get(b"Parent").and_then(Object::as_reference).ok();
    let mut up = parent(&whole);
    for _ in 0..DEEPEST {
        let Some(folder) = up.and_then(|id| doc.get_dictionary(id).ok()) else {
            break;
        };
        for key in INHERITED {
            if !whole.has(key)
                && let Ok(value) = folder.get(key)
            {
                whole.set(key, value.clone());
            }
        }
        up = parent(folder);
    }
    Ok(whole)
}

/// Turns a page where it is.
pub fn turn(doc: &mut Document, page: ObjectId, by: i64) {
    let now = whole(doc, page).ok();
    let now = now.and_then(|p| value(doc, &p, b"Rotate")?.as_i64().ok());
    if let Ok(page) = doc.get_dictionary_mut(page) {
        page.set("Rotate", (now.unwrap_or(0) + by).rem_euclid(360));
    }
}

fn places(doc: &Document) -> HashMap<Vec<u8>, Object> {
    let mut found = HashMap::new();
    let Ok(catalog) = doc.catalog() else {
        return found;
    };
    // Since PDF 1.2 in a tree of names, before that in a dictionary.
    if let Some(old) = dict(doc, catalog, b"Dests") {
        for (name, place) in old.iter() {
            found.insert(name.clone(), place.clone());
        }
    }
    let tree = dict(doc, catalog, b"Names").and_then(|n| dict(doc, n, b"Dests"));
    let mut todo: Vec<(&Dictionary, usize)> = tree.map(|t| (t, 0)).into_iter().collect();
    while let Some((node, depth)) = todo.pop() {
        for pair in list(doc, node, b"Names").map_or(&[][..], |n| n).chunks(2) {
            if let [name, place] = pair
                && let Ok((_, Object::String(name, _))) = doc.dereference(name)
            {
                found.insert(name.clone(), place.clone());
            }
        }
        if depth < DEEPEST && todo.len() < 100_000 {
            let kids = list(doc, node, b"Kids").into_iter().flatten();
            let kids = kids.filter_map(|k| doc.dereference(k).ok()?.1.as_dict().ok());
            todo.extend(kids.map(|k| (k, depth + 1)));
        }
    }
    found
}

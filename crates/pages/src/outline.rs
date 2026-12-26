//! Bookmarks, as far as their pages came along.

use std::collections::HashSet;

use lopdf::{Dictionary, Document, Object, ObjectId, dictionary};

use crate::assemble::Copier;
use crate::open::{DEEPEST, dict, value};

pub struct Bookmark {
    title: Object,
    place: Option<Vec<Object>>,
    /// To a website, say.
    action: Option<Dictionary>,
    /// Its colour and weight, and whether it was open.
    look: Vec<(&'static [u8], Object)>,
    open: bool,
    inside: Vec<Bookmark>,
}

pub fn kept(copier: &Copier, lost: &mut Vec<String>) -> Vec<Bookmark> {
    let doc = copier.from;
    let root = doc.catalog().ok().and_then(|c| dict(doc, c, b"Outlines"));
    let first = root.and_then(|r| r.get(b"First").ok()?.as_reference().ok());
    let mut seen = HashSet::new();
    level(copier, first, &mut seen, lost, 0)
}

fn level(
    copier: &Copier,
    mut next: Option<ObjectId>,
    seen: &mut HashSet<ObjectId>,
    lost: &mut Vec<String>,
    depth: usize,
) -> Vec<Bookmark> {
    let doc = copier.from;
    let mut all = Vec::new();
    while let Some(id) = next.take() {
        let Some(item) = doc.get_dictionary(id).ok().filter(|_| seen.insert(id)) else {
            break;
        };
        let to = |key: &[u8]| item.get(key).ok()?.as_reference().ok();
        next = to(b"Next");
        let inside = match depth < DEEPEST {
            true => level(copier, to(b"First"), seen, lost, depth + 1),
            false => Vec::new(),
        };
        let Some(title) = value(doc, item, b"Title").cloned() else {
            continue;
        };
        let leads = copier.leads(item);
        let place = match leads {
            Some(None) if inside.is_empty() => {
                lost.push(lopdf::decode_text_string(&title).unwrap_or_default());
                continue;
            }
            Some(place) => place,
            None => None,
        };
        let website = dict(doc, item, b"A").filter(|a| a.get(b"URI").is_ok());
        let action = website.and_then(|a| {
            let uri = value(doc, a, b"URI")?.clone();
            Some(dictionary! { "S" => "URI", "URI" => uri })
        });
        let look = [&b"C"[..], b"F"]
            .into_iter()
            .filter_map(|key| Some((key, value(doc, item, key)?.clone())))
            .collect();
        let count = value(doc, item, b"Count").and_then(|c| c.as_i64().ok());
        all.push(Bookmark {
            title,
            place,
            action,
            look,
            open: count.unwrap_or(0) > 0,
            inside,
        });
    }
    all
}

pub fn write(doc: &mut Document, all: Vec<Bookmark>) -> Option<ObjectId> {
    if all.is_empty() {
        return None;
    }
    let root = doc.new_object_id();
    let (first, last, count) = write_level(doc, root, all);
    let dictionary =
        dictionary! { "Type" => "Outlines", "First" => first, "Last" => last, "Count" => count };
    doc.objects.insert(root, dictionary.into());
    Some(root)
}

/// The first and last of the level, and how many lines it shows.
fn write_level(
    doc: &mut Document,
    parent: ObjectId,
    all: Vec<Bookmark>,
) -> (ObjectId, ObjectId, i64) {
    let ids: Vec<ObjectId> = all.iter().map(|_| doc.new_object_id()).collect();
    let mut shown = all.len() as i64;
    for (i, item) in all.into_iter().enumerate() {
        let mut d = dictionary! { "Title" => item.title, "Parent" => parent };
        if let Some(place) = item.place {
            d.set("Dest", place);
        }
        if let Some(action) = item.action {
            d.set("A", action);
        }
        for (key, value) in item.look {
            d.set(key, value);
        }
        if i > 0 {
            d.set("Prev", ids[i - 1]);
        }
        if let Some(next) = ids.get(i + 1) {
            d.set("Next", *next);
        }
        if !item.inside.is_empty() {
            let (first, last, count) = write_level(doc, ids[i], item.inside);
            d.set("First", first);
            d.set("Last", last);
            d.set("Count", if item.open { count } else { -count });
            if item.open {
                shown += count;
            }
        }
        doc.objects.insert(ids[i], d.into());
    }
    (ids[0], ids[ids.len() - 1], shown)
}

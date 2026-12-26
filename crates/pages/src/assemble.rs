//! A new document out of pages of others. Only what the pages need comes
//! along: a page that was left out can't be found again in the file.

use std::collections::{BTreeSet, HashMap};

use formats::{Code, Fault, Note, Report};
use lopdf::{Dictionary, Document, Object, ObjectId, dictionary};

use crate::open::{DEEPEST, Source, dict, list, value, whole};
use crate::{form, outline};

#[derive(Clone, Copy, Debug)]
pub struct Pick {
    pub file: usize,
    pub page: usize,
    /// Clockwise, in degrees.
    pub turn: i64,
}

/// Parts of a page that are about the document it was in.
const LEFT: [&[u8]; 7] = [
    b"Parent",
    b"StructParents",
    b"B",
    b"AA",
    b"PieceInfo",
    b"Metadata",
    b"Annots",
];

/// Copies objects out of one file. Each is copied once, whoever asks for it.
pub struct Copier<'a> {
    pub from: &'a Document,
    pub places: &'a HashMap<Vec<u8>, Object>,
    /// Every page of the file, and what it is now, if it came along.
    pub pages: HashMap<ObjectId, Option<ObjectId>>,
    order: Vec<ObjectId>,
    /// The form fields that came along; the others aren't followed.
    pub fields: Option<form::Kept>,
    made: HashMap<ObjectId, ObjectId>,
    todo: Vec<(ObjectId, ObjectId)>,
}

impl Copier<'_> {
    pub fn reference(&mut self, to: &mut Document, id: ObjectId) -> Object {
        if let Some(page) = self.pages.get(&id) {
            return page.map_or(Object::Null, Object::Reference);
        }
        let from = self.from;
        if !from.has_object(id) {
            return Object::Null;
        }
        let new = *self.made.entry(id).or_insert_with(|| {
            let new = to.new_object_id();
            self.todo.push((id, new));
            new
        });
        Object::Reference(new)
    }

    pub fn object(&mut self, to: &mut Document, object: &Object, depth: usize) -> Object {
        match object {
            Object::Reference(id) => self.reference(to, *id),
            _ if depth > DEEPEST => Object::Null,
            Object::Array(all) => {
                let all = all.iter().map(|o| self.object(to, o, depth + 1));
                Object::Array(all.collect())
            }
            Object::Dictionary(d) => Object::Dictionary(self.dictionary(to, d, depth + 1)),
            Object::Stream(s) => {
                let mut copy = s.clone();
                copy.dict = self.dictionary(to, &s.dict, depth + 1);
                Object::Stream(copy)
            }
            other => other.clone(),
        }
    }

    pub fn dictionary(&mut self, to: &mut Document, d: &Dictionary, depth: usize) -> Dictionary {
        let mut copy = Dictionary::new();
        for (key, value) in d.iter() {
            copy.set(key.clone(), self.object(to, value, depth));
        }
        copy
    }

    /// Copies all that was asked for, and all that asks for in turn.
    pub fn finish(&mut self, to: &mut Document) {
        while let Some((id, new)) = self.todo.pop() {
            let Ok(object) = self.from.get_object(id) else {
                continue;
            };
            let copy = match (object, &self.fields) {
                (Object::Dictionary(d), Some(kept)) if kept.all.contains(&id) => {
                    let d = form::field(self.from, d, &kept.all);
                    Object::Dictionary(self.dictionary(to, &d, 0))
                }
                _ => self.object(to, object, 0),
            };
            to.objects.insert(new, copy);
        }
    }

    /// A place in the document, as an array that begins with its page. Nothing
    /// if the page didn't come along.
    pub fn place(&self, place: &Object) -> Option<Vec<Object>> {
        let mut place = self.from.dereference(place).ok()?.1;
        for _ in 0..4 {
            place = match place {
                Object::Name(name) | Object::String(name, _) => self.places.get(name)?,
                Object::Dictionary(d) => d.get(b"D").ok()?,
                _ => break,
            };
            place = self.from.dereference(place).ok()?.1;
        }
        let mut place = place.as_array().ok()?.clone();
        let page = match place.first()? {
            Object::Reference(id) => *id,
            Object::Integer(n) => *self.order.get(usize::try_from(*n).ok()?)?,
            _ => return None,
        };
        let new = (*self.pages.get(&page)?)?;
        place[0] = Object::Reference(new);
        // The rest are numbers and names.
        place[1..]
            .iter()
            .all(|o| o.as_reference().is_err())
            .then_some(place)
    }

    /// Where a link or bookmark leads inside the document. The outer option is
    /// empty for one that leads elsewhere, such as to a website.
    pub fn leads(&self, d: &Dictionary) -> Option<Option<Vec<Object>>> {
        if let Ok(place) = d.get(b"Dest") {
            return Some(self.place(place));
        }
        let action = dict(self.from, d, b"A")?;
        let kind = value(self.from, action, b"S")?.as_name().ok()?;
        (kind == b"GoTo").then(|| self.place(action.get(b"D").ok()?))
    }
}

/// `spare` keeps the sources whole, for another document out of them.
pub fn assemble(
    sources: &mut [Source],
    picks: &[Pick],
    spare: bool,
    report: &mut Report,
) -> Result<Document, Fault> {
    let version = sources.iter().map(|s| s.doc.version.as_str()).max();
    let mut out = Document::with_version(version.unwrap_or("1.7").max("1.5"));
    let tree = out.new_object_id();
    let ids: Vec<ObjectId> = picks.iter().map(|_| out.new_object_id()).collect();
    let mut made: Vec<Option<Dictionary>> = vec![None; picks.len()];
    let mut bookmarks = Vec::new();
    let mut layers: Option<Dictionary> = None;
    let mut forms = form::Joined::default();
    let (mut lost_links, mut lost_bookmarks) = (0, Vec::new());

    for (file, source) in sources.iter_mut().enumerate() {
        let doc = &source.doc;
        let mut pages: HashMap<ObjectId, Option<ObjectId>> =
            source.pages.iter().map(|id| (*id, None)).collect();
        let mine = picks.iter().enumerate().filter(|(_, p)| p.file == file);
        for (at, pick) in mine.clone() {
            let id = source
                .pages
                .get(pick.page)
                .ok_or("There is no such page.")?;
            // Links lead to the first copy of a page.
            pages.entry(*id).and_modify(|new| {
                new.get_or_insert(ids[at]);
            });
        }
        let used: BTreeSet<usize> = mine.clone().map(|(_, p)| p.page).collect();
        if used.is_empty() {
            continue;
        }
        let shown = used.iter().map(|p| source.pages[*p]);
        let fields = form::kept(doc, shown);
        let mut copier = Copier {
            from: doc,
            places: &source.places,
            pages,
            order: source.pages.clone(),
            fields,
            made: HashMap::new(),
            todo: Vec::new(),
        };

        let mut seen = BTreeSet::new();
        for (at, pick) in mine {
            let mut page = whole(doc, source.pages[pick.page])?;
            let annots = list(doc, &page, b"Annots").cloned().unwrap_or_default();
            LEFT.iter().for_each(|key| {
                page.remove(key);
            });
            let turned = value(doc, &page, b"Rotate").and_then(|r| r.as_i64().ok());
            let first = seen.insert(pick.page);
            let mut page = copier.dictionary(&mut out, &page, 0);
            let mut kept = Vec::new();
            for annot in &annots {
                let Ok((_, Object::Dictionary(d))) = doc.dereference(annot) else {
                    continue;
                };
                let kind = value(doc, d, b"Subtype").and_then(|k| k.as_name().ok());
                match (kind, copier.leads(d)) {
                    // A field has one place for each of its boxes.
                    (Some(b"Widget"), _) if !first => {}
                    (Some(b"Link"), Some(None)) => lost_links += 1,
                    (Some(b"Link"), Some(Some(place))) => {
                        let mut link = d.clone();
                        link.remove(b"A");
                        link.remove(b"Dest");
                        link.remove(b"P");
                        let mut link = copier.dictionary(&mut out, &link, 0);
                        link.set("Dest", place);
                        kept.push(Object::Reference(out.add_object(link)));
                    }
                    _ => kept.push(copier.object(&mut out, annot, 0)),
                }
            }
            if !kept.is_empty() {
                page.set("Annots", kept);
            }
            page.set("Parent", tree);
            page.set("Rotate", (turned.unwrap_or(0) + pick.turn).rem_euclid(360));
            made[at] = Some(page);
        }

        bookmarks.extend(outline::kept(&copier, &mut lost_bookmarks));
        let catalog = doc.catalog().map_err(crate::open::broken)?;
        let more = dict(doc, catalog, b"OCProperties");
        let more = more.map(|more| copier.dictionary(&mut out, more, 0));
        forms.add(&mut copier, &mut out, catalog);
        copier.finish(&mut out);
        layers = match (layers.take(), more) {
            (Some(first), Some(more)) => Some(joined_layers(&out, first, &more)),
            (first, more) => first.or(more),
        };
        if !spare {
            source.doc.objects.clear();
        }
    }

    let kids: Vec<Object> = ids.iter().map(|id| Object::Reference(*id)).collect();
    for (id, page) in ids.iter().zip(made) {
        let page = page.ok_or("There is no such file.")?;
        out.objects.insert(*id, Object::Dictionary(page));
    }
    let count = kids.len() as i64;
    let folder = dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count };
    out.objects.insert(tree, folder.into());
    let mut catalog = dictionary! { "Type" => "Catalog", "Pages" => tree };
    if let Some(layers) = layers {
        catalog.set("OCProperties", layers);
    }
    if let Some(form) = forms.finish(&mut out, report) {
        catalog.set("AcroForm", form);
    }
    if let Some(root) = outline::write(&mut out, bookmarks) {
        catalog.set("Outlines", root);
    }
    let root = out.add_object(catalog);
    out.trailer.set("Root", root);
    if lost_links > 0 {
        report.note(Note::of(
            Code::LinksRemoved,
            lost_links,
            ["to pages left out"],
        ));
    }
    if !lost_bookmarks.is_empty() {
        let n = lost_bookmarks.len();
        report.note(Note::of(Code::BookmarksDropped, n, lost_bookmarks));
    }
    Ok(out)
}

/// Every layer of both, each shown or hidden as it was.
fn joined_layers(doc: &Document, mut first: Dictionary, more: &Dictionary) -> Dictionary {
    let append = |a: &mut Dictionary, b: &Dictionary, key: &[u8]| {
        let mut all = list(doc, a, key).cloned().unwrap_or_default();
        all.extend(list(doc, b, key).cloned().unwrap_or_default());
        if !all.is_empty() {
            a.set(key, all);
        }
    };
    append(&mut first, more, b"OCGs");
    if let (Some(mut a), Some(b)) = (dict(doc, &first, b"D").cloned(), dict(doc, more, b"D")) {
        for key in [&b"ON"[..], b"OFF", b"Order", b"AS", b"RBGroups", b"Locked"] {
            append(&mut a, b, key);
        }
        first.set("D", a);
    }
    first
}

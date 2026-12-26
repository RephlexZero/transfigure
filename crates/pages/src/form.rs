//! Form fields. They hang from the document, not from its pages, and two
//! documents may use the same name for different things.

use std::collections::{HashMap, HashSet};

use formats::{Code, Note, Report};
use lopdf::{Dictionary, Document, Object, ObjectId, StringFormat};

use crate::assemble::Copier;
use crate::open::{DEEPEST, dict, list, value, whole};

/// The fields that came along.
#[derive(Clone, Default)]
pub struct Kept {
    pub all: HashSet<ObjectId>,
    /// On a page, but not in the document's list.
    strays: Vec<ObjectId>,
}

/// The fields with a box on one of these pages, or with none at all. Nothing
/// when there is no form.
pub fn kept(doc: &Document, pages: impl Iterator<Item = ObjectId>) -> Option<Kept> {
    let form = dict(doc, doc.catalog().ok()?, b"AcroForm")?;
    let mut boxes = Vec::new();
    for page in pages {
        let page = whole(doc, page).ok()?;
        let annots = list(doc, &page, b"Annots").into_iter().flatten();
        boxes.extend(annots.filter_map(|a| a.as_reference().ok()));
    }
    let order = boxes.clone();
    let boxes: HashSet<ObjectId> = boxes.into_iter().collect();
    let mut kept = HashSet::new();
    let mut seen = HashSet::new();
    for field in list(doc, form, b"Fields").into_iter().flatten() {
        if let Ok(id) = field.as_reference() {
            look(doc, id, &boxes, &mut kept, &mut seen, 0);
        }
    }
    let mut strays = Vec::new();
    for id in order {
        let widget = |d: &&Dictionary| {
            let kind = d.get(b"Subtype").and_then(Object::as_name);
            kind.is_ok_and(|kind| kind == b"Widget")
        };
        if kept.contains(&id) || doc.get_dictionary(id).ok().filter(widget).is_none() {
            continue;
        }
        let mut root = id;
        for _ in 0..DEEPEST {
            let field = doc.get_dictionary(root).ok();
            match field.and_then(|f| f.get(b"Parent").ok()?.as_reference().ok()) {
                Some(up) if doc.has_object(up) => root = up,
                _ => break,
            }
        }
        if look(doc, root, &boxes, &mut kept, &mut seen, 0) {
            strays.push(root);
        }
    }
    Some(Kept { all: kept, strays })
}

fn look(
    doc: &Document,
    id: ObjectId,
    boxes: &HashSet<ObjectId>,
    kept: &mut HashSet<ObjectId>,
    seen: &mut HashSet<ObjectId>,
    depth: usize,
) -> bool {
    let Ok(field) = doc.get_dictionary(id) else {
        return false;
    };
    if depth > DEEPEST || !seen.insert(id) {
        return false;
    }
    let kids: Vec<ObjectId> = list(doc, field, b"Kids")
        .into_iter()
        .flatten()
        .filter_map(|k| k.as_reference().ok())
        .collect();
    let keep = if kids.is_empty() {
        boxes.contains(&id) || !field.has(b"Rect")
    } else {
        let inside = kids
            .iter()
            .filter(|k| look(doc, **k, boxes, kept, seen, depth + 1));
        inside.count() > 0
    };
    if keep {
        kept.insert(id);
    }
    keep
}

/// Takes the digital signatures off, and says whether there were any. One
/// vouches for the exact bytes it was made for, so on any other file it is
/// only a warning.
pub fn unsign(doc: &mut Document) -> bool {
    let signs = |field: &Dictionary| dict(doc, field, b"V").is_some_and(|v| v.has(b"ByteRange"));
    let signed: Vec<ObjectId> = doc
        .objects
        .iter()
        .filter(|(_, o)| o.as_dict().is_ok_and(signs))
        .map(|(id, _)| *id)
        .collect();
    for id in &signed {
        if let Ok(field) = doc.get_dictionary_mut(*id) {
            field.remove(b"V");
            field.remove(b"Lock");
        }
    }
    if let Ok(catalog) = doc.catalog_mut() {
        catalog.remove(b"Perms");
        let form = catalog.get(b"AcroForm").and_then(Object::as_reference);
        let form = match form {
            Ok(id) => doc.get_dictionary_mut(id).ok(),
            Err(_) => doc
                .catalog_mut()
                .ok()
                .and_then(|c| c.get_mut(b"AcroForm").ok()?.as_dict_mut().ok()),
        };
        if let Some(form) = form {
            form.remove(b"SigFlags");
        }
    }
    !signed.is_empty()
}

/// A field without the boxes that were left out.
pub fn field(doc: &Document, field: &Dictionary, kept: &HashSet<ObjectId>) -> Dictionary {
    let mut field = field.clone();
    if let Some(kids) = list(doc, &field, b"Kids") {
        let ours = |k: &&Object| k.as_reference().is_ok_and(|id| kept.contains(&id));
        let kids: Vec<Object> = kids.iter().filter(ours).cloned().collect();
        field.set("Kids", kids);
    }
    field
}

/// The forms of several documents, on their way to being one.
#[derive(Default)]
pub struct Joined {
    form: Option<Dictionary>,
    fields: Vec<Object>,
    /// Which fields to work out, in order.
    sums: Vec<Object>,
    names: HashMap<ObjectId, Vec<u8>>,
    /// What a field gets when it says nothing itself.
    defaults: HashMap<ObjectId, Vec<(&'static str, Object)>>,
}

impl Joined {
    pub fn add(&mut self, copier: &mut Copier, out: &mut Document, catalog: &Dictionary) {
        let from = copier.from;
        let (Some(form), Some(kept)) = (dict(from, catalog, b"AcroForm"), copier.fields.clone())
        else {
            return;
        };
        type Ids = Vec<(ObjectId, ObjectId)>;
        let ours = |copier: &mut Copier, out: &mut Document, key: &[u8]| -> Ids {
            let all = list(from, form, key).into_iter().flatten();
            let all = all.filter_map(|f| f.as_reference().ok());
            all.filter(|id| kept.all.contains(id))
                .filter_map(|id| Some((id, copier.reference(out, id).as_reference().ok()?)))
                .collect()
        };
        let mut fields = ours(copier, out, b"Fields");
        for id in &kept.strays {
            if let Ok(new) = copier.reference(out, *id).as_reference() {
                fields.push((*id, new));
            }
        }
        if fields.is_empty() {
            return;
        }
        let sums = ours(copier, out, b"CO");
        self.sums
            .extend(sums.into_iter().map(|(_, new)| Object::Reference(new)));
        for (old, new) in fields {
            let field = from.get_dictionary(old).ok();
            if let Some(name) = field.and_then(|f| value(from, f, b"T")?.as_str().ok()) {
                self.names.insert(new, name.to_vec());
            }
            let defaults =
                [("DA", &b"DA"[..]), ("Q", b"Q")]
                    .into_iter()
                    .filter_map(|(name, key)| {
                        let unsaid = field.is_some_and(|f| !f.has(key));
                        unsaid.then_some(())?;
                        Some((name, value(from, form, key)?.clone()))
                    });
            self.defaults.insert(new, defaults.collect());
            self.fields.push(Object::Reference(new));
        }
        let resources = dict(from, form, b"DR").map(|dr| {
            let mut dr = dr.clone();
            if let Some(fonts) = dict(from, &dr, b"Font").cloned() {
                dr.set("Font", fonts);
            }
            copier.dictionary(out, &dr, 0)
        });
        let redraw = value(from, form, b"NeedAppearances").cloned();
        match &mut self.form {
            None => {
                let mut form = Dictionary::new();
                if let Some(resources) = resources {
                    form.set("DR", resources);
                }
                if let Some(redraw) = redraw {
                    form.set("NeedAppearances", redraw);
                }
                self.form = Some(form);
            }
            Some(form) => {
                if let Some(Object::Boolean(true)) = redraw {
                    form.set("NeedAppearances", true);
                }
                let more = resources
                    .as_ref()
                    .and_then(|r| r.get(b"Font").ok()?.as_dict().ok());
                let have = form.get_mut(b"DR").ok().and_then(|r| r.as_dict_mut().ok());
                let have = have.and_then(|r| r.get_mut(b"Font").ok()?.as_dict_mut().ok());
                if let (Some(more), Some(have)) = (more, have) {
                    for (name, font) in more.iter() {
                        if !have.has(name) {
                            have.set(name.clone(), font.clone());
                        }
                    }
                }
            }
        }
    }

    pub fn finish(self, out: &mut Document, report: &mut Report) -> Option<Dictionary> {
        let mut form = self.form?;
        let mut used = HashSet::new();
        let mut renamed = Vec::new();
        for id in self.fields.iter().filter_map(|f| f.as_reference().ok()) {
            let Ok(field) = out.get_dictionary_mut(id) else {
                continue;
            };
            for (key, value) in self.defaults.get(&id).into_iter().flatten() {
                field.set(*key, value.clone());
            }
            let Some(name) = self.names.get(&id) else {
                continue;
            };
            if used.insert(name.clone()) {
                continue;
            }
            let new = (2..)
                .map(|n| numbered(name, n))
                .find(|n| !used.contains(n))?;
            renamed.push(lopdf::decode_text_string(&text(name)).unwrap_or_default());
            field.set("T", text(&new));
            used.insert(new);
        }
        if !renamed.is_empty() {
            report.note(Note::of(Code::FieldsRenamed, renamed.len(), renamed));
        }
        form.set("Fields", self.fields);
        if !self.sums.is_empty() {
            form.set("CO", self.sums);
        }
        Some(form)
    }
}

fn text(bytes: &[u8]) -> Object {
    Object::String(bytes.to_vec(), StringFormat::Literal)
}

/// `Name 2`, in whichever way the name is written down.
fn numbered(name: &[u8], n: u32) -> Vec<u8> {
    let end = format!(" {n}");
    let mut name = name.to_vec();
    match name.starts_with(&[0xfe, 0xff]) {
        true => name.extend(end.bytes().flat_map(|b| [0, b])),
        false => name.extend(end.bytes()),
    }
    name
}

//! HTML parsed by `html5ever` into a plain tree. Dropping it is done
//! without recursion, so a page nested a hundred thousand deep is safe.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use html5ever::driver::ParseOpts;
use html5ever::tendril::{StrTendril, TendrilSink};
use html5ever::tree_builder::{ElementFlags, NodeOrText, QuirksMode, TreeSink};
use html5ever::{Attribute, ExpandedName, QualName, local_name, ns, parse_document};

pub enum Data {
    Document,
    Text(RefCell<String>),
    Element {
        name: QualName,
        attrs: RefCell<Vec<Attribute>>,
        /// What a `<template>` holds, which is not part of the page.
        contents: RefCell<Option<Handle>>,
    },
    Other,
}

pub struct Node {
    pub data: Data,
    parent: Cell<Option<Weak<Node>>>,
    pub children: RefCell<Vec<Handle>>,
}

pub type Handle = Rc<Node>;

impl Node {
    fn new(data: Data) -> Handle {
        Rc::new(Node {
            data,
            parent: Cell::new(None),
            children: RefCell::new(Vec::new()),
        })
    }

    /// The tag of an element, in lower case.
    pub fn tag(&self) -> Option<&str> {
        match &self.data {
            Data::Element { name, .. } => Some(&*name.local),
            _ => None,
        }
    }

    pub fn attr(&self, name: &str) -> Option<String> {
        match &self.data {
            Data::Element { attrs, .. } => attrs
                .borrow()
                .iter()
                .find(|a| &*a.name.local == name)
                .map(|a| a.value.to_string()),
            _ => None,
        }
    }

    pub fn text(&self) -> Option<String> {
        match &self.data {
            Data::Text(t) => Some(t.borrow().clone()),
            _ => None,
        }
    }
}

impl Drop for Node {
    fn drop(&mut self) {
        let mut stack = std::mem::take(&mut *self.children.borrow_mut());
        while let Some(node) = stack.pop() {
            if let Ok(node) = Rc::try_unwrap(node) {
                stack.append(&mut *node.children.borrow_mut());
                if let Data::Element { contents, .. } = &node.data
                    && let Some(inner) = contents.borrow_mut().take()
                {
                    stack.push(inner);
                }
            }
        }
    }
}

struct Sink {
    document: Handle,
    /// What a node that is no element is called, which the parser never asks.
    unnamed: QualName,
}

fn append(parent: &Handle, child: Handle) {
    child.parent.set(Some(Rc::downgrade(parent)));
    parent.children.borrow_mut().push(child);
}

fn append_text(parent: &Handle, text: &StrTendril) -> bool {
    if let Some(last) = parent.children.borrow().last()
        && let Data::Text(existing) = &last.data
    {
        existing.borrow_mut().push_str(text);
        return true;
    }
    false
}

fn index_in_parent(node: &Handle) -> Option<(Handle, usize)> {
    let parent = node.parent.take()?.upgrade()?;
    node.parent.set(Some(Rc::downgrade(&parent)));
    let at = parent
        .children
        .borrow()
        .iter()
        .position(|child| Rc::ptr_eq(child, node))?;
    Some((parent, at))
}

fn detach(node: &Handle) {
    if let Some((parent, at)) = index_in_parent(node) {
        parent.children.borrow_mut().remove(at);
        node.parent.set(None);
    }
}

impl TreeSink for Sink {
    type Handle = Handle;
    type Output = Handle;
    type ElemName<'a> = ExpandedName<'a>;

    fn finish(self) -> Handle {
        self.document
    }

    fn parse_error(&self, _msg: Cow<'static, str>) {}

    fn get_document(&self) -> Handle {
        self.document.clone()
    }

    fn elem_name<'a>(&'a self, target: &'a Handle) -> ExpandedName<'a> {
        match &target.data {
            Data::Element { name, .. } => name.expanded(),
            _ => self.unnamed.expanded(),
        }
    }

    fn create_element(&self, name: QualName, attrs: Vec<Attribute>, flags: ElementFlags) -> Handle {
        Node::new(Data::Element {
            name,
            attrs: RefCell::new(attrs),
            contents: RefCell::new(flags.template.then(|| Node::new(Data::Document))),
        })
    }

    fn create_comment(&self, _text: StrTendril) -> Handle {
        Node::new(Data::Other)
    }

    fn create_pi(&self, _target: StrTendril, _data: StrTendril) -> Handle {
        Node::new(Data::Other)
    }

    fn append(&self, parent: &Handle, child: NodeOrText<Handle>) {
        match child {
            NodeOrText::AppendText(text) => {
                if !append_text(parent, &text) {
                    append(
                        parent,
                        Node::new(Data::Text(RefCell::new(text.to_string()))),
                    );
                }
            }
            NodeOrText::AppendNode(node) => append(parent, node),
        }
    }

    fn append_based_on_parent_node(
        &self,
        element: &Handle,
        prev_element: &Handle,
        child: NodeOrText<Handle>,
    ) {
        if index_in_parent(element).is_some() {
            self.append_before_sibling(element, child);
        } else {
            self.append(prev_element, child);
        }
    }

    fn append_doctype_to_document(
        &self,
        _name: StrTendril,
        _public: StrTendril,
        _system: StrTendril,
    ) {
    }

    fn get_template_contents(&self, target: &Handle) -> Handle {
        match &target.data {
            Data::Element { contents, .. } => contents
                .borrow()
                .clone()
                .unwrap_or_else(|| Node::new(Data::Document)),
            _ => Node::new(Data::Document),
        }
    }

    fn same_node(&self, x: &Handle, y: &Handle) -> bool {
        Rc::ptr_eq(x, y)
    }

    fn set_quirks_mode(&self, _mode: QuirksMode) {}

    fn append_before_sibling(&self, sibling: &Handle, child: NodeOrText<Handle>) {
        let Some((parent, at)) = index_in_parent(sibling) else {
            return;
        };
        let node = match child {
            NodeOrText::AppendText(text) => {
                if at > 0 {
                    let children = parent.children.borrow();
                    if let Data::Text(existing) = &children[at - 1].data {
                        existing.borrow_mut().push_str(&text);
                        return;
                    }
                }
                Node::new(Data::Text(RefCell::new(text.to_string())))
            }
            NodeOrText::AppendNode(node) => {
                detach(&node);
                node
            }
        };
        let at = index_in_parent(sibling).map_or(at, |(_, at)| at);
        node.parent.set(Some(Rc::downgrade(&parent)));
        parent.children.borrow_mut().insert(at, node);
    }

    fn add_attrs_if_missing(&self, target: &Handle, attrs: Vec<Attribute>) {
        if let Data::Element { attrs: have, .. } = &target.data {
            let mut have = have.borrow_mut();
            for attr in attrs {
                if !have.iter().any(|a| a.name == attr.name) {
                    have.push(attr);
                }
            }
        }
    }

    fn remove_from_parent(&self, target: &Handle) {
        detach(target);
    }

    fn reparent_children(&self, node: &Handle, new_parent: &Handle) {
        let moved = std::mem::take(&mut *node.children.borrow_mut());
        for child in &moved {
            child.parent.set(Some(Rc::downgrade(new_parent)));
        }
        new_parent.children.borrow_mut().extend(moved);
    }
}

/// Pages nested deeper than this, counting as the parser will, are
/// flattened before it sees them: its work grows with the square of the
/// depth, so a few hundred kilobytes of `<div>` could keep it busy for good.
const SUSPECT_DEPTH: usize = 2000;
/// How deep the tags that are kept go in such a page.
const KEPT_DEPTH: usize = 200;

const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr", "frame", "basefont", "bgsound", "keygen",
];
/// Elements whose text is not markup.
const RAW_TEXT: &[&str] = &["script", "style", "textarea", "title", "xmp", "plaintext"];
/// Elements that an open element of the same name ends.
const ENDED_BY_SAME: &[&str] = &["p", "li", "dt", "dd", "option", "tr", "td", "th"];

struct Tag<'a> {
    raw: &'a str,
    name: String,
    closing: bool,
    self_closing: bool,
}

/// The tag that starts at `at` (a `<`), if it is one, and where it ends.
fn tag_at(html: &str, at: usize) -> Option<(Tag<'_>, usize)> {
    let rest = &html[at + 1..];
    let closing = rest.starts_with('/');
    let name_start = usize::from(closing);
    let name: String = rest[name_start..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    if name.is_empty() || !rest[name_start..].starts_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    // The first `>` outside quotes ends it.
    let mut quote = None;
    let mut end = None;
    for (i, c) in html[at..].char_indices() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (None, '>') => {
                end = Some(at + i + 1);
                break;
            }
            _ => {}
        }
    }
    let end = end.unwrap_or(html.len());
    let raw = &html[at..end];
    Some((
        Tag {
            raw,
            name,
            closing,
            self_closing: raw.ends_with("/>"),
        },
        end,
    ))
}

/// Where the text of a raw-text element ends: at its closing tag, in any case.
fn raw_text_end(html: &str, from: usize, name: &str) -> usize {
    html[from..]
        .match_indices("</")
        .find(|(at, _)| {
            html[from + at + 2..]
                .get(..name.len())
                .is_some_and(|n| n.eq_ignore_ascii_case(name))
        })
        .map_or(html.len(), |(at, _)| from + at)
}

/// The page with its tags beyond a sensible depth left out, when it has any
/// that are suspect; otherwise the page itself.
fn limit_depth(html: &str) -> Cow<'_, str> {
    // Cheap first: a page with few tags cannot nest deeply.
    if html.matches('<').count() < SUSPECT_DEPTH {
        return Cow::Borrowed(html);
    }
    let mut out = String::with_capacity(html.len());
    let mut open: Vec<(String, bool)> = Vec::new();
    let mut deepest = 0;
    let mut at = 0;
    while at < html.len() {
        let Some(lt) = html[at..].find('<').map(|i| at + i) else {
            out.push_str(&html[at..]);
            break;
        };
        out.push_str(&html[at..lt]);
        at = lt;
        let rest = &html[lt..];
        if rest.starts_with("<!--") {
            let end = rest.find("-->").map_or(rest.len(), |i| i + 3);
            out.push_str(&rest[..end]);
            at += end;
            continue;
        }
        let Some((tag, end)) = tag_at(html, lt) else {
            // A bare `<` or `<!doctype>`, which nothing nests inside.
            let end = if rest.starts_with("<!") || rest.starts_with("<?") {
                rest.find('>').map_or(rest.len(), |i| i + 1)
            } else {
                1
            };
            out.push_str(&rest[..end]);
            at += end;
            continue;
        };
        at = end;
        if tag.closing {
            // Only a recent element can be the one it closes.
            let found = open.iter().rposition(|(name, _)| *name == tag.name);
            if let Some(i) = found.filter(|i| open.len() - i <= 32) {
                for (name, kept) in open.drain(i + 1..).rev() {
                    if kept {
                        let _ = std::fmt::Write::write_fmt(&mut out, format_args!("</{name}>"));
                    }
                }
                if open.pop().is_some_and(|(_, kept)| kept) {
                    out.push_str(tag.raw);
                }
            }
            continue;
        }
        if VOID.contains(&tag.name.as_str()) || tag.self_closing {
            out.push_str(tag.raw);
            continue;
        }
        if ENDED_BY_SAME.contains(&tag.name.as_str())
            && open.last().is_some_and(|(name, _)| *name == tag.name)
            && let Some((name, true)) = open.pop()
        {
            let _ = std::fmt::Write::write_fmt(&mut out, format_args!("</{name}>"));
        }
        let kept = open.len() < KEPT_DEPTH;
        if kept {
            out.push_str(tag.raw);
        }
        open.push((tag.name.clone(), kept));
        deepest = deepest.max(open.len());
        if RAW_TEXT.contains(&tag.name.as_str()) {
            let stop = raw_text_end(html, at, &tag.name);
            if kept {
                out.push_str(&html[at..stop]);
            }
            at = stop;
        }
    }
    if deepest < SUSPECT_DEPTH {
        return Cow::Borrowed(html);
    }
    Cow::Owned(out)
}

/// A page as a tree, the way a browser reads it.
pub fn parse(html: &str) -> Handle {
    let html = limit_depth(html);
    let sink = Sink {
        document: Node::new(Data::Document),
        unnamed: QualName::new(None, ns!(html), local_name!("")),
    };
    parse_document(sink, ParseOpts::default()).one(StrTendril::from(&*html))
}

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

/// A page as a tree, the way a browser reads it.
pub fn parse(html: &str) -> Handle {
    let sink = Sink {
        document: Node::new(Data::Document),
        unnamed: QualName::new(None, ns!(html), local_name!("")),
    };
    parse_document(sink, ParseOpts::default()).one(StrTendril::from(html))
}

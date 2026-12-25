//! Minimal XML tree built on quick-xml, for the zipped-XML formats (DOCX,
//! ODT) and XML ↔ JSON. Names keep their prefix (`w:p`), which is how those
//! formats are written in practice.

use std::collections::HashMap;

use quick_xml::Reader;
use quick_xml::events::Event;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Element {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Node>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Elem(Element),
    Text(String),
}

impl Element {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    pub fn elements(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(|n| match n {
            Node::Elem(e) => Some(e),
            Node::Text(_) => None,
        })
    }

    pub fn child(&self, name: &str) -> Option<&Element> {
        self.elements().find(|e| e.name == name)
    }

    /// Depth-first search for the first descendant with this name.
    pub fn find(&self, name: &str) -> Option<&Element> {
        for e in self.elements() {
            if e.name == name {
                return Some(e);
            }
            if let Some(found) = e.find(name) {
                return Some(found);
            }
        }
        None
    }

    /// All text content, concatenated.
    pub fn text(&self) -> String {
        let mut s = String::new();
        for n in &self.children {
            match n {
                Node::Text(t) => s.push_str(t),
                Node::Elem(e) => s.push_str(&e.text()),
            }
        }
        s
    }
}

fn predefined(name: &str) -> Option<char> {
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        _ => return None,
    })
}

fn char_reference(digits: &str) -> Option<char> {
    let code = match digits.strip_prefix(['x', 'X']) {
        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
        None => digits.parse().ok()?,
    };
    char::from_u32(code)
}

/// A tree this deep is no data file, and recursing through it would be
/// unsafe long before memory ran out.
const MAX_DEPTH: usize = 256;

/// Most text all entity references together may expand to.
const MAX_ENTITY_TEXT: usize = 1_000_000;

fn too_much_text() -> String {
    "This XML file uses entities that expand to far too much text, so it was not converted.".into()
}

/// The entities a document declares for itself, with a budget so that
/// nested ones cannot be multiplied into gigabytes.
#[derive(Default)]
struct Entities {
    declared: HashMap<String, String>,
    spent: usize,
}

impl Entities {
    fn spend(&mut self, length: usize) -> Result<(), String> {
        self.spent += length;
        if self.spent > MAX_ENTITY_TEXT {
            return Err(too_much_text());
        }
        Ok(())
    }

    /// What `&name;` stands for, or nothing when it is not a name this
    /// document knows.
    fn resolve(&mut self, name: &str) -> Result<Option<String>, String> {
        if let Some(digits) = name.strip_prefix('#') {
            return Ok(char_reference(digits).map(String::from));
        }
        if let Some(c) = predefined(name) {
            return Ok(Some(c.to_string()));
        }
        let Some(text) = self.declared.get(name).cloned() else {
            return Ok(None);
        };
        self.spend(text.len())?;
        Ok(Some(text))
    }

    /// Replace every known reference in `raw`; unknown ones stay as written.
    fn expand(&mut self, raw: &str) -> Result<String, String> {
        let mut out = String::with_capacity(raw.len());
        let mut rest = raw;
        while let Some(at) = rest.find('&') {
            out.push_str(&rest[..at]);
            rest = &rest[at..];
            let named = rest.find(';').filter(|end| *end <= 64);
            let resolved = match named {
                Some(end) => self.resolve(&rest[1..end])?.map(|text| (text, end)),
                None => None,
            };
            match resolved {
                Some((text, end)) => {
                    out.push_str(&text);
                    rest = &rest[end + 1..];
                }
                None => {
                    out.push('&');
                    rest = &rest[1..];
                }
            }
            if out.len() > MAX_ENTITY_TEXT + raw.len() {
                return Err(too_much_text());
            }
        }
        out.push_str(rest);
        Ok(out)
    }

    /// Read the internal `<!ENTITY name "value">` declarations of a DOCTYPE.
    /// Parameter and external entities are not followed.
    fn declare(&mut self, doctype: &str) -> Result<(), String> {
        let mut rest = doctype;
        while let Some(at) = rest.find("<!ENTITY") {
            rest = rest[at + "<!ENTITY".len()..].trim_start();
            if rest.starts_with('%') {
                continue;
            }
            let Some(name_end) = rest.find(char::is_whitespace) else {
                break;
            };
            let (name, after) = (&rest[..name_end], rest[name_end..].trim_start());
            let Some(quote) = after.chars().next().filter(|c| matches!(c, '"' | '\'')) else {
                continue;
            };
            let Some(close) = after[1..].find(quote) else {
                break;
            };
            if !self.declared.contains_key(name) {
                let value = self.expand(&after[1..=close])?;
                self.spend(value.len())?;
                self.declared.insert(name.to_string(), value);
            }
            rest = &after[close + 2..];
        }
        Ok(())
    }
}

fn not_valid(xml: &str, position: u64) -> String {
    let before =
        &xml.as_bytes()[..usize::try_from(position).map_or(xml.len(), |p| p.min(xml.len()))];
    let line = before.iter().filter(|b| **b == b'\n').count() + 1;
    format!("This isn’t valid XML: it goes wrong on line {line}.")
}

fn open_element(
    tag: &quick_xml::events::BytesStart,
    entities: &mut Entities,
    problem: impl Fn() -> String,
) -> Result<Element, String> {
    let name = String::from_utf8_lossy(tag.name().as_ref()).into_owned();
    let mut attrs = Vec::new();
    for attr in tag.attributes().with_checks(false) {
        let attr = attr.map_err(|_| problem())?;
        let key = String::from_utf8_lossy(attr.key.as_ref()).into_owned();
        let raw = String::from_utf8_lossy(&attr.value).replace("\r\n", " ");
        let value = entities.expand(&raw.replace(['\t', '\n', '\r'], " "))?;
        attrs.push((key, value));
    }
    Ok(Element {
        name,
        attrs,
        children: Vec::new(),
    })
}

/// Lenient: an element left open at the end of the text is closed for you.
/// The document readers (DOCX, ODT) use this.
pub fn parse(xml: &str) -> Result<Element, String> {
    parse_with(xml, false)
}

/// For data conversions, where a truncated file must not pass as a whole one.
/// An element written `<a></a>` also gets an empty text child, so that it can
/// be told from `<a/>`.
pub fn parse_strict(xml: &str) -> Result<Element, String> {
    parse_with(xml, true)
}

fn close_top(stack: &mut Vec<Element>) {
    let el = stack.pop().expect("checked");
    stack
        .last_mut()
        .expect("root")
        .children
        .push(Node::Elem(el));
}

fn parse_with(xml: &str, strict: bool) -> Result<Element, String> {
    let mut reader = Reader::from_str(xml);
    let mut stack: Vec<Element> = vec![Element::default()];
    let mut entities = Entities::default();

    let push_text = |stack: &mut Vec<Element>, text: &str| {
        let top = stack.last_mut().expect("root");
        if let Some(Node::Text(t)) = top.children.last_mut() {
            t.push_str(text);
        } else {
            top.children.push(Node::Text(text.to_string()));
        }
    };

    loop {
        let position = reader.buffer_position();
        let problem = || not_valid(xml, position);
        match reader.read_event().map_err(|_| problem())? {
            Event::Start(e) => {
                if stack.len() > MAX_DEPTH {
                    return Err(format!(
                        "This XML file is nested more than {MAX_DEPTH} levels deep, which is too many to convert."
                    ));
                }
                stack.push(open_element(&e, &mut entities, problem)?);
            }
            Event::Empty(e) => {
                let el = open_element(&e, &mut entities, problem)?;
                stack
                    .last_mut()
                    .expect("root")
                    .children
                    .push(Node::Elem(el));
            }
            Event::End(_) => {
                if stack.len() > 1 {
                    let top = stack.last_mut().expect("checked");
                    if strict && top.children.is_empty() {
                        top.children.push(Node::Text(String::new()));
                    }
                    close_top(&mut stack);
                }
            }
            Event::Text(t) => {
                let text = t.decode().map_err(|_| problem())?;
                push_text(&mut stack, &text);
            }
            Event::CData(t) => {
                let text = t.decode().map_err(|_| problem())?;
                push_text(&mut stack, &text);
            }
            Event::DocType(t) => {
                entities.declare(&t.decode().map_err(|_| problem())?)?;
            }
            Event::GeneralRef(r) => {
                let name = r.decode().map_err(|_| problem())?;
                let resolved = match r.resolve_char_ref() {
                    Ok(Some(c)) => Some(c.to_string()),
                    _ => entities.resolve(&name)?,
                };
                push_text(&mut stack, &resolved.unwrap_or_else(|| format!("&{name};")));
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if strict && stack.len() > 1 {
        let open = &stack[stack.len() - 1].name;
        return Err(format!(
            "This XML file ends before the <{open}> element is closed."
        ));
    }
    while stack.len() > 1 {
        close_top(&mut stack);
    }
    let root = stack.pop().expect("root");
    root.elements()
        .next()
        .cloned()
        .ok_or_else(|| "This XML file has no elements in it.".to_string())
}

pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

/// Text with the characters XML 1.0 cannot hold removed.
pub fn clean(s: &str) -> String {
    s.chars().filter(|c| is_xml_char(*c)).collect()
}

pub fn is_xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..)
}

/// An attribute value: parsers turn raw line breaks and tabs into spaces, so
/// these are written as references.
pub fn escape_attribute(s: &str) -> String {
    escape(s)
        .replace('\n', "&#10;")
        .replace('\t', "&#9;")
        .replace('\r', "&#13;")
}

/// Read one file out of a ZIP container (DOCX, ODT, XLSX…) as text.
pub fn zip_entry(input: &[u8], path: &str) -> Result<Option<String>, String> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(input))
        .map_err(|_| "This file is damaged, or isn\u{2019}t what its name says it is")?;
    let Ok(mut file) = zip.by_name(path) else {
        return Ok(None);
    };
    let mut s = String::new();
    std::io::Read::read_to_string(&mut file, &mut s)
        .map_err(|e| format!("Failed to read {path}: {e}"))?;
    Ok(Some(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_entities_and_attributes() {
        let root =
            parse(r#"<?xml version="1.0"?><a x="1 &amp; 2"><b>Caf&#233; &amp; co</b><c/></a>"#)
                .unwrap();
        assert_eq!(root.name, "a");
        assert_eq!(root.attr("x"), Some("1 & 2"));
        assert_eq!(root.child("b").unwrap().text(), "Café & co");
        assert!(root.child("c").is_some());
    }
}

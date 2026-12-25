//! Structured data: JSON, YAML, TOML and XML, all through `serde_json::Value`
//! (with key order preserved).

use serde_json::{Map, Number, Value};

use crate::io::{Input, Sink, all, only};
use crate::xml::{self, Element, Node};
use crate::{table, text};
use formats::{Code, Fault, Hop, Job, Note, Report, names};

pub fn run(inputs: Vec<Input>, hop: &Hop, _job: &Job, out: &mut dyn Sink) -> Result<Report, Fault> {
    let mut input = only(inputs)?;
    let data = all(&mut *input.data)?;
    let (from, to) = (hop.from.as_str(), hop.to.as_str());
    if matches!(from, "json" | "yaml" | "toml" | "xml")
        && matches!(to, "json" | "yaml" | "toml" | "xml")
    {
        let label = (from == "xml").then(|| text::declared(&data)).flatten();
        let (text, guess) = text::decode(&data, label.as_deref())?;
        let (value, kept) = read_noted(&text, from)?;
        let (made, lost) = write_noted(&value, to)?;
        out.file(&names::output(&input.name, to), made.as_bytes())?;
        return Ok(Report::from(
            guess
                .into_iter()
                .chain(kept)
                .chain(lost)
                .collect::<Vec<_>>(),
        ));
    }
    table::convert(&data, &input.name, from, to, out)
}

#[cfg(test)]
fn read(text: &str, from: &str) -> Result<Value, Fault> {
    read_noted(text, from).map(|(value, _)| value)
}

/// The value, and a note for anything the file said that JSON's model drops.
fn read_noted(text: &str, from: &str) -> Result<(Value, Vec<Note>), Fault> {
    let plain = |value| (value, Vec::new());
    match from {
        "json" => table::parse_json(text).map(plain),
        "yaml" => read_yaml(text),
        "toml" => {
            let v: toml::Value = toml::from_str(text).map_err(|e| format!("Invalid TOML: {e}"))?;
            Ok(plain(from_toml(v)))
        }
        "xml" => Ok(plain(from_xml(&xml::parse_strict(text)?))),
        _ => Err(format!("Unsupported data format: {from}").into()),
    }
}

#[cfg(test)]
fn write(value: &Value, to: &str) -> Result<String, Fault> {
    write_noted(value, to).map(|(text, _)| text)
}

/// The text, and a note for anything the target format could not carry.
fn write_noted(value: &Value, to: &str) -> Result<(String, Vec<Note>), Fault> {
    let mut notes = Vec::new();
    let mut out = match to {
        "json" => serde_json::to_string_pretty(value).map_err(|e| e.to_string())?,
        "yaml" => write_yaml(value),
        "toml" => write_toml(value, &mut notes)?,
        "xml" => write_xml(value, &mut notes),
        _ => return Err(format!("Unsupported data output: {to}").into()),
    };
    if !out.ends_with('\n') {
        out.push('\n');
    }
    Ok((out, notes))
}

// ── YAML ────────────────────────────────────────────────

fn read_yaml(text: &str) -> Result<(Value, Vec<Note>), Fault> {
    use serde::Deserialize;
    let mut docs = Vec::new();
    let mut dropped = Vec::new();
    let merges = has_merge_key(text);
    for doc in serde_yaml_ng::Deserializer::from_str(text) {
        let mut v =
            serde_yaml_ng::Value::deserialize(doc).map_err(|e| format!("Invalid YAML: {e}"))?;
        if merges {
            v.apply_merge().map_err(|_| {
                "This YAML file has a merge key (<<) that doesn’t point to a mapping.".to_string()
            })?;
        }
        docs.push(from_yaml(v, &mut dropped));
    }
    let value = match docs.len() {
        0 => Value::Null,
        1 => docs.pop().expect("one"),
        // A multi-document stream becomes an array of documents.
        _ => Value::Array(docs),
    };
    dropped.extend(standard_tags(text));
    let notes = if dropped.is_empty() {
        Vec::new()
    } else {
        vec![Note::of(Code::YamlTagsDropped, dropped.len(), dropped)]
    };
    Ok((value, notes))
}

/// The tags CloudFormation writes in short form, which stand for a key.
const FUNCTIONS: [&str; 18] = [
    "And",
    "Base64",
    "Cidr",
    "Equals",
    "FindInMap",
    "GetAtt",
    "GetAZs",
    "If",
    "ImportValue",
    "Join",
    "Length",
    "Not",
    "Or",
    "Select",
    "Split",
    "Sub",
    "ToJsonString",
    "Transform",
];

/// A CloudFormation short tag as the JSON form of the same call, or `None`
/// for any other tag.
fn cloudformation(tag: &str, value: &Value) -> Option<Value> {
    let name = tag.strip_prefix('!')?;
    let key = match name {
        "Ref" | "Condition" => name.to_string(),
        _ if FUNCTIONS.contains(&name) => format!("Fn::{name}"),
        _ => return None,
    };
    let inner = match (name, value) {
        ("GetAtt", Value::String(s)) => {
            Value::Array(s.splitn(2, '.').map(|p| Value::String(p.into())).collect())
        }
        _ => value.clone(),
    };
    Some(Value::Object(Map::from_iter([(key, inner)])))
}

/// A merge key is `<<` written plain. A quoted `"<<"` is an ordinary key,
/// which the reader cannot tell apart once it has read it.
fn has_merge_key(text: &str) -> bool {
    text.match_indices("<<").any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + 2..].trim_start_matches([' ', '\t']);
        before.is_none_or(|c| c.is_whitespace() || c == '{' || c == ',') && after.starts_with(':')
    })
}

/// Tags of YAML's own that the reader hands over as plain values, though they
/// say the value is binary data or a set: found in the text, outside quotes.
fn standard_tags(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    for line in text.lines() {
        for (at, _) in line.match_indices("!!") {
            let before = &line[..at];
            let word: String = line[at + 2..]
                .chars()
                .take_while(char::is_ascii_alphabetic)
                .collect();
            let quoted = |q: char| before.matches(q).count() % 2 == 1;
            let starts_token =
                at == 0 || before.ends_with(|c: char| c.is_whitespace() || c == '[' || c == ',');
            if starts_token
                && !quoted('"')
                && !quoted('\'')
                && ["binary", "set", "omap", "pairs"].contains(&word.as_str())
            {
                found.push(format!("!!{word}"));
            }
        }
    }
    found
}

fn from_yaml(v: serde_yaml_ng::Value, dropped: &mut Vec<String>) -> Value {
    use serde_yaml_ng::Value as Y;
    match v {
        Y::Null => Value::Null,
        Y::Bool(b) => Value::Bool(b),
        Y::Number(n) => {
            if let Some(i) = n.as_i64() {
                Value::from(i)
            } else if let Some(u) = n.as_u64() {
                Value::from(u)
            } else {
                let f = n.as_f64().unwrap_or(f64::NAN);
                Number::from_f64(f)
                    .map(Value::Number)
                    .unwrap_or_else(|| Value::String(n.to_string()))
            }
        }
        Y::String(s) => Value::String(s),
        Y::Sequence(seq) => Value::Array(seq.into_iter().map(|x| from_yaml(x, dropped)).collect()),
        Y::Mapping(m) => {
            let mut out = Map::new();
            for (k, v) in m {
                let key = match from_yaml(k, dropped) {
                    Value::String(s) => s,
                    Value::Null => "null".to_string(),
                    other => other.to_string(),
                };
                out.insert(key, from_yaml(v, dropped));
            }
            Value::Object(out)
        }
        Y::Tagged(t) => {
            let tag = t.tag.to_string();
            let value = from_yaml(t.value, dropped);
            cloudformation(&tag, &value).unwrap_or_else(|| {
                dropped.push(tag);
                value
            })
        }
    }
}

const YAML_WORDS: [&str; 9] = ["y", "n", "yes", "no", "on", "off", "true", "false", "null"];

/// Plain text that every YAML reader takes as a string: it starts with a
/// letter, so it is no number, date, time, `=` or `<<`, and is no word YAML
/// 1.1 turns into a boolean or null.
fn is_plain_yaml(text: &str) -> bool {
    text.chars().next().is_some_and(char::is_alphabetic)
        && text
            .chars()
            .all(|c| c.is_alphanumeric() || " _-./,@()+:=?&%".contains(c))
        && !text.ends_with([' ', ':'])
        && !text.contains(": ")
        && !YAML_WORDS.contains(&text.to_lowercase().as_str())
}

fn yaml_text(text: &str) -> String {
    if is_plain_yaml(text) {
        text.to_string()
    } else {
        serde_json::to_string(text).expect("a string is JSON")
    }
}

/// Integers and decimals as written; exponents as a decimal with a point,
/// which is the only exponent form YAML 1.1 reads as a number.
fn yaml_number(n: &Number) -> String {
    let token = n.to_string();
    let plain = token.trim_start_matches('-');
    if plain.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return token;
    }
    match n.as_f64().filter(|f| f.is_finite()) {
        Some(f) if f.fract() == 0.0 => format!("{f:.1}"),
        Some(f) => f.to_string(),
        None => yaml_text(&token),
    }
}

fn yaml_scalar(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => yaml_number(n),
        Value::String(s) => yaml_text(s),
        Value::Array(_) => "[]".into(),
        Value::Object(_) => "{}".into(),
    }
}

fn is_yaml_block(v: &Value) -> bool {
    match v {
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
        _ => false,
    }
}

fn write_yaml(value: &Value) -> String {
    let mut out = String::new();
    write_yaml_block(&mut out, value, 0);
    out
}

fn write_yaml_block(out: &mut String, value: &Value, indent: usize) {
    let pad = " ".repeat(indent);
    match value {
        Value::Object(o) if !o.is_empty() => {
            for (key, v) in o {
                out.push_str(&format!("{pad}{}:", yaml_text(key)));
                write_yaml_value(out, v, indent + 2);
            }
        }
        Value::Array(a) if !a.is_empty() => {
            for item in a {
                out.push_str(&format!("{pad}-"));
                write_yaml_item(out, item, indent + 2);
            }
        }
        scalar => {
            out.push_str(&format!("{pad}{}\n", yaml_scalar(scalar)));
        }
    }
}

fn write_yaml_value(out: &mut String, value: &Value, indent: usize) {
    if is_yaml_block(value) {
        out.push('\n');
        write_yaml_block(out, value, indent);
    } else {
        out.push_str(&format!(" {}\n", yaml_scalar(value)));
    }
}

/// A sequence item starts on the dash's own line.
fn write_yaml_item(out: &mut String, value: &Value, indent: usize) {
    if is_yaml_block(value) {
        let mut nested = String::new();
        write_yaml_block(&mut nested, value, indent);
        out.push(' ');
        out.push_str(nested.trim_start_matches(' '));
    } else {
        out.push_str(&format!(" {}\n", yaml_scalar(value)));
    }
}

// ── TOML ────────────────────────────────────────────────

fn from_toml(v: toml::Value) -> Value {
    match v {
        toml::Value::String(s) => Value::String(s),
        toml::Value::Integer(i) => Value::from(i),
        toml::Value::Float(f) => Number::from_f64(f)
            .map(Value::Number)
            .unwrap_or_else(|| Value::String(f.to_string())),
        toml::Value::Boolean(b) => Value::Bool(b),
        toml::Value::Datetime(d) => Value::String(d.to_string()),
        toml::Value::Array(a) => Value::Array(a.into_iter().map(from_toml).collect()),
        toml::Value::Table(t) => {
            Value::Object(t.into_iter().map(|(k, v)| (k, from_toml(v))).collect())
        }
    }
}

/// What TOML could not hold of a value.
#[derive(Default)]
struct TomlLoss {
    /// Numbers a TOML integer or float cannot hold exactly are written as
    /// text.
    inexact: bool,
    /// TOML has no null, so those keys are left out.
    nulls: Vec<String>,
}

fn to_toml(v: &Value, name: &str, lost: &mut TomlLoss) -> Option<toml::Value> {
    Some(match v {
        Value::Null => {
            lost.nulls.push(name.to_string());
            return None;
        }
        Value::Bool(b) => toml::Value::Boolean(*b),
        Value::Number(n) => {
            let token = n.to_string();
            if let Ok(i) = token.parse::<i64>() {
                toml::Value::Integer(i)
            } else if let Some(f) = table::exact_float(&token) {
                toml::Value::Float(f)
            } else {
                lost.inexact = true;
                toml::Value::String(token)
            }
        }
        Value::String(s) => toml::Value::String(s.clone()),
        Value::Array(a) => {
            toml::Value::Array(a.iter().filter_map(|x| to_toml(x, name, lost)).collect())
        }
        Value::Object(o) => toml::Value::Table(
            o.iter()
                .filter_map(|(k, v)| to_toml(v, k, lost).map(|v| (k.clone(), v)))
                .collect(),
        ),
    })
}

fn write_toml(value: &Value, notes: &mut Vec<Note>) -> Result<String, Fault> {
    let mut lost = TomlLoss::default();
    let cleaned = to_toml(value, "", &mut lost).unwrap_or(toml::Value::Table(toml::Table::new()));
    // TOML documents are tables; wrap anything else.
    let root = match cleaned {
        toml::Value::Table(_) => cleaned,
        other => {
            notes.push(Note::about(
                Code::ShapeChanged,
                "the whole file, put under “items”",
            ));
            toml::Value::Table([("items".to_string(), other)].into_iter().collect())
        }
    };
    if lost.inexact {
        notes.push(Note::new(Code::DigitsAsText));
    }
    if !lost.nulls.is_empty() {
        notes.push(Note::of(Code::NullsDropped, lost.nulls.len(), lost.nulls));
    }
    toml::to_string_pretty(&root).map_err(|e| format!("Cannot express as TOML: {e}").into())
}

// ── XML ─────────────────────────────────────────────────
//
// Mapping (the common "xml2js" convention): an element becomes an object,
// attributes are `@name` keys, mixed text is `#text`, repeated children become
// arrays, and an element with only text becomes a string.

fn from_xml(root: &Element) -> Value {
    let mut m = Map::new();
    m.insert(root.name.clone(), element_value(root));
    Value::Object(m)
}

fn attributes(el: &Element) -> Map<String, Value> {
    el.attrs
        .iter()
        .map(|(k, v)| (format!("@{k}"), Value::String(v.clone())))
        .collect()
}

fn has_text(el: &Element) -> bool {
    el.children
        .iter()
        .any(|n| matches!(n, Node::Text(t) if !t.trim().is_empty()))
}

/// Text and elements side by side: the pieces in the order they are read,
/// text as strings and each element as a one-key object.
fn mixed_content(el: &Element) -> Value {
    let last = el.children.len() - 1;
    let pieces = el
        .children
        .iter()
        .enumerate()
        .filter_map(|(i, node)| match node {
            Node::Text(t) => {
                let t = if i == 0 { t.trim_start() } else { t };
                let t = if i == last { t.trim_end() } else { t };
                (!t.is_empty()).then(|| Value::String(t.to_string()))
            }
            Node::Elem(child) => {
                let mut one = Map::new();
                one.insert(child.name.clone(), element_value(child));
                Some(Value::Object(one))
            }
        });
    let mut m = attributes(el);
    m.insert("#content".into(), Value::Array(pieces.collect()));
    Value::Object(m)
}

fn element_value(el: &Element) -> Value {
    let has_children = el.elements().next().is_some();
    if has_children && has_text(el) {
        return mixed_content(el);
    }
    let text: String = el
        .children
        .iter()
        .filter_map(|n| match n {
            Node::Text(t) => Some(t.as_str()),
            Node::Elem(_) => None,
        })
        .collect();
    let text = text.trim();
    if el.attrs.is_empty() && !has_children {
        return if el.children.is_empty() {
            Value::Null
        } else {
            Value::String(text.to_string())
        };
    }
    let mut m = attributes(el);
    for child in el.elements() {
        let v = element_value(child);
        match m.get_mut(&child.name) {
            Some(Value::Array(a)) => a.push(v),
            Some(existing) => {
                let prev = existing.take();
                *existing = Value::Array(vec![prev, v]);
            }
            None => {
                m.insert(child.name.clone(), v);
            }
        }
    }
    if !text.is_empty() {
        m.insert("#text".into(), Value::String(text.to_string()));
    }
    Value::Object(m)
}

/// A valid XML name for a key: other characters become `_`.
fn xml_name(key: &str) -> String {
    let mut s: String = key
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ':') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if s.is_empty() || !s.starts_with(|c: char| c.is_alphabetic() || c == '_') {
        s.insert(0, '_');
    }
    s
}

/// One valid, different name per key: a second `first_name` becomes
/// `first_name_2`.
fn unique_names<'a>(keys: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut taken: Vec<String> = Vec::new();
    for key in keys {
        let base = xml_name(key);
        let mut name = base.clone();
        let mut n = 2;
        while taken.contains(&name) {
            name = format!("{base}_{n}");
            n += 1;
        }
        taken.push(name);
    }
    taken
}

fn scalar_text(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn is_markup_key(key: &str) -> bool {
    key.starts_with('@') || key == "#text" || key == "#content"
}

fn has_invalid_xml_char(v: &Value) -> bool {
    let bad = |s: &str| s.chars().any(|c| !xml::is_xml_char(c));
    match v {
        Value::String(s) => bad(s),
        Value::Array(a) => a.iter().any(has_invalid_xml_char),
        Value::Object(o) => o.iter().any(|(k, v)| bad(k) || has_invalid_xml_char(v)),
        _ => false,
    }
}

/// Where an element goes: on its own indented lines, or inline within text.
#[derive(Clone, Copy)]
enum Layout {
    Lines(usize),
    Inline,
}

impl Layout {
    fn pad(self) -> String {
        match self {
            Layout::Lines(depth) => "  ".repeat(depth),
            Layout::Inline => String::new(),
        }
    }

    fn end(self) -> &'static str {
        match self {
            Layout::Lines(_) => "\n",
            Layout::Inline => "",
        }
    }

    fn deeper(self) -> Layout {
        match self {
            Layout::Lines(depth) => Layout::Lines(depth + 1),
            Layout::Inline => Layout::Inline,
        }
    }
}

struct XmlWriter {
    out: String,
    prefixes: Vec<String>,
}

impl XmlWriter {
    /// A prefix nothing declares would make the file unreadable, so it
    /// becomes part of the name.
    fn qualified(&self, name: &str) -> String {
        match name.split_once(':') {
            Some((prefix, local)) => {
                let known =
                    matches!(prefix, "xml" | "xmlns") || self.prefixes.iter().any(|p| p == prefix);
                let separator = if known { ':' } else { '_' };
                format!("{prefix}{separator}{}", local.replace(':', "_"))
            }
            None => name.to_string(),
        }
    }

    /// The `name` attribute says what a key was before it became a name.
    fn original_attribute(original: Option<&str>) -> String {
        original.map_or_else(String::new, |key| {
            format!(" name=\"{}\"", xml::escape_attribute(&xml::clean(key)))
        })
    }

    /// `<a/>` has no text at all; `<a></a>` has an empty string.
    fn leaf(&mut self, name: &str, original: Option<&str>, text: Option<&str>, layout: Layout) {
        let (pad, end) = (layout.pad(), layout.end());
        let name = self.qualified(name);
        let attr = Self::original_attribute(original);
        match text {
            None => self.out.push_str(&format!("{pad}<{name}{attr}/>{end}")),
            Some(text) => {
                let text = xml::escape(&xml::clean(text));
                self.out
                    .push_str(&format!("{pad}<{name}{attr}>{text}</{name}>{end}"));
            }
        }
    }

    /// An array inside an array: its items go in `<item>` elements.
    fn list(&mut self, name: &str, original: Option<&str>, items: &[Value], layout: Layout) {
        if items.is_empty() {
            return self.leaf(name, original, None, layout);
        }
        let (pad, end) = (layout.pad(), layout.end());
        let qualified = self.qualified(name);
        let attr = Self::original_attribute(original);
        self.out.push_str(&format!("{pad}<{qualified}{attr}>{end}"));
        for item in items {
            self.element("item", None, item, layout.deeper());
        }
        self.out.push_str(&format!("{pad}</{qualified}>{end}"));
    }

    fn array_item(&mut self, name: &str, original: Option<&str>, item: &Value, layout: Layout) {
        match item {
            Value::Array(inner) => self.list(name, original, inner, layout),
            _ => self.element(name, original, item, layout),
        }
    }

    fn element(&mut self, name: &str, original: Option<&str>, v: &Value, layout: Layout) {
        match v {
            Value::Array(items) if items.is_empty() => self.leaf(name, original, None, layout),
            Value::Array(items) => {
                for item in items {
                    self.array_item(name, original, item, layout);
                }
            }
            Value::Object(o) => self.object(name, original, o, layout),
            Value::Null => self.leaf(name, original, None, layout),
            scalar => self.leaf(name, original, Some(&scalar_text(scalar)), layout),
        }
    }

    fn object(
        &mut self,
        name: &str,
        original: Option<&str>,
        o: &Map<String, Value>,
        layout: Layout,
    ) {
        let declared = self.prefixes.len();
        self.prefixes.extend(
            o.keys()
                .filter_map(|k| k.strip_prefix("@xmlns:"))
                .map(str::to_string),
        );
        let attr_keys: Vec<&String> = o.keys().filter(|k| k.starts_with('@')).collect();
        let attr_names = unique_names(attr_keys.iter().map(|k| &k[1..]));
        let mut attrs = Self::original_attribute(original.filter(|_| !o.contains_key("@name")));
        for (key, attr_name) in attr_keys.iter().zip(attr_names) {
            attrs.push_str(&format!(
                " {}=\"{}\"",
                self.qualified(&attr_name),
                xml::escape_attribute(&xml::clean(&scalar_text(&o[*key])))
            ));
        }
        let (pad, end) = (layout.pad(), layout.end());
        let qualified = self.qualified(name);
        let text = o.get("#text").map(scalar_text);
        let child_keys: Vec<&String> = o.keys().filter(|k| !is_markup_key(k)).collect();
        if let Some(Value::Array(pieces)) = o.get("#content") {
            self.out.push_str(&format!("{pad}<{qualified}{attrs}>"));
            for piece in pieces {
                self.piece(piece);
            }
            self.out.push_str(&format!("</{qualified}>{end}"));
        } else if child_keys.is_empty() {
            match text {
                Some(t) => {
                    let t = xml::escape(&xml::clean(&t));
                    self.out
                        .push_str(&format!("{pad}<{qualified}{attrs}>{t}</{qualified}>{end}"));
                }
                None => self
                    .out
                    .push_str(&format!("{pad}<{qualified}{attrs}/>{end}")),
            }
        } else {
            self.out
                .push_str(&format!("{pad}<{qualified}{attrs}>{end}"));
            if let Some(t) = text {
                let t = xml::escape(&xml::clean(&t));
                self.out
                    .push_str(&format!("{}{t}{end}", layout.deeper().pad()));
            }
            let names = unique_names(child_keys.iter().map(|k| k.as_str()));
            for (key, child_name) in child_keys.iter().zip(names) {
                let original = (child_name != **key).then_some(key.as_str());
                self.element(&child_name, original, &o[*key], layout.deeper());
            }
            self.out.push_str(&format!("{pad}</{qualified}>{end}"));
        }
        self.prefixes.truncate(declared);
    }

    /// One piece of mixed content: text, or a one-key object for an element.
    fn piece(&mut self, piece: &Value) {
        match piece {
            Value::Object(one) if one.len() == 1 => {
                let (key, v) = one.iter().next().expect("one");
                let name = xml_name(key);
                let original = (name != *key).then_some(key.as_str());
                self.element(&name, original, v, Layout::Inline);
            }
            other => self
                .out
                .push_str(&xml::escape(&xml::clean(&scalar_text(other)))),
        }
    }
}

/// Where writing a value as XML changes what it says, found by walking it as
/// the writer will: names that had to change, and shapes XML has no way to
/// tell apart on the way back.
#[derive(Default)]
struct XmlLoss {
    renamed: Vec<String>,
    shape: Vec<String>,
    prefixes: Vec<String>,
}

impl XmlLoss {
    fn name(&mut self, key: &str) {
        let prefix_unknown = key.split_once(':').is_some_and(|(prefix, _)| {
            !matches!(prefix, "xml" | "xmlns") && !self.prefixes.iter().any(|p| p == prefix)
        });
        if prefix_unknown || xml_name(key) != key {
            self.renamed.push(key.to_string());
        }
    }

    fn names<'a>(&mut self, keys: impl Iterator<Item = &'a str> + Clone) {
        let given: Vec<String> = unique_names(keys.clone());
        for (key, name) in keys.zip(given) {
            if name != xml_name(key) {
                self.renamed.push(key.to_string());
            }
            self.name(key);
        }
    }

    fn element(&mut self, key: &str, v: &Value) {
        match v {
            Value::Array(items) if items.len() < 2 => self.shape.push(key.to_string()),
            Value::Array(items) => {
                for item in items {
                    match item {
                        Value::Array(_) => self.shape.push(key.to_string()),
                        other => self.element(key, other),
                    }
                }
            }
            Value::Object(o) => self.object(key, o),
            Value::String(s) if s.trim() != s || s.contains('\r') => {
                self.shape.push(key.to_string());
            }
            _ => {}
        }
    }

    fn object(&mut self, key: &str, o: &Map<String, Value>) {
        if o.is_empty() {
            self.shape.push(key.to_string());
        }
        let declared = self.prefixes.len();
        self.prefixes.extend(
            o.keys()
                .filter_map(|k| k.strip_prefix("@xmlns:"))
                .map(str::to_string),
        );
        let attributes = o.keys().filter(|k| k.starts_with('@')).map(|k| &k[1..]);
        self.names(attributes);
        let only_attributes = o.keys().any(|k| k.starts_with('@'))
            && o.keys().all(|k| k == "#text" || k.starts_with('@'));
        for (k, v) in o {
            let plain_text = match v {
                Value::String(s) => !s.is_empty() && s.trim() == s && !s.contains('\r'),
                Value::Bool(_) | Value::Number(_) => true,
                _ => false,
            };
            let bad_attribute =
                k.starts_with('@') && matches!(v, Value::Null | Value::Array(_) | Value::Object(_));
            let bad_text = k == "#text" && !(plain_text && only_attributes);
            if bad_attribute || bad_text {
                self.shape.push(k.clone());
            } else if k == "#content" {
                let Value::Array(pieces) = v else {
                    self.shape.push(k.clone());
                    continue;
                };
                for piece in pieces {
                    if let Value::Object(one) = piece {
                        for (name, inner) in one {
                            self.name(name);
                            self.element(name, inner);
                        }
                    }
                }
            }
        }
        let children: Vec<&str> = o
            .keys()
            .filter(|k| !is_markup_key(k))
            .map(String::as_str)
            .collect();
        self.names(children.iter().copied());
        for child in children {
            self.element(child, &o[child]);
        }
        self.prefixes.truncate(declared);
    }
}

fn xml_notes(value: &Value, notes: &mut Vec<Note>) {
    let mut loss = XmlLoss::default();
    match value {
        Value::Object(o) if o.len() == 1 && !o.values().next().is_some_and(Value::is_array) => {
            let (key, v) = o.iter().next().expect("one");
            loss.name(key);
            loss.element(key, v);
        }
        Value::Object(o) => loss.object("root", o),
        other => {
            loss.shape.push("the top level".into());
            match other {
                Value::Array(items) => {
                    for item in items {
                        loss.element("item", item);
                    }
                }
                other => loss.element("root", other),
            }
        }
    }
    if !loss.renamed.is_empty() {
        notes.push(Note::of(
            Code::KeysRenamed,
            loss.renamed.len(),
            loss.renamed,
        ));
    }
    if !loss.shape.is_empty() {
        notes.push(Note::of(Code::ShapeChanged, loss.shape.len(), loss.shape));
    }
}

fn write_xml(value: &Value, notes: &mut Vec<Note>) -> String {
    if has_invalid_xml_char(value) {
        notes.push(Note::new(Code::CharactersDropped));
    }
    xml_notes(value, notes);
    let mut writer = XmlWriter {
        out: String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n"),
        prefixes: Vec::new(),
    };
    let top = Layout::Lines(0);
    match value {
        // A single top-level key names the root element.
        Value::Object(o) if o.len() == 1 && !o.values().next().is_some_and(Value::is_array) => {
            let (key, v) = o.iter().next().expect("one");
            let name = xml_name(key);
            writer.element(&name, (name != *key).then_some(key.as_str()), v, top);
        }
        Value::Array(items) if items.is_empty() => writer.leaf("root", None, None, top),
        Value::Array(items) => {
            writer.out.push_str("<root>\n");
            for item in items {
                writer.array_item("item", None, item, Layout::Lines(1));
            }
            writer.out.push_str("</root>\n");
        }
        other => writer.element("root", None, other, top),
    }
    writer.out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_yaml_roundtrips_through_json() {
        let yaml = "a:\n  b: [1, 2]\n  c: \"007\"\nd: true\n";
        let v = read(yaml, "yaml").unwrap();
        assert_eq!(v["a"]["b"][1], 2);
        assert_eq!(v["a"]["c"], "007");
        let back = read(&write(&v, "yaml").unwrap(), "yaml").unwrap();
        assert_eq!(back, v);
    }

    #[test]
    fn yaml_quotes_ambiguous_strings() {
        let v: Value = serde_json::json!({"s": "true", "n": "1.0", "c": "a: b # c"});
        let yaml = write(&v, "yaml").unwrap();
        assert_eq!(read(&yaml, "yaml").unwrap(), v);
    }

    #[test]
    fn toml_arrays_of_tables() {
        let v: Value =
            serde_json::json!({"t": "x", "servers": [{"host": "a"}, {"host": "b"}], "n": null});
        let toml = write(&v, "toml").unwrap();
        assert!(toml.contains("[[servers]]"));
        let back = read(&toml, "toml").unwrap();
        assert_eq!(back["servers"][1]["host"], "b");
        assert!(back.get("n").is_none());
    }

    #[test]
    fn xml_json_roundtrip() {
        let x =
            r#"<config version="3"><title>Hi &amp; bye</title><tag>a</tag><tag>b</tag></config>"#;
        let v = read(x, "xml").unwrap();
        assert_eq!(v["config"]["@version"], "3");
        assert_eq!(v["config"]["tag"][1], "b");
        let back = read(&write(&v, "xml").unwrap(), "xml").unwrap();
        assert_eq!(back, v);
    }
}

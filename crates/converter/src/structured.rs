//! Structured data: JSON, YAML, TOML and XML, all through `serde_json::Value`
//! (with key order preserved).

use serde_json::{Map, Number, Value};

use crate::xml::{self, Element, Node};
use crate::{Output, table, text_in};

pub fn convert(input: &[u8], from: &str, to: &str) -> Result<Output, String> {
    let label = (from == "xml").then(|| text_in::declared(input)).flatten();
    let (text, note) = text_in::decode(input, label.as_deref())?;
    let (data, lost) = write_noted(&read(&text, from)?, to)?;
    Ok(Output::from(data.into_bytes())
        .notes(Vec::from_iter(note))
        .notes(lost))
}

fn read(text: &str, from: &str) -> Result<Value, String> {
    match from {
        "json" => serde_json::from_str(text).map_err(|e| format!("Invalid JSON: {e}")),
        "yaml" => read_yaml(text),
        "toml" => {
            let v: toml::Value = toml::from_str(text).map_err(|e| format!("Invalid TOML: {e}"))?;
            Ok(from_toml(v))
        }
        "xml" => Ok(from_xml(&xml::parse(text)?)),
        _ => Err(format!("Unsupported data format: {from}")),
    }
}

#[cfg(test)]
fn write(value: &Value, to: &str) -> Result<String, String> {
    write_noted(value, to).map(|(text, _)| text)
}

/// The text, and a note for anything the target format could not carry.
fn write_noted(value: &Value, to: &str) -> Result<(String, Vec<String>), String> {
    let mut notes = Vec::new();
    let mut out = match to {
        "json" => serde_json::to_string_pretty(value).map_err(|e| e.to_string())?,
        "yaml" => write_yaml(value),
        "toml" => write_toml(value, &mut notes)?,
        "xml" => write_xml(value),
        _ => return Err(format!("Unsupported data output: {to}")),
    };
    if !out.ends_with('\n') {
        out.push('\n');
    }
    Ok((out, notes))
}

// ── YAML ────────────────────────────────────────────────

fn read_yaml(text: &str) -> Result<Value, String> {
    use serde::Deserialize;
    let mut docs = Vec::new();
    for doc in serde_yaml_ng::Deserializer::from_str(text) {
        let mut v =
            serde_yaml_ng::Value::deserialize(doc).map_err(|e| format!("Invalid YAML: {e}"))?;
        v.apply_merge().map_err(|_| {
            "This YAML file has a merge key (<<) that doesn’t point to a mapping.".to_string()
        })?;
        docs.push(from_yaml(v));
    }
    Ok(match docs.len() {
        0 => Value::Null,
        1 => docs.pop().expect("one"),
        // A multi-document stream becomes an array of documents.
        _ => Value::Array(docs),
    })
}

fn from_yaml(v: serde_yaml_ng::Value) -> Value {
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
        Y::Sequence(seq) => Value::Array(seq.into_iter().map(from_yaml).collect()),
        Y::Mapping(m) => {
            let mut out = Map::new();
            for (k, v) in m {
                let key = match from_yaml(k) {
                    Value::String(s) => s,
                    Value::Null => "null".to_string(),
                    other => other.to_string(),
                };
                out.insert(key, from_yaml(v));
            }
            Value::Object(out)
        }
        Y::Tagged(t) => from_yaml(t.value),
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

/// TOML has no null, so null values are left out. Numbers a TOML integer or
/// float cannot hold exactly are written as text, and `inexact` says so.
fn to_toml(v: &Value, inexact: &mut bool) -> Option<toml::Value> {
    Some(match v {
        Value::Null => return None,
        Value::Bool(b) => toml::Value::Boolean(*b),
        Value::Number(n) => {
            let token = n.to_string();
            if let Ok(i) = token.parse::<i64>() {
                toml::Value::Integer(i)
            } else if let Some(f) = table::exact_float(&token) {
                toml::Value::Float(f)
            } else {
                *inexact = true;
                toml::Value::String(token)
            }
        }
        Value::String(s) => toml::Value::String(s.clone()),
        Value::Array(a) => {
            toml::Value::Array(a.iter().filter_map(|x| to_toml(x, inexact)).collect())
        }
        Value::Object(o) => toml::Value::Table(
            o.iter()
                .filter_map(|(k, v)| to_toml(v, inexact).map(|v| (k.clone(), v)))
                .collect(),
        ),
    })
}

fn write_toml(value: &Value, notes: &mut Vec<String>) -> Result<String, String> {
    let mut inexact = false;
    let cleaned = to_toml(value, &mut inexact).unwrap_or(toml::Value::Table(toml::Table::new()));
    // TOML documents are tables; wrap anything else.
    let root = match cleaned {
        toml::Value::Table(_) => cleaned,
        other => toml::Value::Table([("items".to_string(), other)].into_iter().collect()),
    };
    if inexact {
        notes.push(
            "Some numbers were too large or too precise for TOML, so they were written as text."
                .into(),
        );
    }
    toml::to_string_pretty(&root).map_err(|e| format!("Cannot express as TOML: {e}"))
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

fn element_value(el: &Element) -> Value {
    let text: String = el
        .children
        .iter()
        .filter_map(|n| match n {
            Node::Text(t) => Some(t.as_str()),
            Node::Elem(_) => None,
        })
        .collect();
    let text = text.trim();
    let has_children = el.elements().next().is_some();
    if el.attrs.is_empty() && !has_children {
        return Value::String(text.to_string());
    }
    let mut m = Map::new();
    for (k, v) in &el.attrs {
        if k.starts_with("xmlns") {
            continue;
        }
        m.insert(format!("@{k}"), Value::String(v.clone()));
    }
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

fn scalar_text(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn write_element(out: &mut String, name: &str, v: &Value, depth: usize) {
    let pad = "  ".repeat(depth);
    let name = xml_name(name);
    match v {
        Value::Array(items) => {
            for item in items {
                write_element(out, &name, item, depth);
            }
        }
        Value::Object(o) => {
            let mut attrs = String::new();
            let mut text = None;
            let mut children = Vec::new();
            for (k, v) in o {
                if let Some(a) = k.strip_prefix('@') {
                    attrs.push_str(&format!(
                        " {}=\"{}\"",
                        xml_name(a),
                        xml::escape(&scalar_text(v))
                    ));
                } else if k == "#text" {
                    text = Some(scalar_text(v));
                } else {
                    children.push((k, v));
                }
            }
            if children.is_empty() {
                match text {
                    Some(t) => out.push_str(&format!(
                        "{pad}<{name}{attrs}>{}</{name}>\n",
                        xml::escape(&t)
                    )),
                    None => out.push_str(&format!("{pad}<{name}{attrs}/>\n")),
                }
            } else {
                out.push_str(&format!("{pad}<{name}{attrs}>\n"));
                if let Some(t) = text {
                    out.push_str(&format!("{pad}  {}\n", xml::escape(&t)));
                }
                for (k, v) in children {
                    write_element(out, k, v, depth + 1);
                }
                out.push_str(&format!("{pad}</{name}>\n"));
            }
        }
        scalar => {
            let t = scalar_text(scalar);
            if t.is_empty() {
                out.push_str(&format!("{pad}<{name}/>\n"));
            } else {
                out.push_str(&format!("{pad}<{name}>{}</{name}>\n", xml::escape(&t)));
            }
        }
    }
}

fn write_xml(value: &Value) -> String {
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    match value {
        // A single top-level key names the root element.
        Value::Object(o) if o.len() == 1 && !o.values().next().is_some_and(Value::is_array) => {
            let (k, v) = o.iter().next().expect("one");
            write_element(&mut out, k, v, 0);
        }
        Value::Array(items) => {
            out.push_str("<root>\n");
            for item in items {
                write_element(&mut out, "item", item, 1);
            }
            out.push_str("</root>\n");
        }
        other => write_element(&mut out, "root", other, 0),
    }
    out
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

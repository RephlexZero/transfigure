//! JSON records: an array of objects is a table, nested keys become dotted
//! column names.

use serde_json::{Map, Value as Json};

use formats::{Code, Fault, Note};

use super::model::{Cell, Sheet, Value, Workbook};
use super::show::{exact_float, float_text, plain, shown};
use crate::text;

/// A JSON number as a cell: its digits are kept as text whenever a number
/// cell would change them.
fn number_cell(token: &str) -> Cell {
    if token.bytes().all(|b| b.is_ascii_digit() || b == b'-') {
        return token
            .parse()
            .map_or_else(|_| Cell::text(token), |n| Cell::of(Value::Int(n)));
    }
    exact_float(token).map_or_else(|| Cell::text(token), |f| Cell::of(Value::Number(f)))
}

/// A list of plain values reads as `a; b`, unless an item holds a `;` itself
/// and the list could not be told from another.
fn list_cell(items: &[Json]) -> Cell {
    let flat = items.iter().all(|x| !x.is_object() && !x.is_array());
    let semicolon = items
        .iter()
        .any(|x| matches!(x, Json::String(s) if s.contains(';')));
    if !flat || semicolon {
        return Cell::text(Json::Array(items.to_vec()).to_string());
    }
    let joined: Vec<String> = items
        .iter()
        .map(|x| match x {
            Json::String(s) => s.clone(),
            other => other.to_string(),
        })
        .collect();
    Cell::text(joined.join("; "))
}

fn json_cell(v: &Json) -> Cell {
    match v {
        Json::Null => Cell::default(),
        Json::Bool(b) => Cell::of(Value::Bool(*b)),
        Json::Number(n) => number_cell(&n.to_string()),
        Json::String(s) => Cell::text(s.clone()),
        Json::Array(a) => list_cell(a),
        other => Cell::text(other.to_string()),
    }
}

/// Nested objects become dotted column names: `{"a":{"b":1}}` is `a.b`. Two
/// keys that end up with the same name keep apart with a number.
fn flatten(
    prefix: &str,
    obj: &Map<String, Json>,
    out: &mut Vec<(String, Json)>,
    renamed: &mut Vec<String>,
) {
    for (k, v) in obj {
        let key = if prefix.is_empty() {
            k.clone()
        } else {
            format!("{prefix}.{k}")
        };
        match v {
            Json::Object(inner) if !inner.is_empty() => flatten(&key, inner, out, renamed),
            _ => {
                let mut name = key.clone();
                let mut n = 2;
                while out.iter().any(|(taken, _)| *taken == name) {
                    name = format!("{key}_{n}");
                    n += 1;
                }
                if name != key {
                    renamed.push(name.clone());
                }
                out.push((name, v.clone()));
            }
        }
    }
}

/// The text as one JSON value; failing that, as a JSON Lines file, one value
/// after another.
pub fn parse(text: &str) -> Result<Json, Fault> {
    let whole = serde_json::from_str::<Json>(text);
    let Err(e) = whole else {
        return whole.map_err(|e| Fault::from(format!("Invalid JSON: {e}")));
    };
    let lines: Result<Vec<Json>, _> = serde_json::Deserializer::from_str(text)
        .into_iter::<Json>()
        .collect();
    match lines {
        Ok(values) if values.len() > 1 => Ok(Json::Array(values)),
        _ => Err(format!("Invalid JSON: {e}").into()),
    }
}

pub fn read(input: &[u8]) -> Result<(Workbook, Vec<Note>), Fault> {
    let (text, guess) = text::decode(input, None)?;
    let mut notes = Vec::from_iter(guess);
    let (rows, more) = rows(parse(&text)?);
    notes.extend(more);
    Ok((Workbook::of_rows(rows), notes))
}

/// The list an object is only a wrapper for, and its key.
fn wrapped(o: &Map<String, Json>) -> Option<(&String, &Vec<Json>)> {
    let mut lists = o.iter().filter_map(|(k, v)| Some((k, v.as_array()?)));
    let found = lists.next().filter(|_| lists.next().is_none())?;
    (o.len() == 1 || (!found.1.is_empty() && found.1.iter().all(Json::is_object))).then_some(found)
}

fn rows(value: Json) -> (Vec<Vec<Cell>>, Vec<Note>) {
    let mut notes = Vec::new();
    let items: Vec<Json> = match value {
        Json::Array(a) => a,
        Json::Object(ref o) if wrapped(o).is_some() => {
            let (key, list) = wrapped(o).expect("checked");
            notes.push(Note::about(Code::RowsFromList, key.clone()));
            list.clone()
        }
        other => vec![other],
    };
    if items.iter().all(Json::is_array) {
        let rows = items
            .iter()
            .map(|r| {
                let list = r.as_array().expect("checked");
                list.iter().map(json_cell).collect()
            })
            .collect();
        return (rows, notes);
    }
    let mut header: Vec<String> = Vec::new();
    let mut records = Vec::new();
    let mut renamed = Vec::new();
    for item in &items {
        let mut flat = Vec::new();
        match item {
            Json::Object(o) => flatten("", o, &mut flat, &mut renamed),
            other => flat.push(("value".to_string(), other.clone())),
        }
        for (k, _) in &flat {
            if !header.contains(k) {
                header.push(k.clone());
            }
        }
        records.push(flat);
    }
    if !renamed.is_empty() {
        notes.push(Note::of(Code::KeysRenamed, renamed.len(), renamed));
    }
    let mut rows = vec![header.iter().map(|h| Cell::text(h.clone())).collect()];
    for rec in records {
        rows.push(
            header
                .iter()
                .map(|h| {
                    rec.iter()
                        .find(|(k, _)| k == h)
                        .map_or_else(Cell::default, |(_, v)| json_cell(v))
                })
                .collect(),
        );
    }
    (rows, notes)
}

// ── Writing ─────────────────────────────────────────────

/// One name for each column, from the first row: blank ones are called
/// `column_3`, repeated ones get a number.
fn header_names(rows: &[Vec<Cell>], renamed: &mut Vec<String>) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let first = rows.first().cloned().unwrap_or_default();
    let width = rows.iter().map(Vec::len).max().unwrap_or(0);
    for i in 0..width {
        let given = first.get(i).map(shown).filter(|s| !s.trim().is_empty());
        let base = given.clone().unwrap_or_else(|| format!("column_{}", i + 1));
        let mut name = base.clone();
        let mut n = 2;
        while names.contains(&name) {
            name = format!("{base}_{n}");
            n += 1;
        }
        if given.as_deref() != Some(name.as_str()) {
            renamed.push(name.clone());
        }
        names.push(name);
    }
    names
}

/// A column where some number is written with zeros in front or behind is
/// text throughout: a JSON number would lose them, and half numbers, half
/// text is worse.
fn text_columns(rows: &[Vec<Cell>], width: usize) -> Vec<bool> {
    (0..width)
        .map(|c| {
            rows.iter().skip(1).any(|row| {
                row.get(c)
                    .is_some_and(|cell| cell.is_number() && shown(cell) != plain(&cell.value))
            })
        })
        .collect()
}

fn to_json(cell: &Cell, as_text: bool) -> Json {
    match &cell.value {
        Value::Empty => Json::Null,
        Value::Bool(b) => Json::Bool(*b),
        Value::Int(_) | Value::Number(_) if as_text => Json::String(shown(cell)),
        Value::Int(n) => Json::from(*n),
        Value::Number(f) => serde_json::Number::from_f64(*f)
            .map(Json::Number)
            .unwrap_or_else(|| Json::String(float_text(*f))),
        other => Json::String(plain(other)),
    }
}

fn records(rows: &[Vec<Cell>], renamed: &mut Vec<String>) -> Vec<Json> {
    let names = header_names(rows, renamed);
    let as_text = text_columns(rows, names.len());
    rows.iter()
        .skip(1)
        .map(|row| {
            let mut m = Map::new();
            for (i, name) in names.iter().enumerate() {
                let value = row
                    .get(i)
                    .map_or(Json::Null, |cell| to_json(cell, as_text[i]));
                m.insert(name.clone(), value);
            }
            Json::Object(m)
        })
        .collect()
}

fn pretty(value: &Json) -> Result<Vec<u8>, Fault> {
    let mut out = serde_json::to_vec_pretty(value).map_err(|e| Fault::from(e.to_string()))?;
    out.push(b'\n');
    Ok(out)
}

/// One sheet as an array of records, several as an object of them.
pub fn write(sheets: &[&Sheet]) -> Result<(Vec<u8>, Vec<Note>), Fault> {
    let mut renamed = Vec::new();
    let value = match sheets {
        [one] => Json::Array(records(&one.rows, &mut renamed)),
        _ => Json::Object(
            sheets
                .iter()
                .map(|s| (s.name.clone(), Json::Array(records(&s.rows, &mut renamed))))
                .collect(),
        ),
    };
    let notes = if renamed.is_empty() {
        Vec::new()
    } else {
        vec![Note::of(Code::KeysRenamed, renamed.len(), renamed)]
    };
    Ok((pretty(&value)?, notes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(input: &[u8]) -> Vec<Vec<Cell>> {
        read(input).unwrap().0.sheets.remove(0).rows
    }

    #[test]
    fn nested_json_flattens_to_columns() {
        let rows = first(br#"[{"a":1,"b":{"c":"x"}},{"a":2,"d":[1,2]}]"#);
        assert_eq!(
            rows[0],
            vec![Cell::text("a"), Cell::text("b.c"), Cell::text("d")]
        );
        assert_eq!(rows[2][2], Cell::text("1; 2"));
    }
}

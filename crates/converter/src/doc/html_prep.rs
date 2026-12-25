//! HTML tidied before it goes to the Markdown converter, which cannot say
//! what some tables mean and runs out of stack on very deep markup:
//!
//! - cells that span columns or rows become the empty cells they cover, so
//!   that every row has every column;
//! - a table whose first row has no header cells gets header cells there,
//!   because a table in Markdown starts with a header;
//! - elements nested more deeply than anyone writes by hand are flattened.

const MAX_DEPTH: usize = 100;
const MAX_SPAN: usize = 64;
const MAX_ROW_SPAN: usize = 1000;

const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track",
    "wbr",
];
/// Elements whose text is not markup.
const RAW_TEXT: &[&str] = &["script", "style", "textarea", "title"];
/// Elements that an element of the same name closes.
const CLOSED_BY_SAME: &[&str] = &["p", "li", "dt", "dd", "option", "tr", "td", "th"];

enum Piece<'a> {
    Text(&'a str),
    Tag(Tag<'a>),
}

struct Tag<'a> {
    raw: &'a str,
    name: String,
    closing: bool,
}

pub fn prepare(html: &str) -> String {
    rewrite(&tokenize(html), 0)
}

/// The value of an attribute in one tag, quoted either way.
pub fn attribute(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(found) = lower[from..].find(name) {
        let at = from + found;
        from = at + name.len();
        let before_ok = at > 0 && lower.as_bytes()[at - 1].is_ascii_whitespace();
        let rest = lower[from..].trim_start();
        if before_ok && rest.starts_with('=') {
            let value = tag[tag.len() - rest.len() + 1..].trim_start();
            return Some(match value.chars().next()? {
                quote @ ('"' | '\'') => value[1..].split(quote).next()?.to_string(),
                _ => value
                    .split(|c: char| c.is_whitespace() || c == '>')
                    .next()?
                    .to_string(),
            });
        }
    }
    None
}

// ── Tokens ──────────────────────────────────────────────

fn tokenize(html: &str) -> Vec<Piece<'_>> {
    let mut pieces = Vec::new();
    let mut at = 0;
    while at < html.len() {
        let Some(lt) = html[at..].find('<').map(|i| at + i) else {
            pieces.push(Piece::Text(&html[at..]));
            break;
        };
        if lt > at {
            pieces.push(Piece::Text(&html[at..lt]));
        }
        let rest = &html[lt..];
        let end = if rest.starts_with("<!--") {
            rest.find("-->").map_or(rest.len(), |i| i + 3)
        } else if rest.starts_with("<!") || rest.starts_with("<?") {
            rest.find('>').map_or(rest.len(), |i| i + 1)
        } else if looks_like_tag(rest) {
            tag_end(rest)
        } else {
            1
        };
        let raw = &rest[..end];
        at = lt + end;
        if end == 1 || !looks_like_tag(raw) {
            pieces.push(Piece::Text(raw));
            continue;
        }
        let tag = parse_tag(raw);
        let raw_text = !tag.closing && RAW_TEXT.contains(&tag.name.as_str());
        let name = tag.name.clone();
        pieces.push(Piece::Tag(tag));
        if raw_text {
            let close = format!("</{name}");
            let stop = html[at..]
                .to_ascii_lowercase()
                .find(&close)
                .map_or(html.len(), |i| at + i);
            if stop > at {
                pieces.push(Piece::Text(&html[at..stop]));
            }
            at = stop;
        }
    }
    pieces
}

fn looks_like_tag(s: &str) -> bool {
    let mut chars = s.chars();
    chars.next() == Some('<')
        && match chars.next() {
            Some('/') => chars.next().is_some_and(|c| c.is_ascii_alphabetic()),
            Some(c) => c.is_ascii_alphabetic(),
            None => false,
        }
}

/// Where a tag ends: the first `>` outside quotes.
fn tag_end(s: &str) -> usize {
    let mut quote = None;
    for (i, c) in s.char_indices() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (None, '>') => return i + 1,
            _ => {}
        }
    }
    s.len()
}

fn parse_tag(raw: &str) -> Tag<'_> {
    let inner = raw.trim_start_matches('<');
    let closing = inner.starts_with('/');
    let name: String = inner
        .trim_start_matches('/')
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    Tag { raw, name, closing }
}

fn is_void(tag: &Tag) -> bool {
    VOID.contains(&tag.name.as_str()) || tag.raw.ends_with("/>")
}

// ── Rewriting ───────────────────────────────────────────

/// Copy the pieces, giving tables a grid and dropping the tags that nest
/// too deeply. `depth` is how deep the pieces already sit.
fn rewrite(pieces: &[Piece], depth: usize) -> String {
    let mut out = String::new();
    // Open elements, and whether their tags were kept.
    let mut open: Vec<(&str, bool)> = Vec::new();
    let mut i = 0;
    while i < pieces.len() {
        match &pieces[i] {
            Piece::Text(text) => out.push_str(text),
            Piece::Tag(tag) if tag.closing => {
                if let Some(at) = open.iter().rposition(|(name, _)| *name == tag.name) {
                    for (name, kept) in open.drain(at + 1..).rev() {
                        if kept {
                            out.push_str(&format!("</{name}>"));
                        }
                    }
                    if open.pop().is_some_and(|(_, kept)| kept) {
                        out.push_str(tag.raw);
                    }
                }
            }
            Piece::Tag(tag) if tag.name == "table" && depth + open.len() < MAX_DEPTH => {
                let end = table_end(pieces, i);
                out.push_str(&table(&pieces[i..end], depth + open.len() + 1));
                i = end;
                continue;
            }
            Piece::Tag(tag) if is_void(tag) => out.push_str(tag.raw),
            Piece::Tag(tag) => {
                if CLOSED_BY_SAME.contains(&tag.name.as_str())
                    && open.last().is_some_and(|(name, _)| *name == tag.name)
                {
                    open.pop();
                }
                let kept = depth + open.len() < MAX_DEPTH;
                if kept {
                    out.push_str(tag.raw);
                }
                open.push((&tag.name, kept));
            }
        }
        i += 1;
    }
    out
}

/// The index after the `</table>` that matches the `<table>` at `start`.
fn table_end(pieces: &[Piece], start: usize) -> usize {
    let mut nest = 0usize;
    for (i, piece) in pieces.iter().enumerate().skip(start) {
        if let Piece::Tag(tag) = piece
            && tag.name == "table"
        {
            if tag.closing {
                nest -= 1;
                if nest == 0 {
                    return i + 1;
                }
            } else {
                nest += 1;
            }
        }
    }
    pieces.len()
}

// ── Tables ──────────────────────────────────────────────

struct Cell {
    header: bool,
    column_span: usize,
    row_span: usize,
    html: String,
}

fn span_of(tag: &Tag, name: &str, most: usize) -> usize {
    attribute(tag.raw, name)
        .and_then(|v| v.trim().parse::<usize>().ok())
        .map_or(1, |n| n.clamp(1, most))
}

/// Close the open cell, whose content runs from where it started to `upto`.
fn finish_cell(
    cell: &mut Option<(&Tag, usize)>,
    upto: usize,
    rows: &mut [Vec<Cell>],
    pieces: &[Piece],
    depth: usize,
) {
    let (Some((tag, from)), Some(row)) = (cell.take(), rows.last_mut()) else {
        return;
    };
    row.push(Cell {
        header: tag.name == "th",
        column_span: span_of(tag, "colspan", MAX_SPAN),
        row_span: span_of(tag, "rowspan", MAX_ROW_SPAN),
        html: rewrite(&pieces[from..upto], depth),
    });
}

/// Read the rows and cells of one table (its own, not those nested inside
/// its cells), then write it again with every spanned cell spelt out.
fn table(pieces: &[Piece], depth: usize) -> String {
    let mut rows: Vec<Vec<Cell>> = Vec::new();
    let mut caption = String::new();
    let mut nest = 0usize;
    // The open cell: its tag, and where its content starts.
    let mut cell: Option<(&Tag, usize)> = None;
    let mut caption_from: Option<usize> = None;

    for (i, piece) in pieces.iter().enumerate() {
        let Piece::Tag(tag) = piece else { continue };
        if tag.name == "table" {
            // The first tag is this table's own.
            if tag.closing {
                nest = nest.saturating_sub(1);
            } else if i > 0 {
                nest += 1;
            }
            continue;
        }
        if nest > 0 {
            continue;
        }
        match (tag.name.as_str(), tag.closing) {
            ("caption", false) => caption_from = Some(i + 1),
            ("caption", true) => {
                if let Some(from) = caption_from.take() {
                    caption = rewrite(&pieces[from..i], depth);
                }
            }
            ("tr", false) => {
                finish_cell(&mut cell, i, &mut rows, pieces, depth);
                rows.push(Vec::new());
            }
            ("tr", true) => finish_cell(&mut cell, i, &mut rows, pieces, depth),
            ("td" | "th", false) => {
                finish_cell(&mut cell, i, &mut rows, pieces, depth);
                if rows.is_empty() {
                    rows.push(Vec::new());
                }
                cell = Some((tag, i + 1));
            }
            ("td" | "th", true) => finish_cell(&mut cell, i, &mut rows, pieces, depth),
            _ => {}
        }
    }
    finish_cell(&mut cell, pieces.len(), &mut rows, pieces, depth);
    rows.retain(|row| !row.is_empty());
    if rows.is_empty() {
        return String::new();
    }
    if rows[0].iter().all(|c| !c.header) {
        rows[0].iter_mut().for_each(|c| c.header = true);
    }
    let mut out = String::new();
    if !caption.trim().is_empty() {
        out.push_str(&format!("<p>{caption}</p>"));
    }
    out.push_str("<table>");
    for row in spread(rows) {
        out.push_str("<tr>");
        for (header, html) in row {
            let tag = if header { "th" } else { "td" };
            out.push_str(&format!("<{tag}>{html}</{tag}>"));
        }
        out.push_str("</tr>");
    }
    out.push_str("</table>");
    out
}

/// Rows of single cells: the cells a cell spans across are added empty, at
/// the columns they cover.
fn spread(rows: Vec<Vec<Cell>>) -> Vec<Vec<(bool, String)>> {
    // For each column, how many more rows a cell above still covers.
    let mut covered: Vec<usize> = Vec::new();
    let skip_covered = |cells: &mut Vec<(bool, String)>, covered: &mut Vec<usize>| {
        while covered.get(cells.len()).is_some_and(|rows| *rows > 0) {
            covered[cells.len()] -= 1;
            cells.push((false, String::new()));
        }
    };
    let mut out = Vec::new();
    for row in rows {
        let mut cells: Vec<(bool, String)> = Vec::new();
        for cell in row {
            skip_covered(&mut cells, &mut covered);
            let column = cells.len();
            cells.push((cell.header, cell.html));
            for _ in 1..cell.column_span {
                cells.push((cell.header, String::new()));
            }
            if cell.row_span > 1 {
                if covered.len() < cells.len() {
                    covered.resize(cells.len(), 0);
                }
                for slot in &mut covered[column..cells.len()] {
                    *slot = cell.row_span - 1;
                }
            }
        }
        skip_covered(&mut cells, &mut covered);
        out.push(cells);
    }
    out
}

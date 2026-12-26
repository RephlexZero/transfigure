//! Lines to paragraphs, headings, lists and tables.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use converter::doc::model::{
    Align, Block, Cell, Dir, Doc, Inline, List, Marks, PageBox, Para, Shift as DocShift, Style,
    Table,
};
use converter::io::Sink;
use formats::{Code, Fault, Note, Report};
use hayro_font::FontCache;
use hayro_interpret::InterpreterCache;
use hayro_syntax::Pdf;

use crate::columns::{Item, parts};
use crate::draw::{settings, wanted};
use crate::glyphs::look;
use crate::grid::{Grid, aligned, ruled, table};
use crate::lines::{Line, Piece, Shift, Span, is_dense, lines, pieces, runs_right_to_left};
use crate::running;

/// What was learned about fonts is let go of after this many pages.
const PAGES_A_CACHE: usize = 32;

#[derive(Clone, Debug, PartialEq)]
struct Marker {
    marks: Marks,
    /// Its place in the list, or nothing for a dot.
    number: Option<u32>,
    /// How many letters of the first line it takes.
    letters: usize,
}

#[derive(Clone, Debug)]
struct Text {
    lines: Vec<Line>,
    size: f32,
    /// The edges that the text around it has.
    from: f32,
    to: f32,
    marker: Option<Marker>,
    heading: Option<u8>,
    page: usize,
    /// It runs another way than the rest of the page.
    aside: bool,
}

#[derive(Clone, Debug)]
enum Found {
    Text(Text),
    Grid(Grid, usize),
}

/// What is usual in the whole document.
struct Usual {
    size: f32,
    pitch: HashMap<i32, f32>,
    /// Emphasis says nothing where everything has it.
    all_bold: bool,
    all_mono: bool,
    words: HashSet<String>,
    links: Vec<Vec<String>>,
}

pub fn read(pdf: &Pdf, out: &mut dyn Sink, report: &mut Report) -> Result<Doc, Fault> {
    let missing = Arc::default();
    let settings = settings(&missing);
    let count = pdf.pages().len();
    let mut shown = Vec::new();
    let mut asides = Vec::new();
    let mut rules = Vec::new();
    let mut links = Vec::new();
    let (mut pictures, mut nameless) = (0, 0);
    let (mut cache, mut fonts) = (InterpreterCache::new(), FontCache::new());
    let mut paper = None;
    for (n, page) in pdf.pages().iter().enumerate() {
        out.step(n as u64, count as u64);
        if n % PAGES_A_CACHE == PAGES_A_CACHE - 1 {
            (cache, fonts) = (InterpreterCache::new(), FontCache::new());
        }
        let seen = look(page, &cache, &fonts, &settings);
        wanted(&missing)?;
        pictures += seen.pictures;
        nameless += seen.nameless;
        links.push(seen.links);
        let mut layers = seen.layers.into_iter();
        let main = layers.next().unwrap_or_default();
        paper = paper.or(Some(main.size).filter(|s| s[0] > 0.0));
        shown.push((main.size[1], pieces(main.glyphs)));
        rules.push(main.rules);
        asides.push(
            layers
                .map(|l| (l.size[1], pieces(l.glyphs)))
                .collect::<Vec<_>>(),
        );
    }
    if shown.iter().all(|(_, p)| p.is_empty()) {
        return Err(Fault::NoText);
    }
    running::removed(&mut shown);
    let backwards = shown
        .iter()
        .chain(asides.iter().flatten())
        .flat_map(|(_, pieces)| pieces)
        .flat_map(|p| &p.glyphs)
        .any(|g| g.text.chars().any(runs_right_to_left));
    let usual = Usual::of(&shown, links);
    let mut found: Vec<Found> = Vec::new();
    for (n, ((_, pieces), rules)) in shown.into_iter().zip(rules).enumerate() {
        let (grids, rest) = ruled(&rules, pieces);
        let items = rest.into_iter().map(Item::Text);
        let items: Vec<Item> = items.chain(grids.into_iter().map(Item::Grid)).collect();
        for part in parts(items) {
            follow(&mut found, blocks(part, n, &usual), &usual);
        }
        for (_, pieces) in std::mem::take(&mut asides[n]) {
            let items = pieces.into_iter().map(Item::Text).collect();
            let mut beside = blocks(items, n, &usual);
            for item in &mut beside {
                if let Found::Text(text) = item {
                    text.aside = true;
                }
            }
            found.extend(beside);
        }
    }
    headings(&mut found, &usual);

    let blocks = written(found, &usual);
    if blocks.is_empty() {
        return Err(Fault::NoText);
    }
    report.note(Note::new(Code::LayoutRebuilt));
    if backwards {
        report.note(Note::new(Code::OrderUncertain));
    }
    if pictures > 0 {
        report.note(Note::of(Code::PicturesDropped, pictures, [""; 0]));
    }
    if nameless > 0 {
        report.note(Note::of(Code::LettersUnknown, nameless, [""; 0]));
    }
    let page = paper.map(|[width, height]| PageBox {
        width,
        height,
        margins: [width.min(height) * 0.1; 4],
    });
    Ok(Doc {
        blocks,
        page,
        ..Doc::default()
    })
}

fn key(size: f32) -> i32 {
    (size * 2.0).round() as i32
}

impl Usual {
    fn of(pages: &[(f32, Vec<Piece>)], links: Vec<Vec<String>>) -> Self {
        let mut sizes: HashMap<i32, usize> = HashMap::new();
        let mut pitches: HashMap<i32, HashMap<i32, usize>> = HashMap::new();
        let mut words = HashSet::new();
        let (mut all, mut bold, mut mono) = (0, 0, 0);
        for (_, pieces) in pages {
            let mut sorted: Vec<&Piece> = pieces.iter().collect();
            sorted.sort_by(|a, b| a.base.total_cmp(&b.base));
            for (i, piece) in sorted.iter().enumerate() {
                *sizes.entry(key(piece.size)).or_default() += piece.glyphs.len();
                let next = sorted[i + 1..].iter().find(|p| {
                    p.base - piece.base > piece.size * 0.5 && p.x0 < piece.x1 && p.x1 > piece.x0
                });
                if let Some(next) = next.filter(|p| key(p.size) == key(piece.size)) {
                    let pitch = next.base - piece.base;
                    if pitch < piece.size * 3.5 {
                        let of = pitches.entry(key(piece.size)).or_default();
                        *of.entry(key(pitch)).or_default() += piece.glyphs.len();
                    }
                }
                for glyph in &piece.glyphs {
                    all += 1;
                    bold += usize::from(glyph.face.bold);
                    mono += usize::from(glyph.face.mono);
                }
                let line = lines(vec![(*piece).clone()]);
                let text = line.first().map(Line::text).unwrap_or_default();
                let mut inside: Vec<&str> = text.split_whitespace().collect();
                inside.pop();
                words.extend(inside.into_iter().map(bare).filter(|w| w.len() > 3));
            }
        }
        let most = |of: &HashMap<i32, usize>| {
            let top = of.iter().max_by_key(|(size, n)| (**n, -**size));
            top.map(|(size, _)| *size as f32 / 2.0)
        };
        Self {
            size: most(&sizes).unwrap_or(10.0),
            pitch: pitches
                .iter()
                .filter_map(|(size, of)| Some((*size, most(of)?)))
                .collect(),
            all_bold: bold * 10 > all * 6,
            all_mono: mono * 10 > all * 6,
            words,
            links,
        }
    }

    fn pitch(&self, size: f32) -> f32 {
        let known = self.pitch.get(&key(size)).copied();
        known.unwrap_or(size * 1.25).clamp(size, size * 2.6)
    }
}

fn bare(word: &str) -> String {
    let word = word.trim_matches(|c: char| !c.is_alphanumeric());
    word.to_lowercase()
}

// ── Paragraphs ──────────────────────────────────────────

fn blocks(items: Vec<Item>, page: usize, usual: &Usual) -> Vec<Found> {
    let mut grids = Vec::new();
    let mut pieces = Vec::new();
    for item in items {
        match item {
            Item::Text(p) => pieces.push(p),
            Item::Grid(g) => grids.push(g),
        }
    }
    grids.sort_by(|a, b| a.y0.total_cmp(&b.y0));
    let mut grids = grids.into_iter().peekable();
    let mut found = Vec::new();
    let mut run: Vec<Line> = Vec::new();
    for line in lines(pieces) {
        while let Some(grid) = grids.next_if(|g| g.y0 < line.base) {
            texts(std::mem::take(&mut run), page, usual, true, &mut found);
            found.push(Found::Grid(grid, page));
        }
        run.push(line);
    }
    texts(run, page, usual, true, &mut found);
    found.extend(grids.map(|g| Found::Grid(g, page)));
    found
}

fn texts(all: Vec<Line>, page: usize, usual: &Usual, tables: bool, found: &mut Vec<Found>) {
    let mut at = 0;
    let mut open: Option<Text> = None;
    while at < all.len() {
        let grid = match tables && all[at].pieces.len() > 1 {
            true => aligned(&all[at..]).filter(|(n, _)| is_table(&all[at..at + n])),
            false => None,
        };
        if let Some((count, gaps)) = grid {
            found.extend(open.take().map(Found::Text));
            found.push(Found::Grid(table(&all[at..at + count], &gaps), page));
            at += count;
            continue;
        }
        let line = &all[at];
        let (from, to) = edges(&all, at);
        let marker = marker(line);
        let goes_on = open
            .as_ref()
            .is_some_and(|text| !breaks(text, line, marker.as_ref(), (from, to), usual));
        match &mut open {
            Some(text) if goes_on => text.lines.push(line.clone()),
            _ => {
                let next = Text {
                    lines: vec![line.clone()],
                    size: line.size,
                    from,
                    to,
                    marker,
                    heading: None,
                    page,
                    aside: false,
                };
                found.extend(open.replace(next).map(Found::Text));
            }
        }
        at += 1;
    }
    found.extend(open.map(Found::Text));
}

/// The left and right edges of the text around a line. What is set further in,
/// such as a summary, has its own.
fn edges(all: &[Line], at: usize) -> (f32, f32) {
    let (size, x0) = (all[at].size, all[at].x0);
    let near = |l: &&Line| (l.size - size).abs() < size * 0.12 && (l.x0 - x0).abs() < size * 2.5;
    let around = all[at.saturating_sub(10)..(at + 11).min(all.len())].iter();
    around
        .filter(near)
        .fold((f32::MAX, f32::MIN), |(a, b), l| (a.min(l.x0), b.max(l.x1)))
}

/// Lists and contents pages line up as well, and are no tables.
fn is_table(all: &[Line]) -> bool {
    let rows = || all.iter().filter(|l| l.pieces.len() > 1);
    let count = rows().count();
    let marked = rows().filter(|l| marker(l).is_some()).count();
    let dotted = rows()
        .filter(|l| l.text().contains("....") || l.text().contains(". . ."))
        .count();
    marked * 2 < count && dotted * 2 < count
}

fn breaks(
    text: &Text,
    line: &Line,
    marker: Option<&Marker>,
    (from, to): (f32, f32),
    usual: &Usual,
) -> bool {
    let last = &text.lines[text.lines.len() - 1];
    let size = text.size;
    if (line.size - size).abs() > size * 0.1 {
        return true;
    }
    let pitch = line.base - last.base;
    let before = match text.lines.len() {
        1 => usual.pitch(size),
        n => (last.base - text.lines[0].base) / (n - 1) as f32,
    };
    if pitch > before * 1.28 {
        return true;
    }
    // A line of the contents, with dots up to its number.
    if last.text().contains("......") {
        return true;
    }
    // Would the first word have fitted on the line before?
    let backwards = line.is_backwards();
    let first = line.pieces.iter().max_by(|a, b| match backwards {
        true => a.x1.total_cmp(&b.x1),
        false => b.x0.total_cmp(&a.x0),
    });
    let word = first.map_or(0.0, |p| first_word(p, backwards));
    let left = match backwards {
        true => last.x0 - from,
        false => to - last.x1,
    };
    let short = left > word + size * 0.6;
    if short {
        return true;
    }
    if let Some(marker) = marker {
        let wide = marker.number.is_none() || line.pieces.len() > 1;
        let level = (line.x0 - text.lines[0].x0).abs() < size * 0.6;
        let again = text.marker.is_some() && level;
        // A dash may just as well be in the middle of a sentence.
        let dash = level && line.text().starts_with(['-', '–', '—']);
        if (wide && !dash) || again {
            return true;
        }
    }
    let start = |l: &Line| if backwards { -l.x1 } else { l.x0 };
    if text.lines.len() > 1 && text.marker.is_none() {
        let indent = start(line) - start(&text.lines[1]);
        let hangs = start(&text.lines[0]) < start(&text.lines[1]) - size * 0.5;
        return match hangs {
            true => start(line) < start(&text.lines[1]) - size * 0.5,
            false => indent > size * 0.8 && indent < size * 5.0,
        };
    }
    // The text of an item doesn't go back to where its mark is.
    text.marker.is_some()
        && text.lines.len() > 1
        && start(line) < start(&text.lines[1]) - size * 0.6
}

fn first_word(piece: &Piece, backwards: bool) -> f32 {
    let mut order: Vec<usize> = (0..piece.glyphs.len()).collect();
    order.sort_by(|a, b| piece.glyphs[*a].x0.total_cmp(&piece.glyphs[*b].x0));
    if backwards {
        order.reverse();
    }
    let mut wide = 0.0;
    let mut last: Option<f32> = None;
    for at in order {
        let glyph = &piece.glyphs[at];
        let (near, far) = match backwards {
            true => (-glyph.x1, -glyph.x0),
            false => (glyph.x0, glyph.x1),
        };
        if last.is_some_and(|l| near - l > piece.size * 0.15) || glyph.text.chars().all(is_dense) {
            wide += if last.is_none() { far - near } else { 0.0 };
            break;
        }
        wide += far - last.unwrap_or(near);
        last = Some(far);
    }
    wide
}

fn marker(line: &Line) -> Option<Marker> {
    let text = line.text();
    let mut chars = text.chars();
    let first = chars.next()?;
    let apart = |rest: &str| rest.starts_with(' ') && !rest.trim().is_empty();
    let dot = Marker {
        marks: Marks::Bullet,
        number: None,
        letters: 1,
    };
    if "•◦▪▫‣●○■□▸►➢✓✔❖\u{f0b7}\u{f0a7}\u{f0d8}\u{f0fc}·".contains(first)
    {
        let gap = line.pieces.len() > 1 || apart(chars.as_str());
        return gap.then_some(dot);
    }
    if "-–—*o".contains(first) && apart(chars.as_str()) {
        // As a mark it stands well apart from the words.
        let piece = &line.pieces[0];
        let next = match piece.glyphs.len() {
            1 => line.pieces.get(1).map(|p| p.x0),
            _ => Some(piece.glyphs[1].x0),
        };
        let gap = next? - piece.glyphs[0].x1;
        return (gap > line.size * if first == 'o' { 0.7 } else { 0.2 }).then_some(dot);
    }
    let word = text.split(' ').next()?;
    if !apart(&text[word.len()..]) || word.chars().count() > 7 {
        return None;
    }
    let inner = word.strip_suffix(['.', ')'])?;
    let inner = inner.strip_prefix('(').unwrap_or(inner);
    let (marks, number) = counted(inner)?;
    Some(Marker {
        marks,
        number: Some(number),
        letters: word.chars().count(),
    })
}

fn counted(word: &str) -> Option<(Marks, u32)> {
    if word.len() < 4 && word.bytes().all(|b| b.is_ascii_digit()) {
        return Some((Marks::Decimal, word.parse().ok()?));
    }
    let lower = word.chars().all(|c| c.is_ascii_lowercase());
    if !lower && !word.chars().all(|c| c.is_ascii_uppercase()) {
        return None;
    }
    let low = word.to_lowercase();
    let roman = roman(&low).filter(|_| low.len() > 1 || low == "i");
    match (roman, &low.bytes().collect::<Vec<_>>()[..]) {
        (Some(n), _) if lower => Some((Marks::LowerRoman, n)),
        (Some(n), _) => Some((Marks::UpperRoman, n)),
        (None, [b]) if lower => Some((Marks::LowerLetter, u32::from(b - b'a') + 1)),
        (None, [b]) => Some((Marks::UpperLetter, u32::from(b - b'a') + 1)),
        _ => None,
    }
}

fn roman(word: &str) -> Option<u32> {
    let value = |c| {
        Some(match c {
            'i' => 1,
            'v' => 5,
            'x' => 10,
            'l' => 50,
            _ => return None,
        })
    };
    let all: Vec<u32> = word.chars().map(value).collect::<Option<_>>()?;
    let sum = all.iter().enumerate().fold(0i64, |sum, (i, n)| {
        let less = all.get(i + 1).is_some_and(|m| m > n);
        sum + if less { -i64::from(*n) } else { i64::from(*n) }
    });
    u32::try_from(sum).ok().filter(|n| *n > 0)
}

/// Puts the next part of the text behind what there is. A sentence or a table
/// may go on from one page or column to the next.
fn follow(found: &mut Vec<Found>, next: Vec<Found>, usual: &Usual) {
    let mut next = next.into_iter().peekable();
    match (found.last_mut(), next.peek()) {
        (Some(Found::Text(a)), Some(Found::Text(b))) if runs_on(a, b, usual) => {
            if let Some(Found::Text(b)) = next.next() {
                a.lines.extend(b.lines);
            }
        }
        (Some(Found::Grid(a, on)), Some(Found::Grid(b, page)))
            if *page == *on + 1 && same_columns(a, b) =>
        {
            if let Some(Found::Grid(b, page)) = next.next() {
                let first = |g: &Grid| g.rows.first().map(|r| r.iter().map(said).collect());
                let again = first(a) == first(&b) as Option<Vec<String>>;
                a.rows.extend(b.rows.into_iter().skip(usize::from(again)));
                *on = page;
            }
        }
        _ => {}
    }
    found.extend(next);
}

fn said(square: &crate::grid::Square) -> String {
    square.lines().iter().map(Line::text).collect()
}

fn same_columns(a: &Grid, b: &Grid) -> bool {
    a.widths.len() == b.widths.len()
        && (a.x0 - b.x0).abs() < 12.0
        && a.widths
            .iter()
            .zip(&b.widths)
            .all(|(a, b)| (a - b).abs() < 12.0)
}

fn runs_on(a: &Text, b: &Text, usual: &Usual) -> bool {
    let (Some(last), Some(first)) = (a.lines.last(), b.lines.first()) else {
        return false;
    };
    if b.marker.is_some()
        || (a.size - b.size).abs() > a.size * 0.06
        || looks_like_heading(a, usual)
        || looks_like_heading(b, usual)
    {
        return false;
    }
    let (end, start) = (last.text(), first.text());
    let Some(end) = end.trim_end_matches(['”', '’', '"', ')']).chars().last() else {
        return false;
    };
    let Some(start) = start.chars().next() else {
        return false;
    };
    let full = a.to - last.x1 < a.size * 4.0 || last.x0 - a.from < a.size * 4.0;
    let ended = ".!?:…。！？؟".contains(end);
    !ended && (start.is_lowercase() || end == '-' || (full && !start.is_ascii_digit()))
}

// ── Headings ────────────────────────────────────────────

fn letters(text: &Text) -> usize {
    let glyphs = text.lines.iter().flat_map(|l| &l.pieces);
    glyphs.map(|p| p.glyphs.len()).sum()
}

fn looks_like_heading(text: &Text, usual: &Usual) -> bool {
    let count = letters(text);
    let words: String = text.lines.iter().map(Line::text).collect();
    if text.aside || text.lines.len() > 4 || count > 220 || !words.chars().any(char::is_alphabetic)
    {
        return false;
    }
    if text.marker.as_ref().is_some_and(|m| m.number.is_none()) {
        return false;
    }
    if text.size > usual.size * 1.12 {
        return true;
    }
    let bold = !usual.all_bold && text.lines.iter().all(Line::is_bold);
    bold && text.size > usual.size * 0.97
        && text.lines.len() < 3
        && count < 120
        && !words.trim_end().ends_with(['.', ',', ';', ':'])
}

fn headings(found: &mut [Found], usual: &Usual) {
    let look = |t: &Text| (key(t.size), t.lines.iter().all(Line::is_bold));
    let mut looks: Vec<(i32, bool)> = Vec::new();
    for item in &*found {
        if let Found::Text(t) = item
            && looks_like_heading(t, usual)
        {
            looks.push(look(t));
        }
    }
    looks.sort_by(|a, b| b.cmp(a));
    looks.dedup();
    // Sizes a hair apart are one size.
    let mut levels: HashMap<(i32, bool), u8> = HashMap::new();
    let mut level = 0u8;
    let mut last: Option<(i32, bool)> = None;
    for look in looks {
        let same =
            last.is_some_and(|l| l.1 == look.1 && (l.0 - look.0) as f32 <= l.0 as f32 * 0.04);
        if !same {
            level = (level + 1).min(6);
            last = Some(look);
        }
        levels.insert(look, level);
    }
    for item in found {
        if let Found::Text(t) = item
            && looks_like_heading(t, usual)
        {
            t.heading = levels.get(&look(t)).copied();
            t.marker = None;
        }
    }
}

// ── Writing it down ─────────────────────────────────────

fn style(span: &Span, usual: &Usual, heading: bool) -> Style {
    Style {
        bold: span.face.bold && !usual.all_bold && !heading,
        italic: span.face.italic,
        code: span.face.mono && !usual.all_mono,
        shift: match span.shift {
            Shift::None => DocShift::None,
            Shift::Up => DocShift::Super,
            Shift::Down => DocShift::Sub,
        },
        ..Style::default()
    }
}

/// The lines as running text, without the first letters that were a mark.
fn inlines(text: &Text, skip: usize, usual: &Usual) -> Vec<Inline> {
    let mut all: Vec<Span> = Vec::new();
    let mut skip = skip;
    for line in &text.lines {
        let mut spans = line.spans();
        for span in &mut spans {
            let cut: String = span.text.chars().skip(skip).collect();
            skip -= skip.min(span.text.chars().count());
            span.text = cut;
        }
        spans.retain(|s| !s.text.is_empty());
        if let (Some(before), Some(first)) = (all.last_mut(), spans.first_mut()) {
            join(before, first, usual);
        }
        for span in spans {
            match all.last_mut() {
                Some(last)
                    if last.face == span.face
                        && last.shift == span.shift
                        && last.link == span.link =>
                {
                    last.text.push_str(&span.text);
                }
                _ => all.push(span),
            }
        }
    }
    if let Some(first) = all.first_mut() {
        first.text = first.text.trim_start().to_string();
    }
    if let Some(last) = all.last_mut() {
        last.text = last.text.trim_end().to_string();
    }
    all.retain(|s| !s.text.is_empty());
    let links = usual.links.get(text.page);
    all.into_iter()
        .map(|span| Inline::Text {
            style: style(&span, usual, text.heading.is_some()),
            link: span.link.and_then(|l| links?.get(l).cloned()),
            text: span.text,
        })
        .collect()
}

/// The end of one line and the start of the next.
fn join(before: &mut Span, next: &mut Span, usual: &Usual) {
    let (Some(end), Some(start)) = (before.text.chars().last(), next.text.chars().next()) else {
        return;
    };
    if end == '\u{ad}' {
        before.text.pop();
        return;
    }
    let mut back = before.text.chars().rev();
    let hyphen =
        matches!(back.next(), Some('-' | '‐')) && back.next().is_some_and(char::is_alphabetic);
    if hyphen && start.is_alphabetic() {
        let head = before.text.split_whitespace().last().unwrap_or_default();
        let head = bare(head.trim_end_matches(['-', '‐']));
        let tail = bare(next.text.split_whitespace().next().unwrap_or_default());
        let known = |w: String| usual.words.contains(&w);
        let compound = known(format!("{head}-{tail}")) || !start.is_lowercase();
        if known(format!("{head}{tail}")) || !compound {
            before.text.pop();
        }
        return;
    }
    if !(is_dense(end) && is_dense(start)) && end != ' ' {
        before.text.push(' ');
    }
}

fn para(text: &Text, usual: &Usual) -> Para {
    let skip = text.marker.as_ref().map_or(0, |m| m.letters);
    let backwards = text.lines.iter().filter(|l| l.is_backwards()).count() * 2 > text.lines.len();
    let middle = (text.from + text.to) / 2.0;
    let centred = |l: &Line| {
        ((l.x0 + l.x1) / 2.0 - middle).abs() < text.size && l.x0 > text.from + text.size * 2.0
    };
    Para {
        inlines: inlines(text, skip, usual),
        align: match text.lines.iter().all(centred) {
            true => Align::Centre,
            false => Align::Start,
        },
        dir: if backwards { Dir::Rtl } else { Dir::Auto },
        ..Para::default()
    }
}

fn is_code(text: &Text, usual: &Usual) -> bool {
    let mut letters = text
        .lines
        .iter()
        .flat_map(|l| &l.pieces)
        .flat_map(|p| &p.glyphs);
    !usual.all_mono && text.heading.is_none() && letters.all(|g| g.face.mono)
}

fn written(found: Vec<Found>, usual: &Usual) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut items: Vec<Text> = Vec::new();
    let mut code: Vec<Line> = Vec::new();
    for item in found {
        match item {
            Found::Text(text) if is_code(&text, usual) => {
                list(std::mem::take(&mut items), usual, &mut blocks);
                code.extend(text.lines);
                continue;
            }
            _ => flush(&mut code, &mut blocks),
        }
        match item {
            Found::Text(text) => {
                let last = items.last().is_some_and(|i: &Text| belongs(i, &text));
                if text.marker.is_some() || last {
                    items.push(text);
                    continue;
                }
                list(std::mem::take(&mut items), usual, &mut blocks);
                let para = para(&text, usual);
                if para.inlines.is_empty() {
                    continue;
                }
                blocks.push(match text.heading {
                    Some(level) => Block::Heading { level, para },
                    None => Block::Para(para),
                });
            }
            Found::Grid(grid, page) => {
                list(std::mem::take(&mut items), usual, &mut blocks);
                blocks.push(Block::Table(cells(grid, page, usual)));
            }
        }
    }
    flush(&mut code, &mut blocks);
    list(items, usual, &mut blocks);
    blocks
}

/// More of the item above: it starts where the item's own words do.
fn belongs(item: &Text, text: &Text) -> bool {
    text.heading.is_none()
        && text.lines[0].x0 > item.lines[0].x0 + item.size * 0.6
        && (item.marker.is_none() || item.lines.len() > 1)
        && (text.lines[0].x0 - item.lines[item.lines.len() - 1].x0).abs() < item.size * 0.6
}

fn flush(code: &mut Vec<Line>, blocks: &mut Vec<Block>) {
    let all = std::mem::take(code);
    let Some(left) = all.iter().map(|l| l.x0).min_by(f32::total_cmp) else {
        return;
    };
    let mut text = String::new();
    let mut last: Option<&Line> = None;
    for line in &all {
        if let Some(last) = last {
            let far = line.base - last.base > last.size * 1.9;
            text.push_str(if far { "\n\n" } else { "\n" });
        }
        let glyphs = &line.pieces[0].glyphs;
        let wide = (glyphs[0].x1 - glyphs[0].x0).max(1.0);
        let indent = ((line.x0 - left) / wide).round() as usize;
        text.extend(std::iter::repeat_n(' ', indent.min(80)));
        text.push_str(&line.text());
        last = Some(line);
    }
    blocks.push(Block::Code {
        language: None,
        text,
    });
}

/// Items with marks, and the paragraphs that belong to them, as lists within
/// lists. A single number is no list: `2.` may just begin a sentence.
fn list(items: Vec<Text>, usual: &Usual, blocks: &mut Vec<Block>) {
    let mut rest = &items[..];
    while let Some(first) = rest.first() {
        let count = rest
            .iter()
            .position(|t| t.marker.is_some() && t.lines[0].x0 < first.lines[0].x0 - t.size * 0.8)
            .unwrap_or(rest.len());
        let (now, later) = rest.split_at(count);
        nest(now, usual, blocks);
        rest = later;
    }
}

fn nest(items: &[Text], usual: &Usual, blocks: &mut Vec<Block>) {
    let Some(first) = items.first() else { return };
    let left = first.lines[0].x0;
    let here = |t: &Text| t.marker.is_some() && (t.lines[0].x0 - left).abs() < t.size * 0.8;
    let mut at = 0;
    while at < items.len() {
        let Some(marker) = items[at].marker.as_ref().filter(|_| here(&items[at])) else {
            blocks.push(Block::Para(para(&items[at], usual)));
            at += 1;
            continue;
        };
        // How far the same kind of mark goes on, counting up.
        let mut list = List {
            marks: marker.marks,
            start: marker.number.unwrap_or(1),
            ..List::default()
        };
        let mut expected = marker.number;
        let mut end = at;
        while end < items.len() {
            let next = &items[end];
            if here(next) {
                let mark = next.marker.as_ref();
                let kind = mark.map(|m| m.marks);
                let roman = kind != Some(list.marks);
                if mark.map(|m| m.number) != Some(expected) || roman {
                    break;
                }
                expected = expected.map(|n| n + 1);
                let own = (end + 1..items.len()).find(|j| here(&items[*j]));
                let own = own.unwrap_or(items.len());
                let mut inside = vec![Block::Para(para(next, usual))];
                let more = &items[end + 1..own];
                match more.iter().position(|t| t.marker.is_some()) {
                    Some(0) | None if more.iter().all(|t| t.marker.is_none()) => {
                        inside.extend(more.iter().map(|t| Block::Para(para(t, usual))));
                    }
                    marked => {
                        let (plain, marked) = more.split_at(marked.unwrap_or(0));
                        inside.extend(plain.iter().map(|t| Block::Para(para(t, usual))));
                        self::list(marked.to_vec(), usual, &mut inside);
                    }
                }
                list.items.push(inside);
                end = own;
            } else {
                break;
            }
        }
        if marker.number.is_some() && list.items.len() < 2 {
            let mut text = items[at].clone();
            text.marker = None;
            blocks.push(Block::Para(para(&text, usual)));
            blocks.extend(list.items.into_iter().flatten().skip(1));
        } else {
            blocks.push(Block::List(list));
        }
        at = end.max(at + 1);
    }
}

fn cells(grid: Grid, page: usize, usual: &Usual) -> Table {
    let mut rows: Vec<Vec<Cell>> = Vec::new();
    for row in &grid.rows {
        let cell = |square: &crate::grid::Square| {
            let mut found = Vec::new();
            texts(square.lines(), page, usual, false, &mut found);
            let texts = found.into_iter().filter_map(|f| match f {
                Found::Text(mut t) => {
                    t.from = t.lines.iter().map(|l| l.x0).fold(f32::MAX, f32::min);
                    Some(t)
                }
                Found::Grid(..) => None,
            });
            let mut blocks = Vec::new();
            for text in texts {
                match text.marker {
                    Some(_) => list(vec![text], usual, &mut blocks),
                    None => blocks.push(Block::Para(para(&text, usual))),
                }
            }
            Cell {
                blocks,
                across: square.across,
                down: square.down,
                fill: None,
            }
        };
        rows.push(row.iter().map(cell).collect());
    }
    let bold = |row: &Vec<crate::grid::Square>| {
        let mut lines = row.iter().flat_map(|s| s.lines()).peekable();
        lines.peek().is_some() && lines.all(|l| l.is_bold())
    };
    let header = !usual.all_bold
        && grid.rows.len() > 1
        && grid.rows.first().is_some_and(bold)
        && !grid.rows.get(1).is_some_and(bold);
    if header {
        for cell in rows.first_mut().into_iter().flatten() {
            for block in &mut cell.blocks {
                if let Block::Para(para) = block {
                    for inline in &mut para.inlines {
                        if let Inline::Text { style, .. } = inline {
                            style.bold = false;
                        }
                    }
                }
            }
        }
    }
    Table {
        widths: grid.widths,
        header_rows: usize::from(header),
        rows,
    }
}

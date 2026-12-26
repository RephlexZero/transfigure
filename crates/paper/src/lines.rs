//! Letters to words, and words to lines.

use unicode_normalization::UnicodeNormalization;

use crate::glyphs::{Face, Glyph};

/// Letters that belong together: nothing between them is wider than a space.
#[derive(Clone, Debug)]
pub struct Piece {
    pub glyphs: Vec<Glyph>,
    /// Whether a space was written before each.
    pub apart: Vec<bool>,
    pub x0: f32,
    pub x1: f32,
    pub base: f32,
    pub size: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shift {
    #[default]
    None,
    Up,
    Down,
}

/// Words that look the same.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub text: String,
    pub face: Face,
    pub shift: Shift,
    pub link: Option<usize>,
}

/// Wider than this, in letter heights, and two words aren't neighbours.
const FAR: f32 = 0.85;

impl Piece {
    fn new(glyph: Glyph) -> Self {
        Self {
            x0: glyph.x0,
            x1: glyph.x1,
            base: glyph.base,
            size: glyph.size,
            glyphs: vec![glyph],
            apart: vec![false],
        }
    }

    pub fn top(&self) -> f32 {
        self.base - self.size * 0.78
    }

    pub fn bottom(&self) -> f32 {
        self.base + self.size * 0.22
    }

    pub fn middle(&self) -> f32 {
        self.base - self.size * 0.3
    }

    /// The size and the baseline that most of it has.
    fn settle(&mut self) {
        let mut sizes: Vec<(f32, f32)> = self.glyphs.iter().map(|g| (g.size, g.base)).collect();
        sizes.sort_by(|a, b| a.0.total_cmp(&b.0));
        self.size = sizes[sizes.len() / 2].0;
        let near = sizes.iter().filter(|s| (s.0 - self.size).abs() < 0.2);
        let mut bases: Vec<f32> = near.map(|s| s.1).collect();
        bases.sort_by(f32::total_cmp);
        self.base = bases[bases.len() / 2];
    }

    fn take(&mut self, other: Piece) {
        self.x0 = self.x0.min(other.x0);
        self.x1 = self.x1.max(other.x1);
        self.glyphs.extend(other.glyphs);
        self.apart.extend(other.apart);
    }

    /// The parts on either side of a line across it.
    pub fn split(self, x: f32) -> (Option<Piece>, Option<Piece>) {
        let mut parts: [Option<Piece>; 2] = [None, None];
        for (glyph, apart) in self.glyphs.into_iter().zip(self.apart) {
            let part = &mut parts[usize::from((glyph.x0 + glyph.x1) / 2.0 > x)];
            let mut one = Piece::new(glyph);
            one.apart = vec![apart];
            match part {
                Some(part) => part.take(one),
                None => *part = Some(one),
            }
        }
        let [mut a, mut b] = parts;
        a.iter_mut().chain(&mut b).for_each(Piece::settle);
        (a, b)
    }
}

/// How far one stretch is from another, or less than nothing if they overlap.
fn between(a: (f32, f32), b: (f32, f32)) -> f32 {
    (b.0 - a.1).max(a.0 - b.1)
}

pub fn pieces(glyphs: Vec<Glyph>) -> Vec<Piece> {
    let mut all: Vec<Piece> = Vec::new();
    let mut apart = false;
    for glyph in glyphs {
        if glyph.text.trim().is_empty() {
            apart = true;
            continue;
        }
        let written = std::mem::take(&mut apart);
        let fits = all.last().is_some_and(|piece| {
            let last = &piece.glyphs[piece.glyphs.len() - 1];
            let size = last.size.max(glyph.size);
            let gap = between((last.x0, last.x1), (glyph.x0, glyph.x1));
            let drop = (last.base - glyph.base).abs();
            let small = last.size.min(glyph.size) < size * 0.86;
            let level = drop < size * 0.12 || (small && drop < size * 0.5);
            level && gap < size * FAR && gap > size * -1.2
        });
        match all.last_mut() {
            Some(piece) if fits => {
                piece.x0 = piece.x0.min(glyph.x0);
                piece.x1 = piece.x1.max(glyph.x1);
                piece.glyphs.push(glyph);
                piece.apart.push(written);
            }
            _ => {
                let mut piece = Piece::new(glyph);
                piece.apart = vec![written];
                all.push(piece);
            }
        }
    }
    all.iter_mut().for_each(Piece::settle);
    joined(all)
}

/// Pieces of one line that touch, whichever order they were drawn in.
fn joined(mut all: Vec<Piece>) -> Vec<Piece> {
    all.sort_by(|a, b| a.base.total_cmp(&b.base));
    let mut done: Vec<Piece> = Vec::new();
    for piece in all {
        let twin = done.iter_mut().rev().take(60).find(|p| {
            let size = p.size.max(piece.size);
            (p.base - piece.base).abs() < size * 0.12
                && between((p.x0, p.x1), (piece.x0, piece.x1)) < size * FAR
                && p.size.min(piece.size) > size * 0.6
        });
        match twin {
            Some(twin) => twin.take(piece),
            None => done.push(piece),
        }
    }
    // One may have closed the gap between two others.
    let mut i = 0;
    while i < done.len() {
        let close = (i + 1..done.len().min(i + 60)).find(|j| {
            let (a, b) = (&done[i], &done[*j]);
            let size = a.size.max(b.size);
            (a.base - b.base).abs() < size * 0.12
                && between((a.x0, a.x1), (b.x0, b.x1)) < size * FAR
                && a.size.min(b.size) > size * 0.6
        });
        match close {
            Some(j) => {
                let piece = done.remove(j);
                done[i].take(piece);
            }
            None => i += 1,
        }
    }
    small(done)
}

/// Puts a raised number or a lowered one beside the word it belongs to.
fn small(mut all: Vec<Piece>) -> Vec<Piece> {
    let mut i = 0;
    while i < all.len() {
        let one = &all[i];
        let host = all.iter().enumerate().position(|(j, p)| {
            let gap = between((p.x0, p.x1), (one.x0, one.x1));
            let drop = p.base - one.base;
            j != i
                && one.size < p.size * 0.82
                && one.glyphs.len() < 12
                && (-0.3 * p.size..0.6 * p.size).contains(&drop)
                && gap < p.size * 0.35
        });
        match host {
            Some(host) => {
                let one = all.remove(i);
                let host = host - usize::from(host > i);
                all[host].take(one);
            }
            None => i += 1,
        }
    }
    all.iter_mut().for_each(Piece::settle);
    all
}

#[derive(Clone, Debug)]
pub struct Line {
    pub pieces: Vec<Piece>,
    pub x0: f32,
    pub x1: f32,
    pub base: f32,
    pub size: f32,
}

impl Line {
    pub fn top(&self) -> f32 {
        self.base - self.size * 0.78
    }

    pub fn is_bold(&self) -> bool {
        let mut letters = self.pieces.iter().flat_map(|p| &p.glyphs);
        letters.all(|g| g.face.bold || !g.text.chars().any(char::is_alphanumeric))
    }

    pub fn text(&self) -> String {
        self.spans().into_iter().map(|s| s.text).collect()
    }

    pub fn spans(&self) -> Vec<Span> {
        let mut spans: Vec<Span> = Vec::new();
        for (i, piece) in self.pieces.iter().enumerate() {
            let mut next = spans_of(piece, self.base, self.size);
            if i > 0
                && let Some(first) = next.first_mut()
            {
                first.text.insert(0, ' ');
            }
            for span in next {
                push(&mut spans, span);
            }
        }
        // A space after raised letters stands on the line.
        for i in 1..spans.len() {
            if spans[i - 1].shift != Shift::None && spans[i - 1].text.ends_with(' ') {
                spans[i - 1].text.pop();
                spans[i].text.insert(0, ' ');
            }
        }
        if self.is_backwards() && self.pieces.len() > 1 {
            // Pieces far apart are read from the right as well.
            let mut other = Line {
                pieces: self.pieces.iter().rev().cloned().collect(),
                ..self.clone()
            };
            other.x0 = f32::NAN;
            return other.spans();
        }
        spans
    }

    pub fn is_backwards(&self) -> bool {
        let text = || self.pieces.iter().flat_map(|p| &p.glyphs);
        let count = |f: fn(char) -> bool| {
            text()
                .flat_map(|g| g.text.chars())
                .filter(|c| f(*c))
                .count()
        };
        !self.x0.is_nan() && count(runs_right_to_left) > count(is_left_to_right)
    }
}

/// Pieces at the same height, from left to right.
pub fn lines(mut pieces: Vec<Piece>) -> Vec<Line> {
    pieces.sort_by(|a, b| a.base.total_cmp(&b.base));
    let mut all: Vec<Line> = Vec::new();
    for piece in pieces {
        let same = all.iter_mut().rev().take(8).find(|l| {
            let size = l.size.min(piece.size);
            (l.base - piece.base).abs() < size * 0.35
                && l.pieces
                    .iter()
                    .all(|p| between((p.x0, p.x1), (piece.x0, piece.x1)) > -size * 0.3)
        });
        match same {
            Some(line) => {
                line.x0 = line.x0.min(piece.x0);
                line.x1 = line.x1.max(piece.x1);
                line.size = line.size.max(piece.size);
                line.pieces.push(piece);
            }
            None => all.push(Line {
                x0: piece.x0,
                x1: piece.x1,
                base: piece.base,
                size: piece.size,
                pieces: vec![piece],
            }),
        }
    }
    for line in &mut all {
        line.pieces.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    }
    all
}

pub fn runs_right_to_left(c: char) -> bool {
    matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}')
        && !c.is_numeric()
}

fn is_left_to_right(c: char) -> bool {
    c.is_alphanumeric() && !runs_right_to_left(c)
}

/// Written without spaces between words.
pub fn is_dense(c: char) -> bool {
    matches!(c as u32,
        0x2e80..=0x30ff | 0x3130..=0x9fff | 0xf900..=0xfaff | 0xff00..=0xffef | 0x20000..=0x3ffff
        | 0x0e00..=0x0eff | 0x1000..=0x109f | 0x1780..=0x17ff)
        && !matches!(c as u32, 0x3130..=0x318f)
}

struct Unit {
    text: String,
    face: Face,
    shift: Shift,
    link: Option<usize>,
}

fn spans_of(piece: &Piece, base: f32, size: f32) -> Vec<Span> {
    let backwards = piece
        .glyphs
        .iter()
        .any(|g| g.text.chars().any(runs_right_to_left));
    let mut order: Vec<usize> = (0..piece.glyphs.len()).collect();
    let x = |i: &usize| piece.glyphs[*i].x0;
    let stray = |w: &[usize]| x(&w[1]) < x(&w[0]) - piece.glyphs[w[0]].size * 0.6;
    if backwards || order.windows(2).any(stray) {
        order.sort_by(|a, b| x(a).total_cmp(&x(b)));
    }
    let gaps: Vec<f32> = order
        .windows(2)
        .map(|w| {
            let (a, b) = (&piece.glyphs[w[0]], &piece.glyphs[w[1]]);
            (b.x0 - a.x1) / a.size.max(b.size)
        })
        .collect();
    let written = piece.apart.iter().skip(1).filter(|a| **a).count();
    let mut sorted = gaps.clone();
    sorted.sort_by(f32::total_cmp);
    let usual = sorted
        .get(sorted.len() / 2)
        .copied()
        .unwrap_or(0.0)
        .max(0.0);
    let wide = match written * 14 >= gaps.len().max(1) {
        // The spaces are written down; other gaps are only for looks.
        true => 0.2 + usual,
        false => 0.16 + if gaps.len() > 4 { usual } else { 0.0 },
    };

    let mut units: Vec<Unit> = Vec::new();
    for (n, at) in order.iter().enumerate() {
        let glyph = &piece.glyphs[*at];
        let drop = base - glyph.base;
        let shift = match glyph.size < size * 0.86 {
            true if drop > size * 0.15 => Shift::Up,
            true if drop < size * -0.08 => Shift::Down,
            _ => Shift::None,
        };
        if n > 0 {
            let before = &piece.glyphs[order[n - 1]];
            // Read from the right, a space stands before the letter it follows.
            let written = match *at > order[n - 1] {
                true => piece.apart[*at] && *at == order[n - 1] + 1,
                false => piece.apart[order[n - 1]] && order[n - 1] == *at + 1,
            };
            let dense = |t: &str| t.chars().all(is_dense);
            let wide = match dense(&before.text) && dense(&glyph.text) {
                true => 0.6,
                false => wide,
            };
            if written || gaps[n - 1] > wide {
                units.push(Unit {
                    text: " ".into(),
                    face: glyph.face,
                    shift: Shift::None,
                    link: glyph.link.filter(|l| before.link == Some(*l)),
                });
            }
        }
        units.push(Unit {
            text: folded(&glyph.text),
            face: glyph.face,
            shift,
            link: glyph.link,
        });
    }
    if backwards {
        units = logical(units);
    }
    let mut spans = Vec::new();
    for unit in units {
        push(
            &mut spans,
            Span {
                text: unit.text,
                face: unit.face,
                shift: unit.shift,
                link: unit.link,
            },
        );
    }
    spans
}

fn push(spans: &mut Vec<Span>, span: Span) {
    match spans.last_mut() {
        Some(last)
            if last.link == span.link
                && ((last.face == span.face && last.shift == span.shift)
                    || span.text.trim().is_empty()) =>
        {
            last.text.push_str(&span.text);
        }
        _ => spans.push(span),
    }
}

/// Letters that are one shape on paper, as the letters they stand for.
fn folded(text: &str) -> String {
    let shape = |c: char| matches!(c as u32, 0xfb00..=0xfb4f | 0xfb50..=0xfdfb | 0xfe70..=0xfefc);
    match text.chars().any(shape) {
        true => text.nfkc().collect(),
        false => text.to_string(),
    }
}

/// From the order on paper to the order of reading.
fn logical(units: Vec<Unit>) -> Vec<Unit> {
    #[derive(Clone, Copy, PartialEq)]
    enum Way {
        Left,
        Right,
        Either,
    }
    let way = |u: &Unit| {
        let mut all = u.text.chars();
        match all.clone().any(runs_right_to_left) {
            true => Way::Right,
            false if all.any(is_left_to_right) => Way::Left,
            false => Way::Either,
        }
    };
    let ways: Vec<Way> = units.iter().map(way).collect();
    let count = |w: Way| ways.iter().filter(|x| **x == w).count();
    let base = match count(Way::Right) >= count(Way::Left) {
        true => Way::Right,
        false => Way::Left,
    };
    // What stands between two of one kind goes with them, the rest with the line.
    let mut settled = ways.clone();
    let mut i = 0;
    while i < ways.len() {
        if ways[i] != Way::Either {
            i += 1;
            continue;
        }
        let end = (i..ways.len())
            .find(|j| ways[*j] != Way::Either)
            .unwrap_or(ways.len());
        let before = i.checked_sub(1).map_or(base, |b| ways[b]);
        let after = ways.get(end).copied().unwrap_or(base);
        settled[i..end].fill(if before == after { before } else { base });
        i = end;
    }
    let mut runs: Vec<(Way, Vec<Unit>)> = Vec::new();
    for (unit, way) in units.into_iter().zip(settled) {
        match runs.last_mut() {
            Some((last, run)) if *last == way => run.push(unit),
            _ => runs.push((way, vec![unit])),
        }
    }
    if base == Way::Right {
        runs.reverse();
    }
    let turn = |(way, mut run): (Way, Vec<Unit>)| {
        if way == Way::Right {
            run.reverse();
        }
        run
    };
    runs.into_iter().flat_map(turn).collect()
}

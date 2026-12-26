//! Lines that come back on every page: titles at the top, page numbers at the
//! bottom. They belong to the paper and not to the text.

use std::collections::HashMap;

use crate::lines::Piece;

/// How much of the page, at either end, may hold them.
const EDGE: f32 = 0.13;

/// Lines nearer than this, in letter heights, are of one text.
const CLOSE: f32 = 1.45;

/// What a line says, with every number the same.
fn shape(piece: &Piece) -> String {
    let text: String = piece.glyphs.iter().map(|g| g.text.as_str()).collect();
    let mut shape = String::new();
    for c in text.chars() {
        let c = if c.is_numeric() { '#' } else { c };
        if !(c == '#' && shape.ends_with('#')) {
            shape.push(c);
        }
    }
    shape
}

fn at_edge(piece: &Piece, height: f32) -> bool {
    let y = piece.middle();
    y < height * EDGE || y > height * (1.0 - EDGE)
}

/// A number of a page, alone or as in `Page 3 of 12` and `- 3 -`.
fn is_number(shape: &str) -> bool {
    let bare: String = shape
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '#')
        .collect();
    matches!(
        bare.to_lowercase().as_str(),
        "#" | "page#" | "page#of#" | "#of#" | "p#"
    ) || (!bare.is_empty() && bare.len() < 7 && bare.chars().all(|c| "ivxlc".contains(c)))
}

/// Takes them out of all pages, each given with its height.
pub fn removed(pages: &mut [(f32, Vec<Piece>)]) {
    // A line counts once a page, and only where the others have it too.
    let mut seen: HashMap<(String, i32), Vec<usize>> = HashMap::new();
    for (n, (height, pieces)) in pages.iter().enumerate() {
        for piece in pieces.iter().filter(|p| at_edge(p, *height)) {
            let at = (piece.base / 4.0).round() as i32;
            for near in [at - 1, at, at + 1] {
                let pages = seen.entry((shape(piece), near)).or_default();
                if pages.last() != Some(&n) {
                    pages.push(n);
                }
            }
        }
    }
    let count = pages.len();
    for (n, (height, pieces)) in pages.iter_mut().enumerate() {
        let gone = |piece: &Piece| {
            if !at_edge(piece, *height) {
                return false;
            }
            let shape = shape(piece);
            let at = (piece.base / 4.0).round() as i32;
            let on = seen.get(&(shape.clone(), at)).map_or(&[][..], |p| p);
            // On facing pages it is every other one, and a chapter may have
            // its own.
            let close = on.iter().filter(|p| p.abs_diff(n) <= 4).count();
            let number = is_number(&shape) && piece.middle() > *height * 0.9;
            close >= 3 || (count <= 3 && close >= 2) || (number && (close >= 2 || count == 1))
        };
        let gone: Vec<bool> = pieces.iter().map(gone).collect();
        // The first line of the text may be on other pages too, but it isn't
        // as far from the next one as a title is.
        let stays: Vec<(f32, f32)> = pieces
            .iter()
            .zip(&gone)
            .filter(|(_, gone)| !**gone)
            .map(|(p, _)| (p.base, p.size))
            .collect();
        let gone: Vec<bool> = pieces
            .iter()
            .zip(gone)
            .map(|(p, gone)| {
                let top = p.middle() < *height / 2.0;
                let inward = |b: f32| if top { b - p.base } else { p.base - b };
                let next = stays
                    .iter()
                    .filter(|s| inward(s.0) > p.size * 0.3)
                    .min_by(|a, b| inward(a.0).total_cmp(&inward(b.0)));
                let apart = next.is_none_or(|n| inward(n.0) > p.size.max(n.1) * CLOSE);
                gone && (apart || is_number(&shape(p)))
            })
            .collect();
        // The first row of a table may have a number where others do. A line
        // goes only as a whole.
        let level = |a: &Piece, b: &Piece| (a.base - b.base).abs() < a.size.max(b.size) * 0.3;
        let whole: Vec<bool> = pieces
            .iter()
            .map(|a| {
                pieces
                    .iter()
                    .zip(&gone)
                    .all(|(b, gone)| *gone || !level(a, b))
            })
            .collect();
        let mut whole = whole.into_iter();
        pieces.retain(|_| whole.next() != Some(true));
    }
}

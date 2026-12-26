//! The parts of a page, in the order they are read: what stands above
//! columns, each column, and what stands below them.

use crate::grid::Grid;
use crate::lines::{Piece, runs_right_to_left};

#[derive(Clone, Debug)]
pub enum Item {
    Text(Piece),
    Grid(Grid),
}

impl Item {
    pub fn across(&self) -> (f32, f32) {
        match self {
            Item::Text(p) => (p.x0, p.x1),
            Item::Grid(g) => (g.x0, g.x1),
        }
    }

    pub fn down(&self) -> (f32, f32) {
        match self {
            Item::Text(p) => (p.top(), p.bottom()),
            Item::Grid(g) => (g.y0, g.y1),
        }
    }

    fn size(&self) -> f32 {
        match self {
            Item::Text(p) => p.size,
            Item::Grid(_) => 10.0,
        }
    }
}

/// A column narrower than this many letter heights is part of a table.
const NARROWEST: f32 = 9.0;
/// With fewer, the lines beside each other must be the rows of a table.
const FEWEST_LINES: usize = 3;

struct Gutter {
    x: f32,
    top: f32,
    bottom: f32,
    worth: f32,
}

pub fn parts(items: Vec<Item>) -> Vec<Vec<Item>> {
    let backwards = {
        let text = items.iter().filter_map(|i| match i {
            Item::Text(p) => Some(p),
            Item::Grid(_) => None,
        });
        let letters = text.flat_map(|p| &p.glyphs).flat_map(|g| g.text.chars());
        let (r, all) = letters.fold((0, 0), |(r, n), c| {
            (
                r + usize::from(runs_right_to_left(c)),
                n + usize::from(c.is_alphabetic()),
            )
        });
        r * 2 > all
    };
    let mut done = Vec::new();
    cut(items, backwards, 0, &mut done);
    done
}

fn cut(items: Vec<Item>, backwards: bool, depth: usize, done: &mut Vec<Vec<Item>>) {
    let best = match items.len() {
        0 => return,
        1..6 => None,
        _ if depth > 24 => None,
        _ => gutter(&items),
    };
    let Some(gutter) = best else {
        done.push(items);
        return;
    };
    let [mut above, mut left, mut right, mut below] = [const { Vec::new() }; 4];
    for item in items {
        let (top, bottom) = item.down();
        let middle = (top + bottom) / 2.0;
        let (x0, x1) = item.across();
        if middle < gutter.top {
            above.push(item);
        } else if middle > gutter.bottom {
            below.push(item);
        } else if (x0 + x1) / 2.0 < gutter.x {
            left.push(item);
        } else {
            right.push(item);
        }
    }
    let (first, second) = if backwards {
        (right, left)
    } else {
        (left, right)
    };
    for part in [above, first, second, below] {
        cut(part, backwards, depth + 1, done);
    }
}

/// The best white strip that has text on both sides.
fn gutter(items: &[Item]) -> Option<Gutter> {
    let mut sizes: Vec<f32> = items.iter().map(Item::size).collect();
    sizes.sort_by(f32::total_cmp);
    let size = sizes[sizes.len() / 2];
    let wide = (size * 0.9).max(6.0);
    let mut edges: Vec<f32> = items.iter().map(|i| i.across().1).collect();
    edges.sort_by(f32::total_cmp);
    edges.dedup_by(|a, b| (*a - *b).abs() < 0.5);
    let downs = || items.iter().map(Item::down);
    let start = downs().map(|d| d.0).fold(f32::MAX, f32::min);
    let end = downs().map(|d| d.1).fold(f32::MIN, f32::max);
    // On the far side of the last beginning there is nothing to stand beside.
    let last = items.iter().map(|i| i.across().0).fold(f32::MIN, f32::max);
    edges.retain(|e| *e < last);
    let mut best: Option<Gutter> = None;
    for edge in edges {
        let (from, to) = (edge + 0.1, edge + wide);
        let crosses = |i: &&Item| i.across().0 < to && i.across().1 > from;
        let mut walls: Vec<(f32, f32)> = items.iter().filter(crosses).map(Item::down).collect();
        walls.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut top = f32::MIN;
        for wall in walls.into_iter().chain([(f32::MAX, f32::MAX)]) {
            let tall = wall.0.min(end) - top.max(start);
            if tall > size * 2.0
                && best.as_ref().is_none_or(|b| tall > b.worth)
                && let Some((worth, (top, bottom))) = worth(items, from, (top, wall.0), size)
                    .or_else(|| pair(items, from, (top, wall.0), size))
                && best.as_ref().is_none_or(|b| worth > b.worth)
            {
                best = Some(Gutter {
                    x: edge + wide / 2.0,
                    top,
                    bottom,
                    worth,
                });
            }
            top = top.max(wall.1);
        }
    }
    best
}

/// Two short pieces of text beside each other, which aren't the rows of a
/// table when they begin at different heights.
fn pair(items: &[Item], x: f32, (top, bottom): (f32, f32), size: f32) -> Option<Strip> {
    let inside = || {
        items.iter().filter(|i| {
            let (a, b) = i.down();
            let middle = (a + b) / 2.0;
            middle > top && middle < bottom
        })
    };
    let reach = |right: bool| {
        let side = inside().filter(|i| (i.across().1 > x) == right);
        side.map(Item::down)
            .fold((f32::MAX, f32::MIN), |(a, b), d| (a.min(d.0), b.max(d.1)))
    };
    let (left, right) = (reach(false), reach(true));
    let short = if left.1 - left.0 < right.1 - right.0 {
        left
    } else {
        right
    };
    let window = (short.0 - size * 0.9, short.1 + size * 0.9);
    let near: Vec<Item> = inside()
        .filter(|i| i.down().1 > window.0 && i.down().0 < window.1)
        .cloned()
        .collect();
    let (left, right): (Vec<&Item>, Vec<&Item>) = near.iter().partition(|i| i.across().1 <= x);
    let first = |side: &[&Item]| side.iter().map(|i| i.down().0).fold(f32::MAX, f32::min);
    let level = (first(&left) - first(&right)).abs() < size * 0.3;
    let beside = left.iter().any(|a| {
        let (top, bottom) = a.down();
        let meets = |b: &&Item| b.down().0 < bottom - size * 0.3 && b.down().1 > top + size * 0.3;
        right.iter().any(meets)
    });
    let few = |side: &[&Item]| side.len() < 2 || side.len() > 4;
    if level || !beside || few(&left) || few(&right) {
        return None;
    }
    let (worth, _) = columns(&near, x, window, size, 2)?;
    Some((worth, window))
}

/// How tall it is, and from where to where it goes.
type Strip = (f32, (f32, f32));

/// How tall the text on both sides is, if both are columns of text and not of
/// a table.
fn worth(items: &[Item], x: f32, within: (f32, f32), size: f32) -> Option<Strip> {
    columns(items, x, within, size, FEWEST_LINES)
}

fn columns(
    items: &[Item],
    x: f32,
    (top, bottom): (f32, f32),
    size: f32,
    fewest: usize,
) -> Option<Strip> {
    let inside = items.iter().filter(|i| {
        let (a, b) = i.down();
        let middle = (a + b) / 2.0;
        middle > top && middle < bottom
    });
    let (left, right): (Vec<&Item>, Vec<&Item>) = inside.partition(|i| i.across().1 <= x);
    let mut reach = (f32::MIN, f32::MAX);
    for side in [&left, &right] {
        let x0 = side.iter().map(|i| i.across().0).fold(f32::MAX, f32::min);
        let x1 = side.iter().map(|i| i.across().1).fold(f32::MIN, f32::max);
        let grid = side.iter().any(|i| matches!(i, Item::Grid(_)));
        let mut rows: Vec<(f32, f32, f32)> = side
            .iter()
            .map(|i| (i.down().0, i.across().0, i.across().1))
            .collect();
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut lines: Vec<(f32, f32, f32)> = Vec::new();
        for row in rows {
            match lines.last_mut() {
                Some(l) if row.0 - l.0 < size * 0.4 => {
                    l.1 = l.1.min(row.1);
                    l.2 = l.2.max(row.2);
                }
                _ => lines.push(row),
            }
        }
        let full = lines
            .iter()
            .filter(|l| l.2 - l.1 > (x1 - x0) * 0.62)
            .count();
        if x1 - x0 < size * NARROWEST {
            return None;
        }
        if !grid && (lines.len() < fewest || full * 5 < lines.len() * 2) {
            return None;
        }
        let downs = || side.iter().map(|i| i.down());
        reach.0 = reach.0.max(downs().map(|d| d.0).fold(f32::MAX, f32::min));
        reach.1 = reach.1.min(downs().map(|d| d.1).fold(f32::MIN, f32::max));
    }
    let tall = reach.1 - reach.0;
    (tall > size * if fewest < FEWEST_LINES { 0.8 } else { 2.0 }).then_some((tall, (top, bottom)))
}

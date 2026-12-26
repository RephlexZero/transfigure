//! Tables: those with lines drawn around their cells, and those that only
//! line up.

use crate::glyphs::Rule;
use crate::lines::{Line, Piece, lines};

#[derive(Clone, Debug)]
pub struct Grid {
    pub x0: f32,
    pub x1: f32,
    pub y0: f32,
    pub y1: f32,
    pub widths: Vec<f32>,
    pub rows: Vec<Vec<Square>>,
}

#[derive(Clone, Debug, Default)]
pub struct Square {
    pub pieces: Vec<Piece>,
    pub across: u32,
    pub down: u32,
}

const NEAR: f32 = 2.5;
const MOST_LINES: usize = 4000;

/// Lines that lie on top of each other, as one.
fn merged(rules: &[Rule], upright: bool) -> Vec<Rule> {
    let mut all: Vec<Rule> = rules
        .iter()
        .filter(|r| r.upright == upright)
        .copied()
        .collect();
    all.sort_by(|a, b| a.at.total_cmp(&b.at).then(a.from.total_cmp(&b.from)));
    let mut done: Vec<Rule> = Vec::new();
    for rule in all {
        let same = done.iter_mut().rev().take(80).find(|r| {
            (r.at - rule.at).abs() < NEAR && rule.from <= r.to + NEAR && rule.to >= r.from - NEAR
        });
        match same {
            Some(same) => {
                same.from = same.from.min(rule.from);
                same.to = same.to.max(rule.to);
            }
            None => done.push(rule),
        }
    }
    done
}

fn steps(mut all: Vec<f32>) -> Vec<f32> {
    all.sort_by(f32::total_cmp);
    all.dedup_by(|a, b| (*a - *b).abs() < NEAR * 1.6);
    all
}

/// Takes the tables with lines around their cells out of the page.
pub fn ruled(rules: &[Rule], pieces: Vec<Piece>) -> (Vec<Grid>, Vec<Piece>) {
    let (flat, tall) = (merged(rules, false), merged(rules, true));
    if flat.len() < 2 || tall.len() < 2 || flat.len() + tall.len() > MOST_LINES {
        return (Vec::new(), pieces);
    }
    let meets = |h: &Rule, v: &Rule| {
        v.at > h.from - NEAR && v.at < h.to + NEAR && h.at > v.from - NEAR && h.at < v.to + NEAR
    };
    // Lines that meet belong to one table.
    let mut seen = vec![false; flat.len()];
    let mut grids = Vec::new();
    let mut rest = pieces;
    for start in 0..flat.len() {
        if std::mem::replace(&mut seen[start], true) {
            continue;
        }
        let (mut across, mut down) = (vec![start], Vec::<usize>::new());
        let mut next = 0;
        while next < across.len() {
            for (v, rule) in tall.iter().enumerate() {
                if !down.contains(&v) && meets(&flat[across[next]], rule) {
                    down.push(v);
                    for (h, other) in flat.iter().enumerate() {
                        if !seen[h] && meets(other, rule) {
                            seen[h] = true;
                            across.push(h);
                        }
                    }
                }
            }
            next += 1;
        }
        let ys = steps(across.iter().map(|h| flat[*h].at).collect());
        let xs = steps(down.iter().map(|v| tall[*v].at).collect());
        if xs.len() < 2 || ys.len() < 2 || (xs.len() - 1) * (ys.len() - 1) < 2 {
            continue;
        }
        let down: Vec<Rule> = down.iter().map(|v| tall[*v]).collect();
        let across: Vec<Rule> = across.iter().map(|h| flat[*h]).collect();
        let (grid, left) = fill(&xs, &ys, &across, &down, rest);
        rest = left;
        grids.extend(grid);
    }
    (grids, rest)
}

fn fill(
    xs: &[f32],
    ys: &[f32],
    flat: &[Rule],
    tall: &[Rule],
    pieces: Vec<Piece>,
) -> (Option<Grid>, Vec<Piece>) {
    let (cols, rows) = (xs.len() - 1, ys.len() - 1);
    if cols * rows > 20_000 {
        return (None, pieces);
    }
    let there = |rules: &[Rule], at: f32, along: f32| {
        let on = |r: &Rule| (r.at - at).abs() < NEAR * 1.6 && r.from < along && r.to > along;
        rules.iter().any(on)
    };
    // How far each cell reaches before there is a line.
    let mut owner = vec![usize::MAX; cols * rows];
    let mut spans = Vec::new();
    for r in 0..rows {
        for c in 0..cols {
            if owner[r * cols + c] != usize::MAX {
                continue;
            }
            let (y, x) = ((ys[r] + ys[r + 1]) / 2.0, (xs[c] + xs[c + 1]) / 2.0);
            let mut across = 1;
            while c + across < cols
                && owner[r * cols + c + across] == usize::MAX
                && !there(tall, xs[c + across], y)
            {
                across += 1;
            }
            let mut down = 1;
            while r + down < rows && !there(flat, ys[r + down], x) {
                down += 1;
            }
            for i in 0..down {
                for j in 0..across {
                    owner[(r + i) * cols + c + j] = spans.len();
                }
            }
            spans.push((r, c, across, down));
        }
    }
    let (x0, x1, y0, y1) = (xs[0], xs[cols], ys[0], ys[rows]);
    let mut cells: Vec<Vec<Piece>> = vec![Vec::new(); spans.len()];
    let mut rest = Vec::new();
    let mut inside = Vec::new();
    for piece in pieces {
        let (x, y) = ((piece.x0 + piece.x1) / 2.0, piece.middle());
        match x > x0 && x < x1 && y > y0 && y < y1 {
            true => inside.push(piece),
            false => rest.push(piece),
        }
    }
    let whole = inside.clone();
    let mut crossing = 0;
    for mut piece in inside {
        let y = piece.middle();
        let row = (0..rows).find(|r| y < ys[r + 1]).unwrap_or(rows - 1);
        let mut least = 0;
        loop {
            let col = |x: f32| (0..cols).find(|c| x < xs[c + 1]).unwrap_or(cols - 1);
            let cell = owner[row * cols + col(piece.x0 + 0.5).max(least)];
            let (_, c, across, _) = spans[cell];
            let wall = xs[c + across];
            if piece.x1 <= wall + NEAR || c + across >= cols {
                cells[cell].push(piece);
                break;
            }
            // Where a word stands across a line, the line isn't a cell's.
            let cut = piece
                .glyphs
                .iter()
                .any(|g| g.x0 < wall - g.size * 0.2 && g.x1 > wall + g.size * 0.2);
            crossing += usize::from(cut);
            // A letter on the line is on the far side of it from here on.
            least = c + across;
            let (left, right) = piece.split(wall);
            cells[cell].extend(left);
            match right {
                Some(right) => piece = right,
                None => break,
            }
        }
    }
    let full = cells.iter().filter(|c| !c.is_empty()).count();
    if full < 2 || crossing > full / 4 || full * 5 < spans.len() {
        rest.extend(whole);
        return (None, rest);
    }
    let mut table: Vec<Vec<Square>> = vec![Vec::new(); rows];
    for ((r, _, across, down), pieces) in spans.into_iter().zip(cells) {
        table[r].push(Square {
            pieces,
            across: across as u32,
            down: down as u32,
        });
    }
    let grid = Grid {
        x0,
        x1,
        y0,
        y1,
        widths: xs.windows(2).map(|w| w[1] - w[0]).collect(),
        rows: table,
    };
    (Some(grid), rest)
}

/// White strips down the lines that are wide enough to stand between columns.
fn gaps(lines: &[&Line]) -> Vec<(f32, f32)> {
    let size = lines.iter().map(|l| l.size).fold(0.0, f32::max);
    let mut taken: Vec<(f32, f32)> = lines
        .iter()
        .flat_map(|l| l.pieces.iter().map(|p| (p.x0, p.x1)))
        .collect();
    taken.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut gaps = Vec::new();
    let mut end = f32::MAX;
    for (from, to) in taken {
        if end != f32::MAX && from - end > size * 0.8 {
            gaps.push((end, from));
        }
        end = if end == f32::MAX { to } else { end.max(to) };
    }
    gaps
}

const FEWEST_ROWS: usize = 3;

/// The length of the table that begins at this line, and its columns' gaps.
pub fn aligned(lines: &[Line]) -> Option<(usize, Vec<(f32, f32)>)> {
    let split = |l: &Line| l.pieces.len() > 1;
    if !lines.first().is_some_and(split) {
        return None;
    }
    let mut best = None;
    let mut taken: Vec<&Line> = Vec::new();
    let mut rows = 0;
    let mut most = 0;
    for (i, line) in lines.iter().enumerate().take(400) {
        if let Some(last) = taken.last()
            && line.base - last.base > last.size.max(line.size) * 4.0
        {
            break;
        }
        taken.push(line);
        let gaps = gaps(&taken);
        most = most.max(gaps.len());
        // One long line that fills a gap ends the table.
        if gaps.is_empty() || gaps.len() * 2 < most {
            break;
        }
        if split(line) {
            rows += 1;
            if rows >= FEWEST_ROWS {
                best = Some((i + 1, gaps));
            }
        } else if taken.iter().rev().take_while(|l| !split(l)).count() > 2 {
            break;
        }
    }
    best
}

/// A table from lines whose words stand under each other.
pub fn table(all: &[Line], gaps: &[(f32, f32)]) -> Grid {
    let walls: Vec<f32> = gaps.iter().map(|g| (g.0 + g.1) / 2.0).collect();
    let col = |p: &Piece| walls.iter().filter(|w| **w < (p.x0 + p.x1) / 2.0).count();
    let mut rows: Vec<Vec<Square>> = Vec::new();
    let mut last = f32::MIN;
    for line in all {
        let mut row = vec![
            Square {
                across: 1,
                down: 1,
                pieces: Vec::new()
            };
            walls.len() + 1
        ];
        for piece in &line.pieces {
            row[col(piece)].pieces.push(piece.clone());
        }
        // A line that has nothing in the first column goes on with the row.
        let goes_on = row[0].pieces.is_empty() && line.base - last < line.size * 1.45;
        match rows.last_mut() {
            Some(before) if goes_on => {
                for (a, b) in before.iter_mut().zip(row) {
                    a.pieces.extend(b.pieces);
                }
            }
            _ => rows.push(row),
        }
        last = line.base;
    }
    let x0 = all.iter().map(|l| l.x0).fold(f32::MAX, f32::min);
    let x1 = all.iter().map(|l| l.x1).fold(f32::MIN, f32::max);
    let edges: Vec<f32> = [x0].into_iter().chain(walls).chain([x1]).collect();
    Grid {
        x0,
        x1,
        y0: all.first().map_or(0.0, Line::top),
        y1: all.last().map_or(0.0, |l| l.base),
        widths: edges.windows(2).map(|w| w[1] - w[0]).collect(),
        rows,
    }
}

impl Square {
    pub fn lines(&self) -> Vec<Line> {
        lines(self.pieces.clone())
    }
}

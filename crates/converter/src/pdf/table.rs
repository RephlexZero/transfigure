//! Tables. One that is too wide is first set smaller, then on a page turned
//! sideways, and then cut into parts that each repeat the first column. A
//! row that is too tall goes on over the page, under the header again.

use std::rc::Rc;

use super::layout::{self, Around, Draw, EDGE, Kind, Layout, SHADE, Slab, Tag, Turn};
use super::text::Rgb;
use crate::doc::model;

const SCALES: [f32; 5] = [1.0, 0.9, 0.8, 0.7, 0.6];

struct Cell {
    column: usize,
    across: usize,
    down: usize,
    fill: Option<Rgb>,
    pieces: Vec<layout::Piece>,
    widths: [f32; 2],
}

pub struct Piece {
    columns: usize,
    header: usize,
    rows: Vec<Vec<Cell>>,
    /// What the source gives the columns.
    given: Vec<f32>,
    /// The narrowest and the widest each column asks to be, without padding.
    asked: Vec<[f32; 2]>,
    pad: [f32; 2],
    grid: bool,
    nested: bool,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub cells: Vec<Placed>,
    pad: f32,
    grid: bool,
    /// The rows to repeat above it at the top of a page.
    pub heads: Rc<Vec<Slab>>,
}

#[derive(Clone, Debug)]
pub struct Placed {
    pub x: f32,
    pub width: f32,
    /// How far in its content sits.
    inset: f32,
    fill: Option<Rgb>,
    pub slabs: Vec<Slab>,
    /// Whether its upper and lower edges are its own, or it goes on there.
    ends: [bool; 2],
}

impl Placed {
    /// The same cell with nothing in it.
    fn shell(&self) -> Self {
        Self {
            slabs: Vec::new(),
            ..*self
        }
    }
}

fn content(slabs: &[Slab]) -> f32 {
    slabs
        .iter()
        .enumerate()
        .map(|(i, s)| s.height + if i > 0 { s.gap } else { 0.0 })
        .sum()
}

pub fn prepare(layout: &mut Layout, table: &model::Table, around: &Around) -> Piece {
    let own = layout.doc.body.is_some();
    let tag = layout.tag(Kind::Table, around.tag);
    let grid = table.grid();
    let columns = grid.iter().map(Vec::len).max().unwrap_or(0);
    let header = table.header_rows.min(grid.len().saturating_sub(1));
    let pad = if own { [5.4, 1.5] } else { [5.0, 4.0] };
    let mut asked = vec![[0.0f32; 2]; columns];
    let mut rows = Vec::new();
    for (r, row) in grid.iter().enumerate() {
        let line = layout.tag(Kind::Row, tag);
        let mut cells = Vec::new();
        for (column, cell) in row.iter().enumerate() {
            let Some(cell) = cell else { continue };
            let across = (cell.across.max(1) as usize).min(columns - column);
            let down = (cell.down.max(1) as usize).min(grid.len() - r);
            let kind = if r < header {
                Kind::HeadCell
            } else {
                Kind::Cell([across as u32, down as u32])
            };
            let within = Around {
                size: layout::cell_size(layout.doc),
                bold: r < header,
                cell: true,
                list: 0,
                tag: layout.tag(kind, line),
                ..around.clone()
            };
            let pieces = layout.prepare_all(&cell.blocks, &within);
            let widths = pieces
                .iter()
                .map(|p| layout.widths(p))
                .fold([0.0f32; 2], |a, b| [a[0].max(b[0]), a[1].max(b[1])]);
            if across == 1 {
                let ask = &mut asked[column];
                *ask = [ask[0].max(widths[0]), ask[1].max(widths[1])];
            }
            cells.push(Cell {
                column,
                across,
                down,
                fill: cell.fill.or((r < header && !own).then_some(SHADE)),
                pieces,
                widths,
            });
        }
        rows.push(cells);
    }
    // A merged cell spreads what it asks for over its columns.
    for cell in rows.iter().flatten().filter(|c| c.across > 1) {
        let under = &mut asked[cell.column..cell.column + cell.across];
        let between = 2.0 * pad[0] * (cell.across - 1) as f32;
        for which in [0, 1] {
            let have: f32 = under.iter().map(|a| a[which]).sum();
            let more = (cell.widths[which] - between - have) / cell.across as f32;
            if more > 0.0 {
                under.iter_mut().for_each(|a| a[which] += more);
            }
        }
    }
    let given = if table.widths.len() == columns && table.widths.iter().all(|w| *w > 0.0) {
        table.widths.clone()
    } else {
        Vec::new()
    };
    Piece {
        columns,
        header,
        rows,
        given,
        asked,
        pad,
        grid: own,
        nested: around.cell,
    }
}

/// Shares a width out: every column what it can't do without, and the rest
/// in proportion to what each would still like.
fn share(asked: &[[f32; 2]], width: f32) -> Vec<f32> {
    let least: f32 = asked.iter().map(|a| a[0]).sum();
    let most: f32 = asked.iter().map(|a| a[1]).sum();
    if most <= width {
        return asked.iter().map(|a| a[1]).collect();
    }
    if least >= width {
        return fill_up(asked.iter().map(|a| a[0]).collect(), width);
    }
    let part = (width - least) / (most - least).max(0.01);
    asked.iter().map(|a| a[0] + (a[1] - a[0]) * part).collect()
}

/// Narrow columns keep what they ask for; the wide ones split what is left.
fn fill_up(asked: Vec<f32>, width: f32) -> Vec<f32> {
    let mut order: Vec<usize> = (0..asked.len()).collect();
    order.sort_by(|a, b| asked[*a].total_cmp(&asked[*b]));
    let mut widths = vec![0.0; asked.len()];
    let mut left = width;
    for (done, &i) in order.iter().enumerate() {
        widths[i] = asked[i].min(left / (asked.len() - done) as f32);
        left -= widths[i];
    }
    widths
}

impl Piece {
    pub fn widths(&self) -> [f32; 2] {
        let pads = 2.0 * self.pad[0] * self.columns as f32;
        [0, 1].map(|which| self.asked.iter().map(|a| a[which]).sum::<f32>() + pads)
    }

    /// The least these columns can do with. A word that would take most of a
    /// page is broken instead.
    fn least(&self, columns: &[usize], width: f32) -> f32 {
        let most = width / (columns.len().min(3)) as f32;
        columns
            .iter()
            .map(|c| self.asked[*c][0].min(most) + 2.0 * self.pad[0])
            .sum()
    }

    fn scale(&self, columns: &[usize], width: f32, start: f32) -> Option<f32> {
        SCALES
            .iter()
            .map(|s| s * start)
            .find(|s| self.least(columns, width / s) * s <= width + 0.01)
    }

    pub fn lay(&self, layout: &Layout, width: f32, scale: f32) -> (Vec<Slab>, f32) {
        if self.columns == 0 {
            return (Vec::new(), 0.0);
        }
        let space = if self.nested { 3.0 } else { 10.0 };
        let all: Vec<usize> = (0..self.columns).collect();
        if let Some(scale) = self.scale(&all, width, scale) {
            return (self.set(layout, &all, width, scale), space);
        }
        if self.nested {
            let slabs = self.set(layout, &all, width, scale * SCALES[SCALES.len() - 1]);
            return (slabs, space);
        }
        // Sideways, the page is as wide as it was tall.
        let wide = layout.wide.max(width);
        let turn = |turn| Slab {
            turn: Some(turn),
            ..Slab::default()
        };
        let mut slabs = vec![turn(Turn::Sideways)];
        if let Some(scale) = self.scale(&all, wide, scale) {
            slabs.append(&mut self.set(layout, &all, wide, scale));
        } else {
            let scale = scale * 0.7;
            let first = 2.0 * self.pad[0] + self.asked[0][0].min(wide / 4.0);
            let repeat = self.columns > 3 && first * scale < wide / 4.0;
            let mut part: Vec<usize> = Vec::new();
            for column in all {
                part.push(column);
                if part.len() > 1 + usize::from(repeat)
                    && self.least(&part, wide / scale) * scale > wide
                {
                    part.pop();
                    slabs.append(&mut self.set(layout, &part, wide, scale));
                    part = if repeat {
                        vec![0, column]
                    } else {
                        vec![column]
                    };
                }
            }
            slabs.append(&mut self.set(layout, &part, wide, scale));
        }
        slabs.push(turn(Turn::Upright));
        (slabs, space)
    }

    /// Some of the columns as rows, at one size.
    fn set(&self, layout: &Layout, columns: &[usize], width: f32, scale: f32) -> Vec<Slab> {
        let [pad, above] = self.pad.map(|p| p * scale);
        let room = width - 2.0 * pad * columns.len() as f32;
        let asked: Vec<[f32; 2]> = columns
            .iter()
            .map(|c| self.asked[*c].map(|w| w * scale))
            .collect();
        let given: f32 = columns.iter().filter_map(|c| self.given.get(*c)).sum();
        let widths: Vec<f32> = if given > 0.0 {
            // What the source says, as far as the longest words allow.
            let fit = (width / given).min(1.0);
            let own: Vec<f32> = columns
                .iter()
                .map(|c| (self.given[*c] * fit - 2.0 * pad).max(1.0))
                .collect();
            let short: f32 = own
                .iter()
                .zip(&asked)
                .map(|(w, a)| (a[0].min(room) - w).max(0.0))
                .sum();
            let spare: f32 = own
                .iter()
                .zip(&asked)
                .map(|(w, a)| (w - a[0]).max(0.0))
                .sum();
            let part = (short / spare.max(0.01)).min(1.0);
            let widths = own.iter().zip(&asked).map(|(w, a)| {
                if *w < a[0] {
                    a[0].min(room)
                } else {
                    w - (w - a[0]) * part
                }
            });
            fill_up(widths.collect(), room)
        } else {
            share(&asked, room)
        };
        let mut edges = vec![0.0];
        for w in &widths {
            edges.push(edges[edges.len() - 1] + w + 2.0 * pad);
        }

        let mut rows: Vec<Vec<Placed>> = self.rows.iter().map(|_| Vec::new()).collect();
        let mut heights = vec![0.0f32; self.rows.len()];
        let mut tall = Vec::new();
        for (r, row) in self.rows.iter().enumerate() {
            for cell in row {
                let under = cell.column..cell.column + cell.across;
                let mut met = columns
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| under.contains(c))
                    .map(|(at, _)| at);
                let Some(from) = met.next() else { continue };
                let to = met.next_back().unwrap_or(from) + 1;
                // A merged cell is written where it starts and nowhere else.
                let starts = columns[from] == cell.column;
                let (x, wide) = (edges[from], edges[to] - edges[from]);
                let slabs = if starts {
                    layout.stack(&cell.pieces, wide - 2.0 * pad, scale).0
                } else {
                    Vec::new()
                };
                let placed = Placed {
                    x,
                    width: wide,
                    inset: pad,
                    fill: cell.fill,
                    slabs,
                    ends: [true, true],
                };
                if cell.down > 1 {
                    tall.push((r, cell.down, placed));
                } else {
                    heights[r] = heights[r].max(content(&placed.slabs));
                    rows[r].push(placed);
                }
            }
            heights[r] = heights[r].max(4.0 * scale);
        }
        for (r, down, mut cell) in tall {
            // Its lines are dealt out to the rows it covers.
            let last = r + down - 1;
            let mut left = std::mem::take(&mut cell.slabs).into_iter().peekable();
            for at in r..=last {
                let mut part = Placed {
                    ends: [at == r, at == last],
                    ..cell.shell()
                };
                let mut used = 0.0;
                while let Some(next) = left.peek() {
                    let gap = if part.slabs.is_empty() { 0.0 } else { next.gap };
                    if at < last && used + gap + next.height > heights[at] + 0.01 {
                        break;
                    }
                    used += gap + next.height;
                    part.slabs.extend(left.next());
                }
                heights[at] = heights[at].max(used);
                rows[at].push(part);
            }
        }

        let mut heads = Rc::new(Vec::new());
        let mut out: Vec<Slab> = Vec::new();
        for (r, mut cells) in rows.into_iter().enumerate() {
            cells.sort_by(|a, b| a.x.total_cmp(&b.x));
            // Reading order follows the columns, and so must the drawing.
            let slab = Slab {
                gap: if r == 0 { 4.0 } else { 0.0 },
                height: heights[r] + 2.0 * above,
                // A header with nothing under it is no use.
                keep: r < self.header,
                row: Some(Row {
                    cells,
                    pad: above,
                    grid: self.grid,
                    heads: heads.clone(),
                }),
                ..Slab::default()
            };
            out.push(slab);
            if r + 1 == self.header && !self.nested {
                let mut repeated = out.clone();
                repeated.iter_mut().for_each(unspoken);
                heads = Rc::new(repeated);
            }
        }
        out
    }
}

/// Takes a repeated header out of what is read aloud.
fn unspoken(slab: &mut Slab) {
    slab.anchor = None;
    for draw in &mut slab.draws {
        if let Draw::Text { tag, .. } | Draw::Picture { tag, .. } = draw {
            *tag = None as Tag;
        }
    }
    if let Some(row) = &mut slab.row {
        let cells = row.cells.iter_mut();
        cells.for_each(|c| c.slabs.iter_mut().for_each(unspoken));
    }
}

impl Row {
    pub fn least(&self) -> f32 {
        let first = self.cells.iter().filter_map(|c| c.slabs.first());
        // Two lines, so that a row doesn't leave a single one behind.
        let most = first.map(|s| s.least() * 2.0).fold(0.0, f32::max);
        let whole = self
            .cells
            .iter()
            .map(|c| content(&c.slabs))
            .fold(0.0, f32::max);
        most.min(whole) + 2.0 * self.pad
    }

    /// The part of it that fits a height, and what is left. At least one
    /// line moves over when `must` is set, however little room there is.
    pub fn split(self, room: f32, must: bool) -> (Option<Slab>, Option<Slab>) {
        let room = room - 2.0 * self.pad;
        let mut later = self;
        let mut here = Self {
            cells: later.cells.iter().map(Placed::shell).collect(),
            heads: later.heads.clone(),
            ..later
        };
        let mut moved = false;
        for (first, rest) in here.cells.iter_mut().zip(&mut later.cells) {
            let mut slabs = std::mem::take(&mut rest.slabs).into_iter();
            let mut taken: Vec<Slab> = Vec::new();
            let mut used = 0.0;
            for slab in slabs.by_ref() {
                let gap = if taken.is_empty() { 0.0 } else { slab.gap };
                if used + gap + slab.height <= room + 0.01 {
                    used += gap + slab.height;
                    taken.push(slab);
                    continue;
                }
                let force = must && taken.is_empty();
                match slab.row {
                    Some(row) => {
                        let (part, left) = row.split(room - used - gap, force);
                        taken.extend(part);
                        rest.slabs.extend(left);
                    }
                    None if force => taken.push(slab),
                    None => rest.slabs.push(slab),
                }
                break;
            }
            rest.slabs.extend(slabs);
            moved |= !taken.is_empty();
            first.ends[1] = false;
            rest.ends[0] = false;
            first.slabs = taken;
        }
        let done = later.cells.iter().all(|c| c.slabs.is_empty());
        let part = |mut row: Row, whole: bool| {
            let tallest = row.cells.iter().map(|c| content(&c.slabs));
            let height = tallest.fold(0.0, f32::max) + 2.0 * row.pad;
            if whole {
                row.cells.iter_mut().for_each(|c| c.ends[1] = true);
            }
            Slab {
                height,
                row: Some(row),
                ..Slab::default()
            }
        };
        match (moved, done) {
            (false, false) => (None, Some(part(later, true))),
            (_, true) => (Some(part(here, true)), None),
            (true, false) => (Some(part(here, false)), Some(part(later, true))),
        }
    }

    /// Its shading, edges and contents, with its top left corner at `x`, `y`.
    pub fn draw(self, [x, y]: [f32; 2], height: f32, out: &mut Vec<Draw>) {
        let line = |area: [f32; 4]| Draw::Rect { area, colour: EDGE };
        for cell in &self.cells {
            if let Some(colour) = cell.fill {
                out.push(Draw::Rect {
                    area: [x + cell.x, y, cell.width, height],
                    colour,
                });
            }
        }
        const THIN: f32 = 0.5;
        for cell in &self.cells {
            let left = x + cell.x;
            // Where a cell goes on over the page both parts get an edge.
            if cell.ends[1] {
                out.push(line([left, y + height - THIN, cell.width, THIN]));
            }
            if cell.ends[0] && (self.grid || cell.fill.is_some()) {
                out.push(line([left, y - THIN, cell.width, THIN]));
            }
            if self.grid {
                out.push(line([left - THIN, y - THIN, THIN, height + THIN]));
                let right = left + cell.width - THIN;
                out.push(line([right, y - THIN, THIN, height + THIN]));
            }
        }
        for cell in self.cells {
            let mut at = y + self.pad;
            for (i, slab) in cell.slabs.into_iter().enumerate() {
                let gap = if i > 0 { slab.gap } else { 0.0 };
                let height = slab.height;
                super::draw(slab, [x + cell.x + cell.inset, at + gap], gap, out);
                at += gap + height;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_share_what_there_is() {
        assert_eq!(share(&[[10.0, 20.0], [10.0, 30.0]], 100.0), [20.0, 30.0]);
        assert_eq!(share(&[[10.0, 20.0], [10.0, 30.0]], 35.0), [15.0, 20.0]);
        assert_eq!(share(&[[10.0, 20.0], [90.0, 90.0]], 50.0), [10.0, 40.0]);
    }
}

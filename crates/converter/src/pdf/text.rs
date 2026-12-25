//! From text to lines of glyphs: faces, writing direction, shaping and where
//! a line may end. Lengths are in points at the text's own size; a table that
//! must shrink sets the same glyphs smaller.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use harfrust::{Buffer, Direction, Feature, Script, ShapeOptions, ShapePlan, Tag};
use unicode_bidi::{BidiInfo, Level};
use unicode_linebreak::{BreakOpportunity, linebreaks};

use super::fonts::{Faces, is_emoji, unseen};
use crate::doc::model::Dir;

const TAB: f32 = 36.0;

pub type Rgb = [u8; 3];

/// How a stretch of text looks.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub face: usize,
    pub size: f32,
    /// How far above the line it sits.
    pub rise: f32,
    pub colour: Rgb,
    pub behind: Option<Rgb>,
    pub underline: bool,
    pub strike: bool,
    pub bold: bool,
    pub link: Option<Rc<str>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glyph {
    pub id: u32,
    /// Where in the paragraph's text it comes from.
    pub at: u32,
    pub advance: f32,
    pub shift: [f32; 2],
}

/// Glyphs of one look, one face and one direction, left to right.
#[derive(Clone, Debug)]
struct Run {
    look: usize,
    face: usize,
    level: Level,
    range: Range<usize>,
    glyphs: Vec<Glyph>,
}

impl Run {
    /// The glyphs of a part of its text, which are all together because
    /// shaping keeps them in order, forwards or backwards.
    fn within(&self, part: &Range<usize>) -> &[Glyph] {
        let at = |g: &Glyph| g.at as usize;
        let (from, to) = if self.level.is_rtl() {
            (
                self.glyphs.partition_point(|g| at(g) >= part.end),
                self.glyphs.partition_point(|g| at(g) >= part.start),
            )
        } else {
            (
                self.glyphs.partition_point(|g| at(g) < part.start),
                self.glyphs.partition_point(|g| at(g) < part.end),
            )
        };
        &self.glyphs[from.min(to)..to]
    }
}

/// Something in a line that isn't text, standing for one character.
#[derive(Clone, Copy, Debug)]
pub struct Thing {
    pub at: usize,
    pub picture: usize,
    pub size: [f32; 2],
}

#[derive(Clone, Debug)]
pub struct Shaped {
    pub text: Rc<str>,
    pub looks: Vec<Look>,
    pub things: Vec<Thing>,
    runs: Vec<Run>,
    /// Where each cluster starts and how wide it is.
    clusters: Vec<(usize, f32)>,
    /// Where a line may end, and whether it must.
    ends: Vec<(usize, bool)>,
    pub rtl: bool,
}

/// One line: a range of the text, and whether the paragraph ends or breaks
/// after it.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub range: Range<usize>,
    pub last: bool,
}

/// A stretch of one line, placed.
pub struct Placed {
    pub x: f32,
    pub width: f32,
    pub look: usize,
    pub face: usize,
    pub range: Range<usize>,
    pub glyphs: Vec<Glyph>,
}

/// A face, whether it runs from the right, and the script.
type PlanFor = (usize, bool, Option<Script>);

/// Shapes text, remembering how each face handles each script.
pub struct Shaper<'a> {
    pub faces: Faces<'a>,
    kern: bool,
    plans: RefCell<HashMap<PlanFor, ShapePlan>>,
}

impl<'a> Shaper<'a> {
    pub fn new(faces: Faces<'a>, kern: bool) -> Self {
        Self {
            kern,
            faces,
            plans: RefCell::default(),
        }
    }

    /// Glyphs for text in one face and one direction.
    fn glyphs(&self, text: &str, from: usize, face: usize, size: f32, rtl: bool) -> Vec<Glyph> {
        let own = &self.faces.all[face];
        let mut buffer = Buffer::new();
        buffer.push_str(text);
        buffer.guess_segment_properties();
        let direction = if rtl {
            Direction::RightToLeft
        } else {
            Direction::LeftToRight
        };
        buffer.set_direction(direction);
        let script = buffer.script();
        let western = [*b"Latn", *b"Grek", *b"Cyrl", *b"Zyyy"];
        let loose = [Feature::new(Tag::new(b"kern"), 0, ..)];
        let features = match script {
            Some(script) if !self.kern && western.contains(&script.tag().to_be_bytes()) => {
                &loose[..]
            }
            _ => &[],
        };
        let mut plans = self.plans.borrow_mut();
        let plan = plans
            .entry((face, rtl, script))
            .or_insert_with(|| ShapePlan::new(&own.shaper, direction, script, None, features));
        let options = ShapeOptions::new().plan(Some(plan)).features(features);
        if harfrust::shape(&own.shaper, &mut buffer, options).is_err() {
            return Vec::new();
        }
        let part = size / own.em;
        buffer
            .glyph_infos()
            .iter()
            .zip(buffer.glyph_positions())
            .map(|(info, place)| Glyph {
                id: info.glyph_id,
                at: from as u32 + info.cluster,
                advance: place.x_advance as f32 * part,
                shift: [place.x_offset as f32 * part, place.y_offset as f32 * part],
            })
            .collect()
    }

    /// `parts` are the ends of the stretches of `text` and their looks.
    pub fn shape(
        &self,
        text: String,
        parts: &[(usize, Look)],
        things: Vec<Thing>,
        dir: Dir,
    ) -> Shaped {
        let base = match dir {
            Dir::Auto => None,
            Dir::Ltr => Some(Level::ltr()),
            Dir::Rtl => Some(Level::rtl()),
        };
        // Plain text needs none of the rules for writing both ways.
        let plain = base.is_none_or(|b| b.is_ltr()) && text.chars().all(|c| (c as u32) < 0x590);
        let (levels, rtl) = if plain {
            (Vec::new(), false)
        } else {
            let info = BidiInfo::new(&text, base);
            let rtl = info.paragraphs.first().is_some_and(|p| p.level.is_rtl());
            (info.levels, rtl)
        };
        let level_at = |at: usize| levels.get(at).copied().unwrap_or(Level::ltr());

        let mut runs: Vec<Run> = Vec::new();
        let mut look = 0;
        for (at, c) in text.char_indices() {
            while look + 1 < parts.len() && at >= parts[look].0 {
                look += 1;
            }
            let Some((_, own)) = parts.get(look) else {
                break;
            };
            let level = level_at(at);
            let end = at + c.len_utf8();
            let last = runs
                .last()
                .filter(|r| r.look == look && r.level == level)
                .map(|r| r.face);
            // Marks, joiners and spaces go with the letters before them.
            let sticks = unseen(c) || c.is_whitespace() || is_mark(c);
            // Spaces between emoji would be as wide as they are.
            let emoji = |face: usize| self.faces.all[face].pack.contains("Emoji");
            let last = last.filter(|f| !c.is_whitespace() || !emoji(*f));
            let face = match last {
                Some(face) if sticks && (unseen(c) || self.faces.of(face, c) == Some(face)) => face,
                _ if unseen(c) => own.face,
                _ => match self.faces.of(own.face, c) {
                    Some(face) => {
                        if is_emoji(c) && emoji(face) {
                            self.faces.emoji.borrow_mut().insert(c);
                        }
                        face
                    }
                    None => {
                        self.faces.missing.borrow_mut().insert(c);
                        own.face
                    }
                },
            };
            match runs.last_mut() {
                Some(run) if last == Some(face) && !is_apart(c) && !run_is_apart(&text, run) => {
                    run.range.end = end;
                }
                _ => runs.push(Run {
                    look,
                    face,
                    level,
                    range: at..end,
                    glyphs: Vec::new(),
                }),
            }
        }

        let mut clusters: Vec<(usize, f32)> = Vec::new();
        for run in &mut runs {
            let piece = &text[run.range.clone()];
            if is_apart(piece.chars().next().unwrap_or(' ')) {
                let width = things
                    .iter()
                    .find(|t| t.at == run.range.start)
                    .map_or(0.0, |t| t.size[0]);
                clusters.push((run.range.start, width));
                continue;
            }
            let size = parts[run.look].1.size;
            let (from, rtl) = (run.range.start, run.level.is_rtl());
            run.glyphs = self.glyphs(piece, from, run.face, size, rtl);
            let first = clusters.len();
            for glyph in &run.glyphs {
                match clusters[first..].last_mut() {
                    Some(last) if last.0 == glyph.at as usize => last.1 += glyph.advance,
                    _ => clusters.push((glyph.at as usize, glyph.advance)),
                }
            }
            if rtl {
                clusters[first..].reverse();
            }
        }
        let ends = linebreaks(&text)
            .map(|(at, kind)| (at, kind == BreakOpportunity::Mandatory))
            .collect();
        Shaped {
            text: text.into(),
            looks: parts.iter().map(|(_, look)| look.clone()).collect(),
            things,
            runs,
            clusters,
            ends,
            rtl,
        }
    }
}

/// Tabs, line ends and pictures are placed by the line, not by a font.
fn is_apart(c: char) -> bool {
    matches!(c, '\t' | '\u{2028}' | '\u{fffc}')
}

fn run_is_apart(text: &str, run: &Run) -> bool {
    text[run.range.start..].chars().next().is_some_and(is_apart)
}

/// Marks that sit on the letter before them, in any script.
fn is_mark(c: char) -> bool {
    matches!(c as u32,
        0x0300..=0x036f | 0x0483..=0x0489 | 0x0591..=0x05c7 | 0x064b..=0x065f | 0x0670
        | 0x1ab0..=0x1aff | 0x1dc0..=0x1dff | 0x20d0..=0x20ff | 0xfe20..=0xfe2f)
        || matches!(c as u32, 0x0900..=0x0dff if !c.is_alphanumeric())
        || matches!(c as u32, 0x1f3fb..=0x1f3ff)
}

fn is_space(c: char) -> bool {
    c.is_whitespace() && !matches!(c, '\u{a0}' | '\u{202f}' | '\u{2007}')
}

impl Shaped {
    fn char_at(&self, at: usize) -> char {
        self.text[at..].chars().next().unwrap_or(' ')
    }

    fn runs_in(&self, range: &Range<usize>) -> &[Run] {
        let from = self.runs.partition_point(|r| r.range.end <= range.start);
        let to = self.runs.partition_point(|r| r.range.start < range.end);
        &self.runs[from.min(to)..to]
    }

    fn step(&self, x: f32, cluster: (usize, f32), scale: f32) -> f32 {
        if self.char_at(cluster.0) == '\t' {
            return ((x / TAB + 0.001).floor() + 1.0) * TAB;
        }
        x + cluster.1 * scale
    }

    pub fn lines(&self, width: f32, scale: f32) -> Vec<Line> {
        let mut lines = Vec::new();
        let (mut start, mut x) = (0, 0.0);
        // The last place this line could end, and the cluster there.
        let mut fits: Option<(usize, usize)> = None;
        // The same after a slash, for addresses longer than a line.
        let mut slash: Option<(usize, usize)> = None;
        let mut ends = self.ends.iter().peekable();
        let mut i = 0;
        while i < self.clusters.len() {
            let cluster = self.clusters[i];
            let at = cluster.0;
            while let Some((end, must)) = ends.next_if(|(end, _)| *end <= at) {
                if *must && at > start {
                    lines.push(Line {
                        range: start..at,
                        last: true,
                    });
                    (start, x, fits, slash) = (at, 0.0, None, None);
                } else if *end > start && self.text[..*end].ends_with('/') {
                    slash = Some((at, i));
                } else if *end > start {
                    fits = Some((at, i));
                }
            }
            let next = self.step(x, cluster, scale);
            if next > width + 0.01 && at > start && !is_space(self.char_at(at)) {
                let after = |place: &(usize, usize)| place.0 > start;
                let place = fits.take().filter(after);
                let (end, from) = place
                    .or_else(|| slash.take().filter(after))
                    .unwrap_or((at, i));
                lines.push(Line {
                    range: start..end,
                    last: false,
                });
                (start, x, i) = (end, 0.0, from);
                continue;
            }
            x = next;
            i += 1;
        }
        lines.push(Line {
            range: start..self.text.len(),
            last: true,
        });
        lines
    }

    /// The widest thing that can't be broken, and the widest line.
    pub fn widths(&self) -> [f32; 2] {
        let (mut word, mut line, mut ink) = (0.0f32, 0.0f32, 0.0f32);
        let (mut widest_word, mut widest_line) = (0.0f32, 0.0f32);
        let mut ends = self.ends.iter().peekable();
        for cluster in &self.clusters {
            while let Some((_, must)) = ends.next_if(|(end, _)| *end <= cluster.0) {
                word = 0.0;
                if *must {
                    (line, ink) = (0.0, 0.0);
                }
            }
            let next = self.step(line, *cluster, 1.0);
            word += next - line;
            line = next;
            if !is_space(self.char_at(cluster.0)) {
                ink = line;
                widest_word = widest_word.max(word);
            }
            widest_line = widest_line.max(ink);
        }
        [widest_word, widest_line]
    }

    /// The looks met in a line; those of the whole text for an empty one.
    pub fn looks_in(&self, line: &Line) -> impl Iterator<Item = &Look> {
        let within = self.runs_in(&line.range).iter().map(|r| r.look);
        let mut found: Vec<usize> = within.collect();
        found.dedup();
        if found.is_empty() && !self.looks.is_empty() {
            found.push(0);
        }
        found.into_iter().map(|i| &self.looks[i])
    }

    /// The pieces of a line from left to right, starting at 0, and how wide
    /// they are together.
    pub fn place(&self, line: &Line, scale: f32, fill: Option<f32>) -> (Vec<Placed>, f32) {
        let text = &self.text[line.range.clone()];
        let trimmed = text.trim_end_matches(is_space);
        let range = line.range.start..line.range.start + trimmed.len();
        let mut runs: Vec<(&Run, Range<usize>)> = self
            .runs_in(&range)
            .iter()
            .map(|r| {
                let own = r.range.start.max(range.start)..r.range.end.min(range.end);
                (r, own)
            })
            .collect();
        reorder(&mut runs, |(r, _)| r.level.number());

        // Stretch the spaces so that the line reaches the edge.
        let spaces = trimmed.matches(' ').count();
        let natural: f32 = match fill {
            Some(_) if !trimmed.contains('\t') => self.clusters
                [self.clusters.partition_point(|c| c.0 < range.start)..]
                .iter()
                .take_while(|(at, _)| *at < range.end)
                .map(|(_, w)| w * scale)
                .sum(),
            _ => f32::MAX,
        };
        let extra = match fill {
            Some(width) if spaces > 0 && natural < width => (width - natural) / spaces as f32,
            _ => 0.0,
        };

        let mut x = 0.0;
        let mut placed = Vec::new();
        for (run, own) in runs {
            let from = x;
            if is_apart(self.char_at(run.range.start)) {
                let width = self
                    .things
                    .iter()
                    .find(|t| t.at == run.range.start)
                    .map_or(0.0, |t| t.size[0]);
                x = self.step(x, (run.range.start, width), scale);
            }
            let glyphs: Vec<Glyph> = run
                .within(&own)
                .iter()
                .map(|g| Glyph {
                    advance: g.advance * scale
                        + if extra > 0.0 && self.char_at(g.at as usize) == ' ' {
                            extra
                        } else {
                            0.0
                        },
                    shift: g.shift.map(|s| s * scale),
                    ..*g
                })
                .collect();
            x += glyphs.iter().map(|g| g.advance).sum::<f32>();
            placed.push(Placed {
                x: from,
                width: x - from,
                look: run.look,
                face: run.face,
                range: own,
                glyphs,
            });
        }
        (placed, x)
    }
}

/// Puts the pieces of a line in the order they are seen in: every stretch
/// at or above each level turned round, from the highest down.
fn reorder<T>(items: &mut [T], level: impl Fn(&T) -> u8) {
    let Some(most) = items.iter().map(&level).max() else {
        return;
    };
    for at in (1..=most).rev() {
        let mut i = 0;
        while i < items.len() {
            let mut end = i;
            while end < items.len() && level(&items[end]) >= at {
                end += 1;
            }
            items[i..end].reverse();
            i = end.max(i) + 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stretches_written_the_other_way_are_turned_round() {
        let mut items = vec![(0, 'a'), (1, 'b'), (2, 'c'), (1, 'd'), (0, 'e')];
        reorder(&mut items, |i| i.0);
        let seen: String = items.iter().map(|i| i.1).collect();
        assert_eq!(seen, "adcbe");
    }
}

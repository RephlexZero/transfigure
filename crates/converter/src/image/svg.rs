//! Drawing an SVG without the browser, for when it can't.

use std::borrow::Cow;

use formats::{ABOUT, Code, Colour, Depth, Fault, Frame, Hop, Job, Note, Raw, Report, names};
use resvg::{tiny_skia, usvg};

use crate::io::{self, Input, Sink, all, only};

/// Vector art has no pixel size of its own. Small icons render at a usable
/// size, on their longer side; larger artwork keeps its declared size.
const USABLE: f32 = 1024.0;
const LARGEST: f32 = 16_384.0;

pub fn run(inputs: Vec<Input>, hop: &Hop, _job: &Job, out: &mut dyn Sink) -> Result<Report, Fault> {
    let mut input = only(inputs)?;
    let data = all(&mut *input.data)?;
    let tree = usvg::Tree::from_data(&data, &usvg::Options::default())
        .map_err(|e| Fault::from(format!("This SVG can’t be read: {e}")))?;
    let size = tree.size();
    let longest = size.width().max(size.height());
    if longest <= 0.0 {
        return Err("This SVG has no size.".into());
    }
    let scale = (USABLE / longest).max(1.0).min(LARGEST / longest);
    let w = (size.width() * scale).round().max(1.0) as u32;
    let h = (size.height() * scale).round().max(1.0) as u32;
    let mut report = Report {
        size: Some([w, h]),
        ..Report::default()
    };
    if hop.to == ABOUT {
        return Ok(report);
    }
    let mut pixmap = tiny_skia::Pixmap::new(w, h).ok_or(Fault::TooBig)?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let mut raw = Vec::new();
    Raw {
        width: w,
        height: h,
        depth: Depth::Eight,
        colour: Colour::Srgb,
        exif: Cow::Borrowed(&[]),
        approximate: false,
        loops: 1,
        frames: vec![Frame {
            millis: 0,
            pixels: Cow::Owned(straight_alpha(pixmap.take())),
        }],
    }
    .write(&mut raw)
    .map_err(io::unreadable)?;
    out.file(&names::output(&input.name, &hop.to), &raw)?;

    let missing = [
        ("<text", "text"),
        ("<image", "pictures"),
        ("<foreignObject", "embedded web content"),
    ]
    .into_iter()
    .filter(|(tag, _)| data.windows(tag.len()).any(|w| w == tag.as_bytes()))
    .map(|(_, name)| name);
    report.note(Note::of(Code::DrawnByFallback, 1, missing));
    Ok(report)
}

fn straight_alpha(mut rgba: Vec<u8>) -> Vec<u8> {
    for px in rgba.as_chunks_mut::<4>().0 {
        let a = px[3] as u32;
        if a != 0 && a != 255 {
            for c in &mut px[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    rgba
}

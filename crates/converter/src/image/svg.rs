//! Drawing an SVG without the browser, for when it can't.

use std::borrow::Cow;
use std::io::Read;

use formats::{ABOUT, Code, Colour, Depth, Fault, Frame, Hop, Job, Note, Raw, Report, names};
use resvg::{tiny_skia, usvg};

use crate::io::{self, Input, Sink, all, only};

/// Vector art has no pixel size of its own. Small icons render at a usable
/// size, on their longer side; larger artwork keeps its declared size.
const USABLE: f32 = 1024.0;
const LARGEST: f32 = 16_384.0;
/// About half a minute of drawing on a phone.
const MOST_EFFORT: u64 = 20_000_000_000;
const MOST_TEXT: u64 = 100_000_000;

pub fn run(inputs: Vec<Input>, hop: &Hop, _job: &Job, out: &mut dyn Sink) -> Result<Report, Fault> {
    let mut input = only(inputs)?;
    let data = all(&mut *input.data)?;
    let text = prepare(&data)?;
    let tree = usvg::Tree::from_str(&text, &usvg::Options::default())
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
    if effort(tree.root(), w as u64 * h as u64, scale) > MOST_EFFORT {
        return Err(Fault::refused("an SVG that would take minutes to draw"));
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
        ("oklch(", "newer colours"),
        ("oklab(", "newer colours"),
        ("color-mix(", "newer colours"),
        ("color(", "newer colours"),
    ]
    .into_iter()
    .filter(|(tag, _)| text.contains(tag))
    .map(|(_, name)| name)
    .collect::<std::collections::BTreeSet<_>>();
    report.note(Note::of(Code::DrawnByFallback, 1, missing));
    Ok(report)
}

/// Reads of a pixel that all shapes and effects together need, roughly.
fn effort(group: &usvg::Group, canvas: u64, scale: f32) -> u64 {
    use usvg::filter::Kind;
    let step = |kind: &Kind| -> u64 {
        match kind {
            Kind::Morphology(m) => {
                let side = |r: usvg::PositiveF32| (r.get() * scale * 2.0) as u64 + 1;
                side(m.radius_x()) * side(m.radius_y())
            }
            Kind::ConvolveMatrix(m) => m.matrix().columns() as u64 * m.matrix().rows() as u64,
            Kind::Turbulence(t) => t.num_octaves() as u64 * 20,
            Kind::GaussianBlur(_) | Kind::DropShadow(_) => 12,
            _ => 4,
        }
    };
    let own = group
        .filters()
        .iter()
        .flat_map(|filter| filter.primitives())
        .map(|p| step(p.kind()).saturating_mul(canvas))
        .fold(0, u64::saturating_add);
    group
        .children()
        .iter()
        .map(|node| match node {
            usvg::Node::Group(inner) => effort(inner, canvas, scale),
            // A shape costs about what the area around it does.
            shape => {
                let Some(area) = shape.abs_layer_bounding_box() else {
                    return 1000;
                };
                let pixels = area.width() as f64 * area.height() as f64 * (scale * scale) as f64;
                (pixels as u64).min(canvas) + 1000
            }
        })
        .fold(own, u64::saturating_add)
}

/// Plain text that the parser takes, from what browsers and drawing programs
/// save.
fn prepare(data: &[u8]) -> Result<String, Fault> {
    let unzipped;
    let data = if data.starts_with(&[0x1f, 0x8b]) {
        let mut text = Vec::new();
        flate2::read::GzDecoder::new(data)
            .take(MOST_TEXT)
            .read_to_end(&mut text)
            .map_err(|_| Fault::Damaged)?;
        unzipped = text;
        &unzipped[..]
    } else {
        data
    };
    let wide = |read: fn([u8; 2]) -> u16| {
        let (pairs, _) = data[2..].as_chunks::<2>();
        String::from_utf16_lossy(&pairs.iter().map(|p| read(*p)).collect::<Vec<_>>())
    };
    let mut text = match data {
        [0xff, 0xfe, ..] => wide(u16::from_le_bytes),
        [0xfe, 0xff, ..] => wide(u16::from_be_bytes),
        _ => String::from_utf8_lossy(data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data)).into(),
    };
    // What it says about its encoding is no longer true.
    if text.starts_with("<?xml")
        && let Some(end) = text.find("?>")
    {
        text.drain(..end + 2);
    }
    if let Some(at) = text.find("<svg") {
        let tag = &text[at..at + text[at..].find('>').unwrap_or(0)];
        let mut add = String::new();
        if !tag.contains("xmlns=") {
            add += " xmlns=\"http://www.w3.org/2000/svg\"";
        }
        if text.contains("xlink:") && !text.contains("xmlns:xlink") {
            add += " xmlns:xlink=\"http://www.w3.org/1999/xlink\"";
        }
        text.insert_str(at + 4, &add);
    }
    Ok(few_octaves(css_variables(text)))
}

/// Puts the values of `--names` where they are used, wherever they were set.
fn css_variables(mut text: String) -> String {
    let mut known: Vec<(String, String)> = Vec::new();
    let mut rest = text.as_str();
    while let Some(at) = rest.find("--") {
        rest = &rest[at + 2..];
        let end = rest.find(|c: char| !(c.is_alphanumeric() || "-_".contains(c)));
        let Some((name, after)) = end.map(|end| rest.split_at(end)) else {
            break;
        };
        if let Some(value) = after.trim_start().strip_prefix(':') {
            let value = value.split([';', '}', '"', '<']).next().unwrap_or_default();
            if !name.is_empty() && !known.iter().any(|(n, _)| n == name) {
                known.push((name.into(), value.trim().into()));
            }
        }
    }
    // A value may use another variable, but not without end.
    for _ in 0..1000 {
        let Some(at) = text.rfind("var(") else { break };
        let Some(end) = text[at..].find(')') else {
            break;
        };
        let inside = &text[at + 4..at + end];
        let (name, fallback) = inside.split_once(',').unwrap_or((inside, "none"));
        let name = name.trim().trim_start_matches("--");
        let value = known
            .iter()
            .find(|(n, _)| n == name)
            .map_or(fallback.trim(), |(_, value)| value)
            .to_string();
        text.replace_range(at..=at + end, &value);
    }
    text
}

/// Each octave of a noise pattern is half as strong as the last, so nobody
/// sees more than ten, while a file can ask for a million.
fn few_octaves(mut text: String) -> String {
    const NAME: &str = "numOctaves=";
    let mut from = 0;
    while let Some(at) = text[from..].find(NAME) {
        let start = from + at + NAME.len() + 1;
        let digits = text
            .get(start..)
            .map_or(0, |t| t.bytes().take_while(u8::is_ascii_digit).count());
        if digits > 1 {
            text.replace_range(start..start + digits, "10");
        }
        from = start;
        if from >= text.len() {
            break;
        }
    }
    text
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

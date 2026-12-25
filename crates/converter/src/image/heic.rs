use std::borrow::Cow;

use formats::{ABOUT, Code, Colour, Depth, Fault, Frame, Hop, Job, Note, Raw, Report, names};

use crate::io::{self, Input, Pipe, Sink, all, only};

/// More pixels than this at 16 bits don't fit beside their copies on a phone.
const MOST_DEEP_PIXELS: u64 = 25_000_000;

pub fn run(inputs: Vec<Input>, hop: &Hop, _job: &Job, out: &mut dyn Sink) -> Result<Report, Fault> {
    let mut input = only(inputs)?;
    let data = all(&mut *input.data)?;
    let info = heic::ImageInfo::from_bytes(&data).ok();
    if hop.to == ABOUT {
        return Ok(Report {
            size: info.map(|i| [i.width, i.height]),
            ..Report::default()
        });
    }
    let refused = |e: heic::At<heic::HeicError>| refusal(&e.to_string());
    let config = heic::DecoderConfig::new();
    let info = info.as_ref();
    let hdr = info.is_some_and(|i| matches!(i.transfer_characteristics, 16 | 18));
    let bits = info.map_or(8, |i| i.bit_depth);
    let small = info.is_some_and(|i| i.width as u64 * i.height as u64 <= MOST_DEEP_PIXELS);
    let mut report = Report::default();
    let (width, height, depth, pixels) = if bits > 8 && (small || hdr) {
        let frame = config.decode_request(&data).decode_yuv().map_err(refused)?;
        let deep = frame.to_rgba16().map_err(|e| refusal(&e.to_string()))?;
        let pixels = deep.into_iter().flat_map(u16::to_le_bytes).collect();
        (
            frame.cropped_width(),
            frame.cropped_height(),
            Depth::Sixteen,
            pixels,
        )
    } else {
        let picture = config
            .decode(&data, heic::PixelLayout::Rgba8)
            .map_err(refused)?;
        if bits > 8 {
            let steps = [format!("{bits}-bit"), "8-bit".into()];
            report.note(Note::of(Code::DepthReduced, 1, steps));
        }
        (picture.width, picture.height, Depth::Eight, picture.data)
    };
    let icc = info.and_then(|i| i.icc_profile.as_deref());
    let colour = match (icc, info) {
        (Some(icc), _) if !hdr => Colour::Icc(icc),
        // 2 means that nobody said.
        (_, Some(i)) if hdr || i.color_primaries != 2 => Colour::Cicp {
            primaries: i.color_primaries as u8,
            transfer: i.transfer_characteristics as u8,
            matrix: 0,
            full: true,
        },
        _ => Colour::Srgb,
    };
    let exif = info.and_then(|i| i.exif.as_deref()).unwrap_or_default();
    out.begin(&names::output(&input.name, &hop.to))?;
    Raw {
        width,
        height,
        depth,
        colour,
        exif: Cow::Borrowed(exif),
        approximate: true,
        loops: 1,
        frames: vec![Frame {
            millis: 0,
            pixels: Cow::Owned(pixels),
        }],
    }
    .write(&mut Pipe(out))
    .map_err(io::unreadable)?;
    report.size = Some([width, height]);
    Ok(report)
}

fn refusal(detail: &str) -> Fault {
    if detail.contains("AV1") {
        Fault::refused("an AVIF picture inside a HEIC file")
    } else if detail.contains("past end of data") {
        Fault::Truncated { kept: 0.0 }
    } else {
        format!("This HEIC can’t be read: {detail}").into()
    }
}

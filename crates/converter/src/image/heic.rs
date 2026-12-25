use std::borrow::Cow;

use formats::{ABOUT, Colour, Depth, Fault, Frame, Hop, Job, Raw, Report, names};

use crate::io::{self, Input, Sink, all, only};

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
    let picture = heic::DecoderConfig::new()
        .decode(&data, heic::PixelLayout::Rgba8)
        .map_err(|e| refusal(&e.to_string()))?;
    let icc = info.as_ref().and_then(|i| i.icc_profile.clone());
    let colour = match (&icc, &info) {
        (Some(icc), _) => Colour::Icc(icc),
        // 2 means that nobody said.
        (None, Some(i)) if i.color_primaries != 2 => Colour::Cicp {
            primaries: i.color_primaries as u8,
            transfer: i.transfer_characteristics as u8,
            matrix: 0,
            full: true,
        },
        _ => Colour::Srgb,
    };
    let mut raw = Vec::with_capacity(picture.data.len() + 4096);
    Raw {
        width: picture.width,
        height: picture.height,
        depth: Depth::Eight,
        colour,
        exif: Cow::Owned(
            info.as_ref()
                .and_then(|i| i.exif.clone())
                .unwrap_or_default(),
        ),
        approximate: true,
        loops: 1,
        frames: vec![Frame {
            millis: 0,
            pixels: Cow::Owned(picture.data),
        }],
    }
    .write(&mut raw)
    .map_err(io::unreadable)?;
    out.file(&names::output(&input.name, &hop.to), &raw)?;
    Ok(Report {
        size: Some([picture.width, picture.height]),
        ..Report::default()
    })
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

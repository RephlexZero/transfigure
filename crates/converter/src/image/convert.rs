//! Turns pictures into files, or into pixels for an encoder in another
//! engine.

use formats::{ABOUT, Code, Fault, Hop, Job, Note, Options, Report, names};
use image::DynamicImage;
use image::metadata::Orientation;

use super::decode::{self, Wanted};
use super::fit::{self, CEILING};
use super::pages::{ImageData, ImagePages};
use super::picture::{Picture, has_alpha, to_8bit};
use super::{encode, photo};
use crate::io::{self, Input, Pipe, Sink, all, only};

const JPG_QUALITY: u8 = 85;
/// Inside a PDF there is no second look at the photo, so it keeps more.
const PDF_QUALITY: u8 = 90;

pub fn run(inputs: Vec<Input>, hop: &Hop, job: &Job, out: &mut dyn Sink) -> Result<Report, Fault> {
    let mut report = Report::default();
    match hop.to.as_str() {
        ABOUT => {
            let mut input = only(inputs)?;
            let data = all(&mut *input.data)?;
            report.size = decode::size(&data, &input.id);
            let pages = tiff_pages(&data, &input.id).len();
            report.pages = (pages > 1).then_some(pages as u32);
        }
        "pdf" => {
            let name = inputs.first().map_or("pictures", |i| &i.name);
            out.begin(&names::output(name, "pdf"))?;
            let mut pdf = ImagePages::new(job.options.paper.clone());
            let mut pages = 0;
            for (i, mut input) in inputs.into_iter().enumerate() {
                let data = all(&mut *input.data)?;
                let partial = job.own(i).accept_partial;
                each_page(data, &input.id, "pdf", &job.options, partial, &mut |page| {
                    add_to_pdf(&mut pdf, page, &input.id, job.options.quality)?;
                    page.picture.notes.drain(..).for_each(|n| report.note(n));
                    pages += 1;
                    Ok(())
                })?;
            }
            let made = pdf.finish();
            if let Some(limit) = job.options.max_bytes
                && made.len() as u64 > limit
            {
                return Err(Fault::OverLimit {
                    least: made.len() as u64,
                });
            }
            out.write(&made)?;
            report.pages = Some(pages);
        }
        to => {
            let mut input = only(inputs)?;
            let data = all(&mut *input.data)?;
            let partial = job.own(0).accept_partial;
            each_page(data, &input.id, to, &job.options, partial, &mut |page| {
                let name = names::part(&input.name, page.label, to);
                if to == "raw" {
                    out.begin(&name)?;
                    let picture = &page.picture;
                    picture.write_raw(&mut Pipe(out)).map_err(io::unreadable)?;
                    report.size = Some([picture.image.width(), picture.image.height()]);
                } else {
                    let (made, size) = write(page, &input.id, to, &job.options)?;
                    out.file(&name, &made)?;
                    report.size = Some(size);
                }
                page.picture.notes.drain(..).for_each(|n| report.note(n));
                Ok(())
            })?;
        }
    }
    Ok(report)
}

/// One picture of a file, with the bytes it came from.
struct Page<'a> {
    label: &'a str,
    /// Empty when the pixels came from another engine.
    data: &'a [u8],
    picture: Picture,
}

type OnPage<'a> = &'a mut dyn FnMut(&mut Page) -> Result<(), Fault>;

fn tiff_pages(data: &[u8], from: &str) -> Vec<u32> {
    if from == "tiff" {
        photo::tiff_pages(data)
    } else {
        Vec::new()
    }
}

/// Decodes a picture, or each page of a TIFF that has several, and makes it
/// smaller when asked.
fn each_page(
    data: Vec<u8>,
    from: &str,
    to: &str,
    options: &Options,
    partial: bool,
    f: OnPage,
) -> Result<(), Fault> {
    let wanted = Wanted {
        moving: matches!(to, "gif" | "raw"),
        details: options.details,
        partial,
    };
    let ready = |mut picture: Picture| {
        if let Some(edge) = options.max_edge.filter(|e| *e > 0) {
            picture.shrink(edge);
        }
        picture
    };
    if from == "raw" {
        return f(&mut Page {
            label: "",
            data: &[],
            picture: ready(decode::decode(data, from, wanted)?),
        });
    }
    let pages = tiff_pages(&data, from);
    if pages.len() < 2 {
        return f(&mut Page {
            label: "",
            data: &data,
            picture: ready(decode::look(&data, from, wanted)?),
        });
    }
    let mut data = data;
    for (i, page) in pages.into_iter().enumerate() {
        photo::turn_to_page(&mut data, page);
        f(&mut Page {
            label: &format!("page {}", i + 1),
            data: &data,
            picture: ready(decode::look(&data, from, wanted)?),
        })?;
    }
    Ok(())
}

fn write(
    page: &mut Page,
    from: &str,
    to: &str,
    options: &Options,
) -> Result<(Vec<u8>, [u32; 2]), Fault> {
    let picture = &mut page.picture;
    let size = [picture.image.width(), picture.image.height()];
    let limit = options.max_bytes;
    let usual = if limit.is_some() {
        CEILING
    } else {
        JPG_QUALITY
    };
    let quality = options.quality.unwrap_or(usual).clamp(1, 100);
    picture.notes.extend(encode::losses(picture, to));

    // A photo that is already small would only lose quality and grow.
    if (from, to) == ("jpg", "jpg") && picture.turned.is_none() && !picture.resized {
        let clean = photo::clean_jpeg(page.data, picture.details.as_deref(), true);
        let made = encode::encode(picture, to, quality)?;
        if let Some(clean) = clean
            && clean.len() <= made.len()
            && limit.is_none_or(|most| clean.len() as u64 <= most)
            && photo::jpeg_shape(page.data).is_some_and(|s| s.components < 4)
        {
            picture.notes.push(Note::new(Code::CopiedExactly));
            return Ok((clean, size));
        }
        if limit.is_none_or(|most| made.len() as u64 <= most) {
            return Ok((made, size));
        }
    }

    let Some(limit) = limit.filter(|_| to != "ico") else {
        return Ok((encode::encode(picture, to, quality)?, size));
    };
    let longest = size[0].max(size[1]);
    let mut last: Option<(u32, Picture)> = None;
    let fitted = fit::under(
        limit,
        quality,
        longest,
        to == "jpg",
        &mut |quality, edge| {
            let Some(edge) = edge else {
                return encode::encode(picture, to, quality);
            };
            if last.as_ref().is_none_or(|(at, _)| *at != edge) {
                last = Some((edge, picture.at_most(edge)));
            }
            let small = last.as_ref().map_or(&*picture, |(_, small)| small);
            encode::encode(small, to, quality)
        },
    )?;
    let size = match (fitted.edge, &last) {
        (Some(_), Some((_, small))) => [small.image.width(), small.image.height()],
        _ => size,
    };
    if fitted.edge.is_some() {
        let words = format!("{} × {} pixels", size[0], size[1]);
        picture.notes.push(Note::about(Code::Shrunk, words));
    }
    Ok((fitted.made, size))
}

fn add_to_pdf(
    pdf: &mut ImagePages,
    page: &Page,
    from: &str,
    quality: Option<u8>,
) -> Result<(), Fault> {
    let picture = &page.picture;
    let img = &picture.image;
    // The data of a JPG goes in as it is: no quality is lost and the file
    // stays small. The page turns it if it was taken sideways.
    let components = match img {
        DynamicImage::ImageLuma8(_) => Some(1),
        DynamicImage::ImageRgb8(_) => Some(3),
        _ => None,
    };
    if from == "jpg"
        && !picture.resized
        && let Some(components) = components
        && photo::jpeg_shape(page.data).is_some_and(|s| s.components == components)
        && let Some(data) = photo::bare_jpeg(page.data)
    {
        pdf.add(
            [img.width(), img.height()],
            ImageData::Jpeg {
                data,
                components,
                icc: picture.icc.clone(),
                turn: picture.turned.unwrap_or(Orientation::NoTransforms),
            },
        );
        return Ok(());
    }
    // Artwork keeps every pixel. A photo already gave some up.
    let lossy = picture.approximate || quality.is_some();
    if lossy && !has_alpha(img) && img.width().max(img.height()) <= u16::MAX as u32 {
        let data = encode::jpg(img, quality.unwrap_or(PDF_QUALITY), None)?;
        let grey = img.color().channel_count() == 1;
        pdf.add(
            [img.width(), img.height()],
            ImageData::Jpeg {
                data,
                components: if grey { 1 } else { 3 },
                icc: None,
                turn: Orientation::NoTransforms,
            },
        );
        return Ok(());
    }
    let img8 = to_8bit(img);
    let alpha = has_alpha(&img8).then(|| img8.to_rgba8().pixels().map(|p| p[3]).collect());
    pdf.add(
        [img.width(), img.height()],
        ImageData::Rgb {
            rgb: img8.to_rgb8().into_raw(),
            alpha,
        },
    );
    Ok(())
}

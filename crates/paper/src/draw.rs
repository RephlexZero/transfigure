//! Pages as pictures.

use std::borrow::Cow;
use std::sync::{Arc, Mutex, PoisonError};

use converter::io::{Pipe, Sink};
use converter::packs;
use formats::{Code, Colour, Depth, Fault, Frame, Job, Note, Raw, Report, names};
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings, render};
use hayro_cmap::CidFamily;
use hayro_font::FontQuery;
use hayro_interpret::InterpreterSettings;
use hayro_syntax::Pdf;

const DPI: f32 = 200.0;
/// A poster at that many dots would take more memory than there is.
const MOST_PIXELS: f32 = 40e6;
const LONGEST_SIDE: f32 = 16_000.0;
/// What was learned about fonts and pictures is let go of after this many.
const PAGES_A_CACHE: usize = 16;

/// How pages are drawn, and the fonts that were missing while they were.
pub fn settings(missing: &Arc<Mutex<Vec<String>>>) -> InterpreterSettings {
    let usual = InterpreterSettings::default().font_resolver;
    let missing = missing.clone();
    InterpreterSettings {
        font_resolver: Arc::new(move |query| {
            let FontQuery::Fallback(font) = query else {
                return usual(query);
            };
            let family = font.character_collection.as_ref().map(|c| &c.family);
            let pack = match family {
                Some(CidFamily::AdobeJapan1) => "NotoSansJP-Regular",
                Some(CidFamily::AdobeGB1) => "NotoSansSC-Regular",
                Some(CidFamily::AdobeCNS1) => "NotoSansSC-Regular",
                Some(CidFamily::AdobeKorea1) => "NotoSansKR-Regular",
                _ => return usual(query),
            };
            match packs::get(pack) {
                Ok(font) => Some((Arc::new(font.to_vec()), 0)),
                Err(_) => {
                    let mut missing = missing.lock().unwrap_or_else(PoisonError::into_inner);
                    missing.push(pack.to_string());
                    None
                }
            }
        }),
        ..InterpreterSettings::default()
    }
}

pub fn wanted(missing: &Mutex<Vec<String>>) -> Result<(), Fault> {
    let mut packs = std::mem::take(&mut *missing.lock().unwrap_or_else(PoisonError::into_inner));
    packs.sort();
    packs.dedup();
    match packs.is_empty() {
        true => Ok(()),
        false => Err(Fault::Needs { packs }),
    }
}

pub fn pages(
    pdf: &Pdf,
    name: &str,
    job: &Job,
    out: &mut dyn Sink,
    report: &mut Report,
) -> Result<(), Fault> {
    let all = pdf.pages();
    let digits = all.len().to_string().len();
    let wanted_pages: Vec<(usize, u16)> = match job.order.is_empty() {
        true => (0..all.len()).map(|p| (p, 0)).collect(),
        false => job
            .order
            .iter()
            .map(|p| (p.page as usize, p.turn))
            .collect(),
    };
    let missing = Arc::default();
    let settings = settings(&missing);
    let mut cache = RenderCache::new();
    for (i, (at, turn)) in wanted_pages.iter().enumerate() {
        out.step(i as u64, wanted_pages.len() as u64);
        if i % PAGES_A_CACHE == PAGES_A_CACHE - 1 {
            cache = RenderCache::new();
        }
        let page = all.get(*at).ok_or("There is no such page.")?;
        let (w, h) = page.render_dimensions();
        if !(w > 0.0 && h > 0.0) {
            return Err(Fault::Damaged);
        }
        let edge = job.options.max_edge.map_or(LONGEST_SIDE, |e| e as f32);
        let scale = (DPI / 72.0)
            .min(edge / w.max(h))
            .min((MOST_PIXELS / (w * h)).sqrt());
        // The renderer cuts parts of a pixel off, so aim just past a whole one.
        let fit = |side: f32| ((side * scale).round().max(1.0) + 0.01) / side;
        let made = render(
            page,
            &cache,
            &settings,
            &RenderSettings {
                hinting: false,
                ..RenderSettings::default()
            },
            &PixmapSettings {
                x_scale: fit(w),
                y_scale: fit(h),
                bg_color: WHITE,
            },
        );
        wanted(&missing)?;
        let size = [u32::from(made.width()), u32::from(made.height())];
        let (pixels, [width, height]) = turned(made.data_as_u8_slice(), size, *turn);
        let raw = Raw {
            width,
            height,
            depth: Depth::Eight,
            colour: Colour::Srgb,
            frames: vec![Frame { pixels, millis: 0 }],
            loops: 0,
            exif: Cow::Borrowed(&[]),
            approximate: false,
        };
        let name = match wanted_pages.len() {
            1 => names::output(name, "raw"),
            _ => names::part(name, &format!("page {:0digits$}", at + 1), "raw"),
        };
        out.begin(&name)?;
        raw.write(&mut Pipe(out))
            .map_err(|e| Fault::from(e.to_string()))?;
    }
    if wanted_pages.len() > 1 {
        report.note(Note::new(Code::PagesSplit));
    }
    Ok(())
}

fn turned(pixels: &[u8], [w, h]: [u32; 2], turn: u16) -> (Cow<'_, [u8]>, [u32; 2]) {
    let (dots, _) = pixels.as_chunks::<4>();
    let (wide, high) = (w as usize, h as usize);
    let from = |at: &dyn Fn(usize, usize) -> usize, w: usize, h: usize| {
        let all = (0..h).flat_map(|y| (0..w).map(move |x| (x, y)));
        Cow::Owned(all.flat_map(|(x, y)| dots[at(x, y)]).collect())
    };
    match turn % 360 {
        90 => (from(&|x, y| (high - 1 - x) * wide + y, high, wide), [h, w]),
        180 => (
            Cow::Owned(dots.iter().rev().flatten().copied().collect()),
            [w, h],
        ),
        270 => (from(&|x, y| x * wide + (wide - 1 - y), high, wide), [h, w]),
        _ => (Cow::Borrowed(pixels), [w, h]),
    }
}

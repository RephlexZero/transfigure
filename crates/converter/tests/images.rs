//! Pictures that used to convert to something other than what was in them:
//! unusual HEIC layouts, colour profiles, photo details, pages and frames.
//! The files come from other tools (see `fixtures/generate.py images-edge`).

use std::io::Cursor;
use std::path::Path;

use check::Output;
use formats::{Code, Details, Fault, Job, Options};
use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageFormat, ImageReader};

fn fixture(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/images")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn ext(name: &str) -> &str {
    name.rsplit('.').next().unwrap()
}

fn convert(name: &str, to: &str) -> Output {
    check::convert_file(
        &fixture(name),
        &serde_json::json!({ "from": ext(name), "to": to }).to_string(),
    )
    .unwrap_or_else(|e| panic!("{name} to {to}: {e}"))
}

fn open(data: &[u8]) -> DynamicImage {
    image::load_from_memory(data).expect("a readable picture")
}

/// The colour in the middle of each of the six patches.
fn middles(img: &DynamicImage) -> Vec<[u8; 4]> {
    let rgba = img.to_rgba8();
    assert_eq!(rgba.dimensions(), (96, 64));
    (0..6)
        .map(|i| rgba.get_pixel(i % 3 * 32 + 16, i / 3 * 32 + 16).0)
        .collect()
}

#[track_caller]
fn assert_same_colours(name: &str, got: &DynamicImage, want: &DynamicImage, tolerance: u8) {
    for (i, (g, w)) in middles(got).iter().zip(middles(want)).enumerate() {
        if w[3] == 0 {
            assert_eq!(g[3], 0, "{name}: patch {i} should be see-through, is {g:?}");
            continue;
        }
        let worst = (0..4).map(|c| g[c].abs_diff(w[c])).max().unwrap();
        assert!(
            worst <= tolerance,
            "{name}: patch {i} is {g:?}, not {w:?} (off by {worst})"
        );
    }
}

// ── HEIC layouts ────────────────────────────────────────

#[test]
fn heic_in_every_chroma_layout_keeps_its_picture() {
    let want = open(&fixture("patches.png"));
    for name in ["c422.heic", "c444.heic"] {
        let got = open(&convert(name, "png").files[0].data);
        assert_same_colours(name, &got, &want, 6);
    }
}

#[test]
fn grey_heic_stays_grey() {
    let got = open(&convert("grey.heic", "png").files[0].data);
    let source = open(&fixture("patches.png"));
    for (g, w) in middles(&got).iter().zip(middles(&source)) {
        assert!(g[0] == g[1] && g[1] == g[2], "{g:?}");
        // The weights Pillow used when it made the grey file.
        let grey = (w[0] as f32 * 0.299 + w[1] as f32 * 0.587 + w[2] as f32 * 0.114) as u8;
        assert!(g[0].abs_diff(grey) <= 4, "{g:?} is not {grey}");
    }
}

#[test]
fn heic_transparency_is_kept() {
    let want = open(&fixture("patches-alpha.png"));
    let got = open(&convert("alpha.heic", "png").files[0].data);
    assert_same_colours("alpha.heic", &got, &want, 6);
}

// ── Colour profiles ─────────────────────────────────────

#[test]
fn display_p3_becomes_srgb() {
    let want = open(&fixture("p3-as-srgb.png"));
    for name in [
        "p3.jpg",
        "p3.png",
        "p3.webp",
        "p3.tiff",
        "p3.heic",
        "p3-nclx.heic",
    ] {
        let got = open(&convert(name, "png").files[0].data);
        assert_same_colours(name, &got, &want, 7);
    }
}

#[test]
fn print_colours_go_through_their_profile() {
    let want = open(&fixture("cmyk-as-srgb.png"));
    for name in ["cmyk.jpg", "cmyk.tiff"] {
        let got = open(&convert(name, "png").files[0].data);
        assert_same_colours(name, &got, &want, 7);
    }
}

#[test]
fn a_plain_picture_is_not_touched_by_colour_handling() {
    let source = open(&fixture("patches.png"));
    let got = open(&convert("patches.png", "bmp").files[0].data);
    assert_eq!(got.to_rgb8(), source.to_rgb8());
}

/// The photo goes into the PDF without being compressed again, so its
/// profile has to travel with it.
#[test]
fn a_wide_gamut_jpg_keeps_its_profile_in_a_pdf() {
    let pdf = &convert("p3.jpg", "pdf").files[0].data;
    let doc = lopdf::Document::load_mem(pdf).expect("a readable PDF");
    let image = doc
        .objects
        .values()
        .filter_map(|o| o.as_stream().ok())
        .find(|s| s.dict.get(b"Width").is_ok())
        .expect("a picture");
    let space = image.dict.get(b"ColorSpace").unwrap().as_array().unwrap();
    assert_eq!(space[0].as_name().unwrap(), b"ICCBased");
    let profile = doc
        .get_object(space[1].as_reference().unwrap())
        .and_then(|o| o.as_stream())
        .unwrap();
    assert_eq!(profile.decompressed_content().unwrap(), fixture("p3.icc"));
}

// ── Photo details ───────────────────────────────────────

const PHONE: [&str; 6] = [
    "phone.jpg",
    "phone.png",
    "phone.webp",
    "phone.tiff",
    "phone.heic",
    "upright.jpg",
];

fn contains(data: &[u8], needle: &[u8]) -> bool {
    data.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn places_owners_and_serial_numbers_never_reach_an_output() {
    // 51.3801 degrees as an EXIF rational would start 51/1.
    let latitude = [
        &[51u8, 0, 0, 0, 1, 0, 0, 0][..],
        &[0, 0, 0, 51, 0, 0, 0, 1][..],
    ];
    for name in PHONE {
        let source = fixture(name);
        assert!(contains(&source, b"SECRET"), "{name} should hold details");
        for to in [
            "png", "jpg", "webp", "gif", "bmp", "ico", "tiff", "avif", "qoi", "tga", "pdf",
        ] {
            if to == ext(name) {
                continue;
            }
            for part in convert(name, to).files {
                for needle in [&b"SECRET"[..], b"photoshop:City", latitude[0], latitude[1]] {
                    assert!(
                        !contains(&part.data, needle),
                        "{name} to {to} still holds {:?}",
                        String::from_utf8_lossy(needle)
                    );
                }
            }
        }
    }
}

fn exif_of(data: &[u8]) -> Vec<u8> {
    ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .unwrap()
        .into_decoder()
        .unwrap()
        .exif_metadata()
        .unwrap()
        .expect("the picture has photo details")
}

#[test]
fn the_date_and_the_camera_are_kept() {
    for name in PHONE {
        for to in ["png", "jpg", "webp"] {
            if to == ext(name) {
                continue;
            }
            let exif = exif_of(&convert(name, to).files[0].data);
            for text in [&b"2024:06:01 12:34:56\0"[..], b"Acme One\0", b"Acme 24mm\0"] {
                assert!(
                    contains(&exif, text),
                    "{name} to {to} lost {}",
                    String::from_utf8_lossy(text)
                );
            }
        }
        let avif = &convert(name, "avif").files[0].data;
        assert!(contains(avif, b"2024:06:01 12:34:56\0"), "{name} to avif");
    }
}

#[test]
fn a_turned_photo_is_turned_once() {
    let out = &convert("phone.jpg", "png").files[0].data;
    let mut decoder = ImageReader::with_format(Cursor::new(out), ImageFormat::Png)
        .into_decoder()
        .unwrap();
    assert_eq!(decoder.dimensions(), (64, 96));
    assert_eq!(
        decoder.orientation().unwrap(),
        image::metadata::Orientation::NoTransforms
    );
}

#[test]
fn an_upright_jpg_goes_into_a_pdf_without_new_compression() {
    let pdf = &convert("upright.jpg", "pdf").files[0].data;
    let doc = lopdf::Document::load_mem(pdf).unwrap();
    let jpg = doc
        .objects
        .values()
        .filter_map(|o| o.as_stream().ok())
        .find(|s| s.dict.get(b"Width").is_ok())
        .unwrap();
    assert_eq!(
        open(&jpg.content).to_rgb8(),
        open(&fixture("upright.jpg")).to_rgb8()
    );
}

// ── WebP ────────────────────────────────────────────────

#[test]
fn a_photo_becomes_a_lossy_webp_that_follows_the_quality() {
    let photo = fixture("no-end-marker.jpg");
    let at = |quality: u8| {
        check::convert_first(
            &photo,
            &serde_json::json!({ "from": "jpg", "to": "webp", "quality": quality }).to_string(),
        )
        .unwrap()
    };
    let (low, high) = (at(40), at(85));
    assert_eq!(&high[8..16], b"WEBPVP8 ");
    assert!(low.len() < high.len(), "{} {}", low.len(), high.len());
    assert!(
        high.len() < photo.len() * 3 / 2,
        "{} grew to {}",
        photo.len(),
        high.len()
    );
}

#[test]
fn artwork_becomes_an_exact_webp() {
    let out = &convert("patches-alpha.png", "webp").files[0].data;
    let (got, want) = (
        open(out).to_rgba8(),
        open(&fixture("patches-alpha.png")).to_rgba8(),
    );
    for (g, w) in got.pixels().zip(want.pixels()) {
        assert!(g == w || (g[3] == 0 && w[3] == 0), "{g:?} is not {w:?}");
    }
}

// ── Pages, frames and damage ────────────────────────────

#[test]
fn every_tiff_page_is_converted() {
    let out = convert("pages.tiff", "png");
    let labels: Vec<_> = out.files.iter().map(|f| f.label.as_str()).collect();
    assert_eq!(labels, ["page 1", "page 2", "page 3"]);
    let colours: Vec<_> = out
        .files
        .iter()
        .map(|f| open(&f.data).to_rgb8().get_pixel(5, 5).0)
        .collect();
    assert_eq!(colours, [[255, 0, 0], [0, 255, 0], [0, 0, 255]]);

    let pdf = convert("pages.tiff", "pdf");
    assert_eq!(pdf.files.len(), 1);
    let doc = lopdf::Document::load_mem(&pdf.files[0].data).unwrap();
    assert_eq!(doc.get_pages().len(), 3);
}

#[test]
fn an_animation_says_that_only_its_first_frame_was_kept() {
    for name in ["moving.webp", "moving.png"] {
        let out = convert(name, "jpg");
        assert!(
            out.notes.iter().any(|n| n.contains("first frame")),
            "{name}: {:?}",
            out.notes
        );
    }
    assert!(convert("patches.png", "jpg").notes.is_empty());
}

#[test]
fn a_photo_that_was_cut_short_says_how_much_is_there() {
    let data = fixture("cut-short.jpg");
    let run = |accept_partial| {
        let own = vec![formats::Own {
            accept_partial,
            ..Default::default()
        }];
        let job = Job {
            own,
            ..Job::default()
        };
        check::run(vec![("cut.jpg".into(), "jpg", data.clone())], "png", &job)
    };
    // Its data ends in the row of blocks above the middle.
    assert_eq!(run(false).unwrap_err(), Fault::Truncated { kept: 0.4375 });
    let top = run(true).unwrap();
    assert!(check::has(&top.report, Code::RowsMissing));
    assert_eq!(open(&top.files[0].1).height(), 112);
    assert_eq!(
        convert("no-end-marker.jpg", "png").notes,
        Vec::<String>::new()
    );
}

// ── Icons ───────────────────────────────────────────────

/// Averaging in the colour hidden under see-through pixels gives artwork a
/// dark edge once it is made smaller.
#[test]
fn a_small_icon_keeps_the_colour_of_its_edges() {
    let mut art = image::RgbaImage::new(200, 200);
    for (x, y, p) in art.enumerate_pixels_mut() {
        let (dx, dy) = (x as i32 - 100, y as i32 - 100);
        if dx * dx + dy * dy < 90 * 90 {
            *p = image::Rgba([255, 200, 0, 255]);
        }
    }
    let mut png = Vec::new();
    DynamicImage::ImageRgba8(art)
        .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
        .unwrap();
    let icon = check::convert_first(&png, r#"{"from":"png","to":"ico"}"#).unwrap();
    for entry in ico::IconDir::read(Cursor::new(icon)).unwrap().entries() {
        let image = entry.decode().unwrap();
        for p in image.rgba_data().chunks(4).filter(|p| p[3] > 40) {
            assert!(
                p[0] > 240 && p[1].abs_diff(200) < 12,
                "{} px icon has {p:?}",
                entry.width()
            );
        }
    }
}

// ── Kinds of TIFF ───────────────────────────────────────

#[test]
fn img_11_every_common_kind_of_tiff_opens() {
    let want = open(&fixture("patches.png"));
    for name in [
        "palette.tiff",
        "planar.tiff",
        "lab.tiff",
        "webp.tiff",
        "tiled.tiff",
    ] {
        let got = open(&convert(name, "png").files[0].data);
        assert_same_colours(name, &got, &want, 3);
    }
    // Its ink amounts came from a plain formula, not from a profile.
    let ink = open(&convert("cmyk16.tiff", "png").files[0].data);
    assert_same_colours("cmyk16.tiff", &ink, &want, 3);
    // Four bits hold sixteen steps, so its colour table is that coarse.
    let coarse = open(&convert("palette4.tiff", "png").files[0].data);
    assert_same_colours("palette4.tiff", &coarse, &want, 9);
    let lines = open(&convert("bilevel.tiff", "png").files[0].data);
    assert!(lines.to_luma8().pixels().all(|p| p[0] == 0 || p[0] == 255));
}

#[test]
fn img_11_a_grey_tiff_keeps_its_transparency() {
    let got = open(&convert("grey-alpha.tiff", "png").files[0].data).to_rgba8();
    assert_eq!(got.dimensions(), (96, 64));
    assert!(got.get_pixel(5, 1)[3] < 10 && got.get_pixel(5, 62)[3] > 245);
}

#[test]
fn img_11_a_kind_of_tiff_we_cannot_read_is_named() {
    let why = check::convert_file(&fixture("zstd.tiff"), r#"{"from":"tiff","to":"png"}"#)
        .expect_err("needs a decoder written in C");
    assert!(why.contains("ZSTD compression"), "{why}");
}

fn tiff_tag(data: &[u8], tag: u16) -> Option<Vec<u16>> {
    let mut reader = tiff::decoder::Decoder::new(Cursor::new(data)).unwrap();
    reader
        .find_tag_unsigned_vec(tiff::tags::Tag::from_u16_exhaustive(tag))
        .unwrap()
}

/// One scan holds every colour, the layout that every reader handles.
#[test]
fn a_jpg_is_laid_out_the_ordinary_way() {
    for quality in [60, 85, 95] {
        let jpg = check::convert_file(
            &fixture("patches.png"),
            &format!(r#"{{"from":"png","to":"jpg","quality":{quality}}}"#),
        )
        .unwrap();
        let jpg = &jpg.files[0].data;
        let scans: Vec<u8> = (jpg.windows(5))
            .filter(|w| w[..2] == [0xff, 0xda])
            .map(|w| w[4])
            .collect();
        assert_eq!(scans, [3], "quality {quality}");
        assert_same_colours("jpg", &open(jpg), &open(&fixture("patches.png")), 6);
    }
}

#[test]
fn a_jpg_with_its_colours_apart_is_never_misread() {
    match check::one(&fixture("apart.jpg"), "jpg", "png") {
        Ok(png) => assert_same_colours("apart.jpg", &open(&png), &open(&fixture("patches.png")), 6),
        Err(fault) => assert!(fault.to_string().contains("each colour separately")),
    }
}

#[test]
fn img_16_a_see_through_tiff_says_so_and_is_compressed() {
    let tiff = &convert("patches-alpha.png", "tiff").files[0].data;
    // 2 stands for transparency that isn't multiplied into the colours.
    assert_eq!(tiff_tag(tiff, 338), Some(vec![2]));
    assert_eq!(tiff_tag(tiff, 277), Some(vec![4]));
    let want = open(&fixture("patches-alpha.png"));
    assert_eq!(open(tiff).to_rgba8(), want.to_rgba8());
    assert!(tiff.len() < 96 * 64, "{} bytes", tiff.len());
    let photo = &convert("phone.jpg", "tiff").files[0].data;
    assert!(tiff_tag(photo, 338).is_none());
    assert!(contains(photo, b"Acme One\0"));
}

// ── Depth and brightness ────────────────────────────────

fn shades(img: &DynamicImage) -> usize {
    let seen: std::collections::HashSet<u16> = img.to_rgb16().pixels().map(|p| p[1]).collect();
    seen.len()
}

#[test]
fn img_19_fine_steps_between_shades_survive() {
    for name in ["ten.heic", "grey16.png"] {
        for to in ["png", "tiff"] {
            if to == ext(name) {
                let again = check::one(&fixture(name), to, to).unwrap();
                assert!(shades(&open(&again)) > 1000, "{name} again");
                continue;
            }
            let out = open(&convert(name, to).files[0].data);
            assert!(
                shades(&out) > 1000,
                "{name} to {to} has {} shades",
                shades(&out)
            );
        }
    }
    let grey = open(&convert("grey16.png", "tiff").files[0].data);
    assert_eq!(grey.color(), image::ColorType::L16);
    assert_eq!(
        grey.to_luma16(),
        open(&fixture("grey16.png")).to_luma16(),
        "the same samples"
    );
}

#[test]
fn img_10_hdr_photos_keep_their_white_and_their_colours() {
    let want = open(&fixture("patches.png"));
    for name in ["pq.heic", "hlg.heic"] {
        let out = convert(name, "png");
        assert_same_colours(name, &open(&out.files[0].data), &want, 6);
        assert!(out.report.has(Code::ToneMapped), "{name}");
        assert!(!out.report.has(Code::ColoursUncertain), "{name}");
    }
}

// ── Animations ──────────────────────────────────────────

/// Where the block is in each frame, and how long the frame stays.
fn steps(data: &[u8]) -> Vec<(u32, u32)> {
    use image::codecs::{gif::GifDecoder, webp::WebPDecoder};
    let input = Cursor::new(data);
    let frames = if data.starts_with(b"GIF") {
        GifDecoder::new(input).unwrap().into_frames()
    } else {
        WebPDecoder::new(input).unwrap().into_frames()
    };
    frames
        .map(|frame| {
            let frame = frame.unwrap();
            let (num, den) = frame.delay().numer_denom_ms();
            let picture = frame.buffer();
            let at = (0..picture.width())
                .find(|x| picture.get_pixel(*x, picture.height() / 2)[0] > 150)
                .expect("a block");
            (at, num / den)
        })
        .collect()
}

#[test]
fn img_8_an_animation_keeps_moving() {
    let want: Vec<(u32, u32)> = (0..24).map(|i| (i * 4, 20 + i % 7 * 30)).collect();
    assert_eq!(steps(&fixture("steps.gif")), want, "the fixture");
    let webp = convert("steps.gif", "webp");
    assert_eq!(webp.notes, Vec::<String>::new());
    let webp = &webp.files[0].data;
    assert_eq!(steps(webp), want);
    let gif = check::one(webp, "webp", "gif").unwrap();
    assert_eq!(steps(&gif), want);
    for data in [&fixture("steps.gif"), webp, &gif] {
        assert_eq!(plays(data), 4);
    }
    let still = convert("steps.gif", "png");
    assert!(still.report.has(Code::FirstFrameOnly));
    assert!(
        convert("steps.gif", "avif")
            .report
            .has(Code::FirstFrameOnly)
    );
}

/// How often it plays. A GIF counts the times after the first.
fn plays(data: &[u8]) -> u32 {
    use image::metadata::LoopCount;
    let input = Cursor::new(data);
    if data.starts_with(b"GIF") {
        let mut gif = gif::DecodeOptions::new().read_info(input).unwrap();
        gif.next_frame_info().unwrap();
        return match gif.repeat() {
            gif::Repeat::Finite(n) => n as u32 + 1,
            gif::Repeat::Infinite => 0,
        };
    }
    let webp = image::codecs::webp::WebPDecoder::new(input).unwrap();
    match webp.loop_count() {
        LoopCount::Finite(n) => n.get(),
        LoopCount::Infinite => 0,
    }
}

#[test]
fn img_8_a_see_through_animation_leaves_no_trail() {
    let gif = &convert("ghosts.webp", "gif").files[0].data;
    let frames = image::codecs::gif::GifDecoder::new(Cursor::new(gif.as_slice()))
        .unwrap()
        .into_frames()
        .collect_frames()
        .unwrap();
    assert_eq!(frames.len(), 5);
    let mut total = 0;
    for (i, frame) in frames.iter().enumerate() {
        let solid = frame.buffer().pixels().filter(|p| p[3] > 128).count();
        assert_eq!(solid, 148, "frame {i}");
        total += frame.delay().numer_denom_ms().0;
    }
    // Hundredths of a second can't hold 33 ms, but the whole must not drift.
    assert!((1220..=1230).contains(&total), "{total} ms");
}

#[test]
fn img_8_a_smaller_animation_still_moves() {
    let small = check::bytes(
        &fixture("steps.gif"),
        "gif",
        "gif",
        Options {
            max_edge: Some(48),
            ..Options::default()
        },
    )
    .unwrap();
    let frames = image::codecs::gif::GifDecoder::new(Cursor::new(&small.files[0].1))
        .unwrap()
        .into_frames()
        .collect_frames()
        .unwrap();
    assert_eq!(frames.len(), 24);
    assert_eq!(frames[0].buffer().dimensions(), (48, 8));
}

// ── Smaller files ───────────────────────────────────────

/// Soft shapes with some grain, as a photo has.
fn scene(w: u32, h: u32) -> image::RgbImage {
    let mut seed = 7u32;
    image::RgbImage::from_fn(w, h, |x, y| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        let grain = (seed >> 16) as f32 % 24.0 - 12.0;
        let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
        let wave = (u * 40.0).sin() * (v * 30.0).cos() * 40.0;
        let shade = |base: f32| (base + wave + grain).clamp(0.0, 255.0) as u8;
        image::Rgb([
            shade(60.0 + 140.0 * u),
            shade(90.0 + 100.0 * v),
            shade(200.0 - 120.0 * u * v),
        ])
    })
}

fn as_file(img: impl Into<DynamicImage>, format: ImageFormat) -> Vec<u8> {
    let mut data = Vec::new();
    img.into()
        .write_to(&mut Cursor::new(&mut data), format)
        .unwrap();
    data
}

#[test]
fn a_file_limit_is_never_exceeded() {
    let photo = as_file(scene(480, 320), ImageFormat::Jpeg);
    for (to, limits) in [
        ("jpg", &[4_000u64, 25_000, 1_000_000][..]),
        ("webp", &[4_000, 25_000, 1_000_000]),
        ("avif", &[4_000, 1_000_000]),
        ("png", &[25_000, 1_000_000]),
    ] {
        for &limit in limits {
            let options = Options {
                max_bytes: Some(limit),
                ..Options::default()
            };
            let got = check::bytes(&photo, "jpg", to, options).unwrap();
            let size = got.files[0].1.len() as u64;
            assert!(size <= limit, "{to} under {limit} is {size}");
            let [w, h] = got.report.size.unwrap();
            assert_eq!(
                got.report.has(Code::Shrunk),
                (w, h) != (480, 320),
                "{to} under {limit} is {w} × {h}"
            );
            if limit == 25_000 && to != "png" {
                assert!(size > limit * 7 / 10, "{to} under {limit} is only {size}");
            }
        }
    }
}

#[test]
fn a_limit_that_cannot_be_met_says_how_small_it_gets() {
    let photo = as_file(scene(480, 320), ImageFormat::Jpeg);
    let options = Options {
        max_bytes: Some(100),
        ..Options::default()
    };
    let fault = check::bytes(&photo, "jpg", "webp", options).unwrap_err();
    assert!(
        matches!(fault, Fault::OverLimit { least } if least > 100),
        "{fault:?}"
    );
}

#[test]
fn img_9_a_jpg_can_be_made_smaller_as_a_jpg() {
    let photo = as_file(scene(900, 600), ImageFormat::Jpeg);
    let job = Job {
        options: Options {
            quality: Some(50),
            ..Options::default()
        },
        ..Job::default()
    };
    let file = ("holiday.jpg".to_string(), "jpg", photo.clone());
    let got = check::run(vec![file], "jpg", &job).unwrap();
    assert!(got.files[0].1.len() < photo.len() * 3 / 4);
    assert_eq!(got.files[0].0, "holiday-small.jpg");
}

/// A photo that is already small would only lose quality and grow.
#[test]
fn a_jpg_that_would_grow_is_only_cleaned() {
    let mut small = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut small, 20)
        .encode_image(&scene(900, 600))
        .unwrap();
    let options = Options {
        quality: Some(97),
        ..Options::default()
    };
    let got = check::bytes(&small, "jpg", "jpg", options).unwrap();
    assert!(
        got.report.has(Code::CopiedExactly),
        "{} became {}",
        small.len(),
        got.files[0].1.len()
    );
    assert_eq!(
        open(&got.files[0].1).to_rgb8(),
        open(&small).to_rgb8(),
        "the same pixels"
    );
    assert!(got.files[0].1.len() <= small.len() + 64);
}

// ── Pictures on pages ───────────────────────────────────

/// `phone.jpg` holds the picture as it was taken and says how to turn it.
fn turned(how: u8) -> Vec<u8> {
    let mut data = fixture("phone.jpg");
    let tag = [1u8, 0x12, 0, 3, 0, 0, 0, 1, 0, 6];
    let at = data
        .windows(tag.len())
        .position(|w| w == tag)
        .expect("a big-endian orientation");
    data[at + 9] = how;
    data
}

#[test]
fn every_way_of_holding_a_phone_comes_out_upright() {
    let upright = open(&fixture("phone.jpg"));
    for how in 1..=8u8 {
        let mut want = upright.clone();
        want.apply_orientation(image::metadata::Orientation::from_exif(how).unwrap());
        let out = check::one(&turned(how), "jpg", "png").unwrap();
        assert_eq!(open(&out).to_rgb8(), want.to_rgb8(), "orientation {how}");
    }
}

fn page_matrix(pdf: &[u8]) -> ([f32; 6], [f32; 4], Vec<u8>) {
    let doc = lopdf::Document::load_mem(pdf).unwrap();
    let page = *doc.get_pages().values().next().unwrap();
    let content = doc.get_page_content(page).unwrap();
    let ops = lopdf::content::Content::decode(&content).unwrap();
    let cm = ops
        .operations
        .iter()
        .find(|op| op.operator == "cm")
        .unwrap();
    let numbers = |list: &[lopdf::Object]| -> Vec<f32> {
        list.iter().map(|o| o.as_float().unwrap()).collect()
    };
    let media = doc
        .get_dictionary(page)
        .and_then(|d| d.get(b"MediaBox"))
        .and_then(|o| o.as_array())
        .unwrap();
    let image = doc
        .objects
        .values()
        .filter_map(|o| o.as_stream().ok())
        .find(|s| s.dict.get(b"Width").is_ok())
        .unwrap();
    (
        numbers(&cm.operands).try_into().unwrap(),
        numbers(media).try_into().unwrap(),
        image.content.clone(),
    )
}

/// The photo's own data goes in, and the page turns it.
#[test]
fn img_14_a_turned_photo_goes_into_a_pdf_as_it_is() {
    let source = open(&fixture("phone.jpg")).to_rgb8();
    let (w, h) = (source.width() as f32, source.height() as f32);
    for how in 1..=8u8 {
        let pdf = check::one(&turned(how), "jpg", "pdf").unwrap();
        let ([a, b, c, d, e, f], _, jpg) = page_matrix(&pdf);
        assert_eq!(open(&jpg).to_rgb8(), source, "orientation {how}");
        // Where a pixel of the stored picture lands, against the upright one.
        let mut upright = DynamicImage::ImageRgb8(source.clone());
        upright.apply_orientation(image::metadata::Orientation::from_exif(how).unwrap());
        let (uw, uh) = (upright.width() as f32, upright.height() as f32);
        let corner = |x: f32, y: f32| (a * x + c * y + e, b * x + d * y + f);
        let all = [
            corner(0.0, 0.0),
            corner(1.0, 0.0),
            corner(0.0, 1.0),
            corner(1.0, 1.0),
        ];
        let left = all.iter().map(|p| p.0).fold(f32::MAX, f32::min);
        let right = all.iter().map(|p| p.0).fold(f32::MIN, f32::max);
        let low = all.iter().map(|p| p.1).fold(f32::MAX, f32::min);
        let high = all.iter().map(|p| p.1).fold(f32::MIN, f32::max);
        for (x, y) in [(16u32, 16u32), (80, 16), (16, 48), (80, 48)] {
            let (px, py) = corner((x as f32 + 0.5) / w, 1.0 - (y as f32 + 0.5) / h);
            let ux = ((px - left) / (right - left) * uw) as u32;
            let uy = ((high - py) / (high - low) * uh) as u32;
            let (got, want) = (upright.to_rgb8(), source.get_pixel(x, y));
            let got = got.get_pixel(ux, uy);
            assert!(
                (0..3).all(|i| got[i].abs_diff(want[i]) < 12),
                "orientation {how}: {x},{y} lands on {ux},{uy}"
            );
        }
    }
}

#[test]
fn img_14_a_phone_photo_makes_a_small_pdf() {
    // A HEIC is decoded, and must not be stored uncompressed.
    let pdf = &convert("phone.heic", "pdf").files[0].data;
    let (_, _, data) = page_matrix(pdf);
    assert!(data.starts_with(&[0xff, 0xd8, 0xff]), "a JPG inside");
}

#[test]
fn pictures_fit_the_paper_that_was_asked_for() {
    use formats::{Paper, PaperSize, PaperTurn};
    let at = |paper: Paper| {
        let options = Options {
            paper,
            ..Options::default()
        };
        let got = check::bytes(
            &as_file(scene(900, 600), ImageFormat::Jpeg),
            "jpg",
            "pdf",
            options,
        );
        let (cm, media, _) = page_matrix(&got.unwrap().files[0].1);
        (cm, media)
    };
    let paper = |size, turn, margin| Paper { size, turn, margin };
    let (cm, media) = at(paper(PaperSize::Picture, PaperTurn::Fit, 0.0));
    assert!((media[2] / media[3] - 1.5).abs() < 0.01, "{media:?}");
    assert_eq!((cm[0], cm[3]), (media[2], media[3]));
    let (cm, media) = at(paper(PaperSize::Letter, PaperTurn::Fit, 18.0));
    assert_eq!((media[2], media[3]), (792.0, 612.0));
    assert!(cm[0] <= 792.0 - 36.0 + 0.1 && cm[4] >= 17.9);
    let (_, media) = at(paper(PaperSize::A4, PaperTurn::Portrait, 0.0));
    assert!(media[2] < media[3]);
}

// ── Hidden details ──────────────────────────────────────

#[test]
fn leaving_places_out_is_said_and_can_be_chosen() {
    let photo = fixture("phone.jpg");
    let with = |details| {
        let options = Options {
            details,
            ..Options::default()
        };
        check::bytes(&photo, "jpg", "png", options).unwrap()
    };
    let useful = with(Details::Useful);
    assert!(useful.report.has(Code::PlaceRemoved));
    let none = with(Details::None);
    assert!(!contains(&none.files[0].1, b"Acme"));
    let all = with(Details::All);
    assert!(!all.report.has(Code::PlaceRemoved));
    let exif = exif_of(&all.files[0].1);
    assert!(contains(&exif, b"SECRET-owner"));
    // Turned already, so nothing may turn it again.
    let mut decoder = ImageReader::with_format(Cursor::new(&all.files[0].1), ImageFormat::Png)
        .into_decoder()
        .unwrap();
    assert_eq!(
        decoder.orientation().unwrap(),
        image::metadata::Orientation::NoTransforms
    );
}

// ── SVG without a browser ───────────────────────────────

fn drawn(svg: &[u8]) -> image::RgbaImage {
    open(&check::one(svg, "svg", "png").unwrap()).to_rgba8()
}

#[test]
fn img_18_an_svg_in_any_text_encoding_is_drawn() {
    let plain =
        r##"<svg width="100" height="100"><rect width="100" height="100" fill="#c03020"/></svg>"##;
    let utf16: Vec<u8> = [0xff, 0xfe]
        .into_iter()
        .chain(plain.encode_utf16().flat_map(u16::to_le_bytes))
        .collect();
    let zipped = {
        use std::io::Write;
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        gz.write_all(plain.as_bytes()).unwrap();
        gz.finish().unwrap()
    };
    for (name, svg) in [
        ("without a namespace", plain.as_bytes()),
        ("in UTF-16", &utf16),
        ("gzipped", &zipped),
    ] {
        assert_eq!(
            drawn(svg).get_pixel(500, 500).0,
            [192, 48, 32, 255],
            "{name}"
        );
    }
}

#[test]
fn img_17_css_variables_colour_an_svg() {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40">
        <style>:root { --main: #2060c0; } rect { fill: var(--main); }</style>
        <rect width="20" height="40"/>
        <rect x="20" width="20" height="40" style="fill: var(--none, #30a050)"/></svg>"##;
    let img = drawn(svg.as_bytes());
    assert_eq!(img.get_pixel(200, 500).0, [32, 96, 192, 255]);
    assert_eq!(img.get_pixel(800, 500).0, [48, 160, 80, 255]);
}

#[test]
fn sec_14_an_svg_that_would_take_minutes_is_quick() {
    let started = std::time::Instant::now();
    let clouds =
        br#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="200"><filter id="f">
        <feTurbulence baseFrequency="0.05" numOctaves="999999"/></filter>
        <rect width="200" height="200" filter="url(#f)"/></svg>"#;
    drawn(clouds);
    let blurs = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="4000" height="4000"><filter id="f">{}</filter>
        <rect width="4000" height="4000" filter="url(#f)"/></svg>"#,
        r#"<feMorphology operator="dilate" radius="900"/>"#.repeat(100)
    );
    let _ = check::one(blurs.as_bytes(), "svg", "png");
    assert!(started.elapsed().as_secs() < 60, "{:?}", started.elapsed());
}

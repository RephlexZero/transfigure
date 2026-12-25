//! Pictures that used to convert to something other than what was in them:
//! unusual HEIC layouts, colour profiles, photo details, pages and frames.
//! The files come from other tools (see `fixtures/generate.py images-edge`).

use std::io::Cursor;
use std::path::Path;

use converter::Output;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};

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
    converter::convert_file(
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
        converter::convert(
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
fn a_photo_that_was_cut_short_says_so() {
    let cut = convert("cut-short.jpg", "png");
    assert!(
        cut.notes.iter().any(|n| n.contains("cut short")),
        "{:?}",
        cut.notes
    );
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
    let icon = converter::convert(&png, r#"{"from":"png","to":"ico"}"#).unwrap();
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

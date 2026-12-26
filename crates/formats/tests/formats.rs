use std::borrow::Cow;

use formats::*;

fn all_but(missing: &[Engine]) -> Engines {
    Engine::ALL
        .into_iter()
        .filter(|e| !missing.contains(e))
        .collect()
}

fn steps(route: &Route, file: usize) -> Vec<String> {
    route.each[file]
        .iter()
        .map(|h| format!("{}: {}→{}", h.engine.name(), h.from, h.to))
        .collect()
}

fn way(from: &str, to: &str) -> Vec<String> {
    let have = all_but(&[]);
    let from = format(from).unwrap().id;
    steps(&route(&[from], to, &Job::default(), &have).unwrap(), 0)
}

fn shaped(shape: Shape) -> Job {
    let mut job = Job::default();
    job.options.shape = shape;
    job
}

// ── The table ───────────────────────────────────────────

#[test]
fn every_ending_is_listed_once_and_finds_its_format() {
    let mut seen = std::collections::HashSet::new();
    for f in FORMATS {
        assert_eq!(f.exts[0], f.id);
        for ext in f.exts {
            assert!(seen.insert(*ext), "{ext} twice");
            assert_eq!(find(&ext.to_uppercase()).unwrap().id, f.id);
        }
    }
}

#[test]
fn every_format_offered_can_be_written_by_the_engines_at_hand() {
    let have = all_but(&[Engine::Media]);
    for f in FORMATS {
        for to in outputs(f.id, &have) {
            assert!(format(to).is_some(), "{to}");
            assert!(
                route(&[f.id], to, &Job::default(), &have).is_some(),
                "{} → {to}",
                f.id
            );
        }
    }
}

#[test]
fn an_engine_that_is_missing_takes_its_offers_with_it() {
    let none = all_but(&[Engine::Avif, Engine::Webp, Engine::Heic, Engine::AudioMore]);
    let png = outputs("png", &none);
    assert!(!png.contains(&"avif") && !png.contains(&"webp") && png.contains(&"jpg"));
    assert_eq!(outputs("heic", &none), ["base64"]);
    assert_eq!(outputs("wav", &none), ["mp3", "flac", "base64"]);
}

#[test]
fn ui_09_nothing_becomes_base64_unless_asked() {
    let have = all_but(&[]);
    assert_eq!(first("zip", &have), None);
    assert_eq!(first("heic", &all_but(&[Engine::Heic])), None);
    for f in FORMATS {
        assert_ne!(first(f.id, &have), Some("base64"));
        assert_ne!(first(f.id, &have), Some(f.id));
    }
}

#[test]
fn the_usual_wish_comes_first_and_the_same_format_last() {
    let have = all_but(&[]);
    assert_eq!(first("heic", &have), Some("jpg"));
    assert_eq!(first("png", &have), Some("webp"));
    assert_eq!(first("jpg", &have), Some("webp"));
    assert_eq!(first("pdf", &have), Some("docx"));
    let usual = if cfg!(feature = "video") {
        "mp4"
    } else {
        "mp3"
    };
    assert_eq!(first("mov", &have), Some(usual));
    assert_eq!(first("json", &have), Some("yaml"));
    let jpg = outputs("jpg", &have);
    assert_eq!(&jpg[jpg.len() - 2..], ["jpg", "base64"]);
    let mp3 = outputs("mp3", &have);
    assert!(mp3.contains(&"mp3"), "{mp3:?}");
    assert!(!outputs("flac", &have).contains(&"flac"));
}

#[test]
fn aud_17_endings_that_hold_sound_are_known() {
    for (ext, id) in [
        ("m4b", "m4a"),
        ("m4r", "m4a"),
        ("mp4", "mp4"),
        ("m4v", "mp4"),
        ("mov", "mov"),
        ("opus", "opus"),
    ] {
        assert_eq!(find(ext).unwrap().id, id);
        assert_eq!(first(id, &all_but(&[Engine::Media])), Some("mp3"));
    }
}

// ── Routes ──────────────────────────────────────────────

#[test]
fn pictures_pass_through_the_colour_step() {
    assert_eq!(way("heic", "jpg"), ["heic: heic→raw", "image: raw→jpg"]);
    assert_eq!(way("avif", "png"), ["browser: avif→raw", "image: raw→png"]);
    assert_eq!(
        way("svg", "webp"),
        ["canvas: svg→raw", "image: raw→raw", "webp: raw→webp"]
    );
    assert_eq!(way("png", "avif"), ["image: png→raw", "avif: raw→avif"]);
    assert_eq!(way("tiff", "pdf"), ["image: tiff→pdf"]);
}

#[test]
fn documents_read_in_one_engine_and_write_in_another() {
    assert_eq!(way("docx", "pdf"), ["doc: docx→doc", "pdf: doc→pdf"]);
    assert_eq!(way("pdf", "docx"), ["paper: pdf→doc", "doc: doc→docx"]);
    assert_eq!(way("md", "html"), ["doc: md→html"]);
    assert_eq!(way("pdf", "pdf"), ["pages: pdf→pdf"]);
}

#[test]
fn pictures_wait_for_one_pdf_as_finished_files() {
    let have = all_but(&[]);
    let route = route(&["heic", "png"], "pdf", &shaped(Shape::One), &have).unwrap();
    assert_eq!(steps(&route, 0), ["heic: heic→raw", "image: raw→jpg"]);
    assert!(steps(&route, 1).is_empty());
    let all = route.all.unwrap();
    assert_eq!((all.engine, all.to.as_str()), (Engine::Image, "pdf"));
}

#[test]
fn a_mixed_batch_becomes_pdfs_and_then_one() {
    let have = all_but(&[]);
    let route = route(&["pdf", "jpg", "docx"], "pdf", &shaped(Shape::One), &have).unwrap();
    assert!(steps(&route, 0).is_empty());
    assert_eq!(steps(&route, 1), ["image: jpg→pdf"]);
    assert_eq!(steps(&route, 2), ["doc: docx→doc", "pdf: doc→pdf"]);
    assert_eq!(route.all.unwrap().engine, Engine::Pages);
}

#[test]
fn an_archive_takes_its_files_as_they_are() {
    let have = all_but(&[]);
    let route = route(&["jpg", "xlsx"], "zip", &Job::default(), &have).unwrap();
    assert!(route.each.iter().all(Vec::is_empty));
    assert_eq!(route.all.unwrap().engine, Engine::Archive);
}

#[test]
fn the_browser_gets_a_turn_when_an_engine_says_so() {
    let have = all_but(&[]);
    let go = |from: &'static str, to: &str| route(&[from], to, &Job::default(), &have).unwrap();
    let elsewhere = Fault::Elsewhere {
        why: Code::Downmixed,
    };

    let tried = go("m4a", "mp3");
    let other = detour(&tried, 0, &elsewhere, &have).unwrap();
    assert_eq!(steps(&other, 0), ["listen: m4a→pcm", "audio: pcm→mp3"]);
    assert_eq!(detour(&other, 0, &elsewhere, &have), None);
    assert_eq!(detour(&tried, 0, &Fault::Damaged, &have), None);

    let drawn = go("svg", "png");
    let other = detour(&drawn, 0, &elsewhere, &have).unwrap();
    assert_eq!(steps(&other, 0), ["svg: svg→raw", "image: raw→png"]);
    assert_eq!(
        detour(&drawn, 0, &elsewhere, &all_but(&[Engine::Svg])),
        None
    );
}

// ── Recognising files ───────────────────────────────────

fn id(name: &str, bytes: &[u8]) -> Option<Id> {
    sniff(bytes, bytes, name).id
}

fn refused(name: &str, bytes: &[u8]) -> Option<&'static str> {
    let seen = sniff(bytes, bytes, name);
    assert!(seen.id.is_none() || seen.refuse.is_none());
    seen.refuse
}

#[test]
fn img_05_ui_02_contents_beat_a_wrong_or_missing_name() {
    let heic = b"\0\0\0\x18ftypheic\0\0\0\0mif1heic";
    assert_eq!(id("IMG_1.jpg", heic), Some("heic"));
    assert_eq!(id("IMG_1", heic), Some("heic"));
    assert_eq!(id("a.png", b"\xff\xd8\xff\xe0"), Some("jpg"));
    assert_eq!(id("a.csv", b"%PDF-1.7\n"), Some("pdf"));
    assert_eq!(id("a", b"\0\0\0\x1cftypavif\0\0\0\0avifmif1"), Some("avif"));
    assert_eq!(id("a.ogg", b"OggS\0\x02........OpusHead"), Some("opus"));
    assert_eq!(id("clip", b"\0\0\0\x14ftypqt  \0\0\0\0qt  "), Some("mov"));
    assert_eq!(id("a.JPEG", b"\xff\xd8\xff\xe0"), Some("jpg"));
}

#[test]
fn text_goes_by_its_name() {
    assert_eq!(id("a.csv", b"a,b\n1,2\n"), Some("csv"));
    assert_eq!(id("a.md", b"# Title"), Some("md"));
    assert_eq!(id("a.csv", b"\xff\xfea\0,\0b\0"), Some("csv"));
    assert_eq!(id("a.csv", b"a\0,\0b\0\n\0"), Some("csv"));
    assert_eq!(id("a.txt", b""), Some("txt"));
    assert_eq!(id("notes", b"hello"), None);
    assert_eq!(id("page", b"<!DOCTYPE html><p>"), Some("html"));
    assert_eq!(id("logo.xml", b"<svg xmlns='x'/>"), Some("xml"));
    assert_eq!(id("logo", b"<?xml version='1.0'?><svg/>"), Some("svg"));
    assert_eq!(id("logo.svgz", b"\x1f\x8b\x08"), Some("svg"));
    assert_eq!(refused("logs.gz", b"\x1f\x8b\x08"), Some("a gzip archive"));
}

#[test]
fn ui_01_bytes_that_are_not_text_are_never_read_as_text() {
    let noise: Vec<u8> = (0..4096u32).map(|n| ((n * 7919) >> 5) as u8).collect();
    assert_eq!(refused("a.csv", &noise), Some("not a text file"));
    assert_eq!(id("photo.jpg", b"Not found"), None);
    assert_eq!(refused("photo.jpg", b"Not found"), Some("a text file"));
}

#[test]
fn an_epub_book_is_a_document() {
    assert_eq!(
        id("a.epub", b"PK\x03\x04mimetypeapplication/epub+zip"),
        Some("epub")
    );
    assert_eq!(
        formats::find("epub").map(|f| f.kind),
        Some(formats::Kind::Document)
    );
}

#[test]
fn files_we_know_but_do_not_read_are_named() {
    for (name, bytes, what) in [
        ("a.avi", &b"RIFF....AVI LIST"[..], "an AVI video"),
        ("a.jxl", b"\xff\x0a\x7f\x02", "a JPEG XL picture"),
        ("a.psd", b"8BPS\0\x01", "a Photoshop file"),
        ("a.zip", b"PK\x03\x04........readme.txt", "a zip archive"),
        (
            "a.nef",
            b"MM\0*\0\0\0\x08....NIKON CORP",
            "a camera’s raw photo",
        ),
        ("a.rar", b"Rar!\x1a\x07", "a RAR archive"),
    ] {
        assert_eq!(refused(name, bytes), Some(what), "{name}");
    }
}

#[test]
fn office_files_are_told_apart_by_what_is_in_them() {
    let zip = |word: &str| [b"PK\x03\x04....", word.as_bytes()].concat();
    assert_eq!(id("a", &zip("word/document.xml")), Some("docx"));
    assert_eq!(id("a.docx", &zip("xl/workbook.xml")), Some("xlsx"));
    let at_the_end = sniff(b"PK\x03\x04", b"....xl/workbook.xml", "a.zip");
    assert_eq!(at_the_end.id, Some("xlsx"));
    let old = |word: &str| {
        let wide = word.encode_utf16().flat_map(u16::to_le_bytes);
        [0xd0, 0xcf, 0x11, 0xe0]
            .into_iter()
            .chain(wide)
            .collect::<Vec<u8>>()
    };
    assert_eq!(id("a", &old("Workbook")), Some("xls"));
    assert_eq!(
        refused("a.doc", &old("WordDocument")),
        Some("an old Word document (.doc)")
    );
}

#[test]
fn sound_with_a_tag_keeps_its_name() {
    assert_eq!(id("a.aac", b"ID3\x04\0\0"), Some("aac"));
    assert_eq!(id("song", b"ID3\x04\0\0"), Some("mp3"));
    assert_eq!(id("song", b"\xff\xfb\x90\x64"), Some("mp3"));
}

// ── Notes and faults ────────────────────────────────────

#[test]
fn notes_of_a_kind_are_said_once() {
    let mut report = Report::default();
    report.note(Note::about(Code::HiddenSheets, "Costs"));
    report.note(Note::about(Code::HiddenSheets, "Old prices"));
    assert_eq!(
        report.notes[0].words(),
        "2 hidden sheets were left out: Costs, Old prices."
    );
    let many = Note::of(Code::HiddenSheets, 5, ["A", "B", "C", "D", "E"]);
    assert_eq!(
        many.words(),
        "5 hidden sheets were left out: A, B, C and 2 more."
    );
    assert_eq!(
        Note::new(Code::PicturesDropped).words(),
        "1 picture was left out."
    );
}

#[test]
fn the_later_step_describes_the_result() {
    let first = Report {
        size: Some([4000, 3000]),
        pages: Some(3),
        notes: vec![Note::new(Code::ToneMapped)],
        ..Report::default()
    };
    let second = Report {
        size: Some([400, 300]),
        notes: vec![Note::new(Code::AlphaFlattened)],
        ..Report::default()
    };
    let both = first.then(second);
    assert_eq!((both.size, both.pages), (Some([400, 300]), Some(3)));
    assert_eq!(both.notes.len(), 2);
}

#[test]
fn a_long_message_is_cut_between_letters() {
    let Fault::Other { message } = Fault::from("é".repeat(500)) else {
        panic!();
    };
    assert_eq!(message.chars().count(), 200);
}

// ── Raw pictures ────────────────────────────────────────

#[test]
fn a_raw_picture_reads_back_as_it_was_written() {
    let raw = Raw {
        width: 2,
        height: 1,
        depth: Depth::Sixteen,
        colour: Colour::Icc(b"profile"),
        exif: Cow::Borrowed(b"MM\0*"),
        approximate: true,
        loops: 3,
        frames: vec![
            Frame {
                millis: 40,
                pixels: Cow::Owned((0..16).collect()),
            },
            Frame {
                millis: 70,
                pixels: Cow::Owned((16..32).collect()),
            },
        ],
    };
    let mut bytes = Vec::new();
    raw.write(&mut bytes).unwrap();
    assert_eq!(Raw::read(&bytes).unwrap(), raw);
    for cut in 0..bytes.len() {
        assert!(Raw::read(&bytes[..cut]).is_err());
    }
}

// ── Names ───────────────────────────────────────────────

#[test]
fn results_are_named_after_their_source() {
    assert_eq!(names::output("trip/photo.HEIC", "jpg"), "trip/photo.jpg");
    assert_eq!(names::output("notes v1.2", "pdf"), "notes v1.2.pdf");
    assert_eq!(names::output("scan.xyz", "pdf"), "scan.pdf");
    assert_eq!(names::output(".env", "txt"), ".env.txt");
    assert_eq!(names::output("photo.png", "base64"), "photo.png.base64");
    assert_eq!(names::output("photo.png.base64", "bin"), "photo.png");
    assert_eq!(names::output("blob.b64", "bin"), "blob.bin");
    assert_eq!(
        names::part("Budget.xlsx", "In/Out", "csv"),
        "Budget - In-Out.csv"
    );
}

#[test]
fn sec_12_no_name_leaves_its_folder() {
    for (from, to) in [
        ("..\\..\\evil.txt", "evil.txt"),
        ("/etc/passwd", "etc/passwd"),
        ("a/../../b.txt", "a/b.txt"),
        ("C:\\x\\y.txt", "C_/x/y.txt"),
        ("nul.txt", "_nul.txt"),
        ("a\u{202e}gpj.exe", "a_gpj.exe"),
        ("trip/day 1./a.jpg", "trip/day 1/a.jpg"),
        ("..", "file"),
    ] {
        assert_eq!(names::safe(from), to);
    }
}

#[test]
fn names_that_collide_get_a_number() {
    let mut paths =
        ["a.webp", "A.webp", "a.webp", "README", "x/a.webp", "README"].map(String::from);
    names::unique(&mut paths);
    assert_eq!(
        paths,
        [
            "a.webp",
            "A (2).webp",
            "a (3).webp",
            "README",
            "x/a.webp",
            "README (2)"
        ]
    );
}

#[test]
fn a_result_never_has_the_name_of_its_source() {
    use formats::names::beside;
    assert_eq!(beside("photo.jpg".into(), "photo.jpg"), "photo-small.jpg");
    assert_eq!(beside("photo.jpg".into(), "PHOTO.JPG"), "photo-small.jpg");
    assert_eq!(beside("photo.png".into(), "photo.jpg"), "photo.png");
    assert_eq!(beside("photo.jpg".into(), "photo.jpeg"), "photo.jpg");
}

#[test]
fn every_format_on_offer_has_a_hint() {
    let have = Engine::ALL.into_iter().collect();
    for from in FORMATS {
        for to in formats::outputs(from.id, &have) {
            if !matches!(to, "m4a" | "opus" | "ogg") {
                let hint = formats::hint(from.id, to);
                assert!(hint.ends_with('.'), "{} to {to}", from.id);
            }
        }
        assert!(from.kind == Kind::Wrapped || !formats::tip(from.id).is_empty());
    }
}

#[test]
fn what_a_file_is_called_fits_in_a_sentence() {
    for f in FORMATS {
        let noun = noun(f.id);
        assert!(noun.split(' ').count() <= 2, "{}: {noun}", f.id);
    }
}

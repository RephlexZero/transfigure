//! Pages moved, joined, split and made smaller, read back with another look
//! at the bytes.

use converter::io::{Files, Input};
use formats::{Code, Fault, Hop, Job, Options, Own, PageRef, PdfPictures, Report, Shape};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};

type Made = (Vec<(String, Vec<u8>)>, Report);

fn run(files: &[(&str, &[u8])], to: &str, job: &Job) -> Result<Made, Fault> {
    let hop = Hop {
        engine: formats::Engine::Pages,
        from: "pdf".into(),
        to: to.into(),
    };
    let inputs = files
        .iter()
        .map(|(name, data)| Input::new(*name, "pdf", data.to_vec()))
        .collect();
    let mut out = Files::default();
    let report = pages::run(inputs, &hop, job, &mut out)?;
    Ok((out.files, report))
}

fn as_they_are() -> Job {
    Job {
        options: Options {
            pictures: PdfPictures::AsTheyAre,
            ..Options::default()
        },
        ..Job::default()
    }
}

fn order(pages: &[(u32, u32, u16)]) -> Job {
    let page = |(file, page, turn): &(u32, u32, u16)| PageRef {
        file: *file,
        page: *page,
        turn: *turn,
    };
    Job {
        order: pages.iter().map(page).collect(),
        ..as_they_are()
    }
}

/// Pages that say `a1`, `a2` and so on. The first links to the last, each has
/// a bookmark, and a field called `name` sits on the first. The size and the
/// quarter turn come from the folder of pages.
fn sample(letter: &str, count: usize) -> Document {
    let mut doc = Document::with_version("1.4");
    let tree = doc.new_object_id();
    let ids: Vec<ObjectId> = (0..count).map(|_| doc.new_object_id()).collect();
    let font = doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
    });
    let field = doc.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Widget", "FT" => "Tx", "F" => 4,
        "T" => Object::string_literal("name"), "V" => Object::string_literal(letter),
        "Rect" => vec![10.into(), 10.into(), 90.into(), 30.into()],
    });
    let link = doc.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Link", "Dest" => Object::string_literal("end"),
        "Rect" => vec![10.into(), 50.into(), 90.into(), 70.into()],
    });
    for (i, id) in ids.iter().enumerate() {
        let words = format!("BT /F1 24 Tf 20 100 Td ({letter}{}) Tj ET", i + 1);
        let content = doc.add_object(Stream::new(Dictionary::new(), words.into_bytes()));
        let mut page = dictionary! { "Type" => "Page", "Parent" => tree, "Contents" => content };
        if i == 0 {
            page.set("Annots", vec![link.into(), field.into()]);
        }
        doc.objects.insert(*id, page.into());
    }
    let kids: Vec<Object> = ids.iter().map(|id| (*id).into()).collect();
    doc.objects.insert(
        tree,
        dictionary! {
            "Type" => "Pages", "Kids" => kids, "Count" => count as i64, "Rotate" => 90,
            "MediaBox" => vec![0.into(), 0.into(), 200.into(), 150.into()],
            "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
        }
        .into(),
    );
    let root = doc.new_object_id();
    let marks: Vec<ObjectId> = ids.iter().map(|_| doc.new_object_id()).collect();
    for (i, id) in marks.iter().enumerate() {
        let mut mark = dictionary! {
            "Title" => Object::string_literal(format!("Mark {letter}{}", i + 1)),
            "Parent" => root,
            "Dest" => vec![ids[i].into(), "Fit".into()],
        };
        if let Some(next) = marks.get(i + 1) {
            mark.set("Next", *next);
        }
        doc.objects.insert(*id, mark.into());
    }
    doc.objects.insert(
        root,
        dictionary! { "First" => marks[0], "Last" => marks[count - 1] }.into(),
    );
    let end: Object = vec![ids[count - 1].into(), "Fit".into()].into();
    let catalog = doc.add_object(dictionary! {
        "Type" => "Catalog", "Pages" => tree, "Outlines" => root,
        "Names" => dictionary! {
            "Dests" => dictionary! { "Names" => vec![Object::string_literal("end"), end] },
        },
        "AcroForm" => dictionary! { "Fields" => vec![field.into()] },
    });
    doc.trailer.set("Root", catalog);
    doc
}

fn bytes(mut doc: Document) -> Vec<u8> {
    let mut made = Vec::new();
    doc.save_to(&mut made).expect("it can be written");
    made
}

fn pdf(letter: &str, count: usize) -> Vec<u8> {
    bytes(sample(letter, count))
}

fn open(bytes: &[u8]) -> Document {
    Document::load_mem(bytes).expect("a PDF")
}

/// What each page says, and how it is turned.
fn says(bytes: &[u8]) -> Vec<(String, i64)> {
    let doc = open(bytes);
    let pages = doc.page_iter().map(|id| {
        let content = String::from_utf8(doc.get_page_content(id)).expect("plain content");
        let words = content.split(['(', ')']).nth(1).expect("some words");
        let page = doc.get_dictionary(id).expect("a page");
        let turn = page.get(b"Rotate").and_then(Object::as_i64).unwrap_or(0);
        (words.to_string(), turn)
    });
    pages.collect()
}

fn marks(bytes: &[u8]) -> Vec<String> {
    let doc = open(bytes);
    let mut said = Vec::new();
    let root = doc.catalog().expect("a catalog").get(b"Outlines").ok();
    let first = root.and_then(|r| {
        doc.dereference(r)
            .ok()?
            .1
            .as_dict()
            .ok()?
            .get(b"First")
            .ok()
    });
    let mut next = first.and_then(|f| f.as_reference().ok());
    while let Some(mark) = next.and_then(|id| doc.get_dictionary(id).ok()) {
        let title = mark
            .get(b"Title")
            .and_then(Object::as_str)
            .expect("a title");
        said.push(String::from_utf8_lossy(title).into_owned());
        let place = mark
            .get(b"Dest")
            .and_then(Object::as_array)
            .expect("a place");
        let page = place[0].as_reference().expect("a page");
        assert!(doc.page_iter().any(|p| p == page), "it leads to a page");
        next = mark.get(b"Next").and_then(Object::as_reference).ok();
    }
    said
}

fn fields(bytes: &[u8]) -> Vec<(String, String)> {
    let doc = open(bytes);
    let form = doc.catalog().expect("a catalog").get(b"AcroForm");
    let Some(form) = form
        .ok()
        .and_then(|f| doc.dereference(f).ok()?.1.as_dict().ok())
    else {
        return Vec::new();
    };
    let all = form
        .get(b"Fields")
        .and_then(Object::as_array)
        .expect("fields");
    let word = |d: &Dictionary, key: &[u8]| {
        let word = d.get(key).and_then(Object::as_str).expect("a word");
        String::from_utf8_lossy(word).into_owned()
    };
    let field = |f: &Object| {
        let f = f.as_reference().expect("a reference");
        let d = doc.get_dictionary(f).expect("a field");
        (word(d, b"T"), word(d, b"V"))
    };
    all.iter().map(field).collect()
}

fn links(bytes: &[u8]) -> Vec<usize> {
    let doc = open(bytes);
    let pages: Vec<ObjectId> = doc.page_iter().collect();
    let mut to = Vec::new();
    for page in &pages {
        let annots = doc.get_dictionary(*page).expect("a page").get(b"Annots");
        for annot in annots.and_then(Object::as_array).into_iter().flatten() {
            let link = doc
                .dereference(annot)
                .expect("there")
                .1
                .as_dict()
                .expect("one");
            if let Ok(place) = link.get(b"Dest").and_then(Object::as_array) {
                let page = place[0].as_reference().expect("a page");
                to.push(pages.iter().position(|p| *p == page).expect("one of ours"));
            }
        }
    }
    to
}

fn words(said: &[(String, i64)]) -> Vec<&str> {
    said.iter().map(|(w, _)| w.as_str()).collect()
}

#[test]
fn counting_pages_makes_no_file() {
    let (files, report) = run(&[("a.pdf", &pdf("a", 7))], "about", &Job::default()).expect("ok");
    assert!(files.is_empty());
    assert_eq!(report.pages, Some(7));
}

#[test]
fn three_become_one_with_their_links_bookmarks_and_fields() {
    let (a, b, c) = (pdf("a", 2), pdf("b", 3), pdf("c", 1));
    let files = [("One.pdf", &a[..]), ("Two.pdf", &b), ("Three.pdf", &c)];
    let (made, report) = run(&files, "pdf", &as_they_are()).expect("merged");
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].0, "One-merged.pdf");
    let made = &made[0].1;
    assert_eq!(words(&says(made)), ["a1", "a2", "b1", "b2", "b3", "c1"]);
    assert!(
        says(made).iter().all(|(_, turn)| *turn == 90),
        "as their folder said"
    );
    assert_eq!(links(made), [1, 4, 5]);
    assert_eq!(marks(made).len(), 6);
    let named = |n: &str, v: &str| (n.to_string(), v.to_string());
    assert_eq!(
        fields(made),
        [
            named("name", "a"),
            named("name 2", "b"),
            named("name 3", "c")
        ]
    );
    assert!(report.has(Code::FieldsRenamed));
    assert_eq!(report.pages, Some(6));
}

#[test]
fn a_page_left_out_is_not_in_the_file() {
    let (made, report) = run(
        &[("Report.pdf", &pdf("a", 3))],
        "pdf",
        &order(&[(0, 1, 0), (0, 0, 90)]),
    )
    .expect("reordered");
    assert_eq!(made[0].0, "Report-edited.pdf");
    let made = &made[0].1;
    assert_eq!(says(made), [("a2".into(), 90), ("a1".into(), 180)]);
    assert_eq!(marks(made).len(), 2);
    assert!(links(made).is_empty(), "the page it led to is gone");
    assert!(report.has(Code::LinksRemoved) && report.has(Code::BookmarksDropped));
    let mut doc = open(made);
    doc.decompress();
    let gone = doc.objects.values().any(|o| {
        o.as_stream()
            .is_ok_and(|s| s.content.windows(4).any(|w| w == b"(a3)"))
    });
    assert!(!gone, "not even its words");
}

#[test]
fn pages_from_several_files_can_be_mixed() {
    let (a, b) = (pdf("a", 2), pdf("b", 2));
    let job = order(&[(1, 1, 0), (0, 0, 0), (1, 0, 270), (0, 0, 0)]);
    let (made, _) = run(&[("a.pdf", &a), ("b.pdf", &b)], "pdf", &job).expect("mixed");
    let said = says(&made[0].1);
    assert_eq!(words(&said), ["b2", "a1", "b1", "a1"]);
    assert_eq!(said[2].1, 0);
    let err = run(&[("a.pdf", &a)], "pdf", &order(&[(0, 9, 0)])).expect_err("no such page");
    assert!(matches!(err, Fault::Other { .. }));
}

#[test]
fn turning_alone_keeps_the_document_as_it_was() {
    let job = order(&[(0, 0, 90), (0, 1, 0)]);
    let (made, _) = run(&[("a.pdf", &pdf("a", 2))], "pdf", &job).expect("turned");
    assert_eq!(says(&made[0].1)[0].1, 180);
    let doc = open(&made[0].1);
    assert!(doc.catalog().expect("a catalog").has(b"Names"));
}

#[test]
fn every_page_can_be_its_own_file() {
    let mut job = as_they_are();
    job.options.shape = Shape::EveryPage;
    let (made, report) = run(&[("Minutes.pdf", &pdf("m", 12))], "pdf", &job).expect("split");
    assert_eq!(made.len(), 12);
    assert_eq!(made[0].0, "Minutes - page 01.pdf");
    assert_eq!(words(&says(&made[11].1)), ["m12"]);
    assert!(report.has(Code::PagesSplit));
}

/// A photograph at 600 dots an inch, all noise and slopes.
fn with_picture() -> Vec<u8> {
    let mut doc = sample("p", 1);
    let (w, h) = (1200u32, 900u32);
    let dot = |i: u32| {
        let (x, y) = (i % w, i / w);
        let grain = (i.wrapping_mul(2_654_435_761) >> 27) as u8;
        [(x / 5) as u8 ^ grain, (y / 4) as u8, ((x + y) / 9) as u8]
    };
    let pixels: Vec<u8> = (0..w * h).flat_map(dot).collect();
    let picture = Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "ColorSpace" => "DeviceRGB",
            "Width" => i64::from(w), "Height" => i64::from(h), "BitsPerComponent" => 8,
        },
        pixels,
    );
    let picture = doc.add_object(picture);
    let page = doc.page_iter().next().expect("a page");
    let words = "q 144 0 0 108 20 20 cm /Im1 Do Q BT /F1 24 Tf 20 100 Td (p1) Tj ET";
    let content = doc.add_object(Stream::new(Dictionary::new(), words.into()));
    let page = doc.get_dictionary_mut(page).expect("a page");
    page.set("Contents", content);
    page.set(
        "Resources",
        dictionary! { "XObject" => dictionary! { "Im1" => picture } },
    );
    doc.compress();
    bytes(doc)
}

fn picture_of(bytes: &[u8]) -> (i64, usize) {
    let doc = open(bytes);
    let picture = doc.objects.values().find_map(|o| {
        let s = o.as_stream().ok()?;
        (s.dict.get(b"Subtype").and_then(Object::as_name).ok()? == b"Image").then_some(s)
    });
    let picture = picture.expect("a picture");
    let wide = picture.dict.get(b"Width").and_then(Object::as_i64);
    (wide.expect("its width"), picture.content.len())
}

#[test]
fn pictures_are_as_fine_as_paper_shows_them() {
    let original = with_picture();
    let (made, _) = run(&[("p.pdf", &original)], "pdf", &Job::default()).expect("smaller");
    let (wide, _) = picture_of(&made[0].1);
    assert_eq!(wide, 300, "two inches at 150 dots");
    assert!(made[0].1.len() * 4 < original.len());
    assert_eq!(words(&says(&made[0].1)), ["p1"]);

    let (kept, _) = run(&[("p.pdf", &original)], "pdf", &as_they_are()).expect("kept");
    assert_eq!(picture_of(&kept[0].1).0, 1200);

    let limit = |bytes| Job {
        options: Options {
            max_bytes: Some(bytes),
            ..Options::default()
        },
        ..Job::default()
    };
    let small = made[0].1.len() as u64;
    let (held, _) = run(&[("p.pdf", &original)], "pdf", &limit(small - 1)).expect("held");
    assert!((held[0].1.len() as u64) < small);
    match run(&[("p.pdf", &original)], "pdf", &limit(50)) {
        Err(Fault::OverLimit { least }) => assert!(least > 50 && least < small),
        other => panic!("{:?}", other.map(|m| m.1)),
    }
}

#[test]
fn a_file_that_gets_no_smaller_comes_back_as_it_was() {
    let (once, _) = run(&[("a.pdf", &pdf("a", 4))], "pdf", &Job::default()).expect("once");
    let (twice, report) = run(&[("a.pdf", &once[0].1)], "pdf", &Job::default()).expect("twice");
    assert!(twice[0].1.len() <= once[0].1.len());
    if report.untouched {
        assert_eq!(twice[0].1, once[0].1);
    }
}

#[test]
fn the_same_pages_make_the_same_file() {
    let (a, b) = (pdf("a", 5), with_picture());
    let make = || {
        run(&[("a.pdf", &a), ("b.pdf", &b)], "pdf", &Job::default())
            .expect("ok")
            .0
    };
    assert_eq!(make(), make());
}

fn locked(password: &str) -> Vec<u8> {
    use lopdf::{EncryptionState, EncryptionVersion, Permissions};
    let mut doc = sample("s", 2);
    let id = Object::string_literal("0123456789abcdef");
    doc.trailer.set("ID", vec![id.clone(), id]);
    let version = EncryptionVersion::V2 {
        document: &doc,
        owner_password: "owner",
        user_password: password,
        key_length: 128,
        permissions: Permissions::all(),
    };
    let state = EncryptionState::try_from(version).expect("a key");
    doc.encrypt(&state).expect("locked");
    bytes(doc)
}

#[test]
fn a_locked_file_asks_and_opens_and_stays_open() {
    let secret = locked("sesame");
    let with = |password: Option<&str>| Job {
        own: vec![Own {
            password: password.map(Into::into),
            ..Own::default()
        }],
        ..as_they_are()
    };
    let ask = |password| run(&[("s.pdf", &secret)], "pdf", &with(password));
    assert!(matches!(ask(None), Err(Fault::Locked { tried: false })));
    assert!(matches!(
        ask(Some("wrong")),
        Err(Fault::Locked { tried: true })
    ));
    let (made, report) = ask(Some("sesame")).expect("opened");
    assert!(report.has(Code::PasswordRemoved));
    assert_eq!(words(&says(&made[0].1)), ["s1", "s2"]);
    assert!(!open(&made[0].1).is_encrypted());

    let (free, report) = run(&[("s.pdf", &locked(""))], "pdf", &as_they_are()).expect("no key");
    assert_eq!(words(&says(&free[0].1)), ["s1", "s2"]);
    assert!(
        !report.has(Code::PasswordRemoved),
        "nobody was asked for one"
    );
}

#[test]
fn rubbish_is_damaged_and_never_a_crash() {
    let good = pdf("a", 2);
    for bad in [&b"%PDF-1.4 nothing"[..], &good[..good.len() / 3], b"hello"] {
        let made = run(&[("a.pdf", bad)], "pdf", &Job::default());
        assert!(
            matches!(made, Err(Fault::Damaged)),
            "{:?}",
            made.map(|m| m.1)
        );
    }
    assert!(matches!(
        run(&[("a.pdf", b"")], "pdf", &Job::default()),
        Err(Fault::Empty)
    ));
}

#[test]
fn a_part_that_cannot_be_read_is_never_left_out_in_silence() {
    let good = pdf("a", 1);
    let text = String::from_utf8_lossy(&good).replace("/BaseFont/Helvetica", "/BaseFont/Hel  ca)");
    let made = run(&[("a.pdf", text.as_bytes())], "pdf", &as_they_are());
    assert!(
        matches!(made, Err(Fault::Damaged)),
        "{:?}",
        made.map(|m| m.1)
    );
}

#[test]
fn a_wrong_list_of_objects_is_made_again() {
    let good = pdf("a", 3);
    let at = good
        .windows(9)
        .rposition(|w| w == b"startxref")
        .expect("its end");
    let mut moved = good.clone();
    // Every place in the list is one object further on than it says.
    moved.splice(9..9, *b"% more words here\n");
    for bad in [&good[..at], &moved[..]] {
        let (made, _) = run(&[("a.pdf", bad)], "pdf", &order(&[(0, 2, 0), (0, 1, 0)])).expect("ok");
        assert_eq!(words(&says(&made[0].1)), ["a3", "a2"]);
    }
}

#[test]
fn a_lock_written_into_the_trailer_opens_as_well() {
    let locked = include_bytes!("../../../e2e/files/userpw.pdf");
    let with = |password: Option<&str>| Job {
        own: vec![Own {
            password: password.map(String::from),
            ..Own::default()
        }],
        ..as_they_are()
    };
    let open = |password| run(&[("a.pdf", &locked[..])], "pdf", &with(password)).map(|m| m.0);
    assert_eq!(open(None), Err(Fault::Locked { tried: false }));
    assert_eq!(open(Some("no")), Err(Fault::Locked { tried: true }));
    let made = open(Some("x")).expect("opens");
    let doc = Document::load_mem(&made[0].1).expect("loads");
    assert!(!doc.is_encrypted() && doc.page_iter().count() > 0);
}

#[test]
fn a_signature_goes_only_when_the_file_changes() {
    let mut doc = sample("s", 2);
    let page = doc.page_iter().next().expect("a page");
    let mark = doc.add_object(dictionary! {
        "Type" => "Sig", "Filter" => "Adobe.PPKLite",
        "ByteRange" => vec![0.into(), 1.into(), 2.into(), 3.into()],
    });
    let field = doc.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Widget", "FT" => "Sig", "V" => mark, "P" => page,
        "T" => Object::string_literal("sign here"),
        "Rect" => vec![0.into(), 0.into(), 9.into(), 9.into()],
    });
    let form = dictionary! { "Fields" => vec![field.into()], "SigFlags" => 3 };
    doc.catalog_mut().expect("a catalog").set("AcroForm", form);
    doc.get_dictionary_mut(page)
        .expect("a page")
        .set("Annots", vec![field.into()]);
    doc.compress();
    let signed = bytes(doc);
    let has = |file: &[u8]| {
        let doc = open(file);
        let mut all = doc.objects.values();
        all.any(|o| {
            o.as_dict()
                .is_ok_and(|d| d.has(b"ByteRange") || d.has(b"SigFlags"))
        })
    };
    assert!(has(&signed));
    let told = |r: &Report| r.notes.iter().any(|n| n.code == Code::SignaturesRemoved);
    let turned = Job {
        order: order(&[(0, 0, 90), (0, 1, 0)]).order,
        ..as_they_are()
    };
    let every = Job {
        options: Options {
            shape: Shape::EveryPage,
            ..as_they_are().options
        },
        ..Job::default()
    };
    for job in [&turned, &order(&[(0, 1, 0), (0, 0, 0)]), &every] {
        let (made, report) = run(&[("a.pdf", &signed)], "pdf", job).expect("made");
        assert!(told(&report) && made.iter().all(|(_, file)| !has(file)));
    }
    let (made, report) = run(&[("a.pdf", &signed)], "pdf", &as_they_are()).expect("made");
    assert_eq!(report.untouched, has(&made[0].1));
    assert_eq!(report.untouched, !told(&report));
}

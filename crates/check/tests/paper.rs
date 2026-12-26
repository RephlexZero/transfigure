//! PDFs read back: their words in the order they are read, and their pages as
//! pictures.

use check::{Got, run};
use formats::{Code, Fault, Job, Options, Own, PageRef};
use lopdf::{Dictionary, Document, Object, Stream, dictionary};

fn convert(name: &str, data: Vec<u8>, to: &str, job: &Job) -> Result<Got, Fault> {
    let id = if name.ends_with(".md") { "md" } else { "pdf" };
    run(vec![(name.into(), id, data)], to, job)
}

fn one(got: Got) -> Vec<u8> {
    assert_eq!(got.files.len(), 1);
    got.files.into_iter().next().expect("a file").1
}

/// What the PDF says, as Markdown.
fn read(pdf: Vec<u8>) -> String {
    let made = convert("a.pdf", pdf, "md", &Job::default()).expect("reads");
    String::from_utf8(one(made)).expect("text")
}

fn there_and_back(md: &str) -> String {
    let pdf = convert("a.md", md.into(), "pdf", &Job::default()).expect("a PDF");
    read(one(pdf))
}

/// Text at a place from the lower left corner, at a size.
type Word<'a> = (f32, f32, f32, &'a str);

fn pdf(size: [i64; 2], pages: &[Vec<Word<'_>>]) -> Vec<u8> {
    let mut doc = Document::with_version("1.4");
    let tree = doc.new_object_id();
    let font = doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
    });
    let mut kids: Vec<Object> = Vec::new();
    for words in pages {
        let text: String = words
            .iter()
            .map(|(x, y, size, text)| format!("BT /F1 {size} Tf {x} {y} Td ({text}) Tj ET\n"))
            .collect();
        let content = doc.add_object(Stream::new(Dictionary::new(), text.into_bytes()));
        let page = dictionary! { "Type" => "Page", "Parent" => tree, "Contents" => content };
        kids.push(doc.add_object(page).into());
    }
    let tree_of = dictionary! {
        "Type" => "Pages", "Count" => kids.len() as i64, "Kids" => kids,
        "MediaBox" => vec![0.into(), 0.into(), size[0].into(), size[1].into()],
        "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
    };
    doc.objects.insert(tree, tree_of.into());
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
    doc.trailer.set("Root", catalog);
    let mut out = Vec::new();
    doc.save_to(&mut out).expect("saves");
    out
}

#[test]
fn headings_lists_tables_and_links_come_back() {
    let md = "# Allotment report\n\nThe committee met in *May* and **agreed** the plan. It costs \
              more than last year, because the water pipe has to be laid again along the whole of \
              the northern side.\n\n## Jobs\n\n- Mend the gate\n- Paint the shed\n- Order seed\n\n\
              1. First the pipe\n2. Then the path\n\n| Plot | Who | Rent |\n| --- | --- | --- |\n\
              | 1 | Ann | 30 |\n| 2 | Bob | 45 |\n| 3 | Cy | 60 |\n\nSee [the rules](https://example.org/rules).\n";
    let back = there_and_back(md);
    assert_eq!(back.trim(), md.trim());
}

#[test]
fn columns_are_read_one_after_the_other() {
    let line = |side: &str, n: usize| format!("{side}{n} some words that fill up the line");
    let mut words: Vec<(f32, f32, f32, String)> =
        vec![(60.0, 740.0, 20.0, "A title over both".into())];
    // Drawn row by row, as some programs do.
    for n in 0..8 {
        let y = 700.0 - n as f32 * 13.0;
        words.push((60.0, y, 10.0, line("left", n)));
        words.push((320.0, y, 10.0, line("right", n)));
    }
    let words: Vec<Word> = words.iter().map(|w| (w.0, w.1, w.2, &w.3[..])).collect();
    let back = read(pdf([600, 800], &[words]));
    let places: Vec<usize> = ["title", "left0", "left7", "right0", "right7"]
        .iter()
        .map(|w| back.find(w).unwrap_or_else(|| panic!("{w} in {back}")))
        .collect();
    assert!(places.is_sorted(), "{back}");
}

#[test]
fn what_stands_on_every_page_is_left_out_and_the_text_goes_on() {
    let numbers: Vec<String> = (1..=5).map(|n| format!("Page {n} of 5")).collect();
    let years = ["one", "two", "three", "four", "five"]
        .map(|y| format!("whole of the long and rather wet summer of year {y} and"));
    let page = |n: usize| -> Vec<Word> {
        vec![
            (60.0, 770.0, 9.0, "The yearly report"),
            // The same on every page, but part of the text.
            (
                60.0,
                740.0,
                10.0,
                "and so it went on, with the same words every time, for the",
            ),
            (60.0, 727.0, 10.0, &years[n]),
            (280.0, 30.0, 9.0, &numbers[n]),
        ]
    };
    let pages: Vec<Vec<Word>> = (0..5).map(page).collect();
    let back = read(pdf([600, 800], &pages));
    assert!(!back.contains("yearly"), "{back}");
    assert!(!back.contains("of 5"), "{back}");
    assert_eq!(back.matches("and so it went on").count(), 5, "{back}");
    assert!(
        back.contains("year two and and so"),
        "one sentence over the pages: {back}"
    );
}

#[test]
fn a_word_cut_in_two_at_the_end_of_a_line_is_whole_again() {
    let back = read(pdf(
        [400, 300],
        &[vec![
            (40.0, 200.0, 10.0, "They walked all the way to the light-"),
            (40.0, 187.0, 10.0, "house and back, on a well-known"),
            (40.0, 174.0, 10.0, "path."),
        ]],
    ));
    assert_eq!(
        back.trim(),
        "They walked all the way to the lighthouse and back, on a well-known path."
    );
}

#[test]
fn text_from_the_right_reads_in_its_own_order() {
    let back = there_and_back("مرحبا بالعالم 123 في الحديقة\n\nשלום עולם\n");
    assert!(back.contains("مرحبا بالعالم 123 في الحديقة"), "{back}");
    assert!(back.contains("שלום עולם"), "{back}");
}

#[test]
fn a_scan_a_lock_and_a_broken_file_say_so() {
    let to = |data: Vec<u8>, job: &Job| convert("a.pdf", data, "docx", job).map(|_| ());
    let blank = pdf([200, 200], &[vec![]]);
    assert_eq!(to(blank, &Job::default()), Err(Fault::NoText));
    assert_eq!(
        to(b"%PDF-1.7 no".to_vec(), &Job::default()),
        Err(Fault::Damaged)
    );
    let locked = include_bytes!("../../../e2e/files/userpw.pdf").to_vec();
    let with = |password: &str| Job {
        own: vec![Own {
            password: Some(password.into()),
            ..Own::default()
        }],
        ..Job::default()
    };
    let shut = Err(Fault::Locked { tried: false });
    assert_eq!(to(locked.clone(), &Job::default()), shut);
    let wrong = Err(Fault::Locked { tried: true });
    assert_eq!(to(locked, &with("no")), wrong);
}

#[test]
fn pages_become_pictures_in_the_order_asked_for() {
    let big = |text| vec![(5.0, 10.0, 40.0, text)];
    let data = pdf([72, 144], &[big("1"), big("2"), big("3")]);
    let job = Job {
        order: [(2, 90), (0, 0)]
            .map(|(page, turn)| PageRef {
                file: 0,
                page,
                turn,
            })
            .to_vec(),
        ..Job::default()
    };
    let made = convert("a.pdf", data.clone(), "png", &job).expect("pictures");
    let sizes: Vec<(String, u32, u32)> = made
        .files
        .iter()
        .map(|(name, png)| {
            let picture = image::load_from_memory(png).expect("a PNG");
            (name.clone(), picture.width(), picture.height())
        })
        .collect();
    let want = [("a - page 3.png", 400, 200), ("a - page 1.png", 200, 400)];
    assert_eq!(sizes, want.map(|(n, w, h)| (n.to_string(), w, h)));

    let small = Job {
        options: Options {
            max_edge: Some(100),
            ..Options::default()
        },
        ..Job::default()
    };
    let made = convert("a.pdf", data, "png", &small).expect("pictures");
    assert_eq!(made.files.len(), 3);
    let picture = image::load_from_memory(&made.files[0].1).expect("a PNG");
    assert_eq!((picture.width(), picture.height()), (50, 100));
    // Dark letters low on white paper.
    let dark = |from: u32, to: u32| {
        let gray = picture.to_luma8();
        (from..to).any(|y| (0..50).any(|x| gray.get_pixel(x, y).0[0] < 80))
    };
    assert!(dark(60, 100) && !dark(0, 60));
}

/// This went round for ever once.
#[test]
fn a_letter_on_the_line_between_two_cells_belongs_to_one() {
    let mut doc = Document::load_mem(&pdf([300, 200], &[vec![]])).expect("loads");
    let mut content = String::new();
    for y in [50, 80, 110, 140] {
        content += &format!("20 {y} m 280 {y} l S\n");
    }
    for x in [20, 150, 280] {
        content += &format!("{x} 50 m {x} 140 l S\n");
    }
    for (y, text) in [
        (60, "ab WWWWWWWWWWWWWWW cd"),
        (90, "mmmmmmmmmmmmmmmmmmmmm"),
        (120, "iiiiiiiiiiii iiiiiiiiiiiiiiiiiiiiiiiiiiii iiii"),
    ] {
        for shift in 0..5 {
            content += &format!("BT /F1 9 Tf {} {y} Td ({text}) Tj ET\n", 40 + shift * 30);
        }
    }
    let page = doc.page_iter().next().expect("a page");
    doc.change_page_content(page, content.into_bytes())
        .expect("writes");
    let mut data = Vec::new();
    doc.save_to(&mut data).expect("saves");
    assert!(read(data).contains('W'));
}

#[test]
fn a_rebuilt_layout_is_told() {
    let got = convert(
        "a.pdf",
        pdf([200, 200], &[vec![(20.0, 100.0, 12.0, "Hello")]]),
        "docx",
        &Job::default(),
    );
    let notes = got.expect("a document").report.notes;
    assert!(notes.iter().any(|n| n.code == Code::LayoutRebuilt));
}

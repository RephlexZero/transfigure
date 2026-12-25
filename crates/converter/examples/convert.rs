//! Run one conversion from the command line, for debugging:
//!
//!     cargo run -p converter --example convert -- in.heic heic jpg out.jpg

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let [_, input, from, to, output] = args.as_slice() else {
        eprintln!("usage: convert <input> <from> <to> <output>");
        std::process::exit(2);
    };
    let data = std::fs::read(input).expect("read input");
    let config = serde_json::json!({ "from": from, "to": to }).to_string();
    let out = match converter::convert_file(&data, &config) {
        Ok(out) => out,
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    };
    for note in &out.notes {
        eprintln!("note: {note}");
    }
    for part in out.files {
        let path = match (part.label.as_str(), output.rsplit_once('.')) {
            ("", _) => output.clone(),
            (label, Some((stem, ext))) => format!("{stem} - {label}.{ext}"),
            (label, None) => format!("{output} - {label}"),
        };
        std::fs::write(path, part.data).expect("write output");
    }
}

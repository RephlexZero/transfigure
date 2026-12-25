//! Text extraction from PDF. PDFs store positioned glyphs, not paragraphs, so
//! this recovers readable paragraphs: lines within a block are joined and
//! blank lines separate blocks.

use converter::doc::model::{Block, Doc, Inline, Para, Style};
use formats::{Code, Fault, Note, Report};

pub fn open(input: &[u8]) -> Result<lopdf::Document, Fault> {
    let doc = lopdf::Document::load_mem(input).map_err(|_| Fault::Damaged)?;
    // Still there after loading only when the file could not be decrypted.
    if doc.trailer.has(b"Encrypt") {
        return Err(Fault::Locked { tried: false });
    }
    Ok(doc)
}

pub fn read(doc: &lopdf::Document, report: &mut Report) -> Result<Doc, Fault> {
    let mut pages: Vec<u32> = doc.get_pages().keys().copied().collect();
    pages.sort_unstable();

    let mut blocks = Vec::new();
    let mut backwards = false;
    for page in pages {
        let text = doc.extract_text(&[page]).unwrap_or_default();
        backwards |= text.chars().any(runs_right_to_left);
        let mut para = String::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() {
                flush(&mut para, &mut blocks);
                continue;
            }
            if para.ends_with('-') && !para.ends_with(" -") {
                // Rejoin a word hyphenated across lines.
                para.pop();
            } else if !para.is_empty() {
                para.push(' ');
            }
            para.push_str(line);
        }
        flush(&mut para, &mut blocks);
    }
    if blocks.is_empty() {
        return Err(Fault::NoText);
    }
    if backwards {
        report.note(Note::new(Code::OrderUncertain));
    }
    Ok(Doc {
        blocks,
        ..Doc::default()
    })
}

/// PDFs store these letters in the order they are drawn, left to right.
fn runs_right_to_left(c: char) -> bool {
    matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}')
}

fn flush(para: &mut String, blocks: &mut Vec<Block>) {
    let t = tidy(&para.split_whitespace().collect::<Vec<_>>().join(" "));
    if !t.is_empty() {
        blocks.push(Block::Para(Para {
            inlines: vec![Inline::Text {
                text: t,
                style: Style::default(),
                link: None,
            }],
            ..Para::default()
        }));
    }
    para.clear();
}

/// Text runs come out of PDFs separated by spaces, which strands punctuation
/// that followed a styled word ("bold , italic"). Reattach it.
fn tidy(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if c == ' ' {
            let next = chars.get(i + 1).copied();
            let prev = i.checked_sub(1).map(|j| chars[j]);
            if matches!(next, Some(',' | '.' | ';' | ':' | '!' | '?' | ')' | ']'))
                || matches!(prev, Some('(' | '['))
            {
                continue;
            }
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn tidy_reattaches_punctuation() {
        assert_eq!(
            super::tidy("bold , italic ( x ) end ."),
            "bold, italic (x) end."
        );
    }
}

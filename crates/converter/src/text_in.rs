//! Text files arrive in many encodings. One place decides which, so no
//! reader can turn a Windows export into question marks.

use encoding_rs::{Encoding, UTF_8, UTF_16BE, UTF_16LE, WINDOWS_1252};

/// The text of a file, with a note when its encoding had to be guessed.
/// `declared` is an encoding the file itself names (an HTML or XML header).
pub fn decode(input: &[u8], declared: Option<&str>) -> Result<(String, Option<String>), String> {
    if let Some((encoding, bom)) = Encoding::for_bom(input) {
        return Ok((lossless(encoding, &input[bom..])?, None));
    }
    if let Some(encoding) = bare_utf16(input) {
        return Ok((lossless(encoding, input)?, None));
    }
    if input.contains(&0) {
        return Err("This isn’t a text file. Its name may have the wrong ending.".into());
    }
    if let Ok(text) = std::str::from_utf8(input) {
        return Ok((text.to_string(), None));
    }
    let named = declared
        .and_then(|label| Encoding::for_label(label.trim().as_bytes()))
        .filter(|e| *e != UTF_8);
    if let Some(encoding) = named
        && let Ok(text) = lossless(encoding, input)
    {
        return Ok((text, None));
    }
    let (text, _) = WINDOWS_1252.decode_without_bom_handling(input);
    Ok((
        text.into_owned(),
        Some(
            "This file doesn’t say how its letters are stored. It was read as Windows \
             Western European text, so check any accented letters."
                .into(),
        ),
    ))
}

fn lossless(encoding: &'static Encoding, input: &[u8]) -> Result<String, String> {
    encoding
        .decode_without_bom_handling_and_without_replacement(input)
        .map(|t| t.into_owned())
        .ok_or_else(|| format!("The {} text in this file is damaged.", encoding.name()))
}

/// UTF-16 without its marker: mostly Latin text has a zero in every other
/// byte.
fn bare_utf16(input: &[u8]) -> Option<&'static Encoding> {
    let head = &input[..input.len().min(512) & !1];
    if head.len() < 4 {
        return None;
    }
    let zeros = |odd: usize| {
        head.iter()
            .skip(odd)
            .step_by(2)
            .filter(|b| **b == 0)
            .count()
    };
    let (even, odd, pairs) = (zeros(0), zeros(1), head.len() / 2);
    if odd * 10 >= pairs * 7 && even == 0 {
        Some(UTF_16LE)
    } else if even * 10 >= pairs * 7 && odd == 0 {
        Some(UTF_16BE)
    } else {
        None
    }
}

/// The encoding named in an XML declaration or an HTML `<meta>`.
pub fn declared(input: &[u8]) -> Option<String> {
    let head = String::from_utf8_lossy(&input[..input.len().min(1024)]).to_lowercase();
    let after = ["encoding=", "charset="]
        .iter()
        .find_map(|key| head.split_once(key).map(|(_, rest)| rest))?;
    let label: String = after
        .trim_start_matches(['"', '\'', ' '])
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':'))
        .collect();
    (!label.is_empty()).then_some(label)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utf16(text: &str, big: bool, bom: bool) -> Vec<u8> {
        let mark = bom.then_some(0xfeff);
        mark.into_iter()
            .chain(text.encode_utf16())
            .flat_map(|u| {
                if big {
                    u.to_be_bytes()
                } else {
                    u.to_le_bytes()
                }
            })
            .collect()
    }

    #[test]
    fn utf16_is_read_with_and_without_its_marker() {
        for big in [false, true] {
            for bom in [false, true] {
                let bytes = utf16("name;city\r\nZoë;Köln\r\n", big, bom);
                let (text, note) = decode(&bytes, None).unwrap();
                assert_eq!(text, "name;city\r\nZoë;Köln\r\n", "big {big}, bom {bom}");
                assert_eq!(note, None);
            }
        }
    }

    #[test]
    fn windows_text_keeps_its_letters_and_says_it_was_a_guess() {
        let (text, note) = decode(b"Caf\xe9 \x80 5 \x96 na\xefve", None).unwrap();
        assert_eq!(text, "Café € 5 – naïve");
        assert!(note.unwrap().contains("Windows"));
    }

    #[test]
    fn a_declared_encoding_wins_over_the_guess() {
        let page = b"<meta charset=\"windows-1251\"><p>\xcf\xf0\xe8\xe2\xe5\xf2</p>";
        let label = declared(page);
        assert_eq!(label.as_deref(), Some("windows-1251"));
        let (text, note) = decode(page, label.as_deref()).unwrap();
        assert!(text.contains("Привет"));
        assert_eq!(note, None);
    }

    #[test]
    fn plain_utf8_loses_only_its_marker() {
        assert_eq!(decode("\u{feff}é".as_bytes(), None).unwrap().0, "é");
        assert_eq!(decode(b"", None).unwrap().0, "");
    }

    #[test]
    fn a_picture_is_not_text() {
        assert!(decode(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01", None).is_err());
    }
}

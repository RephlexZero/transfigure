//! What to say about a result. Every loss has a code, so that a test can ask
//! for it, and the words live here beside it.

use serde::de::IntoDeserializer;
use serde::de::value::{Error, StrDeserializer};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Code {
    PlaceRemoved,
    DetailsRemoved,
    ColoursConverted,
    ColoursUncertain,
    ToneMapped,
    DepthReduced,
    FirstFrameOnly,
    AlphaFlattened,
    RowsMissing,
    DrawnByFallback,
    Downmixed,
    Resampled,
    HighsLost,
    SoundMissing,
    EndMissing,
    PartOnly,
    Clipped,
    TagsDropped,
    PicturesDropped,
    ObjectsDropped,
    HiddenTextSkipped,
    GlyphsMissing,
    EmojiPlain,
    LayoutRebuilt,
    OrderUncertain,
    EncodingGuessed,
    CharactersDropped,
    LettersUnknown,
    QuotesIgnored,
    HiddenSheets,
    AllSheetsHidden,
    SheetsSplit,
    FormulasAsValues,
    FormulasUnknown,
    DigitsAsText,
    KeysRenamed,
    YamlTagsDropped,
    FormulaLike,
    NamesChanged,
    PagesSplit,
    CopiedExactly,
    TrackLost,
    Shrunk,
    LinksRemoved,
    ScriptsRemoved,
    OutsideFilesMissing,
    EquationsFlattened,
    RowsFromList,
    FormatsDropped,
    PasswordRemoved,
    FieldsRenamed,
    BookmarksDropped,
    SignaturesRemoved,
    NullsDropped,
    ShapeChanged,
    #[cfg(feature = "video")]
    SoundLost,
    #[cfg(feature = "video")]
    SoundRemade,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Good,
    Plain,
    Loss,
}

impl Code {
    pub fn named(name: &str) -> Option<Self> {
        let name: StrDeserializer<'_, Error> = name.into_deserializer();
        Code::deserialize(name).ok()
    }

    pub fn tone(self) -> Tone {
        match self {
            Code::PlaceRemoved | Code::CopiedExactly | Code::ScriptsRemoved => Tone::Good,
            Code::DetailsRemoved
            | Code::ColoursConverted
            | Code::ToneMapped
            | Code::Resampled
            | Code::HiddenTextSkipped
            | Code::EmojiPlain
            | Code::LayoutRebuilt
            | Code::EncodingGuessed
            | Code::SheetsSplit
            | Code::DigitsAsText
            | Code::KeysRenamed
            | Code::FormulaLike
            | Code::NamesChanged
            | Code::PagesSplit
            | Code::Shrunk
            | Code::RowsFromList
            | Code::PasswordRemoved
            | Code::FieldsRenamed => Tone::Plain,
            #[cfg(feature = "video")]
            Code::SoundRemade => Tone::Plain,
            _ => Tone::Loss,
        }
    }
}

const MOST_NAMES: usize = 3;
const LONGEST_NAME: usize = 80;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub code: Code,
    /// How many things it is about.
    pub count: u32,
    /// Up to three of them by name.
    pub what: Vec<String>,
}

impl Note {
    pub fn new(code: Code) -> Self {
        Self::of(code, 1, Vec::<String>::new())
    }

    pub fn about(code: Code, what: impl Into<String>) -> Self {
        Self::of(code, 1, [what])
    }

    pub fn of<S: Into<String>>(
        code: Code,
        count: usize,
        what: impl IntoIterator<Item = S>,
    ) -> Self {
        let mut note = Self {
            code,
            count: count.try_into().unwrap_or(u32::MAX),
            what: Vec::new(),
        };
        note.name(what.into_iter().map(Into::into));
        note
    }

    fn name(&mut self, what: impl IntoIterator<Item = String>) {
        for name in what {
            let short: String = name.chars().take(LONGEST_NAME).collect();
            if self.what.len() < MOST_NAMES && !short.is_empty() && !self.what.contains(&short) {
                self.what.push(short);
            }
        }
    }

    pub fn words(&self) -> String {
        let n = self.count;
        let first = self.what.first().map(String::as_str);
        let list = self.what.join(", ");
        // "a, b, c and 2 more"
        let named = match (n as usize).checked_sub(self.what.len()) {
            Some(more) if more > 0 && !self.what.is_empty() => format!("{list} and {more} more"),
            _ => list.clone(),
        };
        let with = |words: &str| {
            if named.is_empty() {
                format!("{words}.")
            } else {
                format!("{words}: {named}.")
            }
        };
        let counted = |one: &str, many: &str| match n {
            1 => format!("1 {one}"),
            n => format!("{n} {many}"),
        };
        let left_out = |one: &str, many: &str| {
            let was = if n == 1 { "was" } else { "were" };
            with(&format!("{} {was} left out", counted(one, many)))
        };
        match self.code {
            Code::PlaceRemoved => with("Private details were left out"),
            Code::DetailsRemoved => with("Some of the photo’s hidden details were left out"),
            Code::ColoursConverted => match first {
                Some(from) => format!("Colours were converted from {from} to sRGB."),
                None => "Colours were converted to sRGB.".into(),
            },
            Code::ColoursUncertain => {
                format!(
                    "Colours may look a little different, because {}.",
                    first.unwrap_or("the picture’s colour profile can’t be used")
                )
            }
            #[cfg(feature = "video")]
            Code::ToneMapped if first == Some("video") => {
                "This is an HDR video. Its colours were adapted to an ordinary screen.".into()
            }
            #[cfg(feature = "video")]
            Code::SoundLost => {
                "This browser can’t carry over the sound of this video, so the new one is silent."
                    .into()
            }
            #[cfg(feature = "video")]
            Code::SoundRemade => format!(
                "The sound was encoded again, as {}.",
                first.unwrap_or("another kind")
            ),
            Code::ToneMapped => {
                "This is an HDR photo. Its brightness was adapted to an ordinary screen.".into()
            }
            Code::DepthReduced => match self.what.as_slice() {
                [from, to] => format!("The original is {from}. It was saved as {to}."),
                _ => "Very fine steps between shades were rounded.".into(),
            },
            Code::FirstFrameOnly => {
                "This picture moves. Only its first frame was kept, because the new format can’t \
                 move."
                    .into()
            }
            Code::AlphaFlattened => "See-through parts became white.".into(),
            Code::RowsMissing => {
                "This picture was cut short, so its lower part is missing. The rest was converted."
                    .into()
            }
            Code::DrawnByFallback if list.is_empty() => {
                "This browser couldn’t draw the SVG, so it was drawn in a simpler way.".into()
            }
            Code::DrawnByFallback => format!(
                "This browser couldn’t draw the SVG, so it was drawn in a simpler way that may \
                 miss its {}.",
                self.what.join(" and ")
            ),
            Code::Downmixed => match first {
                Some(from) => format!("The {from} sound was mixed down to stereo."),
                None => "The surround channels were mixed down to stereo.".into(),
            },
            Code::Resampled => match self.what.as_slice() {
                [from, to] => format!("The sound was converted from {from} to {to}."),
                _ => "The sound was converted to another sampling rate.".into(),
            },
            Code::HighsLost => {
                "This is HE-AAC sound. Only the lower half of its pitches could be read, so it \
                 sounds duller than the original."
                    .into()
            }
            Code::SoundMissing => match first {
                Some(length) => {
                    format!("About {length} of this recording was damaged and became silence.")
                }
                None => "A moment of this recording was damaged and became silence.".into(),
            },
            Code::EndMissing => "This recording was cut short, so its end is missing.".into(),
            Code::PartOnly => {
                "The kind of sound changes partway through. Only the first part was converted."
                    .into()
            }
            Code::Clipped => {
                "Some moments were louder than the new format can hold and were cut to fit.".into()
            }
            Code::TagsDropped if list.is_empty() => {
                "The title, artist and other tags weren’t copied.".into()
            }
            Code::TagsDropped => format!("Not copied: {named}."),
            Code::PicturesDropped => left_out("picture", "pictures"),
            Code::ObjectsDropped => with("Left out"),
            Code::HiddenTextSkipped => "Text that was hidden in the original was left out.".into(),
            Code::GlyphsMissing => with(&format!(
                "{} couldn’t be drawn",
                counted("character", "characters")
            )),
            Code::EmojiPlain => "Emoji were drawn in one colour.".into(),
            Code::LayoutRebuilt => {
                "The layout was rebuilt from where the words sit, so check it.".into()
            }
            Code::OrderUncertain => {
                "This has Arabic or Hebrew text, which can come out in the wrong order.".into()
            }
            Code::EncodingGuessed => format!(
                "This file doesn’t say how its letters are stored. It was read as {}, so check \
                 any accented letters.",
                first.unwrap_or("Windows Western European text")
            ),
            Code::CharactersDropped => {
                with("Some characters can’t be stored in the new format, so they were left out")
            }
            Code::LettersUnknown => format!(
                "{} left out, because this PDF doesn’t say which letters they stand for.",
                counted("character was", "characters were")
            ),
            Code::QuotesIgnored => {
                "A quotation mark was never closed, so it was read as an ordinary character.".into()
            }
            Code::HiddenSheets => left_out("hidden sheet", "hidden sheets"),
            Code::AllSheetsHidden => {
                "Every sheet in this workbook is hidden, so all of them were converted.".into()
            }
            Code::SheetsSplit => with("Each sheet became a file of its own"),
            Code::FormulasAsValues => "Formulas became their results.".into(),
            Code::FormulasUnknown => format!(
                "{} had no saved result, so the formula itself was written. Open and save the \
                 workbook in a spreadsheet program first to get the values.",
                counted("formula", "formulas")
            ),
            Code::DigitsAsText => with(
                "Some numbers have more digits than the new format keeps, so they were written \
                 as text",
            ),
            Code::KeysRenamed => with("Some names had to change to fit the new format"),
            Code::YamlTagsDropped => with("YAML tags were left out and their values kept"),
            Code::FormulaLike => with(
                "Some text starts like a formula, and a spreadsheet program may run it when it \
                 opens this file",
            ),
            Code::NamesChanged => with("Some files were renamed inside the archive"),
            Code::PagesSplit => "Each page became a file of its own.".into(),
            Code::CopiedExactly => "Nothing had to be re-encoded, so no quality was lost.".into(),
            Code::TrackLost => with("Only the first track was kept"),
            Code::Shrunk => match first {
                Some(size) => format!("Made smaller, to {size}, to stay under the limit."),
                None => "Made smaller to stay under the limit.".into(),
            },
            Code::LinksRemoved => left_out("link", "links"),
            Code::ScriptsRemoved => "Scripts and links that run code were left out.".into(),
            Code::OutsideFilesMissing => {
                with("Files this one points to weren’t fetched, so they are missing")
            }
            Code::EquationsFlattened => format!(
                "{} written as plain text.",
                counted("equation was", "equations were")
            ),
            Code::RowsFromList => match first {
                Some(name) => format!("The rows come from the list “{name}”."),
                None => "The rows come from the one list in this file.".into(),
            },
            Code::FormatsDropped => with("Not kept"),
            Code::PasswordRemoved => "The copy has no password.".into(),
            Code::FieldsRenamed => with("Form fields with the same name were renamed"),
            Code::BookmarksDropped => left_out("bookmark", "bookmarks"),
            Code::SignaturesRemoved => {
                "The digital signature was taken off. It only holds for the original file.".into()
            }
            Code::NullsDropped => {
                with("This format has no empty value, so the keys that held one were left out")
            }
            Code::ShapeChanged => with(
                "Some lists, empty values or spaces can’t be kept exactly in this format, so they \
                 came out a little different",
            ),
        }
    }
}

/// What a conversion has to say about itself.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Report {
    pub notes: Vec<Note>,
    pub size: Option<[u32; 2]>,
    pub seconds: Option<f64>,
    pub pages: Option<u32>,
    pub sheets: Vec<String>,
    /// The content was carried over as it was.
    pub untouched: bool,
}

impl Report {
    /// Add a note. Two of a kind become one that counts both.
    pub fn note(&mut self, note: Note) {
        match self.notes.iter_mut().find(|n| n.code == note.code) {
            Some(same) => {
                same.count = same.count.saturating_add(note.count);
                same.name(note.what);
            }
            None => self.notes.push(note),
        }
    }

    pub fn has(&self, code: Code) -> bool {
        self.notes.iter().any(|n| n.code == code)
    }

    /// This report followed by the next engine's. Its facts are about the
    /// result, so they win.
    pub fn then(mut self, next: Report) -> Report {
        for note in next.notes {
            self.note(note);
        }
        Report {
            notes: self.notes,
            size: next.size.or(self.size),
            seconds: next.seconds.or(self.seconds),
            pages: next.pages.or(self.pages),
            sheets: if next.sheets.is_empty() {
                self.sheets
            } else {
                next.sheets
            },
            untouched: next.untouched,
        }
    }
}

impl From<Vec<Note>> for Report {
    fn from(notes: Vec<Note>) -> Self {
        let mut report = Report::default();
        notes.into_iter().for_each(|n| report.note(n));
        report
    }
}

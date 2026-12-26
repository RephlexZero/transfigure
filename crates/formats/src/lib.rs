//! What Transfigure knows about files without opening them: the formats, how
//! to recognise them, which engines turn one into another, and the words for
//! what was lost or went wrong. No codecs, so the page can hold all of it.

mod fault;
mod job;
pub mod names;
mod note;
mod raw;
mod sniff;
mod table;
mod words;

pub use fault::{Failure, Fault};
pub use job::{
    ABOUT, Details, Engine, Engines, Hop, Job, Options, Own, PageRef, Paper, PaperSize, PaperTurn,
    PdfPictures, Route, Shape, detour, route,
};
pub use note::{Code, Note, Report, Tone};
pub use raw::{Colour, Depth, Frame, Raw};
pub use sniff::{HEAD, Sniffed, TAIL, sniff};
pub use table::{FORMATS, Format, Id, Kind, find, first, format, outputs};
pub use words::{hint, noun, rare, tip};

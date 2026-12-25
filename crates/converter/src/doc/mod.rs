//! Documents. Each input format has a reader and each output format a writer,
//! with one model between them, so any document becomes any other with its
//! structure kept.

pub mod model;
#[cfg(any(feature = "doc", feature = "pdf"))]
#[cfg_attr(not(feature = "doc"), allow(dead_code))]
pub(crate) mod old;

#[cfg(feature = "doc")]
mod docx;
#[cfg(feature = "doc")]
mod html;
#[cfg(feature = "doc")]
mod html_prep;
#[cfg(feature = "doc")]
mod markdown;
#[cfg(feature = "doc")]
mod odt;
#[cfg(feature = "doc")]
mod rtf;
#[cfg(feature = "doc")]
mod run;
#[cfg(feature = "doc")]
mod safe;
#[cfg(feature = "doc")]
mod text;

#[cfg(feature = "doc")]
pub use run::run;

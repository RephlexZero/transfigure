//! The conversion code. Each engine is a cargo feature and one `run`
//! function; `formats` decides which of them a file goes through.

pub mod doc;
pub mod io;
pub mod packs;
pub mod table;

#[cfg(feature = "archive")]
pub mod archive;
#[cfg(feature = "audio")]
pub mod audio;
#[cfg(feature = "data")]
pub mod data;
#[cfg(any(
    feature = "image",
    feature = "heic",
    feature = "webp",
    feature = "avif",
    feature = "svg"
))]
pub mod image;
#[cfg(feature = "pdf")]
pub mod pdf;
#[cfg(any(feature = "image", feature = "pdf"))]
mod pdf_file;
#[cfg(feature = "text")]
pub mod text;
#[cfg(feature = "xml")]
pub mod xml;
#[cfg(feature = "zip")]
pub mod zipped;

use formats::{Fault, Hop, Job, Report};
use io::{Input, Sink};

#[allow(unused_variables)]
pub fn run(inputs: Vec<Input>, hop: &Hop, job: &Job, out: &mut dyn Sink) -> Result<Report, Fault> {
    let may_be_empty = |id: &str| matches!(id, "txt" | "md" | "html") || hop.to == "base64";
    if inputs
        .iter()
        .any(|i| i.data.is_empty() && !may_be_empty(&i.id))
    {
        return Err(Fault::Empty);
    }
    match hop.engine {
        #[cfg(feature = "image")]
        formats::Engine::Image => image::run(inputs, hop, job, out),
        #[cfg(feature = "heic")]
        formats::Engine::Heic => image::heic::run(inputs, hop, job, out),
        #[cfg(feature = "webp")]
        formats::Engine::Webp => image::webp::run(inputs, hop, job, out),
        #[cfg(feature = "avif")]
        formats::Engine::Avif => image::avif::run(inputs, hop, job, out),
        #[cfg(feature = "svg")]
        formats::Engine::Svg => image::svg::run(inputs, hop, job, out),
        #[cfg(feature = "audio")]
        formats::Engine::Audio => audio::run(inputs, hop, job, out),
        #[cfg(feature = "audio-more")]
        formats::Engine::AudioMore => audio::run(inputs, hop, job, out),
        #[cfg(feature = "doc")]
        formats::Engine::Doc => doc::run(inputs, hop, job, out),
        #[cfg(feature = "pdf")]
        formats::Engine::Pdf => pdf::run(inputs, hop, job, out),
        #[cfg(feature = "data")]
        formats::Engine::Data => data::run(inputs, hop, job, out),
        #[cfg(feature = "archive")]
        formats::Engine::Archive => archive::run(inputs, hop, job, out),
        other => Err(format!("The {} engine isn’t part of this build.", other.name()).into()),
    }
}

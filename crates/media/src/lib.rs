//! What a browser lacks for making videos: frames in the right colours, a
//! reader and a writer for moving GIFs, and MP3 for videos whose sound has to be made
//! anew. The browser's own encoders do the rest, from `js/media.js`.

mod frames;
mod gif;
mod sound;

pub use frames::{scale_rgb, scale_yuv};
pub use gif::{Gif, Moving};
pub use sound::Mp3;

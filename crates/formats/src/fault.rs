//! Why a file could not be converted.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::Code;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "fault")]
pub enum Fault {
    Empty,
    Damaged,
    /// A document without words, such as a scan.
    NoText,
    /// It stops early; `kept` is the share that is there, from 0 to 1.
    Truncated {
        kept: f32,
    },
    Locked {
        /// A password was given, and it was wrong.
        tried: bool,
    },
    /// Recognised, but not something we read: "AVI video".
    Refused {
        what: String,
    },
    /// The smallest size reached is above the limit asked for.
    OverLimit {
        least: u64,
    },
    TooBig,
    /// Fetch these, hand them over and run again.
    Needs {
        packs: Vec<String>,
    },
    /// The browser may do better: see `detour`.
    Elsewhere {
        why: Code,
    },
    Other {
        message: String,
    },
}

const LONGEST_MESSAGE: usize = 200;

impl Fault {
    pub fn refused(what: impl Into<String>) -> Self {
        Fault::Refused { what: what.into() }
    }

    /// One plain sentence or two for the person whose file it is.
    pub fn words(&self) -> String {
        match self {
            Fault::Empty => "This file is empty.".into(),
            Fault::Damaged => "This file is damaged, or isn’t what its name says it is.".into(),
            Fault::NoText => {
                "There are no words in this file to read. It may be a scan, which is a picture of \
                 a page."
                    .into()
            }
            Fault::Truncated { kept } if *kept <= 0.0 => {
                "This file is incomplete: it ends too early to be read.".into()
            }
            Fault::Truncated { kept } => format!(
                "This file is incomplete: only the first {}% of it is there.",
                (kept * 100.0).round().clamp(1.0, 99.0)
            ),
            Fault::Locked { tried: false } => "This file is locked with a password.".into(),
            Fault::Locked { tried: true } => "That password doesn’t open this file.".into(),
            Fault::Refused { what } => format!("This is {what}, which Transfigure can’t read."),
            Fault::OverLimit { least } => format!(
                "This can’t be made that small. The smallest it gets is {} KB.",
                least.div_ceil(1000)
            ),
            Fault::TooBig => "This file is too large to convert in a browser.".into(),
            Fault::Needs { .. } => {
                "A part this file needs couldn’t be downloaded. Check the connection and try \
                 again."
                    .into()
            }
            Fault::Elsewhere { why } => match why {
                Code::Downmixed => {
                    "This is surround sound in AAC, which this browser can’t read.".into()
                }
                Code::HighsLost => {
                    "This is HE-AAC sound, which this browser can’t read in full.".into()
                }
                _ => "This browser can’t read this file.".into(),
            },
            Fault::Other { message } => message.clone(),
        }
    }
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.words())
    }
}

impl std::error::Error for Fault {}

impl From<String> for Fault {
    fn from(message: String) -> Self {
        if message.chars().count() <= LONGEST_MESSAGE {
            return Fault::Other { message };
        }
        let mut short: String = message.chars().take(LONGEST_MESSAGE - 1).collect();
        short.push('…');
        Fault::Other { message: short }
    }
}

impl From<&str> for Fault {
    fn from(message: &str) -> Self {
        message.to_string().into()
    }
}

/// What the page can see go wrong, besides what an engine says.
#[derive(Clone, Debug, PartialEq)]
pub enum Failure {
    Fault(Fault),
    Crashed,
    /// The engine couldn't be downloaded.
    Missing,
    Cancelled,
}

impl From<Fault> for Failure {
    fn from(fault: Fault) -> Self {
        Failure::Fault(fault)
    }
}

impl Failure {
    pub fn words(&self) -> String {
        match self {
            Failure::Fault(fault) => fault.words(),
            Failure::Crashed => {
                "The converter stopped working on this file. It may be damaged, or too large for \
                 this browser."
                    .into()
            }
            Failure::Missing => {
                "The part that converts this file couldn’t be downloaded. Check the connection \
                 and try again. If that doesn’t help, reload the page."
                    .into()
            }
            Failure::Cancelled => "Stopped.".into(),
        }
    }
}

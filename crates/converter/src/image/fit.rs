//! Files that may not be larger than someone asked for.

use formats::Fault;

/// Below this quality a smaller picture looks better than a rougher one.
pub const FLOOR: u8 = 30;
/// Above this a file only grows.
pub const CEILING: u8 = 95;
const TRIES: u32 = 6;
/// The quality of pictures that had to lose pixels.
const SHRUNK: u8 = 60;
const LEAST_EDGE: u32 = 16;

pub struct Fitted {
    pub made: Vec<u8>,
    #[cfg_attr(not(feature = "avif"), expect(dead_code))]
    pub quality: u8,
    /// The longer side, when it had to be made smaller.
    pub edge: Option<u32>,
}

/// Encodes at a quality and, when it is given, with no more pixels than that
/// on the longer side.
pub type Encode<'a> = &'a mut dyn FnMut(u8, Option<u32>) -> Result<Vec<u8>, Fault>;

/// The best that fits: first by quality, for formats that have one, then by
/// taking pixels away.
pub fn under(
    limit: u64,
    top: u8,
    longest: u32,
    has_quality: bool,
    encode: Encode,
) -> Result<Fitted, Fault> {
    let fits = |made: &Vec<u8>| made.len() as u64 <= limit;
    let made = encode(top, None)?;
    if fits(&made) {
        return Ok(Fitted {
            made,
            quality: top,
            edge: None,
        });
    }
    let mut least = made.len() as u64;
    drop(made);
    if has_quality && top > FLOOR {
        let best = search(limit, FLOOR, top - 1, None, &mut least, encode)?;
        if let Some(best) = best {
            return Ok(best);
        }
    }
    smaller(limit, top.min(SHRUNK), longest, has_quality, least, encode)
}

/// The highest quality that fits, by halving.
fn search(
    limit: u64,
    mut low: u8,
    mut high: u8,
    edge: Option<u32>,
    least: &mut u64,
    encode: Encode,
) -> Result<Option<Fitted>, Fault> {
    let mut best = None;
    for _ in 0..TRIES {
        if low > high {
            break;
        }
        // The last try is for the lowest, if nothing has fitted yet.
        let quality = low + (high - low) / 2;
        let made = encode(quality, edge)?;
        *least = (*least).min(made.len() as u64);
        if made.len() as u64 <= limit {
            low = quality + 1;
            best = Some(Fitted {
                made,
                quality,
                edge,
            });
        } else if quality == low {
            break;
        } else {
            high = quality - 1;
        }
    }
    Ok(best)
}

/// Takes pixels away until it fits. A file's size follows the number of
/// pixels closely enough to guess from.
pub fn smaller(
    limit: u64,
    quality: u8,
    longest: u32,
    has_quality: bool,
    mut least: u64,
    encode: Encode,
) -> Result<Fitted, Fault> {
    let mut edge = longest;
    for _ in 0..12 {
        let share = (limit as f64 / least as f64).sqrt() * 0.96;
        let next = (edge as f64 * share.min(0.95)) as u32;
        if next < LEAST_EDGE {
            break;
        }
        edge = next;
        let made = encode(quality, Some(edge))?;
        least = made.len() as u64;
        if least > limit {
            continue;
        }
        let fitted = Fitted {
            made,
            quality,
            edge: Some(edge),
        };
        if has_quality && least < limit * 8 / 10 {
            let better = search(
                limit,
                quality + 1,
                CEILING.min(quality + 24),
                Some(edge),
                &mut least,
                encode,
            )?;
            return Ok(better.unwrap_or(fitted));
        }
        return Ok(fitted);
    }
    // The size it had when it was last tried, or would have at the smallest.
    let least = if edge > LEAST_EDGE {
        encode(FLOOR.min(quality), Some(LEAST_EDGE))?.len() as u64
    } else {
        least
    };
    Err(Fault::OverLimit { least })
}

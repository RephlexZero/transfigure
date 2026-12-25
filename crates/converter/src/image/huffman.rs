//! Makes a JPG smaller without touching the picture: the same values, written
//! with codes chosen for this picture in place of the standard ones.

/// A code for each symbol, as (bits, length).
type Codes = [(u16, u8); 256];

struct Table {
    /// How many codes there are of each length from 1 to 16.
    lengths: [u8; 16],
    symbols: Vec<u8>,
}

impl Table {
    fn codes(&self) -> Codes {
        let mut codes = [(0, 0); 256];
        let (mut code, mut next) = (0u16, self.symbols.iter());
        for (length, count) in (1..).zip(self.lengths) {
            for symbol in next.by_ref().take(count as usize) {
                codes[*symbol as usize] = (code, length);
                code = code.wrapping_add(1);
            }
            code <<= 1;
        }
        codes
    }

    /// Symbol and length for every possible next 16 bits.
    fn lookup(&self) -> Vec<(u8, u8)> {
        let mut found = vec![(0, 0); 1 << 16];
        for (symbol, (code, length)) in (0..=255).zip(self.codes()) {
            if length > 0 {
                let from = (code as usize) << (16 - length);
                found[from..from + (1 << (16 - length))].fill((symbol, length));
            }
        }
        found
    }

    /// The best codes for symbols seen this often, none longer than 16 bits
    /// and none made only of ones, as the JPEG standard asks (Annex K.2).
    fn fitted(seen: &[u32; 256]) -> Self {
        let mut weight: Vec<u64> = seen.iter().map(|n| *n as u64).chain([1]).collect();
        let mut size = [0usize; 257];
        let mut group: Vec<Vec<usize>> = (0..257).map(|i| vec![i]).collect();
        loop {
            let least = |skip: Option<usize>| {
                (0..257)
                    .filter(|i| weight[*i] > 0 && Some(*i) != skip)
                    .min_by_key(|i| (weight[*i], std::cmp::Reverse(*i)))
            };
            let Some(a) = least(None) else { break };
            let Some(b) = least(Some(a)) else { break };
            weight[a] += std::mem::take(&mut weight[b]);
            let joined = std::mem::take(&mut group[b]);
            group[a].extend(joined);
            group[a].iter().for_each(|i| size[*i] += 1);
        }
        let mut count = [0u32; 258];
        size.iter().filter(|s| **s > 0).for_each(|s| count[*s] += 1);
        for long in (17..count.len()).rev() {
            while count[long] > 0 {
                let mut short = long - 2;
                while count[short] == 0 {
                    short -= 1;
                }
                count[long] -= 2;
                count[long - 1] += 1;
                count[short + 1] += 2;
                count[short] -= 1;
            }
        }
        if let Some(longest) = (1..=16).rev().find(|l| count[*l] > 0) {
            count[longest] -= 1;
        }
        let mut symbols: Vec<u8> = (0..=255).filter(|s| seen[*s as usize] > 0).collect();
        symbols.sort_by_key(|s| (size[*s as usize], *s));
        Self {
            lengths: std::array::from_fn(|i| count[i + 1] as u8),
            symbols,
        }
    }
}

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
    held: u64,
    bits: u32,
}

impl Reader<'_> {
    fn fill(&mut self) {
        while self.bits <= 48 {
            let byte = self.data.get(self.at).copied();
            self.at += if byte == Some(0xff) { 2 } else { 1 };
            self.held = self.held << 8 | byte.unwrap_or(0xff) as u64;
            self.bits += 8;
        }
    }

    fn peek(&self) -> usize {
        (self.held >> (self.bits - 16)) as usize & 0xffff
    }

    fn take(&mut self, n: u32) -> u32 {
        self.bits -= n;
        (self.held >> self.bits) as u32 & ((1 << n) - 1)
    }
}

struct Writer {
    out: Vec<u8>,
    held: u64,
    bits: u32,
}

impl Writer {
    fn put(&mut self, value: u32, n: u32) {
        self.held = self.held << n | value as u64;
        self.bits += n;
        while self.bits >= 8 {
            self.bits -= 8;
            let byte = (self.held >> self.bits) as u8;
            self.out.push(byte);
            if byte == 0xff {
                self.out.push(0);
            }
        }
    }
}

/// Where the parts of a one-scan baseline JPG are.
struct Layout {
    /// Everything before the picture data, without its code tables.
    head: Vec<u8>,
    /// Where in `head` the scan is described, which is where tables go.
    scan: usize,
    data: usize,
    /// The table numbers of each block in a repeating unit.
    unit: Vec<usize>,
    units: usize,
    /// Two for the average of a block, then two for its detail.
    tables: [Option<Table>; 4],
}

fn layout(jpg: &[u8]) -> Option<Layout> {
    let mut head = jpg.get(..2)?.to_vec();
    let mut tables = [const { None }; 4];
    let (mut size, mut parts) = ([0; 2], Vec::new());
    let mut at = 2;
    loop {
        let marker = jpg.get(at..at + 2)?;
        let len = u16::from_be_bytes(jpg.get(at + 2..at + 4)?.try_into().ok()?) as usize;
        let body = jpg.get(at + 4..at + 2 + len)?;
        match marker {
            [0xff, 0xc4] => {
                let mut body = body;
                while let [kind, rest @ ..] = body {
                    let lengths: [u8; 16] = rest.get(..16)?.try_into().ok()?;
                    let count = lengths.iter().map(|n| *n as usize).sum::<usize>();
                    let symbols = rest.get(16..16 + count)?.to_vec();
                    *tables.get_mut((kind >> 4) as usize * 2 + (kind & 15) as usize)? =
                        Some(Table { lengths, symbols });
                    body = &rest[16 + count..];
                }
            }
            [0xff, 0xc0] => {
                let [_, h1, h0, w1, w0, _, rest @ ..] = body else {
                    return None;
                };
                size = [[*w1, *w0], [*h1, *h0]].map(|side| u16::from_be_bytes(side) as usize);
                parts = rest.as_chunks::<3>().0.to_vec();
                head.extend(&jpg[at..at + 2 + len]);
            }
            [0xff, 0xda] => {
                let (held, chosen) = body.split_first()?;
                if *held as usize != parts.len() {
                    return None;
                }
                let scan = head.len();
                head.extend(&jpg[at..at + 2 + len]);
                let wide = parts.iter().map(|p| p[1] as usize >> 4).max()?;
                let tall = parts.iter().map(|p| p[1] as usize & 15).max()?;
                let alone = parts.len() == 1;
                let mut unit = Vec::new();
                for (part, chosen) in parts.iter().zip(chosen.as_chunks::<2>().0) {
                    let blocks = if alone {
                        1
                    } else {
                        (part[1] >> 4) * (part[1] & 15)
                    };
                    unit.extend(vec![(chosen[1] & 15) as usize; blocks as usize]);
                }
                let side =
                    |i: usize, most: usize| size[i].div_ceil(if alone { 8 } else { 8 * most });
                return Some(Layout {
                    head,
                    scan,
                    data: at + 2 + len,
                    unit,
                    units: side(0, wide) * side(1, tall),
                    tables,
                });
            }
            // Restarts and other kinds of JPG are left as they are.
            [0xff, 0xdd | 0xc1..=0xcf] => return None,
            [0xff, _] => head.extend(&jpg[at..at + 2 + len]),
            _ => return None,
        }
        at += 2 + len;
    }
}

impl Layout {
    /// Calls `each` with the table, the symbol and the bits after it.
    fn walk(&self, jpg: &[u8], mut each: impl FnMut(usize, u8, u32)) -> Option<()> {
        let lookups: Vec<_> = (self.tables.iter())
            .map(|t| t.as_ref().map(Table::lookup).unwrap_or_default())
            .collect();
        let mut reader = Reader {
            data: &jpg[self.data..],
            at: 0,
            held: 0,
            bits: 0,
        };
        let mut next = |table: usize| {
            reader.fill();
            let (symbol, length) = *lookups[table].get(reader.peek())?;
            if length == 0 {
                return None;
            }
            reader.take(length as u32);
            each(table, symbol, reader.take((symbol & 15) as u32));
            Some(symbol)
        };
        for _ in 0..self.units {
            for table in &self.unit {
                next(*table)?;
                let mut k = 1;
                while k < 64 {
                    k += match next(table + 2)? {
                        0 => break,
                        symbol => (symbol >> 4) as usize + 1,
                    };
                }
            }
        }
        Some(())
    }
}

/// The same picture in fewer bytes, or the file as it was if it is laid out
/// in some other way.
pub fn fitted(jpg: Vec<u8>) -> Vec<u8> {
    rewrite(&jpg)
        .filter(|new| new.len() < jpg.len())
        .unwrap_or(jpg)
}

fn rewrite(jpg: &[u8]) -> Option<Vec<u8>> {
    let layout = layout(jpg)?;
    let mut seen = [[0u32; 256]; 4];
    layout.walk(jpg, |table, symbol, _| seen[table][symbol as usize] += 1)?;

    let (before, scan) = layout.head.split_at(layout.scan);
    let mut writer = Writer {
        out: Vec::with_capacity(jpg.len()),
        held: 0,
        bits: 0,
    };
    writer.out.extend(before);
    let mut codes = [[(0, 0); 256]; 4];
    for (i, seen) in seen.iter().enumerate() {
        if seen.iter().any(|n| *n > 0) {
            let table = Table::fitted(seen);
            let len = 19 + table.symbols.len() as u16;
            writer.out.extend([0xff, 0xc4]);
            writer.out.extend(len.to_be_bytes());
            writer.out.push((i as u8 >> 1) << 4 | (i as u8 & 1));
            writer.out.extend(table.lengths);
            writer.out.extend(&table.symbols);
            codes[i] = table.codes();
        }
    }
    writer.out.extend(scan);
    layout.walk(jpg, |table, symbol, extra| {
        let (code, length) = codes[table][symbol as usize];
        writer.put(code as u32, length as u32);
        writer.put(extra, (symbol & 15) as u32);
    })?;
    let spare = (8 - writer.bits % 8) % 8;
    writer.put((1 << spare) - 1, spare);
    writer.out.extend([0xff, 0xd9]);
    Some(writer.out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rare_symbols_get_codes_of_at_most_sixteen_bits() {
        // Each twice as common as the last: the plain method wants 40 bits.
        let mut seen = [0; 256];
        for (i, times) in seen.iter_mut().take(31).enumerate() {
            *times = 1 << i;
        }
        let table = Table::fitted(&seen);
        assert_eq!(table.symbols.len(), 31);
        assert_eq!(table.lengths.iter().map(|n| *n as usize).sum::<usize>(), 31);
        let codes = table.codes();
        let mut used: Vec<_> = codes.iter().filter(|c| c.1 > 0).collect();
        assert_eq!(used.len(), 31);
        used.sort_by_key(|(code, length)| (*code as u32) << (16 - length));
        for pair in used.windows(2) {
            let end = ((pair[0].0 as u32) + 1) << (16 - pair[0].1);
            assert!(end <= (pair[1].0 as u32) << (16 - pair[1].1), "{pair:?}");
        }
        let (code, length) = used.last().unwrap();
        assert!((*code as u32) + 1 < 1 << length, "a code made only of ones");
    }

    #[test]
    fn the_picture_is_untouched_and_the_file_smaller() {
        use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
        let (w, h) = (77u16, 53u16);
        let pixels: Vec<u8> = (0..w as usize * h as usize * 3)
            .map(|i| (i * i / 97 % 251) as u8 / 3 + (i / 300) as u8)
            .collect();
        for sampling in [
            SamplingFactor::F_1_1,
            SamplingFactor::F_2_1,
            SamplingFactor::F_2_2,
        ] {
            for (kind, len) in [(ColorType::Rgb, 3), (ColorType::Luma, 1)] {
                let mut plain = Vec::new();
                let mut encoder = Encoder::new(&mut plain, 80);
                encoder.set_sampling_factor(sampling);
                encoder
                    .encode(&pixels[..w as usize * h as usize * len], w, h, kind)
                    .unwrap();
                let small = rewrite(&plain).expect("an ordinary JPG");
                assert!(small.len() < plain.len());
                let open = |jpg: &[u8]| image::load_from_memory(jpg).unwrap();
                assert_eq!(open(&small), open(&plain));
            }
        }
    }

    #[test]
    fn anything_else_comes_back_as_it_was() {
        for other in [&b""[..], b"\xff\xd8", b"\xff\xd8\xff\xda\0\x02", b"GIF89a"] {
            assert_eq!(fitted(other.to_vec()), other);
        }
    }
}

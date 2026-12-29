//! Judges the file of a recording before its decoder sees it. A server's file may be made to harm, and the
//! decoder believes what a file says: a few bytes ask it for gigabytes, or send it round without end. What
//! is taken here is one stream of whole pages, three headers that ask for no more than a real recording
//! does, then sound alone.

/// The most entries of the code books of a file together, and the most numbers in their tables: tens of
/// times what an encoder writes.
const MOST_ENTRIES: u32 = 128 * 1024;
const MOST_NUMBERS: u32 = 1024 * 1024;
/// The numbers an entry stands for, at most.
const MOST_DIMENSIONS: u32 = 32;

/// How every page begins, its version included.
const PAGE: &[u8] = b"OggS\0";
/// The bytes of a page before its table of segments.
const HEAD: usize = 27;
/// The first bytes of the three headers, in their order.
const HEADERS: [&[u8]; 3] = [b"\x01vorbis", b"\x03vorbis", b"\x05vorbis"];

/// What is wrong with a file.
#[derive(thiserror::Error, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fault {
    #[error("not a whole Ogg file: cut, damaged, or something else in it")]
    Torn,
    #[error("more than one stream in it")]
    Streams,
    #[error("its headers are not those of a Vorbis sound")]
    Headers,
    #[error("its code books are larger than a recording needs")]
    Heavy,
}

struct Page<'a> {
    flags: u8,
    serial: [u8; 4],
    number: u32,
    segments: &'a [u8],
    body: &'a [u8],
}

const CONTINUES: u8 = 1;
const FIRST: u8 = 2;

/// The sum a page is checked with.
fn sum(sum: u32, bytes: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0; 256];
        let mut at = 0;
        while at < 256 {
            let mut value = (at as u32) << 24;
            let mut bit = 0;
            while bit < 8 {
                value = (value << 1) ^ if value >> 31 == 1 { 0x04c1_1db7 } else { 0 };
                bit += 1;
            }
            table[at] = value;
            at += 1;
        }
        table
    };
    bytes.iter().fold(sum, |sum, &byte| {
        (sum << 8) ^ TABLE[usize::from((sum >> 24) as u8 ^ byte)]
    })
}

/// The page `bytes` begins with, and what comes after it.
fn page(bytes: &[u8]) -> Option<(Page<'_>, &[u8])> {
    let (head, rest) = bytes.split_first_chunk::<HEAD>()?;
    if !head.starts_with(PAGE) {
        return None;
    }
    let (segments, rest) = rest.split_at_checked(usize::from(head[26]))?;
    let long = segments.iter().map(|&one| usize::from(one)).sum();
    let (body, rest) = rest.split_at_checked(long)?;
    let says = u32::from_le_bytes([head[22], head[23], head[24], head[25]]);
    let found = [&head[..22], &[0; 4], &head[26..], segments, body];
    if found.into_iter().fold(0, sum) != says {
        return None;
    }
    let page = Page {
        flags: head[5],
        serial: [head[14], head[15], head[16], head[17]],
        number: u32::from_le_bytes([head[18], head[19], head[20], head[21]]),
        segments,
        body,
    };
    Some((page, rest))
}

/// Whether the decoder may read `bytes`.
pub(super) fn judge(bytes: &[u8]) -> Result<(), Fault> {
    let mut left = bytes;
    let mut headers: [Vec<u8>; 3] = Default::default();
    // The packets ended, whether one goes on in the next page, and the stream of all.
    let (mut ended, mut open, mut serial) = (0_usize, false, None);
    let mut number = 0;
    while !left.is_empty() {
        let (page, rest) = page(left).ok_or(Fault::Torn)?;
        left = rest;
        if *serial.get_or_insert(page.serial) != page.serial {
            return Err(Fault::Streams);
        }
        if (page.flags & FIRST != 0) != (number == 0) {
            return Err(Fault::Streams);
        }
        if page.number != number || (page.flags & CONTINUES != 0) != open {
            return Err(Fault::Torn);
        }
        number += 1;
        // A seek looks for a page anywhere, and may take the rest of a packet for a packet.
        let page_inside = page.body.windows(4).any(|four| four == b"OggS");
        let header_inside = HEADERS.iter().any(|header| page.body.starts_with(header));
        if page_inside || open && header_inside {
            return Err(Fault::Torn);
        }
        let mut body = page.body;
        for &long in page.segments {
            let (piece, rest) = body.split_at_checked(long.into()).ok_or(Fault::Torn)?;
            body = rest;
            if let Some(header) = headers.get_mut(ended) {
                header.extend_from_slice(piece);
            } else if !open && piece.first().is_some_and(|kind| kind & 1 == 1) {
                // A header again, among the sound.
                return Err(Fault::Headers);
            }
            open = long == u8::MAX;
            ended += usize::from(!open);
        }
    }
    if open || number == 0 {
        return Err(Fault::Torn);
    }
    let [_, comments, setup] = &headers;
    if ended < headers.len() || !(headers.iter().zip(HEADERS)).all(|(one, is)| one.starts_with(is))
    {
        return Err(Fault::Headers);
    }
    judge_comments(comments).ok_or(Fault::Headers)?;
    judge_books(setup)
}

/// Each says how long it is: no longer than what there is.
fn judge_comments(header: &[u8]) -> Option<()> {
    let mut left = header.get(HEADERS[1].len()..)?;
    let mut number = |skipped: u32| {
        left = left.get(usize::try_from(skipped).ok()?..)?;
        let (value, rest) = left.split_first_chunk::<4>()?;
        left = rest;
        Some(u32::from_le_bytes(*value))
    };
    // Who wrote it, then how many there are.
    let writer = number(0)?;
    let count = number(writer)?;
    let mut before = 0;
    for _ in 0..count {
        before = number(before)?;
    }
    left.get(usize::try_from(before).ok()?..).map(|_| ())
}

/// Bits, the lowest of each byte first.
struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    /// The next `count`, 32 at most.
    fn take(&mut self, count: u32) -> Option<u32> {
        let from = self.bytes.get(self.at / 8..)?;
        let mut eight = [0; 8];
        for (to, byte) in eight.iter_mut().zip(from) {
            *to = *byte;
        }
        let value = u64::from_le_bytes(eight) >> (self.at % 8);
        self.skip(count.into())?;
        Some((value & ((1 << count) - 1)) as u32)
    }

    fn skip(&mut self, count: u64) -> Option<()> {
        self.at = self.at.checked_add(usize::try_from(count).ok()?)?;
        (self.at <= self.bytes.len() * 8).then_some(())
    }
}

/// The bits `value` is written in.
fn bits_of(value: u32) -> u32 {
    u32::BITS - value.leading_zeros()
}

/// The code books: what the decoder makes its tables from.
fn judge_books(header: &[u8]) -> Result<(), Fault> {
    let bytes = header.get(HEADERS[2].len()..).unwrap_or_default();
    let mut bits = Bits { bytes, at: 0 };
    let books = bits.take(8).ok_or(Fault::Headers)? + 1;
    let (mut entries, mut numbers) = (0, 0);
    for _ in 0..books {
        let (more, by) = judge_book(&mut bits).ok_or(Fault::Headers)??;
        entries += more;
        numbers += more * by;
        if entries > MOST_ENTRIES || numbers > MOST_NUMBERS {
            return Err(Fault::Heavy);
        }
    }
    Ok(())
}

/// How many entries the next book has, and how many numbers each has in its table; `None` when it does not
/// hold.
fn judge_book(bits: &mut Bits<'_>) -> Option<Result<(u32, u32), Fault>> {
    if bits.take(24)? != 0x0056_4342 {
        return None;
    }
    let (dimensions, entries) = (bits.take(16)?, bits.take(24)?);
    if dimensions == 0 || entries == 0 {
        return None;
    }
    if dimensions > MOST_DIMENSIONS || entries > MOST_ENTRIES {
        return Some(Err(Fault::Heavy));
    }
    if bits.take(1)? == 1 {
        // How many there are of each length, one length after the other.
        let mut long = bits.take(5)? + 1;
        let mut told = 0;
        while told < entries {
            let more = bits.take(bits_of(entries - told))?;
            told += more;
            if told > entries || long > 32 {
                return None;
            }
            long += 1;
        }
    } else if bits.take(1)? == 1 {
        for _ in 0..entries {
            if bits.take(1)? == 1 {
                bits.skip(5)?;
            }
        }
    } else {
        bits.skip(u64::from(entries) * 5)?;
    }
    let kind = bits.take(4)?;
    if kind == 0 {
        return Some(Ok((entries, 0)));
    }
    bits.skip(64)?;
    let wide = bits.take(4)? + 1;
    bits.skip(1)?;
    let written = match kind {
        // As many as there are whole steps to a side.
        1 => {
            let holds = |side: u32| {
                let all = u64::from(side).checked_pow(dimensions);
                all.is_some_and(|all| all <= u64::from(entries))
            };
            (1_u32..).take_while(|&side| holds(side)).last()?
        }
        2 => entries * dimensions,
        _ => return None,
    };
    bits.skip(u64::from(written) * u64::from(wide))?;
    Some(Ok((entries, dimensions)))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::content::default_content_dir;

    /// A file of `pages`: the stream of each, its flags, its packets.
    pub fn file(pages: &[(u32, u8, &[&[u8]])]) -> Vec<u8> {
        let mut all = Vec::new();
        for (number, (serial, flags, packets)) in (0_u32..).zip(pages) {
            let mut page = [PAGE, &[*flags], &[0; 8]].concat();
            page.extend(serial.to_le_bytes());
            page.extend(number.to_le_bytes());
            page.extend([0; 4]);
            let segments: Vec<u8> = (packets.iter())
                .flat_map(|packet| {
                    let full = std::iter::repeat_n(255, packet.len() / 255);
                    full.chain([(packet.len() % 255) as u8])
                })
                .collect();
            page.push(segments.len().try_into().unwrap());
            page.extend(segments);
            page.extend(packets.concat());
            let check = sum(0, &page).to_le_bytes();
            page[22..26].copy_from_slice(&check);
            all.extend(page);
        }
        all
    }

    /// Bits written one after the other: how many, and their value.
    fn written(parts: &[(u32, u32)]) -> Vec<u8> {
        let bits =
            (parts.iter()).flat_map(|&(count, value)| (0..count).map(move |at| value >> at & 1));
        let bits: Vec<u32> = bits.collect();
        let bytes = bits.chunks(8).map(|eight| {
            let ones = eight.iter().enumerate().map(|(at, &bit)| bit << at);
            ones.sum::<u32>() as u8
        });
        bytes.collect()
    }

    const HELLO: &[u8] = b"\x01vorbis\0\0\0\0\x01\x80\x3e\0\0\0\0\0\0\0\0\0\0\0\0\0\0\xb8\x01";
    const NOTHING_SAID: &[u8] = b"\x03vorbis\0\0\0\0\0\0\0\0\x01";

    /// A file whose code books are `count` times the one of `parts`.
    pub fn with_books(count: u32, parts: &[(u32, u32)]) -> Vec<u8> {
        let mut all = vec![(8, count - 1)];
        for _ in 0..count {
            all.extend(parts);
        }
        let setup = [HEADERS[2], &written(&all)].concat();
        file(&[
            (7, FIRST, &[HELLO]),
            (7, 0, &[NOTHING_SAID, &setup]),
            (7, 4, &[b"\0\0"]),
        ])
    }

    /// A book of `entries` of `dimensions`, all of one length, its table steps of nothing.
    fn book(entries: u32, dimensions: u32) -> Vec<(u32, u32)> {
        let long = bits_of(entries) - 1;
        let list = [
            (24, 0x0056_4342),
            (16, dimensions),
            (24, entries),
            (1, 1),
            (5, long - 1),
        ];
        let table = [
            (bits_of(entries), entries),
            (4, 1),
            (32, 0),
            (32, 0),
            (4, 0),
            (1, 0),
            (1, 0),
        ];
        [&list[..], &table].concat()
    }

    #[test]
    fn what_asks_for_too_much_is_refused() {
        assert_eq!(judge(&with_books(1, &book(1 << 12, 31))), Ok(()));
        // 5 KB that ask for 4 GB.
        let bomb = with_books(256, &book(1 << 17, 31));
        assert!(bomb.len() < 8_000);
        assert_eq!(judge(&bomb), Err(Fault::Heavy));
        // Many that each hold.
        assert_eq!(
            judge(&with_books(64, &book(1 << 12, 31))),
            Err(Fault::Heavy)
        );
        // One that stands for nothing: the decoder stops the program on it.
        assert_eq!(judge(&with_books(1, &book(2, 0))), Err(Fault::Headers));
        // A comment of 4 GB, and 4 billion of them.
        for comments in [
            b"\x03vorbis\0\0\0\0\x01\0\0\0\xff\xff\xff\xff",
            b"\x03vorbis\0\0\0\0\xff\xff\xff\xff\0\0\0\0",
        ] {
            let setup = [HEADERS[2], &written(&[(8, 0)]), &written(&book(4, 1))].concat();
            let pages = file(&[
                (7, FIRST, &[HELLO]),
                (7, 0, &[comments, &setup]),
                (7, 4, &[b"\0"]),
            ]);
            assert_eq!(judge(&pages), Err(Fault::Headers));
        }
    }

    #[test]
    fn one_stream_of_sound_alone_is_taken() {
        let folder = default_content_dir().join("mossholm/assets/audio");
        let good = std::fs::read(folder.join("mhx_splash_small_1.ogg")).unwrap();
        assert_eq!(judge(&good), Ok(()));
        // Another stream after it, or the same again.
        assert_eq!(judge(&[&good[..], &good].concat()), Err(Fault::Streams));
        let other = file(&[(7, 0, &[b"\0"])]);
        assert_eq!(judge(&[&good[..], &other].concat()), Err(Fault::Streams));
        // Something behind it, a part of it, one bit of it changed.
        assert_eq!(judge(&[&good[..], b"more"].concat()), Err(Fault::Torn));
        assert_eq!(judge(&good[..good.len() / 2]), Err(Fault::Torn));
        assert_eq!(judge(&[]), Err(Fault::Torn));
        let mut changed = good.clone();
        changed[good.len() / 2] ^= 1;
        assert_eq!(judge(&changed), Err(Fault::Torn));
        // A page in a page, and a header among the sound.
        let setup = [HEADERS[2], &written(&[(8, 0)]), &written(&book(4, 1))].concat();
        for hidden in [&b"\0 OggS"[..], NOTHING_SAID] {
            let pages = file(&[
                (7, FIRST, &[HELLO]),
                (7, 0, &[NOTHING_SAID, &setup]),
                (7, 4, &[b"\0", hidden]),
            ]);
            assert!(judge(&pages).is_err());
        }
    }
}

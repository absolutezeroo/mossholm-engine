//! What the host says of a block, its `params` or its properties, and of the inputs of a screen, as the guest reads a
//! kept value (`guest/mossholm.cpp`, format 1): the host writes it, the script reads a table. The other way round, what
//! a script gives an input ([`scalar`]) and the rows of a list ([`rows`]).

use std::collections::BTreeMap;

use game_content::blocks::ScriptParam;

const FORMAT: u8 = 1;
const NO: u8 = 1;
const YES: u8 = 2;
const NUMBER: u8 = 3;
const TEXT: u8 = 4;
const TABLE: u8 = 5;

/// `param` as the bytes a kept value has, for an event that carries one.
#[must_use]
pub fn value(param: &ScriptParam) -> Vec<u8> {
    let mut out = vec![FORMAT];
    write(param, &mut out);
    out
}

/// The text, the whole number or the boolean that `kept` holds, as the guest wrote it; `None` for a table, for a
/// number with a fraction and for damaged bytes.
#[must_use]
pub fn scalar(kept: &[u8]) -> Option<ScriptParam> {
    let mut kept = Reader::of(kept)?;
    let value = kept.scalar()?;
    kept.0.is_empty().then_some(value)
}

/// One row of a list, as a script gives it: what is filed under each name.
pub type RowFields = BTreeMap<String, ScriptParam>;

/// Why what a script gives is no rows.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum NotRows {
    #[error("the rows are a table of them, from the first on without a hole")]
    NoList,
    #[error("row {0} is not a table of what it holds, by name")]
    NoRow(u32),
    #[error(
        "a row holds texts, booleans and whole numbers of 32 bits, not what row {row} has under {name:?}"
    )]
    Holds { row: u32, name: String },
}

/// The rows that `kept` holds, as the guest wrote a Lua list of tables, in its order.
pub fn rows(kept: &[u8]) -> Result<Vec<RowFields>, NotRows> {
    let mut kept = Reader::of(kept).ok_or(NotRows::NoList)?;
    let count = kept.table().ok_or(NotRows::NoList)?;
    let mut rows = Vec::new();
    // Nothing is sized by a count read: each row takes bytes, and they run out.
    for at in 1..=count {
        if kept.scalar() != Some(ScriptParam::Int(i64::from(at))) {
            return Err(NotRows::NoList);
        }
        let fields = kept.table().ok_or(NotRows::NoRow(at))?;
        let mut row = RowFields::new();
        for _ in 0..fields {
            let Some(ScriptParam::Text(name)) = kept.scalar() else {
                return Err(NotRows::NoRow(at));
            };
            let Some(value) = kept.scalar() else {
                let name = name.chars().take(MAX_NAMED).collect();
                return Err(NotRows::Holds { row: at, name });
            };
            row.insert(name, value);
        }
        rows.push(row);
    }
    kept.0.is_empty().then_some(rows).ok_or(NotRows::NoList)
}

/// The most characters of a name of the script's that an error says again.
const MAX_NAMED: usize = 64;

/// What is left to read of a kept value.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    /// `kept`, past its format.
    fn of(kept: &'a [u8]) -> Option<Self> {
        let (&format, rest) = kept.split_first()?;
        (format == FORMAT).then_some(Self(rest))
    }

    fn bytes<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (bytes, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(*bytes)
    }

    fn count(&mut self) -> Option<u32> {
        self.bytes().map(u32::from_le_bytes)
    }

    /// The pairs of the table that begins here.
    fn table(&mut self) -> Option<u32> {
        let [tag] = self.bytes()?;
        (tag == TABLE).then(|| self.count())?
    }

    fn scalar(&mut self) -> Option<ScriptParam> {
        let [tag] = self.bytes()?;
        match tag {
            NO | YES => Some(ScriptParam::Bool(tag == YES)),
            NUMBER => {
                let number = f64::from_le_bytes(self.bytes()?);
                // All that an input or a column may hold is far within them.
                if number.fract() != 0.0 || number.abs() > f64::from(u32::MAX) {
                    return None;
                }
                #[expect(clippy::cast_possible_truncation, reason = "whole, and small enough")]
                let number = number as i64;
                Some(ScriptParam::Int(number))
            }
            TEXT => {
                let length = usize::try_from(self.count()?).ok()?;
                let (words, rest) = self.0.split_at_checked(length)?;
                self.0 = rest;
                Some(ScriptParam::Text(String::from_utf8(words.to_vec()).ok()?))
            }
            _ => None,
        }
    }
}

fn write(param: &ScriptParam, out: &mut Vec<u8>) {
    match param {
        ScriptParam::Bool(yes) => out.push(if *yes { YES } else { NO }),
        ScriptParam::Int(number) => int(*number, out),
        ScriptParam::Text(words) => text(words, out),
        ScriptParam::List(items) => {
            table(items.len(), out);
            // A Lua list is filed from 1.
            for (place, item) in (1_i64..).zip(items) {
                int(place, out);
                write(item, out);
            }
        }
        ScriptParam::Map(fields) => {
            table(fields.len(), out);
            for (key, item) in fields {
                text(key, out);
                write(item, out);
            }
        }
    }
}

/// Lua's numbers are doubles: an integer past 2^53 is rounded.
fn int(number: i64, out: &mut Vec<u8>) {
    #[expect(clippy::cast_precision_loss, reason = "what Lua would make of it")]
    let number = number as f64;
    out.push(NUMBER);
    out.extend_from_slice(&number.to_le_bytes());
}

/// A length, bounded by the block file's own size.
fn count(length: usize, out: &mut Vec<u8>) {
    let length = u32::try_from(length).unwrap_or(u32::MAX);
    out.extend_from_slice(&length.to_le_bytes());
}

fn text(words: &str, out: &mut Vec<u8>) {
    out.push(TEXT);
    count(words.len(), out);
    out.extend_from_slice(words.as_bytes());
}

fn table(length: usize, out: &mut Vec<u8>) {
    out.push(TABLE);
    count(length, out);
}

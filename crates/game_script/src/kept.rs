//! What the host says of a block, its `params` or its properties, and of the inputs of a screen, as the guest reads a
//! kept value (`guest/mossholm.cpp`, format 1): the host writes it, the script reads a table.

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
    let &[FORMAT, tag, ref rest @ ..] = kept else {
        return None;
    };
    match tag {
        NO | YES if rest.is_empty() => Some(ScriptParam::Bool(tag == YES)),
        NUMBER => {
            let number = f64::from_le_bytes(rest.try_into().ok()?);
            // All that an input may hold is far within them.
            if number.fract() != 0.0 || number.abs() > f64::from(u32::MAX) {
                return None;
            }
            #[expect(clippy::cast_possible_truncation, reason = "whole, and small enough")]
            let number = number as i64;
            Some(ScriptParam::Int(number))
        }
        TEXT => {
            let (length, words) = rest.split_first_chunk::<4>()?;
            let whole = usize::try_from(u32::from_le_bytes(*length)) == Ok(words.len());
            let words = whole.then(|| String::from_utf8(words.to_vec()).ok())??;
            Some(ScriptParam::Text(words))
        }
        _ => None,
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

//! The rows of a list that a screen shows, as the server sends them (`docs/specs/screen-lists.md`): each is encoded
//! once, and the same bytes go to all who look, several rows in a message.

use serde::{Deserialize, Serialize};

use super::ScreenValue;
use crate::{BoundedBytes, BoundedList};

/// Values of a row (`game_content::screens::MAX_LIST_COLUMNS`, checked where both are known).
pub const MAX_ROW_VALUES: usize = 8;
/// Bytes of the rows of one message, which stays under 1200 bytes.
pub const MAX_ROWS_BYTES: usize = 1150;
/// Bytes of a row's number, at most.
pub const MAX_ROW_NUMBER_BYTES: usize = 10;

/// A row of a list that the server shows, never the number of another while it runs. The rows stand in the order of
/// their numbers.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
pub struct RowNumber(pub u64);

/// What a row says.
#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct RowSays {
    /// Nobody may choose it, for the reason of that place among its list's.
    pub refused: Option<u8>,
    /// One for each column of the list, of its kind, in its order.
    pub columns: BoundedList<ScreenValue, MAX_ROW_VALUES>,
}

impl RowSays {
    /// Its bytes, as [`RowsBytes::push`] takes them; `None` only if it cannot be written at all.
    pub fn encode(&self) -> Option<Vec<u8>> {
        postcard::to_stdvec(self).ok()
    }
}

/// A row, new or in place of the one of that number.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct ListRow {
    pub number: RowNumber,
    pub says: RowSays,
}

/// The rows of a message are not rows.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[error("the rows of a list cannot be read")]
pub struct RowsUnreadable;

/// Rows one after the other, each as a [`ListRow`] is.
#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct RowsBytes(BoundedBytes<MAX_ROWS_BYTES>);

impl RowsBytes {
    /// Adds a row, `says` being the bytes of its [`RowSays`]; `false`, and nothing is added, when it has no room.
    pub fn push(&mut self, number: RowNumber, says: &[u8]) -> bool {
        let mut bytes = [0; MAX_ROW_NUMBER_BYTES];
        let Ok(number) = postcard::to_slice(&number, &mut bytes) else {
            return false;
        };
        let more = number.len() + says.len();
        self.0.as_bytes().len() + more <= MAX_ROWS_BYTES
            && self.0.extend(number)
            && self.0.extend(says)
    }

    pub fn is_empty(&self) -> bool {
        self.0.as_bytes().is_empty()
    }

    /// Their bytes on the wire, but the count of them.
    pub fn len(&self) -> usize {
        self.0.as_bytes().len()
    }

    /// The rows, in the order they were added.
    pub fn read(&self) -> Result<Vec<ListRow>, RowsUnreadable> {
        let mut left = self.0.as_bytes();
        let mut rows = Vec::new();
        // Each takes three bytes at least: this ends.
        while !left.is_empty() {
            let (row, rest) = postcard::take_from_bytes(left).map_err(|_| RowsUnreadable)?;
            rows.push(row);
            left = rest;
        }
        Ok(rows)
    }
}

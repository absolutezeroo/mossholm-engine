//! The lists that a player's open screen shows (`docs/specs/screen-lists.md`): which source is in each, and the
//! messages that tell its client of them. What is to be told, and to whom first, is [`super::lists`]'s; what a row
//! commits the player to is [`super::inputs`]'s.
//!
//! What was not sent yet goes with the screen, whatever closes it: a session that opens starts from nothing.

use std::ops::RangeInclusive;

use bevy::prelude::Resource;
use game_content::screens::{MAX_LIST_COLUMNS, ScreenDef};
use game_protocol::{
    BoundedList, ListExtent, MAX_GONE_ROWS, MAX_ROW_NUMBER_BYTES, MAX_ROW_VALUES, MAX_ROWS_BYTES,
    PlayerId, RowNumber, RowsBytes, UiToClient,
};

use super::ScreenSession;
use super::lists::{ListOf, Lists, Looking, MAX_ROW_BYTES, Refused, Told};

// A row always fits in a message of its own, and what a definition may say on the wire.
const _: () = assert!(
    MAX_ROW_NUMBER_BYTES + MAX_ROW_BYTES <= MAX_ROWS_BYTES && MAX_LIST_COLUMNS == MAX_ROW_VALUES
);

/// Default of `screen_list_bytes_per_player` in `server.ron`: about four messages.
pub const DEFAULT_LIST_BYTES_PER_PLAYER: u32 = 4_800;
/// Default of `screen_list_bytes_per_tick`.
pub const DEFAULT_LIST_BYTES_PER_TICK: u32 = 256 * 1024;
/// Range of `screen_list_bytes_per_player`: at the least a row for each list of a screen.
pub const LIST_BYTES_PER_PLAYER_RANGE: RangeInclusive<u32> = 1_200..=65_536;
/// Range of `screen_list_bytes_per_tick`.
pub const LIST_BYTES_PER_TICK_RANGE: RangeInclusive<u32> = 4_800..=16 * 1024 * 1024;
/// Bytes counted for a message beside its rows.
const MESSAGE_BYTES: usize = 12;

/// The bytes sent for the lists of screens in a tick (`server.ron`).
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct ListLimits {
    /// To one player, for all the lists of its screen.
    pub bytes_per_player: usize,
    /// To all of them.
    pub bytes_per_tick: usize,
}

impl Default for ListLimits {
    fn default() -> Self {
        Self {
            bytes_per_player: DEFAULT_LIST_BYTES_PER_PLAYER as usize,
            bytes_per_tick: DEFAULT_LIST_BYTES_PER_TICK as usize,
        }
    }
}

/// What a list of the open screen shows.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Shown {
    looking: Looking,
    untold: Untold,
}

/// What the client is still to be told of a list.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Untold {
    session: u16,
    list: u8,
    messages: Vec<UiToClient>,
    bytes: usize,
}

impl Untold {
    fn push(&mut self, message: UiToClient, bytes: usize) {
        self.messages.push(message);
        self.bytes = self.bytes.saturating_add(bytes + MESSAGE_BYTES);
    }

    /// The list is empty, and its rows come.
    fn anew(&mut self) {
        let (session, list) = (self.session, self.list);
        let extent = ListExtent::Whole;
        self.push(
            UiToClient::ListShown {
                session,
                list,
                extent,
            },
            0,
        );
    }

    fn rows(&mut self, rows: RowsBytes, loaded: bool) {
        let (session, list, bytes) = (self.session, self.list, rows.len());
        self.push(
            UiToClient::ListRows {
                session,
                list,
                loaded,
                rows,
            },
            bytes,
        );
    }

    fn tell(&mut self, told: &Told<'_>) {
        let (session, list) = (self.session, self.list);
        if told.anew {
            self.anew();
        }
        for gone in told.gone.chunks(MAX_GONE_ROWS) {
            let rows = gone.iter().map(|&number| RowNumber(number)).collect();
            // `chunks` gives no more than the list takes.
            if let Some(rows) = BoundedList::new(rows) {
                self.push(
                    UiToClient::ListGone {
                        session,
                        list,
                        rows,
                    },
                    gone.len() * MAX_ROW_NUMBER_BYTES,
                );
            }
        }
        let mut rows = RowsBytes::default();
        for &(number, says) in &told.rows {
            if !rows.push(RowNumber(number), says) {
                self.rows(std::mem::take(&mut rows), false);
                rows.push(RowNumber(number), says);
            }
        }
        if told.loaded || !rows.is_empty() {
            self.rows(rows, told.loaded);
        }
    }
}

/// Finds out what each of those who look at lists is to be told in this tick, and leaves it in their sessions
/// ([`ScreenSession::take_lists`]). Each comes with the bytes it may be sent. To be called once at each tick, also when
/// nobody looks ([`Lists::deliver`]).
pub(super) fn tell_lists<'a>(
    sessions: impl Iterator<Item = (usize, &'a mut ScreenSession)>,
    lists: &mut Lists,
    bytes_per_tick: usize,
) {
    let (mut looking, mut untold) = (Vec::new(), Vec::new());
    for (most, session) in sessions {
        // The lists of one screen share what its player may be sent.
        let each = most / session.shown.len().max(1);
        for shown in session.shown.values_mut() {
            looking.push((each, &mut shown.looking));
            untold.push(&mut shown.untold);
        }
    }
    lists.deliver(&mut looking, bytes_per_tick, |at, told| {
        if let Some(untold) = untold.get_mut(at) {
            untold.tell(&told);
        }
    });
}

impl ScreenSession {
    /// Whether a list of the open screen shows something.
    pub(super) fn shows_lists(&self) -> bool {
        !self.shown.is_empty()
    }

    /// What the list named `list` of `definition`, the open screen's, shows.
    pub(super) fn looking(&self, definition: &ScreenDef, list: &str) -> Option<&Looking> {
        let place = (definition.lists.iter()).position(|there| there.name == list)?;
        let shown = self.shown.get(&u8::try_from(place).ok()?)?;
        Some(&shown.looking)
    }

    /// Shows the source `source`, a pack and a name, to `player`, whose session this is, in the list of that place of the
    /// open screen, until it is closed or that list is shown another. One it shows already goes on as it was.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the scripts that show lists are to come")
    )]
    pub(crate) fn show_list(
        &mut self,
        lists: &Lists,
        player: PlayerId,
        source: (&str, &str),
        list: u8,
    ) -> Result<(), Refused> {
        let (session, screen) = self.open.ok_or(Refused::NoScreen)?;
        let of: ListOf = (screen, list);
        let looking = lists.show(source, of, player)?;
        if (self.shown.get(&list)).is_some_and(|shown| shown.looking.same_source(&looking)) {
            return Ok(());
        }
        let mut untold = Untold {
            session,
            list,
            messages: Vec::new(),
            bytes: 0,
        };
        untold.anew();
        self.shown.insert(list, Shown { looking, untold });
        Ok(())
    }

    /// Takes the messages still to be sent of the lists, which come after what else is told before the offers, and about
    /// how many bytes they are.
    pub(super) fn take_lists(&mut self) -> (Vec<UiToClient>, usize) {
        let (mut messages, mut bytes) = (Vec::new(), 0_usize);
        for shown in self.shown.values_mut() {
            messages.append(&mut shown.untold.messages);
            bytes = bytes.saturating_add(std::mem::take(&mut shown.untold.bytes));
        }
        (messages, bytes)
    }
}

#[cfg(test)]
mod tests;

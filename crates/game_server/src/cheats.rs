//! Recording that a cheat was used in this world (ADR 0031): the first use is
//! written once in the world database (`world_meta` `cheats_used`, with its UTC date), which
//! the world list shows. Two things count as a use: a command whose capability is flagged
//! `cheat` that succeeded (`commands::run`), and a player flying by its rights (`mossholm.fly` is a cheat:
//! only a world that allows them gives it, `insert_world_rules`). One whose mode has it fly (ADR 0099), or
//! who flies by a status alone (ADR 0086), uses none.
//!
//! The mark is sent as one `Request::SetMeta` (`try_send`, never a wait, INV-09): a full queue
//! keeps it for the next tick, and the final save sends it too. Once sent or already in the
//! database, nothing more is looked at: the flight check runs only while the mark is not
//! recorded.
//!
//! What the date means: the first cheat **recorded**, not necessarily the first ever. A world
//! made before the mark existed (and every version 1 world, which allows cheats) is marked at
//! the first flight seen after the update; a player restored flying marks it on spawning. The
//! mark is information shown in a list, never a rule: it is recorded when sent, so a write
//! the writer refuses (logged by `drain_replies` with its request id) or a crash before the
//! commit loses it until the next cheat of a later run.

use bevy::log::{debug, error, info};
use bevy::prelude::*;
use game_content::modes::Flight;
use game_persistence::{MetaKey, Request, RequestId, SendError};
use game_sim::{MoveAbilities, MoveState, PlayModes, PlayerMode};

use crate::session::SessionPlayer;
use crate::world::{WorldDatabase, utc_now};

/// Whether this world's first cheat is recorded, or due to be.
#[derive(Resource, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheatMark {
    /// In the world database already (read at open), or sent to it.
    recorded: bool,
    /// A cheat was used and the mark is not sent yet.
    due: bool,
}

impl CheatMark {
    /// The mark of a world whose database says whether a cheat was ever used.
    pub fn new(already_used: bool) -> Self {
        Self {
            recorded: already_used,
            due: false,
        }
    }

    /// A cheat was used now: the mark is sent at the next chance, unless it is recorded.
    pub fn note(&mut self) {
        if !self.recorded {
            self.due = true;
        }
    }

    /// Whether the world's database has (or is being sent) the mark.
    #[cfg(test)]
    pub fn is_recorded(&self) -> bool {
        self.recorded
    }

    /// Whether a use waits to be sent.
    #[cfg(test)]
    pub fn is_due(&self) -> bool {
        self.due
    }
}

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<CheatMark>().add_systems(
        PostUpdate,
        // After the tick's commit: both queue requests to the writer, and the mark does not
        // need to ride the tick's transaction (it says a cheat was used, nothing more).
        (note_flight, send_cheat_mark)
            .chain()
            .after(crate::world::commit_chunk_saves)
            .run_if(|mark: Res<'_, CheatMark>| !mark.recorded),
    )
    // A use in the last ticks, its queue full then: one more chance before the barrier.
    .add_systems(
        crate::shutdown::FinalSave,
        send_cheat_mark.after(crate::world::commit_chunk_saves),
    );
}

/// What tells of a player's flight.
type Flying = (
    &'static MoveState,
    Option<&'static PlayerMode>,
    Option<&'static MoveAbilities>,
);

/// A player flying where its mode does not have it fly uses a cheat, unless it has no right to fly: a status
/// then has it fly, as the packs say. Only players whose movement changed are
/// looked at.
fn note_flight(
    players: Query<'_, '_, Flying, (Changed<MoveState>, With<SessionPlayer>)>,
    modes: PlayModes<'_>,
    mut mark: ResMut<'_, CheatMark>,
) {
    if mark.due {
        return;
    }
    let cheats =
        |(state, mode, abilities): (&MoveState, Option<&PlayerMode>, Option<&MoveAbilities>)| {
            state.flying()
                && modes.rules(mode).fly == Flight::No
                && abilities.is_none_or(|abilities| abilities.fly)
        };
    if players.iter().any(cheats) {
        mark.note();
    }
}

/// Sends the mark once ([`CheatMark::send_with`] through the world database's `try_send`).
/// Without a world database (tests) there is nothing to write: the mark only lives for the
/// run.
fn send_cheat_mark(mut mark: ResMut<'_, CheatMark>, database: Option<ResMut<'_, WorldDatabase>>) {
    if !mark.due {
        return;
    }
    match database {
        Some(mut database) => mark.send_with(|request| database.0.try_send(request)),
        None => {
            debug!("a cheat was used; no world database to record it in");
            *mark = CheatMark::new(true);
        }
    }
}

impl CheatMark {
    /// Sends a due mark through `try_send` (the world database's, or a fake one in tests): sent,
    /// it is recorded; a full queue keeps it due for the next tick; a stopped writer gives it
    /// up (logged).
    pub(crate) fn send_with(
        &mut self,
        try_send: impl FnOnce(Request) -> Result<RequestId, SendError>,
    ) {
        if !self.due {
            return;
        }
        let request = Request::SetMeta {
            key: MetaKey::CheatsUsed,
            value: utc_now(),
        };
        match try_send(request) {
            Ok(id) => {
                info!(
                    request = id.0,
                    "a cheat was used in this world for the first time: recorded"
                );
                *self = Self::new(true);
            }
            Err(SendError::Full(_)) => {
                debug!("the world database is behind: the cheat mark waits");
            }
            Err(SendError::Closed(_)) => {
                error!("the world database has stopped: the cheat mark is not recorded");
                *self = Self::new(true);
            }
        }
    }
}

#[cfg(test)]
mod tests;

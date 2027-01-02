//! The way back of a player (ADR 0109): the places it left for another realm, which it goes back to from the last one.

use game_protocol::PlayerId;
use game_voxel::SubBlockPos;

use super::{PlayerSession, PlayerSnapshot};
use crate::{DbError, RealmId};

/// The most places one has to go back to: past it, the oldest is forgotten.
pub const MAX_WAY_PLACES: usize = 8;

/// A place a player left: its feet and where it looked.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct WayPlace {
    pub realm: RealmId,
    pub pos: SubBlockPos,
    pub yaw: u16,
}

/// The places a player goes back to, from the oldest, in place of those the database held, written only if its session is
/// still `session`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct WaySave {
    pub player: PlayerId,
    pub session: PlayerSession,
    pub places: Vec<WayPlace>,
}

/// The columns of a row of `player_way`: `depth`, `realm`, `x`, `y`, `z`, `yaw`.
pub(crate) type WayRow = (i64, i64, i64, i64, i64, i64);

impl WayPlace {
    /// Those of the rows `rows`, in the order of their depths, which follow one another from 0.
    pub(crate) fn all_from_db(rows: Vec<WayRow>) -> Result<Vec<Self>, DbError> {
        if rows.len() > MAX_WAY_PLACES {
            return Err(DbError::corrupt(
                "player_way",
                format!("more than {MAX_WAY_PLACES} places to go back to"),
            ));
        }
        (0..)
            .zip(rows)
            .map(|(place, (depth, realm, x, y, z, yaw))| {
                if depth != place {
                    return Err(DbError::corrupt(
                        "player_way",
                        format!("a place at {depth}, where {place} comes"),
                    ));
                }
                let (pos, modes) = ((x, y, z), (0, 0));
                let at = PlayerSnapshot::from_db("player_way", realm, pos, yaw, modes)?;
                Ok(Self {
                    realm: at.realm,
                    pos: at.pos,
                    yaw: at.yaw,
                })
            })
            .collect()
    }
}

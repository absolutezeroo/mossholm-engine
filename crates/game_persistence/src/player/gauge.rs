//! What a player has of each gauge (`player_gauge`, ADR 0086), by the gauge's name. The rules and the
//! bounds are the content's: a value read back is brought within them by the server, and a name no
//! pack has any more keeps its row.

use game_protocol::PlayerId;

use super::PlayerSession;
use crate::DbError;

/// The longest gauge name (`player_gauge.gauge`), in bytes.
pub const MAX_GAUGE_NAME_LEN: usize = 64;
/// The furthest from 0 a value may be, in thousandths.
pub const MAX_GAUGE_VALUE: i32 = 1_000_000_000;
/// The most gauges one save writes: what a set of packs may have.
pub const MAX_SAVED_GAUGES: usize = 64;
/// The most rows read of a player: those of packs taken away since add to those it plays with.
pub(crate) const MAX_STORED_GAUGES: usize = 4096;

/// What a player has of one gauge.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct StoredGauge {
    /// Its full name, `pack:name`.
    pub gauge: String,
    /// In thousandths.
    pub value: i32,
}

impl StoredGauge {
    /// Whether the table takes it.
    pub(crate) fn valid(&self) -> bool {
        valid_name(&self.gauge) && self.value.unsigned_abs() <= MAX_GAUGE_VALUE.unsigned_abs()
    }

    /// One read from `table`.
    pub(crate) fn from_db(
        table: &'static str,
        gauge: Option<String>,
        value: i64,
    ) -> Result<Self, DbError> {
        i32::try_from(value)
            .ok()
            .zip(gauge)
            .map(|(value, gauge)| Self { gauge, value })
            .filter(Self::valid)
            .ok_or_else(|| DbError::corrupt(table, format!("a gauge that is none, at {value}")))
    }
}

fn valid_name(name: &str) -> bool {
    (3..=MAX_GAUGE_NAME_LEN).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b':')
}

/// What a player has of its gauges at the end of the tick, written only if its session is still
/// `session`. A gauge it does not name keeps its row.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct GaugeSave {
    pub player: PlayerId,
    pub session: PlayerSession,
    pub gauges: Vec<StoredGauge>,
}

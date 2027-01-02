//! Players in the world database (`reports/Player persistence S4c.md`, step S4c-1; ADR 0006
//! amendment "player persistence design"): the rows of the `player`, `player_identity` and
//! `player_state` tables (migration `20261211120000_players`) as types, and their decoding.
//! Values read back are untrusted: each decoder is at least as strict as its column's
//! `CHECK`s (a session must also fit in a `u32`) and answers [`DbError::Corrupt`] otherwise.
//! Writes (players in the tick batch, `database/players.rs`) go through the tick's transaction;
//! reads through the reader lane (`writer/load/player.rs`).

mod batch;
mod cooldown;
mod gauge;
mod mode;
mod status;
mod way;

use std::num::NonZeroU32;

use game_protocol::PlayerId;
use game_voxel::SubBlockPos;

use crate::{DbError, RealmId};

pub use batch::{NewPlayer, PlayerJoin, PlayerSave};
pub use cooldown::{
    CooldownSave, MAX_COOLDOWN_NAME_LEN, MAX_COOLDOWN_TICKS, MAX_SAVED_COOLDOWNS, StoredCooldown,
};
pub(crate) use gauge::MAX_STORED_GAUGES;
pub use gauge::{GaugeSave, MAX_GAUGE_NAME_LEN, MAX_GAUGE_VALUE, MAX_SAVED_GAUGES, StoredGauge};
pub(crate) use mode::ModeRow;
pub use mode::{MAX_ASIDE_SETS, MAX_MODE_NAME_LEN, ModeSave, StoredAside, StoredMode};
pub use status::{
    MAX_SAVED_STATUSES, MAX_STATUS_LEFT, MAX_STATUS_NAME_LEN, StatusSave, StoredStatus,
};
pub(crate) use way::WayRow;
pub use way::{MAX_WAY_PLACES, WayPlace, WaySave};

/// Whether `name` may be a gauge's, a status's, a cooldown's or a mode's: `pack:name`, of at most `longest` bytes.
pub(crate) fn valid_name(name: &str, longest: usize) -> bool {
    (3..=longest).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b':')
}

#[cfg(test)]
mod tests;

/// The longest identity subject (`player_identity.subject`).
pub const MAX_SUBJECT_LEN: usize = 64;

/// Where an outside identity comes from (`player_identity.provider`). Stored as text; new
/// providers are appended by a migration (the column's `CHECK`), never renamed.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub enum IdentityProvider {
    /// The world's host (the `game` binary's own link): one per world, empty subject.
    LocalHost,
    /// A development client, identified by its netcode client id: anyone with the dev key can
    /// claim any of them, so it is a throwaway identity.
    DevClient,
    /// A LAN guest's device: the random id its host signed into its token.
    LanDevice,
    /// Reserved for accounts (X1).
    Account,
}

impl IdentityProvider {
    /// Every provider, in declaration order.
    pub const ALL: [Self; 4] = [
        Self::LocalHost,
        Self::DevClient,
        Self::LanDevice,
        Self::Account,
    ];

    /// Its value in `player_identity.provider`.
    pub const fn as_db(self) -> &'static str {
        match self {
            Self::LocalHost => "local_host",
            Self::DevClient => "dev_client",
            Self::LanDevice => "lan_device",
            Self::Account => "account",
        }
    }

    /// A provider read from `table`.
    pub(crate) fn from_db(table: &'static str, raw: &str) -> Result<Self, DbError> {
        Self::ALL
            .into_iter()
            .find(|provider| provider.as_db() == raw)
            .ok_or_else(|| DbError::corrupt(table, format!("unknown identity provider {raw:?}")))
    }
}

/// The BLAKE3 key derivation context of a LAN device's stored identity (fixed: changing it
/// would make every guest a new player).
const LAN_DEVICE_CONTEXT: &str = "voxel-mmo 2026-12-12 lan_device identity v1";

/// An outside identity: who connects, before it is resolved to a [`PlayerId`]. Built from the
/// link (never from a message the client chose, INV-28) or read back from the database.
/// Its `Debug` shows the provider and the subject's length, never the subject (an account
/// id or a device key hash may identify a person): a log can print a key safely.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct IdentityKey {
    provider: IdentityProvider,
    subject: Vec<u8>,
}

impl std::fmt::Debug for IdentityKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IdentityKey")
            .field("provider", &self.provider)
            .field("subject_len", &self.subject.len())
            .finish()
    }
}

impl IdentityKey {
    /// The world's host.
    pub fn local_host() -> Self {
        Self {
            provider: IdentityProvider::LocalHost,
            subject: Vec::new(),
        }
    }

    /// A LAN guest's device, from its 16-byte random id, read by the integrated
    /// server from the connect token its host signed (never from a message, INV-28). Stored as
    /// a keyed BLAKE3 hash of the id, never the id: the id is what the guest presents to join,
    /// so a copy of the world's database must not let anyone pose as its guests (the schema's
    /// "never a usable secret").
    pub fn lan_device(device: [u8; 16]) -> Self {
        Self {
            provider: IdentityProvider::LanDevice,
            subject: blake3::derive_key(LAN_DEVICE_CONTEXT, &device).to_vec(),
        }
    }

    /// A development client with netcode client id `client_id` (big-endian).
    pub fn dev_client(client_id: u64) -> Self {
        Self {
            provider: IdentityProvider::DevClient,
            subject: client_id.to_be_bytes().to_vec(),
        }
    }

    /// A key read from `table`: the host's subject is empty and every other one is not, and
    /// none is longer than [`MAX_SUBJECT_LEN`]. Crate-only: outside, a key comes from the link
    /// alone (`local_host`, `dev_client`, `lan_device`), never from bytes a client could choose
    /// (INV-28).
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "a load looks an identity up, never reads one back; listing a player's \
                      identities (linking a LAN device to an account) will"
        )
    )]
    pub(crate) fn from_db(
        table: &'static str,
        provider: &str,
        subject: Vec<u8>,
    ) -> Result<Self, DbError> {
        let provider = IdentityProvider::from_db(table, provider)?;
        if (provider == IdentityProvider::LocalHost) != subject.is_empty() {
            return Err(DbError::corrupt(
                table,
                format!(
                    "{} identity with a subject of {} bytes",
                    provider.as_db(),
                    subject.len()
                ),
            ));
        }
        if subject.len() > MAX_SUBJECT_LEN {
            return Err(DbError::corrupt(
                table,
                format!("identity subject of {} bytes", subject.len()),
            ));
        }
        Ok(Self { provider, subject })
    }

    /// Where the identity comes from (`player_identity.provider`).
    pub fn provider(&self) -> IdentityProvider {
        self.provider
    }

    /// Its value in `player_identity.subject`.
    pub fn subject(&self) -> &[u8] {
        &self.subject
    }
}

/// A player id read from `table` (`player.id` and the columns that reference it).
pub(crate) fn player_id_from_db(table: &'static str, raw: i64) -> Result<PlayerId, DbError> {
    u32::try_from(raw)
        .ok()
        .and_then(PlayerId::new)
        .ok_or_else(|| DbError::corrupt(table, format!("player id {raw}")))
}

/// A player's session (`player_state.session`): 1 at its first login, one more at each
/// later login (a [`crate::PlayerJoin`]). A save carries the session it was taken in and is
/// written only if that is still the current one: an older session can never overwrite a
/// newer one (the session fence, INV-29).
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct PlayerSession(NonZeroU32);

impl PlayerSession {
    /// The session of a player's first login.
    pub const FIRST: Self = Self(NonZeroU32::MIN);

    /// The session `raw`, `None` for 0.
    pub const fn new(raw: u32) -> Option<Self> {
        match NonZeroU32::new(raw) {
            Some(raw) => Some(Self(raw)),
            None => None,
        }
    }

    /// Its value (`player_state.session`).
    pub const fn get(self) -> u32 {
        self.0.get()
    }

    /// The next login's session, `None` past `u32::MAX` logins of one player.
    #[must_use]
    pub const fn next(self) -> Option<Self> {
        match self.0.checked_add(1) {
            Some(next) => Some(Self(next)),
            None => None,
        }
    }

    /// A session read from `table`.
    pub(crate) fn from_db(table: &'static str, raw: i64) -> Result<Self, DbError> {
        u32::try_from(raw)
            .ok()
            .and_then(Self::new)
            .ok_or_else(|| DbError::corrupt(table, format!("player session {raw}")))
    }
}

/// What the server restores at spawn (`player_state`): the feet position, the heading of the
/// last input and the movement mode. Never a grant (the server's rights decide those) nor anything
/// transferable (INV-29).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PlayerSnapshot {
    /// The realm `pos` is in: one without the other would name another place.
    pub realm: RealmId,
    /// `game_sim::SimPos`: feet, in 1/4096 block.
    pub pos: SubBlockPos,
    /// `MoveInput::yaw` of the last input (one turn over `u16`).
    pub yaw: u16,
    /// `MoveState::flying`: the mode, not the right to fly.
    pub flying: bool,
    /// `MoveState::noclipping` (ADR 0031): the mode, not the right to noclip.
    pub noclip: bool,
}

impl PlayerSnapshot {
    /// A snapshot read from `table`'s `realm`, `x`, `y`, `z`, `yaw`, `flying` and `noclip` columns.
    pub(crate) fn from_db(
        table: &'static str,
        realm: i64,
        (x, y, z): (i64, i64, i64),
        yaw: i64,
        (flying, noclip): (i64, i64),
    ) -> Result<Self, DbError> {
        let coordinate = |raw: i64| {
            i32::try_from(raw)
                .map_err(|_| DbError::corrupt(table, format!("player coordinate {raw}")))
        };
        let realm = (u32::try_from(realm).ok().and_then(RealmId::new))
            .ok_or_else(|| DbError::corrupt(table, format!("player realm {realm}")))?;
        let pos = SubBlockPos::new(coordinate(x)?, coordinate(y)?, coordinate(z)?);
        let yaw =
            u16::try_from(yaw).map_err(|_| DbError::corrupt(table, format!("player yaw {yaw}")))?;
        let flag = |raw: i64, what: &str| match raw {
            0 => Ok(false),
            1 => Ok(true),
            other => Err(DbError::corrupt(table, format!("player {what} {other}"))),
        };
        Ok(Self {
            realm,
            pos,
            yaw,
            flying: flag(flying, "flying")?,
            noclip: flag(noclip, "noclip")?,
        })
    }
}

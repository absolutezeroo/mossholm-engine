//! Creatures as the database keeps them (ADR 0096, migration `20261228150000_creatures`): one row each, in the
//! chunk it stands in, with what it had of its gauges, whom it trusts (ADR 0102, migration
//! `20261228190000_creature_trust`), what lasts on it (`20261231120000_creature_statuses`) and what it has from its
//! parents (`20261231180000_creature_traits`); and the
//! pieces of land that were given theirs, and what is missing in the regions where some died (ADR 0105,
//! `20261231210000_creature_lack`). Written by a
//! tick ([`CreatureWrite`], [`LandGiven`] and [`LandLack`] in [`crate::TickBatch`]), read with a chunk
//! ([`crate::ChunkLoads::try_load_creatures`]).
//!
//! A row says what was true at one time of the world's clock: what time did since is the server's to work out.
//! One whose kind no pack has any more is left as it is, for the day the pack comes back.

use game_protocol::PlayerId;
use game_voxel::SubBlockPos;

use crate::player::{MAX_GAUGE_NAME_LEN, valid_name};
use crate::{ChunkKey, ColumnKey, DbError, StoredGauge, StoredStatus};

/// The longest name of a creature's kind, or of the file that says where some come, in bytes.
pub const MAX_CREATURE_NAME_LEN: usize = MAX_GAUGE_NAME_LEN;
/// The most creatures a load of a chunk reads, the first that ever came first: the others stay in their rows.
pub const MAX_CHUNK_CREATURES: usize = 4096;
/// The most gauges one creature is saved with.
pub const MAX_CREATURE_SAVED_GAUGES: usize = 64;

/// The most statuses one creature is saved with.
pub const MAX_CREATURE_SAVED_STATUSES: usize = 64;

/// The most traits one creature is saved with, and the longest name of one, in bytes.
pub const MAX_CREATURE_TRAITS: usize = 16;
pub const MAX_TRAIT_NAME_LEN: usize = 32;
/// The most a trait multiplies by, in thousandths.
pub const MAX_TRAIT: i32 = 100_000;

/// The most bytes of what mods keep on one creature, all of them together: its row is written again and again.
pub const MAX_CREATURE_DATA_LEN: usize = 4096;

/// The most players one creature is saved with its trust of.
pub const MAX_CREATURE_TRUSTS: usize = 8;
/// The most a creature trusts a player, in thousandths.
pub const MAX_TRUST: i32 = 100_000;

/// How much a creature trusts a player.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct StoredTrust {
    pub player: PlayerId,
    /// In thousandths, 1 to [`MAX_TRUST`].
    pub value: i32,
    /// The world's clock when that player last did something to it.
    pub seen: u64,
}

impl StoredTrust {
    fn valid(&self) -> bool {
        (1..=MAX_TRUST).contains(&self.value)
    }

    /// A row read back, untrusted: `None` for one that no server writes.
    pub(crate) fn from_db((player, value, seen): (i64, i64, i64)) -> Option<Self> {
        let trust = Self {
            player: PlayerId::new(u32::try_from(player).ok()?)?,
            value: i32::try_from(value).ok()?,
            seen: u64::try_from(seen).ok()?,
        };
        trust.valid().then_some(trust)
    }
}

/// What a creature has from its parents, by a name of its file.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct StoredTrait {
    pub name: String,
    /// What it multiplies by, in thousandths, 1 to [`MAX_TRAIT`].
    pub value: i32,
}

impl StoredTrait {
    fn valid(&self) -> bool {
        let named = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_';
        (1..=MAX_TRAIT_NAME_LEN).contains(&self.name.len())
            && self.name.bytes().all(named)
            && (1..=MAX_TRAIT).contains(&self.value)
    }

    /// A row read back, untrusted: `None` for one that no server writes.
    pub(crate) fn from_db(name: Option<String>, value: i64) -> Option<Self> {
        let read = Self {
            name: name?,
            value: i32::try_from(value).ok()?,
        };
        read.valid().then_some(read)
    }
}

/// The number of a creature for as long as the world lasts, from 1: never given to another.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct CreatureKey(i64);

impl CreatureKey {
    /// `None` for one the table does not take.
    #[must_use]
    pub const fn new(key: i64) -> Option<Self> {
        if key > 0 { Some(Self(key)) } else { None }
    }

    #[must_use]
    pub const fn get(self) -> i64 {
        self.0
    }
}

/// What is kept of a creature.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct CreatureRecord {
    /// `pack:name`.
    pub kind: String,
    /// Where its feet are.
    pub at: SubBlockPos,
    pub yaw: u16,
    /// The world's clock when it came to be.
    pub born: u64,
    /// The world's clock when this was so.
    pub saved: u64,
    /// The one it came with or was born of; it may be no more.
    pub mother: Option<CreatureKey>,
    /// The world's clock when it became the kind it is.
    pub became: u64,
    /// How much sooner it grows for what was done to it, in ticks of that clock.
    pub sooner: u64,
    /// The place it comes back to, if it has one.
    pub home: Option<SubBlockPos>,
    /// What it had of its gauges then. One that is not named keeps its row.
    pub gauges: Vec<StoredGauge>,
    /// The players it trusts, each once: all of them, one that is not there is forgotten.
    pub trusts: Vec<StoredTrust>,
    /// What lasted on it at `saved`, each once, in the order of their names: all of them.
    pub statuses: Vec<StoredStatus>,
    /// The number its colours and its size are drawn from, if it has it from a parent.
    pub coat: Option<u8>,
    /// What it has from its parents, each once, in the order of their names. They never change: only its first row
    /// writes them.
    pub traits: Vec<StoredTrait>,
    /// What mods keep on it, as the server writes it: whole, `None` for nothing.
    pub data: Option<Vec<u8>>,
}

/// One change of a tick: the creature `key` is so at the end of it, in `chunk`; `None`: it is no more.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct CreatureWrite {
    pub key: CreatureKey,
    /// The chunks its row was in since the last one that is committed: what a load reads there is old until
    /// this is. For the server alone: the database finds the row by its number.
    pub from: Vec<ChunkKey>,
    pub now: Option<(ChunkKey, CreatureRecord)>,
}

/// The piece of land that begins at the chunk column `piece` was given what the file `spawn` says.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct LandGiven {
    /// `pack:name`.
    pub spawn: String,
    pub piece: ColumnKey,
}

/// The most that a region lacks of what one file brings, in thousandths, and the most of them that no other took the
/// place of.
pub const MAX_LACK: i32 = 1_000_000;
pub const MAX_GONE: u16 = 1000;

/// How many are missing, in the region that begins at the chunk column `region`, of those that the file `spawn` says
/// live there.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LandLack {
    /// `pack:name`.
    pub spawn: String,
    pub region: ColumnKey,
    /// In thousandths of one, to [`MAX_LACK`].
    pub lack: i32,
    /// How many of those that died no other has taken the place of yet, to [`MAX_GONE`]. With neither, its row goes.
    pub gone: u16,
    /// The world's clock when it was so.
    pub since: u64,
}

/// What a load reads of the creatures of a chunk.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct StoredCreatures {
    /// In the order of their numbers.
    pub creatures: Vec<(CreatureKey, CreatureRecord)>,
    /// Rows this build cannot read, or past [`MAX_CHUNK_CREATURES`]: they stay as they are.
    pub left: usize,
}

/// What the server knows of the creatures before any chunk is loaded.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct CreatureIndex {
    /// The chunks that have some, each once.
    pub chunks: Vec<ChunkKey>,
    /// The highest number ever given, 0 for none.
    pub last: i64,
    pub given: Vec<LandGiven>,
    pub lacks: Vec<LandLack>,
}

impl CreatureWrite {
    /// Why no server means this, if so.
    pub(crate) fn fault(&self) -> Option<&'static str> {
        let (_, record) = self.now.as_ref()?;
        if !valid_name(&record.kind, MAX_CREATURE_NAME_LEN) {
            Some("a kind that has no name")
        } else if record.gauges.len() > MAX_CREATURE_SAVED_GAUGES {
            Some("too many gauges")
        } else if !record.gauges.iter().all(StoredGauge::valid) {
            Some("a gauge that is none")
        } else if record.trusts.len() > MAX_CREATURE_TRUSTS {
            Some("too many players trusted")
        } else if !record.trusts.iter().all(StoredTrust::valid) {
            Some("a trust that is none")
        } else if record.statuses.len() > MAX_CREATURE_SAVED_STATUSES {
            Some("too many statuses")
        } else if !record.statuses.iter().all(StoredStatus::valid) {
            Some("a status that is none")
        } else if record.traits.len() > MAX_CREATURE_TRAITS {
            Some("too many traits")
        } else if !record.traits.iter().all(StoredTrait::valid) {
            Some("a trait that is none")
        } else if record
            .data
            .as_ref()
            .is_some_and(|data| data.len() > MAX_CREATURE_DATA_LEN)
        {
            Some("too much data")
        } else {
            None
        }
    }
}

impl LandGiven {
    pub(crate) fn is_valid(&self) -> bool {
        valid_name(&self.spawn, MAX_CREATURE_NAME_LEN)
    }

    /// A row read back, untrusted.
    pub(crate) fn from_db(spawn: Option<String>, piece: i64) -> Result<Self, DbError> {
        let piece = ColumnKey::from_db("creature_land", piece)?;
        (spawn.map(|spawn| Self { spawn, piece }))
            .filter(Self::is_valid)
            .ok_or_else(|| DbError::corrupt("creature_land", "a name that is none".to_owned()))
    }
}

impl LandLack {
    pub(crate) fn is_valid(&self) -> bool {
        valid_name(&self.spawn, MAX_CREATURE_NAME_LEN)
            && (0..=MAX_LACK).contains(&self.lack)
            && self.gone <= MAX_GONE
    }

    /// A row read back, untrusted.
    pub(crate) fn from_db(
        (spawn, region, lack, gone, since): (Option<String>, i64, i64, i64, i64),
    ) -> Result<Self, DbError> {
        let region = ColumnKey::from_db("creature_lack", region)?;
        let read = |spawn| {
            Some(Self {
                spawn,
                region,
                lack: i32::try_from(lack).ok()?,
                gone: u16::try_from(gone).ok()?,
                since: u64::try_from(since).ok()?,
            })
        };
        (spawn.and_then(read))
            .filter(Self::is_valid)
            .ok_or_else(|| DbError::corrupt("creature_lack", "a row that is none".to_owned()))
    }
}

/// Three columns that are all there, or none.
type PlaceRow = (Option<i64>, Option<i64>, Option<i64>);

/// A row of `creature`: its number, kind, `x`, `y`, `z`, `yaw`, `born`, `saved`, `mother`, `became`, its home, its data, its coat and `sooner`.
pub(crate) type CreatureRow = (
    i64,
    Option<String>,
    i64,
    i64,
    i64,
    i64,
    i64,
    i64,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<Vec<u8>>,
    Option<i64>,
    i64,
);

/// A stored creature without its gauges, untrusted: `None` past what the table's `CHECK`s allow.
pub(crate) fn creature_from_db(
    (
        key,
        kind,
        x,
        y,
        z,
        yaw,
        born,
        saved,
        mother,
        became,
        home_x,
        home_y,
        home_z,
        data,
        coat,
        sooner,
    ): CreatureRow,
) -> Option<(CreatureKey, CreatureRecord)> {
    let axis = |value: i64| i32::try_from(value).ok();
    // Its row stays as it is rather than lose what a mod keeps.
    if (data.as_ref()).is_some_and(|data| data.len() > MAX_CREATURE_DATA_LEN) {
        return None;
    }
    let record = CreatureRecord {
        kind: kind.filter(|kind| valid_name(kind, MAX_CREATURE_NAME_LEN))?,
        at: SubBlockPos::new(axis(x)?, axis(y)?, axis(z)?),
        yaw: u16::try_from(yaw).ok()?,
        born: u64::try_from(born).ok()?,
        saved: u64::try_from(saved).ok()?,
        // One that is no number is nobody.
        mother: mother.and_then(CreatureKey::new),
        became: u64::try_from(became.unwrap_or(born)).ok()?,
        sooner: u64::try_from(sooner).ok()?,
        // One that is no place is none: it makes another.
        home: place_from_db((home_x, home_y, home_z)),
        gauges: Vec::new(),
        trusts: Vec::new(),
        statuses: Vec::new(),
        // One that is none is drawn from its number.
        coat: coat.and_then(|coat| u8::try_from(coat).ok()),
        traits: Vec::new(),
        data,
    };
    Some((CreatureKey::new(key)?, record))
}

fn place_from_db((x, y, z): PlaceRow) -> Option<SubBlockPos> {
    let axis = |value: Option<i64>| i32::try_from(value?).ok();
    Some(SubBlockPos::new(axis(x)?, axis(y)?, axis(z)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_no_server_writes_is_none() {
        let row = |key, kind: &str, x, yaw, born| -> CreatureRow {
            (
                key,
                Some(kind.to_owned()),
                x,
                -1,
                2,
                yaw,
                born,
                9,
                None,
                None,
                None,
                None,
                None,
                None,
                Some(7),
                0,
            )
        };
        let mut too_soon = row(1, "ns:walker", 0, 0, 0);
        too_soon.15 = -1;
        assert!(creature_from_db(row(1, "ns:walker", -5, 65_535, 0)).is_some());
        for (at, refused) in [
            row(0, "ns:walker", 0, 0, 0),
            row(1, "Walker", 0, 0, 0),
            row(1, "", 0, 0, 0),
            row(1, "ns:walker", 1 << 31, 0, 0),
            row(1, "ns:walker", 0, 65_536, 0),
            row(1, "ns:walker", 0, 0, -1),
            (
                1, None, 0, 0, 0, 0, 0, 0, None, None, None, None, None, None, None, 0,
            ),
            too_soon,
        ]
        .into_iter()
        .enumerate()
        {
            // By its place: so many columns are not printed as a tuple.
            assert_eq!(creature_from_db(refused), None, "{at}");
        }
    }

    #[test]
    fn a_home_is_whole_or_none() {
        assert_eq!(
            place_from_db((Some(-5), Some(6), Some(7))),
            Some(SubBlockPos::new(-5, 6, 7))
        );
        for refused in [
            (None, None, None),
            (Some(1), None, Some(1)),
            (Some(1 << 31), Some(0), Some(0)),
        ] {
            assert_eq!(place_from_db(refused), None, "{refused:?}");
        }
    }

    #[test]
    fn a_trait_no_server_writes_is_none() {
        let read = |name: &str, value| StoredTrait::from_db(Some(name.to_owned()), value);
        assert!(read("calm_2", 1).is_some() && read(&"a".repeat(32), 100_000).is_some());
        let long = "a".repeat(33);
        for (name, value) in [
            ("", 1000),
            ("Calm", 1000),
            ("ns:calm", 1000),
            (long.as_str(), 1000),
            ("calm", 0),
            ("calm", 100_001),
            ("calm", 1 << 32),
        ] {
            assert_eq!(read(name, value), None, "{name} {value}");
        }
        assert_eq!(StoredTrait::from_db(None, 1000), None);
    }

    #[test]
    fn a_trust_no_server_writes_is_none() {
        assert!(StoredTrust::from_db((1, 1, 0)).is_some());
        assert!(StoredTrust::from_db((4_294_967_295, 100_000, 9)).is_some());
        for refused in [
            (0, 1, 0),
            (1 << 32, 1, 0),
            (1, 0, 0),
            (1, 100_001, 0),
            (1, 1, -1),
        ] {
            assert_eq!(StoredTrust::from_db(refused), None, "{refused:?}");
        }
    }
}

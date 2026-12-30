//! The lists that scripts fill and screens show (`docs/specs/screen-lists.md`): *sources*, each filled once for all who
//! look, who may see each, and what every player is still to be told of the one it looks at. Neither network nor
//! script here: a row is the bytes it is sent as, encoded once when it is set.
//!
//! **A player goes over a source in passes**, by the numbers of the rows, and is told of those changed since the pass
//! before began. The first pass is the loading. A pass follows the rows and not the changes, so it ends however fast
//! they change, and each row has its turn. A player costs a few numbers ([`Reading`]), never a queue.
//!
//! **A row's number is never used again**, by any source, while the server runs: a player who names a row by it means
//! that row or none, also after one of the same id was made in its place.

use std::collections::{BTreeMap, BTreeSet};

use bevy::prelude::Resource;
use game_protocol::PlayerId;

/// The most rows of a source.
pub(crate) const MAX_ROWS: usize = 5_000;
/// The most rows of the sources of a pack: one takes some hundred bytes of memory, however little it says.
pub(crate) const MAX_PACK_ROWS: usize = 100_000;
/// The most bytes of a row on the wire.
pub(crate) const MAX_ROW_BYTES: usize = 256;
/// The most bytes of the rows of a source, their ids included.
pub(crate) const MAX_SOURCE_BYTES: usize = 1024 * 1024;
/// The most bytes of the sources of a pack.
pub(crate) const MAX_PACK_BYTES: usize = 8 * 1024 * 1024;
/// The most rows that the scripts of a pack set and remove in a tick. A pack can count on it, so it is no setting; past it
/// the tick would be long, whoever looks. A source remembers as many removed rows, or as many as it has rows if that is
/// more: past them, to start again costs no more than to be told what went.
pub(crate) const MAX_CHANGES: usize = 1_000;
/// The most sources of a pack.
pub(crate) const MAX_SOURCES: usize = 1_024;
/// The most players a source is for, when it is not for everyone.
pub(crate) const MAX_AUDIENCE: usize = 1_024;
/// Bytes counted for a row beside its own: its number and its length, at most.
const ROW_OVERHEAD: usize = 12;
/// Bytes counted for a removed row: its number, at most.
const GONE_BYTES: usize = 10;
/// Changed rows up to which they are put in order; past that all the rows are gone through.
const FEW_CHANGES: usize = 128;

/// Who may see a source.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Audience {
    Everyone,
    Only(BTreeSet<PlayerId>),
}

/// The list of a screen that a source is for: the screen's number, and the list's place in it.
pub(crate) type ListOf = (u16, u8);

/// A source, by a number never used again while the server runs.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) struct SourceId(u64);

/// Why what a script asked of a source was not done: nothing of it was.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
pub(crate) enum Refused {
    #[error("no screen is open")]
    NoScreen,
    #[error("no such source")]
    NoSource,
    #[error("the source is for another list")]
    OtherList,
    #[error("the source is not for that player")]
    NotForThem,
    #[error("the source is for everyone")]
    ForEveryone,
    #[error("a source is for {MAX_AUDIENCE} players at most, or for everyone")]
    TooManyPlayers,
    #[error("a pack has {MAX_SOURCES} sources at most")]
    TooManySources,
    #[error("a source has {MAX_ROWS} rows at most")]
    TooManyRows,
    #[error("a pack sets and removes {MAX_CHANGES} rows at most in a tick")]
    TooManyChanges,
    #[error("a row takes {MAX_ROW_BYTES} bytes at most")]
    RowTooLarge,
    #[error("a row is there twice")]
    Twice,
    #[error("a source takes {MAX_SOURCE_BYTES} bytes at most")]
    SourceTooLarge,
    #[error("the sources of a pack take {MAX_PACK_BYTES} bytes at most")]
    PackTooLarge,
    #[error("the sources of a pack have {MAX_PACK_ROWS} rows at most")]
    TooManyInPack,
}

/// A row as a script sets it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct NewRow {
    pub id: String,
    /// Nobody may choose it.
    pub refused: bool,
    /// What it is sent as, its columns and why it is refused.
    pub body: Box<[u8]>,
}

impl NewRow {
    fn bytes(&self) -> usize {
        self.id.len() + self.body.len()
    }
}

#[derive(Clone, Debug)]
struct Row {
    is: NewRow,
    /// The change of the source that made it as it is.
    change: u64,
}

/// The rows of one list.
#[derive(Clone, Debug)]
struct Source {
    of: ListOf,
    audience: Audience,
    /// By number, which is their order.
    rows: BTreeMap<u64, Row>,
    numbers: BTreeMap<String, u64>,
    /// Each row by its last change.
    changes: BTreeMap<u64, u64>,
    /// The rows removed, by the change that did.
    gone: BTreeMap<u64, u64>,
    /// Up to this change, some removed rows are not remembered.
    forgotten: u64,
    /// The number of the last change; 0 before any.
    last: u64,
    bytes: usize,
}

/// How far a player was told of a source.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(crate) struct Reading {
    /// The rows changed after this one are to be told: the last change there was as the last whole pass began.
    since: u64,
    pass: Option<Pass>,
    /// The removed rows are told up to this change.
    gone: u64,
    /// The first pass has ended.
    loaded: bool,
}

/// A pass under way.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Pass {
    /// The last change as it began.
    began: u64,
    /// The rows up to this number are done.
    after: u64,
}

/// What a player is to be told of the list it looks at, in this order.
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub(crate) struct Told<'a> {
    /// It starts again from an empty list.
    pub anew: bool,
    pub gone: Vec<u64>,
    /// Rows by number, new or in place of the one of that number.
    pub rows: Vec<(u64, &'a [u8])>,
    /// The first pass ends with these.
    pub loaded: bool,
}

impl Told<'_> {
    fn is_empty(&self) -> bool {
        !self.anew && !self.loaded && self.gone.is_empty() && self.rows.is_empty()
    }
}

impl Source {
    fn sees(&self, player: PlayerId) -> bool {
        match &self.audience {
            Audience::Everyone => true,
            Audience::Only(players) => players.contains(&player),
        }
    }

    fn change(&mut self) -> u64 {
        self.last += 1;
        self.last
    }

    /// Where a player who opens it now starts: what was removed before is nothing to it.
    fn start(&self) -> Reading {
        Reading {
            gone: self.last,
            ..Reading::default()
        }
    }

    /// The numbers of the rows changed after `since`, among those after the row `after`, in order.
    fn changed(&self, since: u64, after: u64) -> Changed<'_> {
        let recent = || self.changes.range(since.saturating_add(1)..);
        let rest = || self.rows.range(after.saturating_add(1)..);
        if recent().take(FEW_CHANGES + 1).count() > FEW_CHANGES {
            return Changed::Many(rest(), since);
        }
        let mut few: Vec<u64> = recent().map(|(_, &row)| row).collect();
        few.retain(|&row| row > after);
        few.sort_unstable();
        Changed::Few(few.into_iter(), &self.rows)
    }

    /// What `reading` is to be told next, within `room` bytes, which what is told is taken from.
    fn tell(&self, reading: &mut Reading, room: &mut usize) -> Told<'_> {
        let mut told = Told::default();
        if reading.gone < self.forgotten {
            *reading = self.start();
            told.anew = true;
        }
        if reading.loaded && reading.since == self.last && reading.pass.is_none() {
            return told;
        }
        for (&change, &row) in self.gone.range(reading.gone.saturating_add(1)..) {
            let Some(left) = room.checked_sub(GONE_BYTES) else {
                return told;
            };
            *room = left;
            told.gone.push(row);
            reading.gone = change;
        }
        reading.gone = self.last;
        let mut pass = reading.pass.unwrap_or(Pass {
            began: self.last,
            after: 0,
        });
        for (number, row) in self.changed(reading.since, pass.after) {
            let Some(left) = room.checked_sub(row.is.body.len() + ROW_OVERHEAD) else {
                reading.pass = Some(pass);
                return told;
            };
            *room = left;
            told.rows.push((number, row.is.body.as_ref()));
            pass.after = number;
        }
        told.loaded = !reading.loaded;
        *reading = Reading {
            since: pass.began,
            pass: None,
            gone: reading.gone,
            loaded: true,
        };
        told
    }

    /// Whether who is as far as `reading` was told of a row as it is since the change `change`.
    fn was_told(reading: &Reading, number: u64, change: u64) -> bool {
        let in_pass = |pass: Pass| number <= pass.after && change <= pass.began;
        (reading.loaded && change <= reading.since) || reading.pass.is_some_and(in_pass)
    }

    fn remove(&mut self, id: &str) {
        let Some(number) = self.numbers.remove(id) else {
            return;
        };
        if let Some(row) = self.rows.remove(&number) {
            self.bytes = self.bytes.saturating_sub(row.is.bytes());
            self.changes.remove(&row.change);
        }
        let change = self.change();
        self.gone.insert(change, number);
        let remembered = self.rows.len().max(MAX_CHANGES);
        while self.gone.len() > remembered
            && let Some((forgotten, _)) = self.gone.pop_first()
        {
            self.forgotten = forgotten;
        }
    }
}

/// The changed rows of a source, in the order of their numbers.
enum Changed<'a> {
    Few(std::vec::IntoIter<u64>, &'a BTreeMap<u64, Row>),
    /// All the rows left, of which those changed after that.
    Many(std::collections::btree_map::Range<'a, u64, Row>, u64),
}

impl<'a> Iterator for Changed<'a> {
    type Item = (u64, &'a Row);

    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Few(numbers, rows) => {
                numbers.find_map(|number| Some((number, rows.get(&number)?)))
            }
            Self::Many(rows, since) => rows
                .find(|(_, row)| row.change > *since)
                .map(|(&number, row)| (number, row)),
        }
    }
}

/// What a player looks at: the list of its open screen, and how far it was told of it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Looking {
    player: PlayerId,
    /// None once the source is gone, or no longer for that player.
    source: Option<SourceId>,
    reading: Reading,
}

impl Looking {
    /// Whether both look at the same source, and not at one that was gone when its list was last told of.
    pub fn same_source(&self, other: &Self) -> bool {
        self.source.is_some() && self.source == other.source
    }
}

/// What the sources of a pack come to.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
struct Held {
    rows: usize,
    bytes: usize,
}

impl Held {
    fn less(self, rows: usize, bytes: usize) -> Self {
        Self {
            rows: self.rows.saturating_sub(rows),
            bytes: self.bytes.saturating_sub(bytes),
        }
    }
}

/// Every source, of all packs.
#[derive(Resource, Clone, Default, Debug)]
pub(crate) struct Lists {
    sources: BTreeMap<SourceId, Source>,
    /// Those of each pack, by name.
    named: BTreeMap<String, BTreeMap<String, SourceId>>,
    /// What each pack's come to.
    held: BTreeMap<String, Held>,
    /// The rows each pack set and removed in this tick.
    changes: BTreeMap<String, usize>,
    /// The last number given to a row, then to a source.
    last_row: u64,
    last_source: u64,
    /// Whose turn it is to be told of changes, then to load: places among those who look.
    turns: [usize; 2],
}

impl Lists {
    fn id(&self, pack: &str, name: &str) -> Result<SourceId, Refused> {
        let found = self.named.get(pack).and_then(|named| named.get(name));
        found.copied().ok_or(Refused::NoSource)
    }

    /// The list of a screen that the source of that name is for.
    pub fn of(&self, (pack, name): (&str, &str)) -> Result<ListOf, Refused> {
        let source = self.sources.get(&self.id(pack, name)?);
        source.map(|source| source.of).ok_or(Refused::NoSource)
    }

    fn source(&mut self, pack: &str, name: &str) -> Result<&mut Source, Refused> {
        let id = self.id(pack, name)?;
        self.sources.get_mut(&id).ok_or(Refused::NoSource)
    }

    /// An empty source; one of that name is dropped first.
    pub fn create(
        &mut self,
        (pack, name): (&str, &str),
        of: ListOf,
        audience: Audience,
    ) -> Result<(), Refused> {
        if matches!(&audience, Audience::Only(players) if players.len() > MAX_AUDIENCE) {
            return Err(Refused::TooManyPlayers);
        }
        let held = self.named.get(pack);
        if held.is_some_and(|held| held.len() >= MAX_SOURCES && !held.contains_key(name)) {
            return Err(Refused::TooManySources);
        }
        self.drop_source(pack, name);
        self.last_source += 1;
        let id = SourceId(self.last_source);
        let source = Source {
            of,
            audience,
            rows: BTreeMap::new(),
            numbers: BTreeMap::new(),
            changes: BTreeMap::new(),
            gone: BTreeMap::new(),
            forgotten: 0,
            last: 0,
            bytes: 0,
        };
        self.sources.insert(id, source);
        let named = self.named.entry(pack.to_owned()).or_default();
        named.insert(name.to_owned(), id);
        Ok(())
    }

    /// Whether there was one of that name.
    pub fn drop_source(&mut self, pack: &str, name: &str) -> bool {
        let id = (self.named.get_mut(pack)).and_then(|named| named.remove(name));
        let source = id.and_then(|id| self.sources.remove(&id));
        if let (Some(source), Some(held)) = (&source, self.held.get_mut(pack)) {
            *held = held.less(source.rows.len(), source.bytes);
        }
        source.is_some()
    }

    /// Drops every source of a pack.
    pub fn drop_pack(&mut self, pack: &str) {
        for id in self.named.remove(pack).unwrap_or_default().values() {
            self.sources.remove(id);
        }
        self.held.remove(pack);
        // Its scripts are read again: they fill their sources in this same tick.
        self.changes.remove(pack);
    }

    /// What the changes of a pack in this tick come to with `more`.
    fn with_changes(&self, pack: &str, more: usize) -> Result<usize, Refused> {
        let before = self.changes.get(pack).copied().unwrap_or_default();
        let changes = before.saturating_add(more);
        (changes <= MAX_CHANGES)
            .then_some(changes)
            .ok_or(Refused::TooManyChanges)
    }

    /// Whether a pack may still change `rows` rows in this tick: to be asked before they are read and written.
    pub fn may_change(&self, pack: &str, rows: usize) -> Result<(), Refused> {
        self.with_changes(pack, rows).map(|_| ())
    }

    /// Has a source that is not for everyone be for `player` too, or no more.
    pub fn allow(
        &mut self,
        (pack, name): (&str, &str),
        player: PlayerId,
        sees: bool,
    ) -> Result<(), Refused> {
        let Audience::Only(players) = &mut self.source(pack, name)?.audience else {
            return Err(Refused::ForEveryone);
        };
        if !sees {
            players.remove(&player);
        } else if players.len() >= MAX_AUDIENCE && !players.contains(&player) {
            return Err(Refused::TooManyPlayers);
        } else {
            players.insert(player);
        }
        Ok(())
    }

    /// Adds `rows`, or puts them in place of those of the same id: all of them, or none. One set as it was already is
    /// no change.
    pub fn set(&mut self, (pack, name): (&str, &str), rows: Vec<NewRow>) -> Result<(), Refused> {
        let changes = self.with_changes(pack, rows.len())?;
        let in_pack = self.held.get(pack).copied().unwrap_or_default();
        let mut last_row = self.last_row;
        let source = self.source(pack, name)?;
        let (mut added, mut taken, mut freed) = (0_usize, 0_usize, 0_usize);
        let mut ids = BTreeSet::new();
        for row in &rows {
            if row.body.len() > MAX_ROW_BYTES {
                return Err(Refused::RowTooLarge);
            }
            if !ids.insert(row.id.as_str()) {
                return Err(Refused::Twice);
            }
            taken = taken.saturating_add(row.bytes());
            let held = source.numbers.get(&row.id);
            match held.and_then(|number| source.rows.get(number)) {
                Some(held) => freed = freed.saturating_add(held.is.bytes()),
                None => added += 1,
            }
        }
        if source.rows.len().saturating_add(added) > MAX_ROWS {
            return Err(Refused::TooManyRows);
        }
        let bytes = source.bytes.saturating_add(taken).saturating_sub(freed);
        if bytes > MAX_SOURCE_BYTES {
            return Err(Refused::SourceTooLarge);
        }
        let in_pack = Held {
            rows: in_pack.rows.saturating_add(added),
            bytes: in_pack.bytes.saturating_add(taken).saturating_sub(freed),
        };
        if in_pack.bytes > MAX_PACK_BYTES {
            return Err(Refused::PackTooLarge);
        }
        if in_pack.rows > MAX_PACK_ROWS {
            return Err(Refused::TooManyInPack);
        }
        for row in rows {
            let number = source.numbers.get(&row.id).copied().unwrap_or_else(|| {
                last_row += 1;
                source.numbers.insert(row.id.clone(), last_row);
                last_row
            });
            if let Some(held) = source.rows.get(&number) {
                if held.is == row {
                    continue;
                }
                source.changes.remove(&held.change);
            }
            let change = source.change();
            source.changes.insert(change, number);
            source.rows.insert(number, Row { is: row, change });
        }
        source.bytes = bytes;
        self.last_row = last_row;
        self.held.insert(pack.to_owned(), in_pack);
        self.changes.insert(pack.to_owned(), changes);
        Ok(())
    }

    /// Removes the rows of these ids; those there are not are nothing.
    pub fn remove<'a>(
        &mut self,
        (pack, name): (&str, &str),
        ids: impl IntoIterator<Item = &'a str, IntoIter: ExactSizeIterator>,
    ) -> Result<(), Refused> {
        let ids = ids.into_iter();
        let changes = self.with_changes(pack, ids.len())?;
        let source = self.source(pack, name)?;
        let before = (source.rows.len(), source.bytes);
        for id in ids {
            source.remove(id);
        }
        let rows = before.0.saturating_sub(source.rows.len());
        let freed = before.1.saturating_sub(source.bytes);
        if let Some(held) = self.held.get_mut(pack) {
            *held = held.less(rows, freed);
        }
        self.changes.insert(pack.to_owned(), changes);
        Ok(())
    }

    /// Shows a source to `player`, in the list `of` of its open screen, from its first row.
    pub fn show(
        &self,
        (pack, name): (&str, &str),
        of: ListOf,
        player: PlayerId,
    ) -> Result<Looking, Refused> {
        let id = self.id(pack, name)?;
        let source = self.sources.get(&id).ok_or(Refused::NoSource)?;
        if source.of != of {
            return Err(Refused::OtherList);
        }
        if !source.sees(player) {
            return Err(Refused::NotForThem);
        }
        Ok(Looking {
            player,
            source: Some(id),
            reading: source.start(),
        })
    }

    /// The source that `looking` still looks at.
    fn looked_at(&self, looking: &Looking) -> Option<&Source> {
        let source = self.sources.get(&looking.source?)?;
        source.sees(looking.player).then_some(source)
    }

    /// The id of the row `number` of the list looked at; `None` for one that is not there, any more or at all.
    pub fn row(&self, looking: &Looking, number: u64) -> Option<&str> {
        let row = self.looked_at(looking)?.rows.get(&number)?;
        Some(&row.is.id)
    }

    /// The number of the row of that id, in the list looked at.
    pub fn number(&self, looking: &Looking, id: &str) -> Option<u64> {
        self.looked_at(looking)?.numbers.get(id).copied()
    }

    /// Whether the row `number` may be chosen by who looks.
    pub fn may_choose(&self, looking: &Looking, number: u64) -> bool {
        let row = (self.looked_at(looking)).and_then(|source| source.rows.get(&number));
        row.is_some_and(|row| !row.is.refused)
    }

    /// What an offer of the row `number` stands for: another number as soon as the row reads otherwise. `None` when
    /// there is nothing to agree to: it is not there, refused, or the player was not yet told how it reads now.
    pub fn stands(&self, looking: &Looking, number: u64) -> Option<u64> {
        let row = self.looked_at(looking)?.rows.get(&number)?;
        let told = Source::was_told(&looking.reading, number, row.change);
        (told && !row.is.refused).then_some(row.change)
    }

    /// Gives `tell` what each of those who look is to be told in this tick, by its place in `looking`, where it comes with
    /// the bytes it may be sent. All of them are sent `bytes` at most: three quarters for what changed, the rest and what
    /// is left of them for the loadings, each in turn from one tick to the next.
    ///
    /// To be called once at each tick, also when nobody looks: the packs may then change rows again.
    pub fn deliver(
        &mut self,
        looking: &mut [(usize, &mut Looking)],
        bytes: usize,
        mut tell: impl FnMut(usize, Told<'_>),
    ) {
        self.changes.clear();
        let count = looking.len();
        let mut turns = self.turns;
        let mut left = bytes;
        // Decided before anything is told: who ends its loading in this tick is not served twice.
        let loading: Vec<bool> = looking.iter().map(|(_, one)| !one.reading.loaded).collect();
        for (loads, turn) in [false, true].into_iter().zip(&mut turns) {
            let kept = if loads { 0 } else { bytes / 4 };
            let mut waits = None;
            for step in 0..count {
                let at = (*turn % count + step) % count;
                let (Some((most, one)), Some(&is_loading)) = (looking.get_mut(at), loading.get(at))
                else {
                    continue;
                };
                if is_loading != loads || one.source.is_none() {
                    continue;
                }
                let Some(source) = self.looked_at(one) else {
                    one.source = None;
                    let told = Told {
                        anew: true,
                        loaded: true,
                        ..Told::default()
                    };
                    tell(at, told);
                    continue;
                };
                let room = (*most).min(left.saturating_sub(kept));
                let mut unused = room;
                let told = source.tell(&mut one.reading, &mut unused);
                left = left.saturating_sub(room - unused);
                // Cut short by the others, not by its own share: it is first the next time.
                let full = one.reading.pass.is_some() || one.reading.gone < source.last;
                if full && room < *most && waits.is_none() {
                    waits = Some(at);
                }
                if !told.is_empty() {
                    tell(at, told);
                }
            }
            *turn = waits.unwrap_or(*turn);
        }
        self.turns = turns;
    }
}

#[cfg(test)]
mod tests;

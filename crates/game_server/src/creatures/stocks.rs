//! How many of those that a file of `world/spawns/` brings live in each region of land (its `population`, ADR 0105).
//!
//! A region is counted only once one died there: what it lacks since then, and how many of the dead no other took the place
//! of. Time makes the lack smaller by the world's clock, worked out as it is asked: a region costs nothing while nobody is
//! there, and nothing goes through them all (INV-30).

use std::collections::{BTreeMap, BTreeSet};

use game_content::creatures::SpawnPopulation;
use game_persistence::{ColumnKey, LandLack, RealmId};
use game_sim::TICK_HZ;
use game_voxel::{BlockPos, CHUNK_SIZE};

use super::mind::Draws;
use super::spawns::{Spawn, Spawns};
use super::{Creatures, KindId};
use crate::world::BlockBiomes;

/// One of them, in thousandths.
const ONE: i32 = 1000;
/// From how many regions beside an empty one, itself empty since, those that come over may have come.
const FROM_FAR: u8 = 3;

/// A `population`, in the units of the world.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Population {
    /// In thousandths, one at least.
    most: i32,
    /// The ticks until there is one more, and until one comes from beside.
    back: u64,
    from_beside: Option<u64>,
    /// How many chunks a side a region has.
    side: i32,
    /// Whether they stay: each that died then has a place to be taken.
    stay: bool,
}

/// What a region lacks at the time `since` of the world's clock.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
struct Lack {
    /// In thousandths of one.
    lack: i32,
    /// How many of those that died no other took the place of yet.
    gone: u16,
    since: u64,
}

/// What the regions lack of what each file brings; one that is not there lacks nothing.
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub(super) struct Lacks {
    of: BTreeMap<String, BTreeMap<ColumnKey, Lack>>,
    /// Those that are not recorded as they are now.
    changed: BTreeSet<(String, ColumnKey)>,
}

/// How a region is, for who asks.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct RegionStock {
    /// How many live there, and would if none had died.
    pub live: f32,
    pub most: u16,
    /// How many are to come in the place of those that died.
    pub to_come: u16,
}

impl Population {
    pub fn new(says: SpawnPopulation, stay: bool) -> Self {
        // `as` saturates.
        let ticks = |s: f32| ((s * TICK_HZ as f32).round() as u64).max(1);
        Self {
            most: i32::from(says.most.max(1)) * ONE,
            back: ticks(says.back_s),
            from_beside: says.from_beside_s.map(ticks),
            side: (i32::from(says.region) / CHUNK_SIZE).max(1),
            stay,
        }
    }

    /// The region of the block `at` of `realm`: its first column of chunks.
    fn region(&self, realm: RealmId, at: BlockPos) -> Option<ColumnKey> {
        let chunk = at.chunk();
        let first = |along: i32| along.div_euclid(self.side) * self.side;
        ColumnKey::of(realm, first(chunk.x), first(chunk.z))
    }

    /// What is left of `was` at the time `now`; `beside`: whether some may come over from a region beside.
    fn left(&self, was: Lack, now: u64, beside: impl FnOnce() -> bool) -> i32 {
        let mut time = now.saturating_sub(was.since);
        let mut lack = was.lack.min(self.most);
        if lack == self.most {
            let first = self.from_beside.filter(|first| *first <= time);
            let Some(first) = first.filter(|_| beside()) else {
                return lack;
            };
            time -= first;
            lack -= ONE;
        }
        let back = time.saturating_mul(ONE.unsigned_abs().into()) / self.back;
        lack.saturating_sub(i32::try_from(back).unwrap_or(i32::MAX))
            .max(0)
    }
}

impl Lacks {
    pub fn stored(rows: Vec<LandLack>) -> Self {
        let mut all = Self::default();
        for LandLack {
            spawn,
            region,
            lack,
            gone,
            since,
        } in rows
        {
            let lack = Lack { lack, gone, since };
            all.of.entry(spawn).or_default().insert(region, lack);
        }
        all
    }

    fn get(&self, file: &str, region: ColumnKey) -> Option<Lack> {
        self.of.get(file)?.get(&region).copied()
    }

    /// What `region` lacks at the time `now` of what `file` brings.
    fn at(&self, (file, says): (&str, &Population), region: ColumnKey, now: u64) -> Lack {
        let Some(was) = self.get(file, region) else {
            return Lack::default();
        };
        let lack = says.left(was, now, || {
            self.comes_over((file, says), region, now, FROM_FAR)
        });
        // Where nothing changed, the time that went by still counts.
        let since = if lack == was.lack { was.since } else { now };
        Lack { lack, since, ..was }
    }

    /// Whether half of them live in one of the four regions beside `region`, or do again since some came there from up
    /// to `far` regions farther.
    fn comes_over(
        &self,
        (file, says): (&str, &Population),
        region: ColumnKey,
        now: u64,
        far: u8,
    ) -> bool {
        let side = says.side;
        let beside = [(side, 0), (-side, 0), (0, side), (0, -side)];
        (beside.into_iter())
            .filter_map(|(x, z)| ColumnKey::of(region.realm(), region.x() + x, region.z() + z))
            .any(|other| {
                self.get(file, other).is_none_or(|was| {
                    let from_farther =
                        || far > 0 && self.comes_over((file, says), other, now, far - 1);
                    says.left(was, now, from_farther) <= says.most / 2
                })
            })
    }

    /// `region` lacks so much from now on.
    fn put(&mut self, file: &str, region: ColumnKey, lack: Lack) {
        let of = self.of.entry(file.to_owned()).or_default();
        if (lack.lack, lack.gone) == (0, 0) {
            of.remove(&region);
        } else {
            of.insert(region, lack);
        }
        self.changed.insert((file.to_owned(), region));
    }

    /// Those that changed since the last call, as the database is to have them.
    pub fn take_changed(&mut self) -> Vec<LandLack> {
        let changed = std::mem::take(&mut self.changed);
        let row = |(spawn, region): (String, ColumnKey)| {
            let Lack { lack, gone, since } = self.get(&spawn, region).unwrap_or_default();
            LandLack {
                spawn,
                region,
                lack,
                gone,
                since,
            }
        };
        changed.into_iter().map(row).collect()
    }
}

/// The file that says how many of `kind` live where these biomes are: the first that holds there, or else the first of all,
/// since one may go and die beside where its own live. With `stays`, among those that bring ones that stay, or that leave.
fn counts(
    spawns: &Spawns,
    (kind, stays): (KindId, Option<bool>),
    biomes: BlockBiomes,
) -> Option<(&Spawn, &Population)> {
    let named =
        |rule: &&Spawn| rule.kind == kind || rule.with.iter().any(|(with, _)| *with == kind);
    let mut rules = (spawns.rules.iter().filter(named))
        .filter_map(|rule| Some((rule, rule.population.as_ref()?)))
        .filter(|(_, says)| stays.is_none_or(|stays| stays == says.stay));
    let holds = |(rule, _): &(&Spawn, &Population)| {
        let places = rule.place.biomes.as_ref();
        places.is_none_or(|places| places.has(biomes))
    };
    let first = rules.next()?;
    if holds(&first) {
        return Some(first);
    }
    Some(rules.find(holds).unwrap_or(first))
}

impl Creatures {
    /// One of `kind` died at `at`, whose biomes are these: its region has one fewer. `stays`: whether it was saved with the
    /// world.
    pub(super) fn is_missed(
        &mut self,
        ((kind, stays), at): ((KindId, bool), BlockPos),
        spawns: &Spawns,
        biomes: BlockBiomes,
    ) {
        let now = self.clock;
        let Some((rule, says)) = counts(spawns, (kind, Some(stays)), biomes) else {
            return;
        };
        let Some(region) = says.region(self.kept.realm, at) else {
            return;
        };
        let lacks = &mut self.kept.lacks;
        let was = lacks.at((&rule.name, says), region, now);
        let most = u16::try_from(says.most / ONE).unwrap_or(u16::MAX);
        let more = u16::from(says.stay);
        let lack = Lack {
            lack: was.lack.saturating_add(ONE).min(says.most),
            gone: was.gone.saturating_add(more).min(most),
            // There were more than its file says: they do not have the first to come wait longer.
            since: if was.lack >= says.most {
                was.since
            } else {
                now
            },
        };
        lacks.put(&rule.name, region, lack);
    }

    /// The region of `at` that `rule` counts in, if it does.
    pub(super) fn region_of(&self, rule: &Spawn, at: BlockPos) -> Option<ColumnKey> {
        rule.population.as_ref()?.region(self.kept.realm, at)
    }

    /// How many of those of `rule` may come in `region` now: in the place of those that died for those that stay; as many
    /// as there are, or none, the more often the fewer live there, for the others.
    pub(super) fn may_come(&mut self, rule: &Spawn, region: ColumnKey, draws: &mut Draws) -> usize {
        let Some(says) = &rule.population else {
            return usize::MAX;
        };
        let lacks = &mut self.kept.lacks;
        let lack = lacks.at((&rule.name, says), region, self.clock);
        if (lack.lack, lack.gone) == (0, 0) && lacks.get(&rule.name, region).is_some() {
            // Whole again: its row goes.
            lacks.put(&rule.name, region, lack);
        }
        if says.stay {
            return usize::from(lack.to_come());
        }
        let left = 1.0 - lack.lack as f32 / says.most as f32;
        // No draw where none is missing: the others stay the same.
        if lack.lack == 0 || draws.share() < left {
            usize::MAX
        } else {
            0
        }
    }

    /// `count` of those of `rule` came in `region`, in the place of as many that died.
    pub(super) fn took_places(&mut self, rule: &Spawn, region: ColumnKey, count: usize) {
        let Some(says) = rule.population.as_ref().filter(|says| says.stay) else {
            return;
        };
        let lacks = &mut self.kept.lacks;
        let mut lack = lacks.at((&rule.name, says), region, self.clock);
        lack.gone = (lack.gone).saturating_sub(u16::try_from(count).unwrap_or(u16::MAX));
        lacks.put(&rule.name, region, lack);
    }

    /// How the region of `at` is for `kind`, by the first file that counts it there; with `missing`, once so many are.
    pub(crate) fn region_stock(
        &mut self,
        (kind, at): (KindId, BlockPos),
        spawns: &Spawns,
        biomes: BlockBiomes,
        missing: Option<u16>,
    ) -> Option<RegionStock> {
        let now = self.clock;
        let (rule, says) = counts(spawns, (kind, None), biomes)?;
        let region = says.region(self.kept.realm, at)?;
        let most = u16::try_from(says.most / ONE).unwrap_or(u16::MAX);
        let lacks = &mut self.kept.lacks;
        if let Some(missing) = missing {
            let missing = missing.min(most);
            let lack = Lack {
                lack: i32::from(missing) * ONE,
                gone: if says.stay { missing } else { 0 },
                since: now,
            };
            lacks.put(&rule.name, region, lack);
        }
        let lack = lacks.at((&rule.name, says), region, now);
        Some(RegionStock {
            live: (says.most - lack.lack) as f32 / ONE as f32,
            most,
            to_come: lack.to_come(),
        })
    }
}

impl Lack {
    /// How many are to come in the place of those that died: those that time made up for.
    fn to_come(self) -> u16 {
        let missing = u16::try_from((self.lack + ONE - 1) / ONE).unwrap_or(u16::MAX);
        self.gone.saturating_sub(missing)
    }
}

#[cfg(test)]
mod tests;

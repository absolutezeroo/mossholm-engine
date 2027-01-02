//! The areas mods protect (ADR 0050): inside one, only the players it lists may break or place,
//! and use what is there unless the area says anyone may. The server keeps and applies them,
//! not the script that asked for them: a script that fails opens nothing.
//!
//! It judges what players ask alone, by the cell their edit changes: what the world does on its
//! own (a fall, a flow, a push) and what a script sets are not asked of it; but a block outside one that
//! nobody may use neither takes from its containers nor puts into them (ADR 0095). One that is harmless also
//! keeps every harm from whoever stands in it (ADR 0086), listed or not: a command alone harms there.
//! [`SafeSpawn`] does that alone around the spawn point, by the server's settings.

use std::collections::BTreeMap;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_persistence::{ModSpace, RealmId};
use game_protocol::PlayerId;
use game_voxel::{BlockPos, SubBlockPos};

use crate::realm::{MainState as _, Realms, begins_from};
use crate::world::SpawnPoint;

/// The players one area lists, at most.
pub(crate) const MAX_ALLOWED: usize = 64;
/// The first byte of a saved area: what it means never changes. One of another realm than the main one has its number after
/// the two first bytes.
const FORMAT: u8 = 1;
const FORMAT_IN_REALM: u8 = ModSpace::AREA_IN_REALM;
/// What the second byte of a saved area says, a bit each.
const USABLE: u8 = 1;
const HARMLESS: u8 = 1 << 1;
/// The bounds of `safe_spawn_blocks`.
pub(crate) const SAFE_SPAWN_RANGE: std::ops::RangeInclusive<i32> = 0..=1024;

/// A box of cells, its corners included.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Area {
    min: (i32, i32, i32),
    max: (i32, i32, i32),
    /// Who may act inside, by number.
    allowed: Vec<u32>,
    /// Whether anyone may use what is there: what opens or is pressed.
    usable: bool,
    /// Whether nothing harms who is inside.
    harmless: bool,
}

/// What an area lets be, beside who may act in it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct AreaRules {
    /// Anyone may use what is there: what opens or is pressed.
    pub usable: bool,
    /// Nothing harms who is inside.
    pub harmless: bool,
}

impl Area {
    /// The box between two cells, given in any order. Past [`MAX_ALLOWED`], nobody more is
    /// listed.
    pub(crate) fn new(
        first: BlockPos,
        second: BlockPos,
        allowed: &[u32],
        AreaRules { usable, harmless }: AreaRules,
    ) -> Self {
        Self {
            min: (
                first.x.min(second.x),
                first.y.min(second.y),
                first.z.min(second.z),
            ),
            max: (
                first.x.max(second.x),
                first.y.max(second.y),
                first.z.max(second.z),
            ),
            allowed: allowed.iter().copied().take(MAX_ALLOWED).collect(),
            usable,
            harmless,
        }
    }

    fn holds(&self, at: BlockPos) -> bool {
        (self.min.0..=self.max.0).contains(&at.x)
            && (self.min.1..=self.max.1).contains(&at.y)
            && (self.min.2..=self.max.2).contains(&at.z)
    }

    /// Whether a block at `from` may use the container at `to` by itself, for all this area says.
    fn lets_through(&self, from: BlockPos, to: BlockPos) -> bool {
        self.usable || self.lets_flow(from, to)
    }

    /// Whether a block at `from` may change the fluid of the cell `to` by itself, for all this area says.
    fn lets_flow(&self, from: BlockPos, to: BlockPos) -> bool {
        !self.holds(to) || self.holds(from)
    }

    /// Whether it holds a cell at most `reach` blocks from `at` along each axis.
    fn is_near(&self, at: BlockPos, reach: i32) -> bool {
        [
            (self.min.0, at.x, self.max.0),
            (self.min.1, at.y, self.max.1),
            (self.min.2, at.z, self.max.2),
        ]
        .into_iter()
        .all(|(min, at, max)| min <= at.saturating_add(reach) && max >= at.saturating_sub(reach))
    }

    /// As it is saved, `realm` being the one it is in.
    pub(crate) fn encode(&self, realm: RealmId) -> Vec<u8> {
        let says = |what: bool, bit: u8| if what { bit } else { 0 };
        let rules = says(self.usable, USABLE) | says(self.harmless, HARMLESS);
        let mut saved = if realm.is_main() {
            vec![FORMAT, rules]
        } else {
            let [a, b, c, d] = realm.get().to_le_bytes();
            vec![FORMAT_IN_REALM, rules, a, b, c, d]
        };
        let (min, max) = (self.min, self.max);
        for side in [min.0, min.1, min.2, max.0, max.1, max.2] {
            saved.extend_from_slice(&side.to_le_bytes());
        }
        for player in &self.allowed {
            saved.extend_from_slice(&player.to_le_bytes());
        }
        saved
    }

    /// The realm it is in, and what it is.
    fn decode(saved: &[u8]) -> Option<(RealmId, Self)> {
        let (&[format, rules], rest) = saved.split_first_chunk::<2>()?;
        let (realm, rest) = match format {
            FORMAT => (RealmId::MAIN, rest),
            FORMAT_IN_REALM => {
                let (number, rest) = rest.split_first_chunk::<4>()?;
                let realm = RealmId::new(u32::from_le_bytes(*number))?;
                // It has one way to be written.
                (Some(realm).filter(|realm| !realm.is_main())?, rest)
            }
            _ => return None,
        };
        let (sides, players) = rest.split_first_chunk::<24>()?;
        let sides = sides.as_chunks::<4>().0;
        let side = |at: usize| sides.get(at).copied().map(i32::from_le_bytes);
        let (players, left) = players.as_chunks::<4>();
        if rules & !(USABLE | HARMLESS) != 0 || !left.is_empty() || players.len() > MAX_ALLOWED {
            return None;
        }
        let area = Self {
            min: (side(0)?, side(1)?, side(2)?),
            max: (side(3)?, side(4)?, side(5)?),
            allowed: players.iter().copied().map(u32::from_le_bytes).collect(),
            usable: rules & USABLE != 0,
            harmless: rules & HARMLESS != 0,
        };
        Some((realm, area))
    }
}

/// The protected areas of a realm, by pack and name.
#[derive(Component, Clone, Default)]
pub(crate) struct Areas(BTreeMap<(String, String), Area>);

impl Areas {
    /// Protects `area` under the name `name` of `pack`, in place of any there. `false`, with
    /// nothing changed, when the pack protects `limit` areas already.
    pub(crate) fn protect(&mut self, limit: usize, pack: &str, name: &str, area: Area) -> bool {
        let key = (pack.to_owned(), name.to_owned());
        let full = !self.0.contains_key(&key)
            && self.0.keys().filter(|(other, _)| other == pack).count() >= limit;
        if !full {
            self.0.insert(key, area);
        }
        !full
    }

    /// Whether there was an area of that name to release.
    pub(crate) fn release(&mut self, pack: &str, name: &str) -> bool {
        let key = (pack.to_owned(), name.to_owned());
        self.0.remove(&key).is_some()
    }

    /// How many `pack` protects, one of that `name` apart.
    fn others(&self, pack: &str, name: &str) -> usize {
        let other = |(of, named): &&(String, String)| of == pack && named != name;
        self.0.keys().filter(other).count()
    }

    /// Whether `player` may not act on the cell `at`: `using` what is there, else breaking or
    /// placing. Every area holding the cell must let it.
    pub(crate) fn forbids(&self, player: Option<PlayerId>, at: BlockPos, using: bool) -> bool {
        self.0.values().any(|area| {
            let listed = player.is_some_and(|player| area.allowed.contains(&player.get()));
            area.holds(at) && !listed && !(using && area.usable)
        })
    }

    /// Whether a block at `from` may take from the container at `to`, or put into it, by itself: not from
    /// outside an area whose containers not everybody may open.
    pub(crate) fn lets_through(&self, from: BlockPos, to: BlockPos) -> bool {
        self.0.values().all(|area| area.lets_through(from, to))
    }

    /// Whether a block at `from` may take a fluid away from the cell `to`, or put one there, by itself: not
    /// from outside an area.
    pub(crate) fn lets_flow(&self, from: BlockPos, to: BlockPos) -> bool {
        self.0.values().all(|area| area.lets_flow(from, to))
    }

    /// Those with a cell at most `reach` blocks from `at` along each axis, for who asks of many cells there.
    pub(crate) fn near(&self, at: BlockPos, reach: i32) -> NearAreas<'_> {
        let near = self.0.values().filter(|area| area.is_near(at, reach));
        NearAreas(near.collect())
    }

    /// Whether nothing harms a player whose feet are in the cell `at`.
    pub(crate) fn harmless(&self, at: BlockPos) -> bool {
        self.0.values().any(|area| area.harmless && area.holds(at))
    }
}

/// The areas of every realm, those that are not open included: each has its own again as it opens ([`begin_areas`]). A name is a
/// pack's whatever the realm.
#[derive(Resource, Default)]
pub(crate) struct AllAreas(BTreeMap<RealmId, Areas>);

impl AllAreas {
    /// Takes a saved area, at start-up. One that cannot be read is left out, and said so: the
    /// server still starts.
    pub(crate) fn restore(&mut self, pack: &str, name: &str, saved: &[u8]) {
        let Some((realm, area)) = Area::decode(saved) else {
            error!(pack, "a protected area cannot be read: it protects nothing");
            return;
        };
        let areas = &mut self.0.entry(realm).or_default().0;
        areas.insert((pack.to_owned(), name.to_owned()), area);
    }

    /// Nothing is left of `realm`: the writer took out what is kept of its areas with it.
    pub(crate) fn forget(&mut self, realm: RealmId) {
        self.0.remove(&realm);
    }
}

/// The server has `all` the areas, and each realm its own, from the moment it opens.
pub(crate) fn begin_areas(world: &mut World, all: AllAreas) {
    let of = |all: &AllAreas, realm| all.0.get(&realm).cloned().unwrap_or_default();
    world.insert_main(of(&all, RealmId::MAIN));
    world.insert_resource(all);
    begins_from::<Areas, AllAreas>(world, of);
}

/// What changes the areas, in the realm they are of and in what is kept of all.
#[derive(SystemParam)]
pub(crate) struct ChangesAreas<'w, 's> {
    all: ResMut<'w, AllAreas>,
    realms: Realms<'w, 's, &'static mut Areas>,
}

impl ChangesAreas<'_, '_> {
    /// The areas of `realm`, if it is open.
    pub(crate) fn of(&self, realm: RealmId) -> Option<&Areas> {
        self.realms.get(realm)
    }

    /// Protects `area` of `realm` under the name `name` of `pack`, in place of any of that name wherever it was. `false`, with
    /// nothing changed, when the pack protects `limit` areas already.
    pub(crate) fn protect(
        &mut self,
        limit: usize,
        realm: RealmId,
        (pack, name): (&str, &str),
        area: Area,
    ) -> bool {
        let elsewhere = (self.all.0.iter()).filter(|(of, _)| **of != realm);
        let elsewhere: usize = elsewhere.map(|(_, areas)| areas.others(pack, name)).sum();
        let room = limit.saturating_sub(elsewhere);
        let there = self.all.0.entry(realm).or_default();
        // One of that name that is elsewhere leaves its place to this one.
        if !there.protect(room, pack, name, area.clone()) {
            return false;
        }
        self.release_but(pack, name, Some(realm));
        if let Some(mut areas) = self.realms.get_mut(realm) {
            areas.protect(usize::MAX, pack, name, area);
        }
        true
    }

    /// Whether there was an area of that name to release.
    pub(crate) fn release(&mut self, pack: &str, name: &str) -> bool {
        self.release_but(pack, name, None)
    }

    /// Releases the area of that name, unless it is in `keeps`.
    fn release_but(&mut self, pack: &str, name: &str, keeps: Option<RealmId>) -> bool {
        let others = self.all.0.iter_mut().filter(|(of, _)| Some(**of) != keeps);
        let mut found = others.filter_map(|(of, areas)| areas.release(pack, name).then_some(*of));
        let Some(realm) = found.next() else {
            return false;
        };
        drop(found);
        if let Some(mut areas) = self.realms.get_mut(realm) {
            areas.release(pack, name);
        }
        true
    }
}

/// The protected areas around a place.
#[derive(Default)]
pub(crate) struct NearAreas<'a>(Vec<&'a Area>);

impl NearAreas<'_> {
    /// [`Areas::lets_through`].
    pub(crate) fn lets_through(&self, from: BlockPos, to: BlockPos) -> bool {
        self.0.iter().all(|area| area.lets_through(from, to))
    }

    /// [`Areas::lets_flow`].
    pub(crate) fn lets_flow(&self, from: BlockPos, to: BlockPos) -> bool {
        self.0.iter().all(|area| area.lets_flow(from, to))
    }
}

/// How far from the spawn point nothing harms a player, in blocks, each way; 0: nowhere
/// (`safe_spawn_blocks`).
#[derive(Resource, Clone, Copy, Default, Debug)]
pub(crate) struct SafeSpawn(pub i32);

impl SafeSpawn {
    /// Whether `at` is around the spawn point `spawn` of its realm: never in one without.
    pub(crate) fn is_around(self, spawn: Option<&SpawnPoint>, at: BlockPos) -> bool {
        spawn.is_some_and(|spawn| self.holds(spawn.0.block(), at))
    }

    fn holds(self, spawn: BlockPos, at: BlockPos) -> bool {
        let near = |one: i32, other: i32| one.abs_diff(other) <= self.0.unsigned_abs();
        self.0 > 0 && near(spawn.x, at.x) && near(spawn.y, at.y) && near(spawn.z, at.z)
    }
}

/// The place around the spawn point of each realm where nothing harms, by the server's settings.
#[derive(SystemParam)]
pub(crate) struct NearSpawn<'w, 's> {
    around: Option<Res<'w, SafeSpawn>>,
    spawns: Realms<'w, 's, Option<&'static SpawnPoint>>,
}

impl NearSpawn<'_, '_> {
    /// Whether `at` is in that of `realm`.
    pub fn holds(&self, realm: RealmId, at: BlockPos) -> bool {
        let spawn = self.spawns.get(realm).flatten();
        (self.around.as_ref()).is_some_and(|safe| safe.is_around(spawn, at))
    }
}

/// Where nothing harms a player.
#[derive(SystemParam)]
pub(crate) struct SafePlaces<'w, 's> {
    areas: Realms<'w, 's, Option<&'static Areas>>,
    near_spawn: NearSpawn<'w, 's>,
}

impl SafePlaces<'_, '_> {
    /// Those of `realm`.
    pub fn of(&self, realm: RealmId) -> SafeIn<'_> {
        let near_spawn = &self.near_spawn;
        SafeIn {
            areas: self.areas.get(realm).flatten(),
            around: near_spawn.around.as_deref().copied().unwrap_or_default(),
            spawn: near_spawn.spawns.get(realm).flatten(),
        }
    }
}

/// Where nothing harms a player in a realm.
#[derive(Clone, Copy)]
pub(crate) struct SafeIn<'a> {
    areas: Option<&'a Areas>,
    around: SafeSpawn,
    spawn: Option<&'a SpawnPoint>,
}

impl SafeIn<'_> {
    /// Whether nothing harms a player whose feet are at `feet`.
    pub fn hold(&self, feet: SubBlockPos) -> bool {
        let at = feet.block();
        self.around.is_around(self.spawn, at)
            || (self.areas).is_some_and(|areas| areas.harmless(at))
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce as _;

    use super::*;

    /// Asked of the areas around a place, the answer is the one all of them give.
    #[test]
    fn the_areas_around_a_place_answer_as_all_do() {
        let rules = AreaRules {
            usable: false,
            harmless: false,
        };
        let cell = |x| BlockPos::new(x, 0, 0);
        let mut areas = Areas::default();
        for (name, x) in [("beside", 4), ("far", 100)] {
            let area = Area::new(cell(x), cell(x + 2), &[], rules);
            assert!(areas.protect(10, "mossholm", name, area));
        }
        let near = areas.near(cell(0), 4);
        assert_eq!(near.0.len(), 1, "one of them touches the box");
        assert_eq!(areas.near(cell(0), 3).0.len(), 0);
        for (from, to) in [(3, 4), (4, 5), (4, 3), (0, 1)] {
            let (from, to) = (cell(from), cell(to));
            assert_eq!(near.lets_flow(from, to), areas.lets_flow(from, to));
            assert_eq!(near.lets_through(from, to), areas.lets_through(from, to));
        }
        assert!(!near.lets_flow(cell(3), cell(4)));
    }

    fn area(allowed: &[u32], usable: bool) -> Area {
        Area::new(
            BlockPos::new(2, 5, -3),
            BlockPos::new(-2, 1, 3),
            allowed,
            AreaRules {
                usable,
                harmless: false,
            },
        )
    }

    #[test]
    fn a_block_outside_a_closed_area_does_not_reach_into_it() {
        let (inside, other) = (BlockPos::new(2, 3, 0), BlockPos::new(1, 3, 0));
        let outside = BlockPos::new(3, 3, 0);
        let mut areas = Areas::default();
        assert!(areas.lets_through(outside, inside));
        assert!(areas.protect(2, "ns", "home", area(&[1], false)));
        assert!(!areas.lets_through(outside, inside));
        assert!(areas.lets_through(inside, outside), "its own goes out");
        assert!(areas.lets_through(inside, other));
        assert!(areas.protect(2, "ns", "home", area(&[1], true)));
        assert!(areas.lets_through(outside, inside), "anyone may open it");
    }

    #[test]
    fn nothing_harms_in_a_harmless_area_nor_around_a_safe_spawn() {
        let corner = BlockPos::new(1, 1, 1);
        let rules = AreaRules {
            usable: false,
            harmless: true,
        };
        let safe = Area::new(BlockPos::new(0, 0, 0), corner, &[], rules);
        let (main, other) = (RealmId::MAIN, RealmId::new(7).unwrap());
        for realm in [main, other] {
            let read = Area::decode(&safe.encode(realm));
            assert_eq!(read, Some((realm, safe.clone())));
        }
        let mut areas = Areas::default();
        assert!(areas.protect(2, "ns", "home", area(&[], true)));
        assert!(!areas.harmless(corner));
        assert!(areas.protect(2, "ns", "arena", safe));
        assert!(areas.harmless(corner));
        assert!(!areas.harmless(BlockPos::new(2, 1, 1)));

        let spawn = BlockPos::new(10, 64, -10);
        assert!(!SafeSpawn(0).holds(spawn, spawn));
        assert!(SafeSpawn(3).holds(spawn, BlockPos::new(13, 61, -13)));
        assert!(!SafeSpawn(3).holds(spawn, BlockPos::new(14, 64, -10)));
    }

    #[test]
    fn only_the_listed_act_inside_and_anyone_outside() {
        let mut areas = Areas::default();
        assert!(areas.protect(1, "ns", "home", area(&[1], false)));
        let inside = BlockPos::new(-2, 5, 3);
        assert!(!areas.forbids(Some(PlayerId::FIRST), inside, false));
        assert!(areas.forbids(None, inside, false));
        assert!(areas.forbids(PlayerId::new(2), inside, true));
        assert!(!areas.forbids(None, BlockPos::new(-2, 6, 3), false));
        assert!(areas.release("ns", "home"));
        assert!(!areas.release("ns", "home"));
        assert!(!areas.forbids(None, inside, false));
    }

    #[test]
    fn what_is_there_is_used_by_anyone_when_the_area_says_so() {
        let mut areas = Areas::default();
        assert!(areas.protect(1, "ns", "shop", area(&[], true)));
        let inside = BlockPos::new(0, 1, 0);
        assert!(!areas.forbids(None, inside, true));
        assert!(areas.forbids(None, inside, false));
    }

    /// Wherever they are: a name is a pack's in every realm, and a realm that opens has those it had.
    #[test]
    fn a_pack_protects_so_many_areas_and_no_other_pack_releases_them() {
        let (main, other) = (RealmId::MAIN, RealmId::new(7).unwrap());
        let inside = BlockPos::new(0, 1, 0);
        let mut world = World::new();
        begin_areas(&mut world, AllAreas::default());
        let changes = move |mut areas: ChangesAreas<'_, '_>| {
            assert!(areas.protect(1, main, ("ns", "a"), area(&[], false)));
            assert!(!areas.protect(1, main, ("ns", "b"), area(&[], false)));
            assert!(!areas.protect(1, other, ("ns", "b"), area(&[], false)));
            assert!(
                areas.protect(1, main, ("ns", "a"), area(&[1], false)),
                "the same name again"
            );
            assert!(areas.protect(1, main, ("other", "b"), area(&[], false)));
            assert!(!areas.release("other", "a"));
            assert!(areas.release("other", "b"));
            assert!(areas.of(main).unwrap().forbids(None, inside, false));
            assert!(
                areas.protect(1, other, ("ns", "a"), area(&[], false)),
                "it goes there"
            );
            assert!(!areas.of(main).unwrap().forbids(None, inside, false));
        };
        world.run_system_once(changes).unwrap();
        let opened = crate::realm::open_realm(&mut world, other);
        let areas = world.get::<Areas>(opened).unwrap();
        assert!(areas.forbids(None, inside, false));
        let released = world.run_system_once(|mut areas: ChangesAreas<'_, '_>| {
            (areas.release("ns", "a"), areas.release("ns", "a"))
        });
        assert_eq!(released.unwrap(), (true, false));
        let areas = world.get::<Areas>(opened).unwrap();
        assert!(!areas.forbids(None, inside, false));
    }

    #[test]
    fn a_saved_area_is_read_back_and_a_damaged_one_left_out() {
        let kept = area(&[3, 9], true);
        let saved = kept.encode(RealmId::MAIN);
        assert_eq!(Area::decode(&saved), Some((RealmId::MAIN, kept)));
        let mut unknown = saved.clone();
        unknown[1] = 4;
        let cut = [&saved[..saved.len() - 1], &saved[..20], &[2, 0][..], &[]];
        for damaged in cut.into_iter().chain([&unknown[..]]) {
            assert_eq!(Area::decode(damaged), None, "{damaged:?}");
        }
        // The main realm is never written as another one.
        let main = [&[FORMAT_IN_REALM, 1, 0, 0, 0, 0][..], &saved[2..]].concat();
        assert_eq!(Area::decode(&main), None);
        let mut areas = AllAreas::default();
        areas.restore("ns", "a", &saved[..10]);
        assert!(areas.0.is_empty());
    }
}

//! What the `world/spawns/` files say, checked: the names they have come out whole, and one that another pack takes
//! away, or the place of, is not there.

use std::collections::{BTreeMap, BTreeSet};

use super::{Known, parsed, problem};
use crate::ContentError;
use crate::checks::{Checks, named_files};
use crate::creatures::{
    CreatureSource, LEAVES_AFTER_S_RANGE, LEAVES_BEYOND_RANGE, MAX_CREATURE_NAME_BYTES,
    MAX_CREATURE_NAMES, MAX_ONE_IN, MAX_SPAWN_GROUP, MAX_SPAWN_WITH, MAX_SPAWNS,
    POPULATION_MOST_RANGE, POPULATION_S_RANGE, REGION_RANGE, REGION_STEP, SPAWN_AWAY_RANGE,
    SPAWN_EVERY_S_RANGE, SPAWN_NEAR_RANGE, SpawnFile, SpawnPopulation,
};
use crate::realms::{MAIN_REALM, MAX_REALMS};

/// Every file of `packs` that says where a creature comes from, but for those that others replace.
pub(super) fn all_spawns<S: AsRef<str>>(
    packs: &[CreatureSource<'_, S>],
    known: &Known<'_>,
    needs: &BTreeMap<&str, BTreeSet<String>>,
    errors: &mut Vec<ContentError>,
) -> BTreeMap<String, SpawnFile> {
    let none = BTreeSet::new();
    // Every one with a file, one that is not read too: what names it is not at fault.
    let mut names = BTreeSet::new();
    let mut read = Vec::new();
    for source in packs {
        let pack = source.manifest.id.as_str();
        let folder = format!("{}/world/spawns", source.dir);
        for (stem, file, text) in named_files(&folder, source.spawns, errors) {
            let name = format!("{pack}:{stem}");
            names.insert(name.clone());
            match parsed::<SpawnFile>(&file, text) {
                Ok(says) => read.push((name, pack, file, says)),
                Err(error) => errors.push(error),
            }
        }
    }
    let mut spawns = BTreeMap::new();
    // Each one replaced, and the file that puts another in its place: none when it is only taken away.
    let mut replaced: BTreeMap<String, Option<String>> = BTreeMap::new();
    for (name, pack, file, mut says) in read {
        let mut checks = Checks {
            at: file.clone(),
            pack,
            needs: needs.get(pack).unwrap_or(&none),
            errors: &mut *errors,
            problem,
        };
        if name.len() > MAX_CREATURE_NAME_BYTES {
            checks.refuse(format!(
                "the name `{name}` is {} bytes, at most {MAX_CREATURE_NAME_BYTES}",
                name.len()
            ));
        }
        let replaces = std::mem::take(&mut says.replaces);
        checks.count("replaces", replaces.len(), 0..=MAX_CREATURE_NAMES);
        let only_replaces = !replaces.is_empty() && says == SpawnFile::default();
        let others: BTreeSet<String> = (replaces.iter())
            .filter_map(|other| checks.replaces(other))
            .collect();
        for other in others {
            if !names.contains(&other) {
                checks.refuse(format!(
                    "`replaces`: no pack has `{other}` (a `world/spawns/` file)"
                ));
                continue;
            }
            let by = replaced.entry(other.clone()).or_default();
            if only_replaces {
                continue;
            }
            if let Some(by) = by {
                checks.refuse(format!(
                    "`replaces`: {by} takes the place of `{other}` too: only one may"
                ));
            } else {
                *by = Some(file.clone());
            }
        }
        // Read for what it takes away alone.
        if !only_replaces {
            spawns.extend(checks.spawn(says, known).map(|spawn| (name, spawn)));
        }
    }
    // One that replaces, and is replaced in turn, still takes the place of what it named.
    spawns.retain(|name, _| !replaced.contains_key(name));
    if spawns.len() > MAX_SPAWNS {
        let message = format!("{} files, at most {MAX_SPAWNS}", spawns.len());
        errors.push(problem("spawns", message));
    }
    spawns
}

impl Checks<'_> {
    fn population(&mut self, population: SpawnPopulation) {
        let SpawnPopulation {
            most,
            back_s,
            from_beside_s,
            region,
        } = population;
        if !POPULATION_MOST_RANGE.contains(&most) {
            self.refuse(format!(
                "`population.most` is {most}, expected 1 to {}",
                POPULATION_MOST_RANGE.end()
            ));
        }
        self.within("population.back_s", back_s, POPULATION_S_RANGE);
        if let Some(from_beside_s) = from_beside_s {
            self.within(
                "population.from_beside_s",
                from_beside_s,
                POPULATION_S_RANGE,
            );
        }
        if !REGION_RANGE.contains(&region) || !region.is_multiple_of(REGION_STEP) {
            let (least, most) = REGION_RANGE.into_inner();
            self.refuse(format!(
                "`population.region` is {region}, expected {least} to {most} by {REGION_STEP}"
            ));
        }
    }

    /// `None` when its creature is none; what else is wrong is among the errors.
    pub(super) fn spawn(&mut self, mut spawn: SpawnFile, known: &Known<'_>) -> Option<SpawnFile> {
        if spawn.with_land.is_none() && spawn.over_time.is_none() {
            self.refuse("neither `with_land` nor `over_time`: none ever comes".to_owned());
        }
        if let Some(with_land) = spawn.with_land {
            if !(1..=MAX_ONE_IN).contains(&with_land.one_in) {
                self.refuse(format!(
                    "`with_land.one_in` is {}, expected 1 to {MAX_ONE_IN}",
                    with_land.one_in
                ));
            }
            self.group_size("with_land.group", with_land.group);
            if spawn.place.under_sky == Some(false) {
                self.refuse(
                    "`with_land`: those come on the surface, never where `under_sky` is `false`"
                        .to_owned(),
                );
            }
            if spawn.leaves.is_some() {
                self.refuse(
                    "`with_land` with `leaves`: those of the land come once, and stay".to_owned(),
                );
            }
        }
        if let Some(over_time) = spawn.over_time {
            self.within("over_time.every_s", over_time.every_s, SPAWN_EVERY_S_RANGE);
            self.within("over_time.near", over_time.near, SPAWN_NEAR_RANGE);
            self.span("over_time.away", over_time.away, SPAWN_AWAY_RANGE);
            self.group_size("over_time.group", over_time.group);
            if over_time.most_near == 0 {
                self.refuse("`over_time.most_near` is 0: none ever comes".to_owned());
            }
        } else if spawn.hours.is_some() {
            self.refuse("`hours` says when they come `over_time`, which is not there".to_owned());
        }
        if let Some((from, to)) = spawn.hours {
            self.within("hours", from, 0.0..=24.0);
            self.within("hours", to, 0.0..=24.0);
        }
        if let Some(leaves) = spawn.leaves {
            self.within("leaves.beyond", leaves.beyond, LEAVES_BEYOND_RANGE);
            self.within("leaves.after_s", leaves.after_s, LEAVES_AFTER_S_RANGE);
        }
        if spawn.dangerous && spawn.over_time.is_none() {
            self.refuse(
                "`dangerous`: it says how often they come `over_time`, which is not there"
                    .to_owned(),
            );
        }
        if let Some(population) = spawn.population {
            self.population(population);
            if spawn.with_land.is_none() && spawn.leaves.is_none() {
                self.refuse(
                    "`population`: none ever comes without `with_land`: those that stay come in the place of one that died"
                        .to_owned(),
                );
            }
            if spawn.over_time.is_none() {
                self.refuse(
                    "`population`: those that died are made up for `over_time`, which is not there"
                        .to_owned(),
                );
            }
        }
        self.count("realms", spawn.realms.len(), 0..=MAX_REALMS);
        for realm in &mut spawn.realms {
            if realm != MAIN_REALM
                && let Some(whole) = self.name("realms", realm)
            {
                *realm = whole;
            }
        }
        let place = &mut spawn.place;
        self.names_or_tags("where.biomes", &place.biomes);
        if !place.on.is_empty() {
            self.blocks_of("where.on", &mut place.on, known);
        }
        if !place.fluids.is_empty() {
            self.blocks_of("where.in", &mut place.fluids, known);
            for fluid in &place.fluids {
                let registry = &known.loaded.registry;
                let is_one = (registry.type_of(fluid))
                    .and_then(|kind| registry.default_state(kind))
                    .is_some_and(|id| registry.fluid(id).is_some());
                if !is_one {
                    self.refuse(format!("`where.in`: `{fluid}` is no fluid"));
                }
            }
            if !place.on.is_empty() {
                self.refuse("`where`: `on` with `in`: one in a fluid stands on nothing".to_owned());
            }
        }
        if let Some((lowest, highest)) = place.height
            && lowest > highest
        {
            self.refuse(format!(
                "`where.height` is ({lowest}, {highest}), expected the lowest first"
            ));
        }
        if let Some((least, most)) = place.lit
            && (least > most || most > 15)
        {
            self.refuse(format!(
                "`where.lit` is ({least}, {most}), expected the least first, 15 at most"
            ));
        }
        self.count("with", spawn.with.len(), 0..=MAX_SPAWN_WITH);
        for beside in &mut spawn.with {
            let (least, most) = beside.count;
            if least > most || most == 0 || most > MAX_SPAWN_GROUP {
                self.refuse(format!(
                    "`with.count` is ({least}, {most}), expected the least first, 0 to {MAX_SPAWN_GROUP}"
                ));
            }
            let Some(creature) = self.name("with.creature", &beside.creature) else {
                continue;
            };
            if !known.kinds.contains(&creature) {
                self.refuse(format!("`with`: no pack has the creature `{creature}`"));
            }
            beside.creature = creature;
        }
        if spawn.creature.is_empty() {
            self.refuse("`creature`: it says none that comes".to_owned());
            return None;
        }
        let creature = self.name("creature", &spawn.creature)?;
        if !known.kinds.contains(&creature) {
            self.refuse(format!("`creature`: no pack has the creature `{creature}`"));
            return None;
        }
        spawn.creature = creature;
        Some(spawn)
    }

    fn group_size(&mut self, at: &str, (least, most): (u8, u8)) {
        if least == 0 || least > most || most > MAX_SPAWN_GROUP {
            self.refuse(format!(
                "`{at}` is ({least}, {most}), expected the least first, 1 to {MAX_SPAWN_GROUP}"
            ));
        }
    }
}

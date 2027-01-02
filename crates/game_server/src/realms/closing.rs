//! A realm closes once it is of no use and nothing of it would be lost: nobody was in it nor asked for it for a while, no
//! state of its own keeps it open (`realm::keeps_open`: its chunks unload as they are saved, what flies there ends), and
//! then all that was recorded is on disk. Some of that is of no chunk, and the writer's answers alone tell it
//! ([`ChunkSaves::mark`]).
//!
//! Somebody who comes meanwhile finds it as it was: nothing of it is undone before the last step.

use std::collections::BTreeSet;

use bevy::prelude::*;
use game_persistence::RealmId;
use game_sim::Tick;

use super::{RealmEmptied, RealmLimits, Stage, WorldRealms};
use crate::far::TileGenerator;
use crate::realm::{InRealm, close_realm, entity_of, is_kept_open};
use crate::world::{
    ChunkGeneration, ChunkGenerator, ChunkSaves, SaveMark, WorldLimits, ticks_since,
};

/// Notes which realms somebody is in, and has each of the others looked at once it was of no use for long enough.
pub(super) fn close_empty_realms(
    realms: Option<ResMut<'_, WorldRealms>>,
    players: Query<'_, '_, &InRealm>,
    (limits, tick): (Res<'_, RealmLimits>, Res<'_, Tick>),
    mut commands: Commands<'_, '_>,
) {
    let Some(mut realms) = realms.filter(|realms| !realms.known.is_empty()) else {
        return;
    };
    let inhabited: BTreeSet<RealmId> = players.iter().map(|realm| realm.0).collect();
    for (name, known) in &mut realms.known {
        let Stage::Open(open) = &mut known.stage else {
            continue;
        };
        let peopled = inhabited.contains(&open.number);
        if peopled {
            open.used = *tick;
        } else if open.peopled {
            let (name, number) = (name.clone(), open.number);
            commands.trigger(RealmEmptied { name, number });
        }
        open.peopled = peopled;
        let of_no_use = ticks_since(*tick, open.used).min(ticks_since(*tick, known.asked));
        // One that ends waits for nobody.
        if peopled || (of_no_use < limits.idle_ticks && !known.ending) {
            open.mark = None;
            continue;
        }
        let number = open.number;
        commands.queue(move |world: &mut World| close_once_kept(world, number));
    }
}

/// Closes the realm `number`, which is of no use, if all of it is on disk; else one step nearer.
fn close_once_kept(world: &mut World, number: RealmId) {
    let kept_open = is_kept_open(world, number);
    let Some(saves) = world.get_resource::<ChunkSaves>() else {
        return;
    };
    let now = saves.mark();
    let is_kept = |mark| saves.is_kept(mark);
    let known = world.get_resource::<WorldRealms>();
    let Some(mark) = known.and_then(|realms| realms.mark_of(number)) else {
        return;
    };
    let mark = match mark {
        _ if kept_open => None,
        Some(mark) if is_kept(mark) => return close(world, number),
        Some(mark) => Some(mark),
        None => Some(now),
    };
    if let Some(mut realms) = world.get_resource_mut::<WorldRealms>()
        && let Some(open) = realms.open_mut(number)
    {
        open.mark = mark;
    }
}

fn close(world: &mut World, number: RealmId) {
    let land = entity_of(world, number)
        .and_then(|entity| (world.entity_mut(entity)).take::<(ChunkGenerator, TileGenerator)>());
    if !close_realm(world, number) {
        return;
    }
    // The columns it remembers are large: they are freed on a thread that makes chunks.
    let threads = (world.get_resource::<WorldLimits>()).map_or(1, WorldLimits::generation_threads);
    if let Some(mut generation) = world.get_resource_mut::<ChunkGeneration>() {
        let pool = generation.pool(threads);
        pool.spawn(async move { drop(land) }).detach();
    }
    if let Some(mut realms) = world.get_resource_mut::<WorldRealms>() {
        realms.forget(number);
    }
    info!(number = number.get(), "a realm closes: nobody is in it");
}

impl WorldRealms {
    /// What the realm `number` waits for to close, if it is open.
    fn mark_of(&self, number: RealmId) -> Option<Option<SaveMark>> {
        (self.known.values()).find_map(|known| match &known.stage {
            Stage::Open(open) if open.number == number => Some(open.mark),
            _ => None,
        })
    }

    /// The realm `number` is open no more, and ends in its time.
    fn forget(&mut self, number: RealmId) {
        let is_it = |stage: &Stage| matches!(stage, Stage::Open(open) if open.number == number);
        let mut at_once = false;
        self.known.retain(|_, known| {
            let is_it = is_it(&known.stage);
            at_once |= is_it && known.ending;
            !is_it
        });
        self.endings.is_left(number, at_once);
    }
}

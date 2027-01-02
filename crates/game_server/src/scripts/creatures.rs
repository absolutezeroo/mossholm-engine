//! What scripts ask of the creatures, and what they hear of them. The creatures are lent to the scripts'
//! reads for the length of a run, and come back before a command is made.

use crate::realm::Realms;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_persistence::RealmId;
use game_protocol::{CreatureId, PlayerId};
use game_script::{
    Command, CreaturesCameEvent, CreaturesDeedEvent, CreaturesDiedEvent, CreaturesHarmedEvent,
    CreaturesMadeEvent, CreaturesUsedEvent, Event,
};
use game_sim::{Blocks, Bodies, Items, VoxelWorld};
use game_voxel::ItemTypeId;

use crate::creatures::harmed::Attacker;
use crate::creatures::{
    Came, CreatureCame, CreatureDeed, CreatureDied, CreatureHarmed, CreatureLimits, CreatureUsed,
    Creatures, DeedAbout, Kinds, Land, Remains,
};
use crate::gauges::BodyRules;
use crate::inventory::StackData;
use crate::protected::{Areas, NearSpawn};

use super::Telling;
use super::run::{block_pos, duration, script_pos_in, thousandths};

/// The creatures of a world that has them.
#[derive(SystemParam)]
pub(super) struct ScriptCreatures<'w, 's> {
    creatures: Realms<'w, 's, Option<&'static mut Creatures>>,
    kinds: Option<Res<'w, Kinds>>,
    limits: Option<Res<'w, CreatureLimits>>,
    harms: Option<Res<'w, BodyRules>>,
    near_spawn: NearSpawn<'w, 's>,
    remains: Option<ResMut<'w, Remains>>,
    /// The kinds the reads look at: copied once, their names and rules never change.
    read: Local<'s, Option<Arc<Kinds>>>,
}

/// What a command about a creature is judged in.
pub(super) struct Ground<'a> {
    pub realm: RealmId,
    /// The blocks of that one, as the areas are its.
    pub world: &'a VoxelWorld,
    pub blocks: &'a Blocks,
    pub bodies: &'a Bodies,
    pub areas: Option<&'a Areas>,
    /// Whether what comes of it can be saved.
    pub saving: bool,
}

impl ScriptCreatures<'_, '_> {
    /// Those of `realm`, moved out for the scripts to read: none in a world without creatures.
    pub(super) fn lend(&mut self, realm: RealmId) -> Creatures {
        let creatures = self.creatures.get_mut(realm).flatten();
        creatures.map_or_else(Creatures::default, |mut creatures| {
            std::mem::take(creatures.bypass_change_detection())
        })
    }

    pub(super) fn give_back(&mut self, realm: RealmId, lent: Creatures) {
        if let Some(mut creatures) = self.creatures.get_mut(realm).flatten() {
            *creatures.bypass_change_detection() = lent;
        }
    }

    /// The realm the creature `id` is in, if it is there.
    pub(super) fn realm_of(&self, id: u32) -> Option<RealmId> {
        let is_in = |&realm: &RealmId| {
            let creatures = self.creatures.get(realm).flatten();
            creatures.is_some_and(|creatures| creatures.feet(CreatureId(id)).is_some())
        };
        self.creatures.numbers().iter().copied().find(is_in)
    }

    /// Drops what the dead kept once no script has yet to hear of them: `unheard` names the others, and is
    /// asked only when something is kept.
    pub(super) fn forget_remains(&mut self, unheard: impl FnOnce() -> BTreeSet<u32>) {
        if let Some(remains) = &mut self.remains
            && !remains.0.is_empty()
        {
            let unheard = unheard();
            remains.0.retain(|id, _| unheard.contains(&id.0));
        }
    }

    /// What the dead kept, for the reads of this run.
    pub(super) fn remains(&self) -> BTreeMap<CreatureId, (RealmId, StackData)> {
        (self.remains.as_ref()).map_or_else(BTreeMap::new, |remains| remains.0.clone())
    }

    /// The kinds there are, for the reads.
    pub(super) fn kinds(&mut self) -> Arc<Kinds> {
        let kinds = &self.kinds;
        let copied = || Arc::new(kinds.as_deref().cloned().unwrap_or_default());
        Arc::clone(self.read.get_or_insert_with(copied))
    }

    /// Makes what `command`, asked by `pack`, asks of a creature, `by` being the player it is the blow of. The event is what
    /// its script hears of one it asked for.
    pub(super) fn ask(
        &mut self,
        command: &Command,
        ground: &Ground<'_>,
        (pack, by): (&str, Option<Attacker>),
    ) -> Result<Option<Event>, String> {
        if !ground.saving {
            return Err("what comes of it could not be saved".to_owned());
        }
        let all = (self.creatures).sum(|creatures| creatures.map_or(0, |here| here.counts().0));
        let creatures = self.creatures.get_mut(ground.realm).flatten();
        let (Some(mut creatures), Some(kinds)) = (creatures, &self.kinds) else {
            return Err("this world has no creatures".to_owned());
        };
        let creatures = creatures.bypass_change_detection();
        let amount =
            |amount| thousandths(amount).ok_or("the amount is no number or past a million");
        let land = Land {
            world: ground.world,
            blocks: &ground.blocks.0,
            bodies: ground.bodies,
        };
        match command {
            Command::CreaturesSpawn(spawn) => {
                let most = self.limits.as_ref().map_or(0, |limits| limits.most);
                let most = creatures.most_here(all, most);
                let at = block_pos(spawn.at);
                let id = creatures.spawn(&spawn.kind, at, (kinds, land), most)?;
                let made = creatures.seen(id, kinds).map(|seen| {
                    Event::CreaturesMade(CreaturesMadeEvent {
                        id: id.0,
                        kind: seen.kind.to_owned(),
                        at: script_pos_in(ground.realm, seen.cell),
                        tag: spawn.tag.clone(),
                    })
                });
                Ok(made)
            }
            Command::CreaturesSetData(set) => {
                let kept = (pack, set.value.as_deref());
                creatures.set_data(CreatureId(set.id), kept)?;
                Ok(None)
            }
            Command::CreaturesRequestDeed(request) => {
                let player = request.player.map(player_named).transpose()?;
                let mut about = (player.map(DeedAbout::Player).into_iter())
                    .chain((request.creature).map(|id| DeedAbout::Creature(CreatureId(id))))
                    .chain(request.at.map(|at| DeedAbout::Place(block_pos(at))));
                let asked = (request.deed.as_str(), about.next());
                if about.next().is_some() {
                    return Err("a deed is about one thing".to_owned());
                }
                creatures.request_deed(CreatureId(request.id), asked, (kinds, land))?;
                Ok(None)
            }
            Command::CreaturesSetTrust(set) => {
                let value = thousandths(set.value).ok_or("the trust is no number")?;
                let trusts = (player_named(set.player)?, value);
                creatures.set_trust(CreatureId(set.id), trusts)?;
                Ok(None)
            }
            Command::CreaturesGiveStatus(give) => {
                let lasts = give.seconds.map(duration).transpose()?;
                let bodies = self.harms.as_ref().ok_or("this world has no statuses")?;
                let status = (give.status.as_str(), lasts);
                creatures.give_status(CreatureId(give.id), status, (bodies, kinds))?;
                Ok(None)
            }
            Command::CreaturesTakeStatus(take) => {
                let bodies = self.harms.as_ref().ok_or("this world has no statuses")?;
                let id = CreatureId(take.id);
                creatures.take_status(id, &take.status, (bodies, kinds))?;
                Ok(None)
            }
            Command::CreaturesRemove(remove) => {
                creatures.take_away(CreatureId(remove.id))?;
                Ok(None)
            }
            Command::CreaturesAdd(add) => {
                let gauge = (add.gauge.as_str(), amount(add.amount)?);
                creatures.add_to_gauge(CreatureId(add.id), gauge, kinds)?;
                Ok(None)
            }
            Command::CreaturesHarm(harm) => {
                let amount = amount(harm.amount)?;
                if amount <= 0 {
                    return Err("a harm takes more than 0".to_owned());
                }
                let kind = (self.harms.as_ref())
                    .and_then(|harms| harms.kind(harms.touch.kind(&harm.harm)?))
                    .ok_or_else(|| format!("no harm {:?}", harm.harm))?;
                let id = CreatureId(harm.id);
                let seen = creatures.seen(id, kinds);
                let safe = |cell| {
                    self.near_spawn.holds(ground.realm, cell)
                        || ground.areas.is_some_and(|areas| areas.harmless(cell))
                };
                if seen.is_some_and(|seen| safe(seen.cell)) {
                    return Err("nothing harms where it is".to_owned());
                }
                creatures.harm_asked(id, (kind, amount), by, kinds)?;
                Ok(None)
            }
            _ => Err("not about creatures".to_owned()),
        }
    }
}

/// The player a script names by its number.
fn player_named(player: u32) -> Result<PlayerId, String> {
    PlayerId::new(player).ok_or_else(|| "no player has that number".to_owned())
}

/// One appeared, told after what happened before.
pub(super) fn creature_came(came: On<'_, '_, CreatureCame>, mut telling: Telling<'_, '_>) {
    let (how, was) = match came.how {
        Came::Wild => ("wild", None),
        Came::Spawned => ("spawned", None),
        Came::Back => ("back", None),
        Came::Born => ("born", None),
        Came::Grown(was) => ("grown", Some(was.0)),
    };
    let event = Event::CreaturesCame(CreaturesCameEvent {
        id: came.id.0,
        kind: came.kind.clone(),
        at: script_pos_in(came.realm, came.cell),
        how: how.to_owned(),
        was,
    });
    telling.came(came.realm, event);
}

/// One was harmed and lives, told after what happened before.
pub(super) fn creature_harmed(harmed: On<'_, '_, CreatureHarmed>, mut telling: Telling<'_, '_>) {
    let event = Event::CreaturesHarmed(CreaturesHarmedEvent {
        id: harmed.id.0,
        kind: harmed.kind.clone(),
        at: script_pos_in(harmed.realm, harmed.cell),
        harm: harmed.harm.clone(),
        by: harmed.by.map(PlayerId::get),
        by_creature: harmed.by_creature.map(|id| id.0),
    });
    telling.came(harmed.realm, event);
}

/// One began a told deed, or what became of it.
pub(super) fn creature_deed(deed: On<'_, '_, CreatureDeed>, mut telling: Telling<'_, '_>) {
    let event = Event::CreaturesDeed(CreaturesDeedEvent {
        id: deed.id.0,
        kind: deed.kind.clone(),
        at: script_pos_in(deed.realm, deed.cell),
        deed: deed.deed.clone(),
        phase: deed.phase.name().to_owned(),
        player: deed.player.map(PlayerId::get),
        other: deed.other.map(|id| id.0),
    });
    telling.came(deed.realm, event);
}

/// One died, told after what happened before.
pub(super) fn creature_died(
    died: On<'_, '_, CreatureDied>,
    items: Option<Res<'_, Items>>,
    mut remains: ResMut<'_, Remains>,
    mut telling: Telling<'_, '_>,
) {
    if let Some(data) = &died.data {
        remains.0.insert(died.id, (died.realm, data.clone()));
    }
    let event = Event::CreaturesDied(CreaturesDiedEvent {
        id: died.id.0,
        kind: died.kind.clone(),
        at: script_pos_in(died.realm, died.cell),
        by: died.by.map(PlayerId::get),
        item: item_name(items.as_deref(), died.with),
        by_creature: died.by_creature.map(|id| id.0),
    });
    telling.came(died.realm, event);
}

/// A player used something on one, told after what it did before.
pub(super) fn creature_used(
    used: On<'_, '_, CreatureUsed>,
    items: Option<Res<'_, Items>>,
    mut telling: Telling<'_, '_>,
) {
    let event = Event::CreaturesUsed(CreaturesUsedEvent {
        player: used.player.get(),
        id: used.id.0,
        kind: used.kind.clone(),
        at: script_pos_in(used.realm, used.cell),
        item: item_name(items.as_deref(), used.item),
        taken: used.taken,
    });
    telling.came(used.realm, event);
}

fn item_name(items: Option<&Items>, item: Option<ItemTypeId>) -> Option<String> {
    Some(items?.get(item?)?.name.clone())
}

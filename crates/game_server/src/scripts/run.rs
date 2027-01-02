//! A tick of the scripts: what happened is queued for them, they run within their budget, then
//! each command they asked is judged as a player's action would be, and made or refused ([`make`]), in the realm of what it names.
//! Where a pack knows of other realms than the main one, all those that are open are lent to them; else the main one alone.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, PoisonError};

use bevy::ecs::system::SystemParam;
use bevy::log::{debug, info, warn};
use bevy::prelude::*;
use game_content::gauges::GaugeTable;
use game_content::modes::ModeTable;
use game_persistence::{ModSpace, ModWrite, RealmId};
use game_script::{
    Asked, BlocksBrokenEvent, BlocksPlacedEvent, BlocksSetCommand, BlocksUsedEvent, Event, Hook,
    Pos, Space, Tick,
};
use game_sim::{Items, Recipes, VoxelWorld};
use game_voxel::{Aabb, BlockId, BlockPos, BlockRegistry, SubBlockPos};

use super::commands::About;
use super::items::{self, Written};
use super::judge::{Judged, realm_names};
use super::known::WorldTables;
use super::log::{Missed, Trouble, say_stopped};
use super::tell::Lines;
use super::world::{Lands, Looked, RecipeIndex, place_in_block};
use super::{Happened, Heard, Scripts, pack_of};
use crate::edit::{Deed, Did, FlowContext, FrameEdits, NotSet};
use crate::inventory::WornItems;
use crate::mechanisms::BlockScripts;

mod displays;
mod make;
mod present;
mod together;
mod vitals;

use make::{Made, Makes};
pub(super) use present::{Present, feet_told};
use together::Together;
pub(super) use vitals::{duration, thousandths};

/// What scripts read by names, copied once: the world's blocks, gauges, items and modes never change.
#[derive(SystemParam)]
pub(super) struct Named<'w, 's> {
    registry: Local<'s, Option<Arc<BlockRegistry>>>,
    gauges: Local<'s, Option<Arc<GaugeTable>>>,
    items: Local<'s, Option<Arc<Items>>>,
    modes: Local<'s, Option<Arc<ModeTable>>>,
    index: Local<'s, Option<Arc<RecipeIndex>>>,
    realms: Local<'s, Option<Arc<[String]>>>,
    recipes: Option<Res<'w, Recipes>>,
    worn: Option<Res<'w, WornItems>>,
    tables: Option<Res<'w, WorldTables>>,
    scripted: Option<Res<'w, BlockScripts>>,
}

impl Named<'_, '_> {
    /// What the scripts read of the world, its `realms` and its players, of whom nothing is moved yet but what they hold.
    fn look(&mut self, makes: &mut Makes<'_, '_>, realms: &[RealmId]) -> Looked {
        let now = makes.clock.ticks();
        let next = game_sim::Tick(makes.tick.0.wrapping_add(1));
        let lands = (realms.iter())
            .map(|&realm| (realm, makes.land(realm, now)))
            .collect();
        let (reservoirs, matches) = makes.writes.rules();
        let registry = (self.registry).get_or_insert_with(|| Arc::new(makes.blocks.0.clone()));
        let items = (self.items)
            .get_or_insert_with(|| Arc::new(makes.items.as_deref().cloned().unwrap_or_default()));
        let modes = (self.modes)
            .get_or_insert_with(|| Arc::new(makes.at.p1().modes().cloned().unwrap_or_default()));
        let gauges = (self.gauges).get_or_insert_with(|| {
            let names = makes.present.gauge_names.as_deref();
            Arc::new(names.map_or_else(GaugeTable::default, |names| names.0.clone()))
        });
        let named = (self.realms).get_or_insert_with(|| realm_names(makes.realms.as_deref()));
        let mut players = (makes.present).seen(&mut makes.inventories, (now, next));
        for seen in players.values_mut() {
            seen.waiting = makes.waiting_for(seen.entity);
        }
        Looked {
            lands: Lands::new(lands),
            lists: Default::default(),
            blocks: Arc::clone(registry),
            players,
            now,
            container_slots: makes.containers.slots(),
            items: Arc::clone(items),
            worn: (self.worn.as_ref()).map_or_else(Arc::default, |worn| Arc::clone(&worn.0)),
            scripted: self.scripted.as_deref().cloned().unwrap_or_default(),
            gone: None,
            reservoirs,
            matches,
            creature_kinds: makes.creatures.kinds(),
            remains: makes.creatures.remains(),
            recipes: self.index.clone().unwrap_or_default(),
            loot: (self.tables.as_ref()).map_or_else(Arc::default, |tables| Arc::clone(&tables.0)),
            realms: Arc::clone(named),
            modes: Arc::clone(modes),
            gauge_names: Arc::clone(gauges),
        }
    }
}

pub(super) fn run_scripts(
    scripts: ResMut<'_, Scripts>,
    mut heard: ResMut<'_, Heard>,
    judged: Res<'_, Judged>,
    mut makes: Makes<'_, '_>,
    mut named: Named<'_, '_>,
    mut trouble: Local<'_, Trouble>,
) {
    if let Some(missed) = trouble.due(makes.tick.0, makes.settings.warn_interval_ticks) {
        warn_of(&missed);
    }
    let mut host = scripts.0.lock().unwrap_or_else(PoisonError::into_inner);
    let lost = std::mem::take(&mut judged.0.lock().unwrap_or_else(PoisonError::into_inner).lost);
    if lost {
        (makes.inventories).halt_saves("the script runtime lost the world lent to it");
        return;
    }
    let now = makes.clock.ticks();
    host.set_clock(now, game_sim::TICK_HZ);
    let open = makes.lands.numbers();
    // What happened in a realm nobody knows of is told to none, and kept for none.
    for &realm in &*open {
        makes.take_heard(realm, &mut heard, named.scripted.as_deref());
    }
    let realms = if host.has_realms() {
        &*open
    } else {
        &[RealmId::MAIN]
    };
    if named.index.is_none() {
        let recipes = named.recipes.as_deref();
        *named.index = recipes.map(|recipes| Arc::new(RecipeIndex::of(&recipes.0)));
    }
    // Done by the scripts as they last ran, or by a command since: before what players did in this tick.
    for bettered in makes.inventories.take_bettered() {
        host.push(items::bettered_event(bettered));
    }
    for happened in heard.0.drain(..) {
        let event = match happened {
            Happened::Did(realm, deed) => event(&makes.blocks, realm, deed),
            Happened::Came(event) => Some(event),
            Happened::Told(script, event) => {
                host.tell(&script, event);
                None
            }
        };
        if let Some(event) = event {
            host.push(event);
        }
    }
    for event in makes.sky.news(now).into_iter().flatten() {
        host.push(event);
    }
    for (script, event) in makes.containers.news() {
        host.tell(&script, event);
    }
    // A player's own emotes wait for a script's word while one decides them.
    (makes.at.p0()).scripts_decide(host.hears(Hook::EmotesAsked));
    // Every death of this run is queued by now.
    makes.creatures.forget_remains(|| host.unheard_deaths());
    // What an operator cleared is handed over by a run, events or none.
    let idle = host.waiting() == 0 && !host.has_due(now) && !host.decided();
    // So is what the packs owe paid.
    if idle && !host.has_unsaved() && !host.owes() {
        return;
    }

    // What the blocks changed before now kept is gone before a script reads it.
    for &realm in realms {
        makes.follow(realm);
    }
    let know_realms = host.packs_in_realms().clone();
    let mut looked = named.look(&mut makes, realms);
    makes.lend(&mut looked);
    let mut boxes = BTreeMap::new();
    let mut creatures_made = Vec::new();
    let most = makes.settings.limits.storage_tick_bytes;
    let mut written = (Written::default(), most);
    // What the handlers of one event ask is made before the next runs: none decides on an
    // inventory or a cell that is about to change.
    let (back, mut ran) = host.run_each(looked, |mut looked, batch| {
        // The lands go back while the commands are made, and the inventories they touch.
        makes.take_back(&mut looked);
        let touched: BTreeSet<u32> = (batch.iter())
            .filter_map(|asked| About::of(&asked.command).touched_player())
            .collect();
        for player in &touched {
            if let Some(seen) = looked.players.get_mut(player)
                && let Some(inventory) = seen.inventory.take()
            {
                makes.inventories.give_back(seen.entity, inventory);
            }
        }
        let mut told = Vec::new();
        let mut changed = BTreeSet::new();
        let mut made = Made {
            looked: &mut looked,
            know_realms: &know_realms,
            written: &mut written,
            boxes: &mut boxes,
            creatures_made: &mut creatures_made,
            changed: &mut changed,
        };
        let mut refuse = |asked: &Asked, why: String, told: &mut Vec<_>| {
            let knows = know_realms.contains(pack_of(&asked.script));
            told.extend(refusal(asked, why, knows, &mut trouble));
        };
        let (together, mut batch) = Together::part(batch);
        if let Some(call) = &together {
            let done = makes.make_together(call, &mut made);
            let why = done.as_ref().err().map(|(_, why)| why.as_str());
            told.extend(call.ended(why));
            // What it asked beside goes with it.
            if let Err((asked, why)) = done {
                refuse(asked, why, &mut told);
                batch.clear();
            }
        }
        for asked in batch {
            if let Err(why) = makes.make(&asked, &mut made) {
                refuse(&asked, why, &mut told);
            }
        }
        for player in &touched {
            if let Some(seen) = looked.players.get_mut(player) {
                seen.inventory = makes.inventories.lend(seen.entity);
            }
        }
        for realm in changed {
            makes.follow(realm);
        }
        makes.lend(&mut looked);
        (looked, told)
    });
    host.count_refused(trouble.take_refused());
    let Some(mut looked) = back else {
        // Only a fault of the engine: what is left in memory is not the world.
        (makes.inventories).halt_saves("the script runtime lost the world lent to it");
        return;
    };
    makes.take_back(&mut looked);
    heard.0.extend(creatures_made);
    for seen in looked.players.into_values() {
        if let Some(inventory) = seen.inventory {
            makes.inventories.give_back(seen.entity, inventory);
        }
    }

    // Saved in this tick's batch, with the blocks and items of the same events.
    let noted = std::mem::take(&mut ran.changes);
    (makes.inventories).record_mod_data(noted.into_iter().map(|change| ModWrite {
        pack: change.pack,
        space: match change.space {
            Space::Storage => ModSpace::Storage,
            Space::Timers => ModSpace::Timers,
        },
        key: change.key,
        value: change.value,
    }));

    let lines = makes.settings.log_lines_per_tick;
    report(ran, lines, &mut trouble, &mut makes.lines);
}

/// `asked` was not made: counted for the log, and what its script is told of it, which `knows` of other realms than the main one
/// or is told of no place in them.
fn refusal(
    asked: &Asked,
    why: String,
    knows: bool,
    trouble: &mut Trouble,
) -> Option<(String, Event)> {
    debug!(script = %asked.script, "command refused: {why}");
    let mut heard = About::of(&asked.command).refused(why.clone());
    heard.at = heard.at.filter(|at| knows || at.realm.is_none());
    trouble.refuse(asked.script.clone(), heard.command.clone(), why);
    // A handler of refusals is told of none of its own, or it could loop for ever.
    (!asked.of_a_refusal).then(|| (asked.script.clone(), Event::ServerRefused(heard)))
}

/// Puts what the tick's scripts said in the server's log, `lines` of them at most, and says which are stopped.
fn report(ran: Tick, lines: usize, trouble: &mut Trouble, told: &mut Lines) {
    for failure in ran.failures {
        if failure.stopped {
            say_stopped(&failure, told);
        } else {
            trouble.fail(failure.script, failure.why);
        }
    }
    for (script, line) in ran.lines.iter().take(lines) {
        info!(script = %script, "{line}");
    }
    let left = ran.lines.len().saturating_sub(lines);
    trouble.leave_lines(u64::try_from(left).unwrap_or(u64::MAX));
    trouble.drop_events(ran.dropped);
    trouble.leave_blocks(ran.not_asked);
}

fn warn_of(missed: &Missed) {
    for (script, (events, why)) in &missed.failed {
        warn!(script = %script, events, "script failed, the events are lost: {why}");
    }
    if missed.not_asked > 0 {
        warn!(
            gave = missed.not_asked,
            "too many blocks went or creatures died at once: they gave what the packs say, no script was asked"
        );
    }
    if (missed.refused, missed.dropped, missed.lines) == (0, 0, 0) {
        return;
    }
    let (script, why) =
        (missed.last.as_ref()).map_or(("", ""), |(script, why)| (script.as_str(), why.as_str()));
    warn!(
        refused = missed.refused,
        events_dropped = missed.dropped,
        lines_left_out = missed.lines,
        script,
        "the scripts could not do all they asked; last refused: {why}"
    );
}

/// The middle of the floor of `cell`.
fn feet_of(cell: BlockPos) -> SubBlockPos {
    let corner = SubBlockPos::from_block(cell);
    let half = SubBlockPos::from_block(BlockPos::new(1, 0, 0)).x / 2;
    SubBlockPos::new(corner.x + half, corner.y, corner.z + half)
}

pub(super) fn block_pos(at: Pos) -> BlockPos {
    BlockPos::new(at.x, at.y, at.z)
}

/// The cell `at` of `realm` as scripts have it: the main one is not said.
pub(super) fn script_pos_in(realm: RealmId, at: BlockPos) -> Pos {
    Pos {
        realm: realm_told(realm),
        ..script_pos(at)
    }
}

/// The cell `at` of `world` as scripts have it.
pub(super) fn place_of(world: &VoxelWorld, at: BlockPos) -> Pos {
    Pos {
        realm: Some(world.number()).filter(|&number| number != 0),
        ..script_pos(at)
    }
}

/// How scripts are told of `realm`: nothing for the main one.
pub(super) fn realm_told(realm: RealmId) -> Option<u32> {
    (!realm.is_main()).then_some(realm.get())
}

pub(super) fn script_pos(at: BlockPos) -> Pos {
    Pos {
        x: at.x,
        y: at.y,
        z: at.z,
        realm: None,
    }
}

/// A `blocks.set` whose names are blocks of the world.
struct SetBlock {
    pos: BlockPos,
    /// What the cell has to hold, when that is asked.
    was: Option<BlockId>,
    to: BlockId,
}

impl SetBlock {
    /// `set`, or why it cannot be, in words.
    fn of(registry: &BlockRegistry, set: &BlocksSetCommand) -> Result<Self, String> {
        // Quoted and escaped: a script's text starts no line of the log.
        let id = |name: &String| {
            let known = registry.id_of(name);
            known.ok_or_else(|| format!("no block {name:?}"))
        };
        Ok(Self {
            pos: block_pos(set.at),
            was: set.was.as_ref().map(id).transpose()?,
            to: id(&set.block)?,
        })
    }

    fn make(
        &self,
        frame: &mut FrameEdits,
        ctx: &mut FlowContext<'_>,
        boxes: &[Aabb],
    ) -> Result<(), String> {
        let set = frame.set_block(ctx, boxes, self.pos, (self.was, self.to));
        set.map_err(|why| not_set(ctx.registry, why))
    }
}

/// Why a block was not set, in words.
fn not_set(registry: &BlockRegistry, why: NotSet) -> String {
    match why {
        NotSet::Holds(block) => format!("the cell holds {}", registry.name(block).unwrap_or("?")),
        why => why.to_string(),
    }
}

/// The event of `deed`, done in `realm`; `None` for a block without a name.
fn event(registry: &BlockRegistry, realm: RealmId, deed: Deed) -> Option<Event> {
    let player = deed.player.get();
    let (origin, part) = place_in_block(registry, deed.block, deed.pos);
    let told = |at| script_pos_in(realm, at);
    let (at, origin, part) = (told(deed.pos), told(origin), u32::from(part));
    let block = registry.name(deed.block)?.to_owned();
    let was = registry.name(deed.was)?.to_owned();
    let revision = deed.revision.0;
    Some(match deed.did {
        Did::Broke => Event::BlocksBroken(BlocksBrokenEvent {
            player,
            at,
            origin,
            part,
            block,
            was,
            revision,
        }),
        Did::Placed => Event::BlocksPlaced(BlocksPlacedEvent {
            player,
            at,
            origin,
            part,
            block,
            was,
            revision,
        }),
        Did::Used => Event::BlocksUsed(BlocksUsedEvent {
            player,
            at,
            origin,
            part,
            block,
            was,
            revision,
        }),
    })
}

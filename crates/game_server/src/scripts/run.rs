//! A tick of the scripts: what happened is queued for them, they run within their budget, then
//! each command they asked is judged as a player's action would be, and made or refused.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, PoisonError};

use bevy::ecs::system::SystemParam;
use bevy::log::{debug, info, warn};
use bevy::prelude::*;
use game_content::gauges::{GaugeTable, MAX_GAUGE_VALUE};
use game_content::modes::ModeTable;
use game_content::screens::ValueKind;
use game_content::statuses::MAX_STATUS_MS;
use game_persistence::{ModSpace, ModWrite};
use game_protocol::{
    BoundedText, EffectName, ParticlesStarted, PlayerId, ScreenValue, SoundName, SoundStarted,
    StartsAt,
};
use game_script::{
    Asked, BlocksBrokenEvent, BlocksPlacedEvent, BlocksSetCommand, BlocksUsedEvent, Command, Event,
    Hook, Pos, ServerRefusedEvent, Space, Tick, TransactionsEndedEvent, made_together, read_scalar,
};
use game_sim::{
    Blocks, Bodies, BodyState, GaugeNames, Items, PlayModes, PlayerInput, PlayerMode, PrevSimPos,
    Recipes, SimPos, SimVel, Statuses, VoxelWorld, status_ticks,
};
use game_voxel::{Aabb, BlockId, BlockPos, BlockRegistry, SUB_BLOCK_UNITS, SubBlockPos};

use super::block_data::{self, BlockWrites, Planned};
use super::containers::ScriptContainers;
use super::creatures::{Ground, ScriptCreatures};
use super::items::{self, Hands, Written, label_bytes};
use super::judge::Judged;
use super::log::{Missed, Trouble};
use super::screens::{self, Shown};
use super::sky::Sky;
use super::tell::Lines;
use super::world::{Looked, RecipeIndex, Seen, Vitals, place_in_block};
use super::{Happened, Heard, ScriptSettings, Scripts, hear, pack_of};
use crate::creatures::harmed::Attacker;
use crate::edit::{Deed, Did, FlowContext, FrameEdits, NotSet};
use crate::effects::{ParticlesAsked, SoundsAsked};
use crate::emotes::Emoting;
use crate::gauges::{BodyRules, Dead, GaugeRules, Lasting, Moment, PlayerGauges, Source};
use crate::inventory::{Changes, ItemSystem, SelectedSlot, WornItems, label_name};
use crate::mechanisms::BlockScripts;
use crate::mechanisms::networks::Networks;
use crate::protected::{Area, AreaRules, Areas};
use crate::screens::{Lists, OnScreen, PackScreens, ScreenSession};
use crate::session::{
    ModeSwitch, NotChanged, Placing, SessionPlayer, Sessions, Teleported, any_in_world,
};
use crate::world::{LoadedChunks, WorldClock, WorldLimits};

/// The players of the world, as scripts see them and as blocks would close on them.
#[derive(SystemParam)]
pub(super) struct Present<'w, 's> {
    players: Query<
        'w,
        's,
        (
            Entity,
            &'static SessionPlayer,
            &'static SimPos,
            Option<&'static BodyState>,
            Option<&'static SelectedSlot>,
            Option<&'static mut PlayerGauges>,
            Option<&'static mut Statuses>,
            Option<&'static mut ScreenSession>,
            Has<Dead>,
            Option<&'static PlayerInput>,
            Option<&'static PlayerMode>,
        ),
    >,
    screens: Res<'w, PackScreens>,
    lists: Res<'w, Lists>,
    bodies: Res<'w, Bodies>,
    sessions: Res<'w, Sessions>,
    gauge_rules: Option<Res<'w, GaugeRules>>,
    gauge_names: Option<Res<'w, GaugeNames>>,
    body_rules: Option<Res<'w, BodyRules>>,
    modes: PlayModes<'w>,
}

impl Present<'_, '_> {
    /// Each player as scripts see it, with its inventory moved out: [`give_back`].
    fn seen(
        &self,
        items: &mut ItemSystem<'_, '_>,
        at_tick: (u64, game_sim::Tick),
    ) -> BTreeMap<u32, Seen> {
        let rules = self.gauge_rules.as_deref().map(|rules| &rules.0);
        self.players
            .iter()
            .map(
                |(entity, session, at, _, slot, gauges, statuses, screen, _, input, mode)| {
                    let feet = at.0.block();
                    let seen = Seen {
                        screen: Shown::of(&self.screens.defs, screen),
                        entity,
                        feet: (feet.x, feet.y, feet.z),
                        slot: slot.map(|slot| slot.0),
                        look: input.map_or((0, 0), |input| (input.0.yaw, input.0.pitch)),
                        inventory: items.lend(entity),
                        vitals: Vitals::of(gauges, statuses, rules, at_tick),
                        mode: mode.map(|mode| mode.0),
                    };
                    (session.player.get(), seen)
                },
            )
            .collect()
    }

    /// Every player's box, but the dead ones', which nobody sees.
    fn boxes(&self) -> Vec<Aabb> {
        self.players
            .iter()
            .filter(|(.., dead, _, _)| !dead)
            .map(|(_, _, at, body, ..)| self.bodies.of(body).aabb(at.0))
            .collect()
    }

    /// Whether the player `entity` is within the world with its feet in the middle of `cell`.
    fn has_room(&self, entity: Entity, cell: BlockPos) -> bool {
        self.players
            .get(entity)
            .is_ok_and(|(_, _, _, body, ..)| any_in_world(self.bodies.motion(body), feet_of(cell)))
    }

    /// The middle of the body of the player `entity`, about: where what is given it goes.
    pub(super) fn waist(&self, entity: Entity) -> Option<SubBlockPos> {
        let (_, _, at, ..) = self.players.get(entity).ok()?;
        let SubBlockPos { x, y, z } = at.0;
        Some(SubBlockPos::new(x, y.saturating_add(SUB_BLOCK_UNITS), z))
    }

    /// The player `player` as one whose blow a creature takes.
    fn attacker(&self, player: u32) -> Result<Attacker, &'static str> {
        let entity = self.living(player)?;
        let found = self.players.get(entity).map_err(|_| "the player left")?;
        let (_, session, at, body, .., mode) = found;
        Ok(Attacker {
            player: session.player,
            feet: at.0,
            eyes: self.bodies.of(body).eyes,
            sensed: self.modes.rules(mode).sensed,
            with: None,
        })
    }

    pub(super) fn entity(&self, player: u32) -> Option<Entity> {
        self.sessions.entity_of(PlayerId::new(player)?)
    }

    /// Whether `player` is in the world and dead.
    fn is_dead(&self, player: u32) -> bool {
        (self.entity(player)).is_some_and(|player| {
            let found = self.players.get(player);
            found.is_ok_and(|(.., dead, _, _)| dead)
        })
    }

    /// What `seen` reads of its player's gauges and statuses, copied again after a change.
    fn read_again(&self, seen: &mut Seen, at_tick: (u64, game_sim::Tick)) {
        let Ok((.., gauges, statuses, _, _, _, _)) = self.players.get(seen.entity) else {
            return;
        };
        let rules = self.gauge_rules.as_deref().map(|rules| &rules.0);
        seen.vitals = Vitals::of(gauges, statuses, rules, at_tick);
    }

    /// The entity of a player in the world and alive.
    pub(super) fn living(&self, player: u32) -> Result<Entity, &'static str> {
        let entity = self.entity(player).ok_or("the player left")?;
        if self.is_dead(player) {
            return Err("the player is dead");
        }
        Ok(entity)
    }

    /// Gives the gauge `gauge` of `player` what `to` gives from what it holds, in thousandths.
    /// Nothing of it is told to the scripts.
    fn set_gauge(
        &mut self,
        player: u32,
        gauge: &str,
        now: u64,
        to: impl FnOnce(i32) -> i32,
    ) -> Result<(), String> {
        let names = self.gauge_names.as_deref();
        let number = names.and_then(|names| names.number(gauge));
        let (Some(number), Some(names), Some(rules)) = (number, names, self.gauge_rules.as_deref())
        else {
            return Err(format!("no gauge {gauge:?}"));
        };
        let entity = self.living(player)?;
        let none = "the player has no gauges";
        let Ok((.., Some(mut gauges), _, _, _, _, _)) = self.players.get_mut(entity) else {
            return Err(none.to_owned());
        };
        let held = gauges.value(rules, number, now).ok_or(none)?;
        let mark = gauges.news_mark();
        gauges.set(rules, number, to(held), now).ok_or(none)?;
        gauges.hush(rules, names, now, mark);
        Ok(())
    }

    /// Does `ask` to the statuses of `player` and what they act on. Nothing of it is told to the
    /// scripts.
    fn with_lasting(
        &mut self,
        player: u32,
        at: Moment,
        now: u64,
        ask: impl FnOnce(&BodyRules, &mut Lasting<'_, '_>) -> Result<(), String>,
    ) -> Result<(), String> {
        let (Some(bodies), Some(rules), Some(names)) = (
            self.body_rules.as_deref(),
            self.gauge_rules.as_deref(),
            self.gauge_names.as_deref(),
        ) else {
            return Err("the server has no gauges".to_owned());
        };
        let entity = self.living(player)?;
        let Ok((.., Some(mut gauges), Some(mut statuses), _, _, _, _)) =
            self.players.get_mut(entity)
        else {
            return Err("the player has no statuses".to_owned());
        };
        let mark = gauges.news_mark();
        let done = ask(
            bodies,
            &mut Lasting {
                bodies,
                rules,
                gauges: &mut gauges,
                statuses: &mut statuses,
                at,
            },
        );
        gauges.hush(rules, names, now, mark);
        done
    }

    /// Does `ask` with the screen named `name` and the session of the player `player`.
    fn with_screen(
        &mut self,
        player: u32,
        name: &str,
        ask: impl FnOnce(u16, OnScreen<'_>, &mut ScreenSession) -> Result<(), String>,
    ) -> Result<(), String> {
        let number = self.screens.defs.number_of(name);
        let Some((number, shown)) =
            number.and_then(|number| Some((number, self.screens.on(number, &self.lists)?)))
        else {
            return Err(format!("no screen {name:?}"));
        };
        let entity = self.entity(player).ok_or("the player left")?;
        let Ok((.., Some(mut session), _, _, _)) = self.players.get_mut(entity) else {
            return Err("the player has no screens".to_owned());
        };
        ask(number, shown, &mut session)
    }

    /// As [`Self::with_screen`], if the player has that screen open.
    fn with_open(
        &mut self,
        player: u32,
        name: &str,
        ask: impl FnOnce(OnScreen<'_>, &mut ScreenSession) -> Result<(), String>,
    ) -> Result<(), String> {
        self.with_screen(player, name, |number, shown, session| {
            if session.current() != Some(number) {
                return Err("the player does not have that screen open".to_owned());
            }
            ask(shown, session)
        })
    }

    /// The screen that `seen` has open, copied again after a change.
    fn read_screen(&self, seen: &mut Seen) {
        if let Ok((.., screen, _, _, _)) = self.players.get(seen.entity) {
            seen.screen = Shown::of(&self.screens.defs, screen);
        }
    }

    /// Puts `player` in the mode named `name`: its number, and whether a screen is still open: a change closes
    /// it. Nothing of it is told to the scripts.
    fn set_mode(
        &mut self,
        switch: &mut ModeSwitch<'_, '_>,
        (player, name): (u32, &str),
        items: &mut ItemSystem<'_, '_>,
        world: &VoxelWorld,
    ) -> Result<(u8, bool), String> {
        let unknown = || format!("no mode {name:?}");
        let to = (switch.modes())
            .and_then(|modes| modes.number(name))
            .ok_or_else(unknown)?;
        let entity = self.entity(player).ok_or("the player left")?;
        let screen = match self.players.get_mut(entity) {
            Ok((.., screen, _, _, _)) => screen,
            Err(_) => None,
        };
        match switch.change(entity, to, screen, items, Some(world)) {
            Ok(_) => {
                let shows = (self.players.get(entity).ok())
                    .and_then(|(.., screen, _, _, _)| screen?.current())
                    .is_some();
                Ok((to, shows))
            }
            Err(NotChanged::NoMode) => Err(unknown()),
            Err(NotChanged::NoPlayer) => Err("the player left".to_owned()),
            Err(NotChanged::NotSaving) => Err("the world does not save now".to_owned()),
            Err(NotChanged::TooManySets) => {
                Err("the player has as many inventories aside as one may".to_owned())
            }
        }
    }

    /// Sets the value `name` of the screen `screen`, which the player has open: `make` gives
    /// it from the value's kind, `None` for one of another kind or past its bounds.
    fn set_value(
        &mut self,
        player: u32,
        screen: &str,
        name: &str,
        make: impl FnOnce(ValueKind) -> Option<ScreenValue>,
    ) -> Result<(), String> {
        self.with_open(player, screen, |shown, session| {
            let definition = shown.definition;
            let found = (definition.values.iter())
                .position(|value| value.name == name)
                .and_then(|at| Some((u8::try_from(at).ok()?, definition.values.get(at)?.kind)));
            let Some((at, kind)) = found else {
                return Err(format!("the screen has no value {name:?}"));
            };
            let now = make(kind).ok_or("the value is not of its kind or past its bounds")?;
            if session.tell(at, now) {
                Ok(())
            } else {
                Err("too many values in this tick".to_owned())
            }
        })
    }
}

pub(super) fn run_scripts(
    scripts: ResMut<'_, Scripts>,
    mut heard: ResMut<'_, Heard>,
    mut frame: ResMut<'_, FrameEdits>,
    chunks: LoadedChunks<'_>,
    blocks: Res<'_, Blocks>,
    (items, scripted, mut writes, networks): (
        Option<Res<'_, Items>>,
        Option<Res<'_, BlockScripts>>,
        BlockWrites<'_>,
        Option<Res<'_, Networks>>,
    ),
    mut present: Present<'_, '_>,
    mut inventories: ItemSystem<'_, '_>,
    // Those that are only asked of, as one parameter: a system takes so many.
    mut asked_of: (
        ResMut<'_, ParticlesAsked>,
        ResMut<'_, Areas>,
        ResMut<'_, Lines>,
        ResMut<'_, SoundsAsked>,
        // The two look at what a player is at.
        ParamSet<'_, '_, (Emoting<'_, '_>, ModeSwitch<'_, '_>)>,
    ),
    (settings, judged, world_limits): (
        Res<'_, ScriptSettings>,
        Res<'_, Judged>,
        Res<'_, WorldLimits>,
    ),
    (tick, clock): (Res<'_, game_sim::Tick>, Res<'_, WorldClock>),
    mut sky: Sky<'_, '_>,
    (mut containers, mut creatures): (ScriptContainers<'_, '_>, ScriptCreatures<'_, '_>),
    // What scripts read by names, copied once: the world's blocks, gauges and modes never change.
    (
        mut registry,
        mut gauge_names,
        mut item_types,
        mut mode_table,
        mut recipe_index,
        recipes,
        worn,
    ): (
        Local<'_, Option<Arc<game_voxel::BlockRegistry>>>,
        Local<'_, Option<Arc<GaugeTable>>>,
        Local<'_, Option<Arc<Items>>>,
        Local<'_, Option<Arc<ModeTable>>>,
        Local<'_, Option<Arc<RecipeIndex>>>,
        Option<Res<'_, Recipes>>,
        Option<Res<'_, WornItems>>,
    ),
    mut trouble: Local<'_, Trouble>,
    mut commands: Commands<'_, '_>,
) {
    if let Some(missed) = trouble.due(tick.0, settings.warn_interval_ticks) {
        warn_of(&missed);
    }
    let mut host = scripts.0.lock().unwrap_or_else(PoisonError::into_inner);
    let lost = std::mem::take(&mut judged.0.lock().unwrap_or_else(PoisonError::into_inner).lost);
    if lost {
        inventories.halt_saves("the script runtime lost the world lent to it");
        return;
    }
    // The names scripts read blocks by: copied once, the world's blocks never change.
    let registry = registry.get_or_insert_with(|| Arc::new(blocks.0.clone()));
    heard.take_deeds(&mut frame);
    host.set_clock(clock.ticks(), game_sim::TICK_HZ);
    let rested = inventories.take_rested();
    if let Some(scripted) = scripted.as_deref().filter(|_| !rested.is_empty()) {
        hear::rested(&mut heard, &blocks, &chunks.world, scripted, rested);
    }
    if recipe_index.is_none() {
        *recipe_index = recipes.map(|recipes| Arc::new(RecipeIndex::of(&recipes.0)));
    }
    for happened in heard.0.drain(..) {
        let event = match happened {
            Happened::Did(deed) => event(registry, deed),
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
    for event in sky.news(clock.ticks()).into_iter().flatten() {
        host.push(event);
    }
    for (script, event) in containers.news() {
        host.tell(&script, event);
    }
    // A player's own emotes wait for a script's word while one decides them.
    asked_of
        .4
        .p0()
        .scripts_decide(host.hears(Hook::EmotesAsked));
    // Every death of this run is queued by now.
    creatures.forget_remains(|| host.unheard_deaths());
    if host.waiting() == 0 && !host.has_due(clock.ticks()) && !host.decided() {
        return;
    }

    let LoadedChunks {
        mut world,
        mut messages,
        mut residency,
    } = chunks;
    // Read first: nothing runs between the world's leaving and its coming back.
    let next = game_sim::Tick(tick.0.wrapping_add(1));
    let at_tick = (clock.ticks(), next);
    let moment = Moment::after(*tick, *clock);
    let players = present.seen(&mut inventories, at_tick);
    // What the blocks changed before now kept is gone before a script reads it.
    writes.follow(&mut frame, registry, inventories.saves());
    let looked =
        Looked {
            // Lent without copying a chunk: a change would be seen by nothing else.
            world: std::mem::take(world.bypass_change_detection()),
            messages: std::mem::take(messages.bypass_change_detection()),
            blocks: Arc::clone(registry),
            players,
            now: clock.ticks(),
            sky: sky.view(clock.ticks()),
            container_slots: containers.slots(),
            containers: containers.lend(),
            items: Arc::clone(
                item_types
                    .get_or_insert_with(|| Arc::new(items.as_deref().cloned().unwrap_or_default())),
            ),
            worn: (worn.as_ref()).map_or_else(Arc::default, |worn| Arc::clone(&worn.0)),
            scripted: scripted.as_deref().cloned().unwrap_or_default(),
            data: writes.shared(),
            reservoirs: writes.reservoirs(),
            fluids: writes.lend(),
            networks: networks.as_deref().cloned().unwrap_or_default(),
            ground: inventories.lend_ground(),
            creature_kinds: creatures.kinds(),
            creatures: creatures.lend(),
            remains: creatures.remains(),
            recipes: recipe_index.clone().unwrap_or_default(),
            modes: Arc::clone(mode_table.get_or_insert_with(|| {
                Arc::new(asked_of.4.p1().modes().cloned().unwrap_or_default())
            })),
            gauge_names: Arc::clone(gauge_names.get_or_insert_with(|| {
                let names = present.gauge_names.as_deref();
                Arc::new(names.map_or_else(GaugeTable::default, |names| names.0.clone()))
            })),
        };
    let boxes = present.boxes();
    // What scripts are told of the creatures they asked for, heard at the next run.
    let mut creatures_made = Vec::new();
    let mut made = 0_usize;
    let mut written = (Written::default(), settings.limits.storage_tick_bytes);
    // What the handlers of one event ask is made before the next runs: none decides on an
    // inventory or a cell that is about to change.
    let (back, mut ran) = host.run_each(looked, |mut looked, batch| {
        // The world goes back while the commands are made, and the inventories they touch.
        *world.bypass_change_detection() = std::mem::take(&mut looked.world);
        *messages.bypass_change_detection() = std::mem::take(&mut looked.messages);
        containers.give_back(std::mem::take(&mut looked.containers));
        writes.give_back(std::mem::take(&mut looked.fluids));
        inventories.give_back_ground(std::mem::take(&mut looked.ground));
        creatures.give_back(std::mem::take(&mut looked.creatures));
        let touched: BTreeSet<u32> = (batch.iter())
            .filter_map(|asked| items::touched_player(&asked.command))
            .collect();
        for player in &touched {
            if let Some(seen) = looked.players.get_mut(player)
                && let Some(inventory) = seen.inventory.take()
            {
                inventories.give_back(seen.entity, inventory);
            }
        }
        let mut told = Vec::new();
        let mut ctx = FlowContext {
            world: &mut world,
            registry: &blocks,
            residency: &mut residency,
            caps: world_limits.modified_caps(),
            messages: &mut messages,
            now: tick.0,
        };
        // A call that opens a transaction, or writes data: what it asks of items, fluids and data, and
        // the blocks it sets (those where it writes, without a transaction), are made before the
        // rest, or nothing it asked is.
        let mut batch = batch;
        let opens = |asked: &Asked| matches!(asked.command, Command::TransactionsOpen(_));
        let transaction = batch.iter().position(opens).map(|at| batch.remove(at));
        let reopened = batch.iter().any(opens);
        batch.retain(|asked| !opens(asked));
        if transaction.is_some() || batch.iter().any(|asked| made_together(&asked.command)) {
            let (together, rest) = block_data::part(batch, transaction.is_some());
            batch = rest;
            made = (together.iter())
                .map(|asked| items::cost(&asked.command))
                .fold(made, usize::saturating_add)
                .saturating_add(usize::from(transaction.is_some()));
            let saving = inventories.saves().accepts_edits();
            let mut hands = Hands {
                items: items.as_deref(),
                inventories: &mut inventories,
                containers: &mut containers,
                present: &present,
                world: ctx.world,
            };
            let mut changes = Changes::default();
            let mut planned = Planned::default();
            let mut sets: Vec<(&Asked, SetBlock)> = Vec::new();
            let mut about_items = None;
            let mut failed = None;
            if let Some(open) = &transaction {
                let why = if reopened {
                    Some("a call opens one transaction")
                } else if made > settings.commands_per_tick {
                    Some("too many commands in this tick")
                } else {
                    None
                };
                failed = why.map(|why| (open, why.to_owned()));
            }
            for asked in &together {
                if failed.is_some() {
                    break;
                }
                let pack = pack_of(&asked.script);
                let done = if made > settings.commands_per_tick {
                    Err("too many commands in this tick".to_owned())
                } else {
                    match &asked.command {
                        Command::BlocksSet(set) => SetBlock::of(ctx.registry, set).map(|set| {
                            planned.places((hands.world, ctx.registry), set.pos, set.to);
                            sets.push((asked, set));
                        }),
                        Command::BlocksSetData(set) => writes.work_out(
                            &mut planned,
                            (hands.world, ctx.registry),
                            block_pos(set.at),
                            (pack, set.value.as_deref()),
                            saving,
                            &mut written,
                        ),
                        Command::BlocksSetLabel(set) => {
                            label_bytes(&set.lines, set.bar).and_then(|label| {
                                writes.work_out(
                                    &mut planned,
                                    (hands.world, ctx.registry),
                                    block_pos(set.at),
                                    (&label_name(pack), label.as_deref()),
                                    saving,
                                    &mut written,
                                )
                            })
                        }
                        command @ (Command::FluidsPut(_)
                        | Command::FluidsTake(_)
                        | Command::FluidsMove(_)) => {
                            writes.pour(&mut planned, (hands.world, ctx.registry), command, saving)
                        }
                        command => {
                            about_items = Some(asked);
                            hands.work_out(&mut changes, command, (pack, true), &mut written)
                        }
                    }
                };
                if let Err(why) = done {
                    failed = Some((asked, why));
                    break;
                }
            }
            if failed.is_none()
                && let Some(open) = &transaction
            {
                // All of them or none: a block once set is not taken back.
                let places: Vec<_> = (sets.iter())
                    .map(|(_, set)| (set.pos, (set.was, set.to)))
                    .collect();
                frame.quietly(open.of_a_change, open.of_a_network);
                if let Err((index, why)) = frame.set_blocks(&mut ctx, &boxes, &places)
                    && let Some(&(asked, _)) = sets.get(index)
                {
                    failed = Some((asked, not_set(ctx.registry, why)));
                }
                frame.quietly(false, false);
            } else if failed.is_none() {
                for (asked, set) in &sets {
                    frame.quietly(asked.of_a_change, asked.of_a_network);
                    let made = set.make(&mut frame, &mut ctx, &boxes);
                    frame.quietly(false, false);
                    if let Err(why) = made {
                        failed = Some((*asked, why));
                        break;
                    }
                }
            }
            if failed.is_none()
                && let Some(last) = about_items
            {
                let mut hands = Hands {
                    items: items.as_deref(),
                    inventories: &mut inventories,
                    containers: &mut containers,
                    present: &present,
                    world: ctx.world,
                };
                if let Err(why) = hands.commit(&mut changes) {
                    failed = Some((last, why));
                }
            }
            if let Some(open) = &transaction
                && let Command::TransactionsOpen(opened) = &open.command
            {
                let why = failed.as_ref().map(|(_, why)| why.clone());
                let ended = TransactionsEndedEvent {
                    tag: opened.tag.clone(),
                    done: why.is_none(),
                    why,
                    player: opened.player,
                };
                told.push((open.script.clone(), Event::TransactionsEnded(ended)));
            }
            match failed {
                None => writes.commit(planned, &mut frame, ctx.registry, inventories.saves()),
                Some((asked, why)) => {
                    refuse(asked, why, &mut told, &mut trouble);
                    batch.clear();
                }
            }
        }
        for asked in batch {
            made = made.saturating_add(items::cost(&asked.command));
            let refused: Option<String> = if made > settings.commands_per_tick {
                Some("too many commands in this tick".to_owned())
            } else {
                match &asked.command {
                    // A decision takes its own before they come here.
                    Command::BlocksRefuse(_)
                    | Command::ContainersRefuse(_)
                    | Command::ItemsRefuse(_) => Some("only while an action is decided".to_owned()),
                    // Taken apart above: never among the rest.
                    Command::BlocksSetData(_) | Command::BlocksSetLabel(_) => None,
                    Command::TransactionsOpen(_) => None,
                    // The runtime takes these before they come here.
                    Command::ModsSend(_) => None,
                    Command::BlocksSet(set) => {
                        frame.quietly(asked.of_a_change, asked.of_a_network);
                        let done = SetBlock::of(ctx.registry, set)
                            .and_then(|set| set.make(&mut frame, &mut ctx, &boxes));
                        frame.quietly(false, false);
                        done.err()
                    }
                    Command::PlayersTeleport(to) => {
                        let cell = block_pos(to.at);
                        match present.entity(to.player) {
                            _ if !cell.is_in_world() => {
                                Some("the cell is past the world's edge".to_owned())
                            }
                            None => Some("the player left".to_owned()),
                            Some(entity) if !present.has_room(entity, cell) => {
                                Some("that is past the world's edge for a player".to_owned())
                            }
                            Some(entity) => {
                                commands.entity(entity).insert(put_at(cell, *tick));
                                // Where later handlers find the player.
                                if let Some(seen) = looked.players.get_mut(&to.player) {
                                    seen.feet = (cell.x, cell.y, cell.z);
                                }
                                None
                            }
                        }
                    }
                    Command::PlayersTell(tell) => match present.entity(tell.player) {
                        None => Some("the player left".to_owned()),
                        Some(entity) => (asked_of.2.tell(entity, &tell.text, tell.seconds))
                            .err()
                            .map(str::to_owned),
                    },
                    Command::ScreensOpen(open) if present.is_dead(open.player) => {
                        Some("the player is dead".to_owned())
                    }
                    Command::ScreensOpen(open) => {
                        let done =
                            present.with_screen(open.player, &open.screen, |number, _, on| {
                                on.open(number);
                                Ok(())
                            });
                        if done.is_ok()
                            && let Some(seen) = looked.players.get_mut(&open.player)
                        {
                            present.read_screen(seen);
                        }
                        done.err()
                    }
                    Command::ScreensClose(close) => {
                        let done = present.with_open(close.player, &close.screen, |_, on| {
                            on.dismiss();
                            Ok(())
                        });
                        if done.is_ok()
                            && let Some(seen) = looked.players.get_mut(&close.player)
                        {
                            seen.screen = None;
                        }
                        done.err()
                    }
                    Command::ScreensSetNumber(set) => present
                        .set_value(set.player, &set.screen, &set.name, |kind| match kind {
                            ValueKind::Number { min, max } => (min..=max)
                                .contains(&set.number)
                                .then_some(ScreenValue::Number(set.number)),
                            _ => None,
                        })
                        .err(),
                    Command::ScreensSetFlag(set) => present
                        .set_value(set.player, &set.screen, &set.name, |kind| {
                            (kind == ValueKind::Flag).then_some(ScreenValue::Flag(set.flag))
                        })
                        .err(),
                    Command::ScreensSetText(set) => present
                        .set_value(set.player, &set.screen, &set.name, |kind| match kind {
                            ValueKind::Text { max_length }
                                if set.text.chars().count() <= usize::from(max_length) =>
                            {
                                BoundedText::new(&set.text).map(ScreenValue::Text)
                            }
                            _ => None,
                        })
                        .err(),
                    Command::ScreensSetItem(set) => {
                        let id_of = |name: &str| items.as_deref()?.id_of(name);
                        match screens::shown_item(set.item.as_deref(), set.count, id_of) {
                            Err(why) => Some(why.to_owned()),
                            Ok(shown) => present
                                .set_value(set.player, &set.screen, &set.name, |kind| {
                                    (kind == ValueKind::Item).then_some(ScreenValue::Item(shown))
                                })
                                .err(),
                        }
                    }
                    Command::ScreensSetInput(set) => {
                        let to = read_scalar(&set.value);
                        let done = present.with_open(set.player, &set.screen, |shown, on| {
                            screens::set((shown, on), &set.name, to.as_ref())
                        });
                        if done.is_ok()
                            && let Some(seen) = looked.players.get_mut(&set.player)
                        {
                            present.read_screen(seen);
                        }
                        done.err()
                    }
                    Command::ScreensRefuseOption(set) => present
                        .with_open(set.player, &set.screen, |shown, on| {
                            let option = (set.name.as_str(), set.option.as_str());
                            screens::refuse((shown.definition, on), option, Some(&set.reason))
                        })
                        .err(),
                    Command::ScreensAllowOption(set) => present
                        .with_open(set.player, &set.screen, |shown, on| {
                            let option = (set.name.as_str(), set.option.as_str());
                            screens::refuse((shown.definition, on), option, None)
                        })
                        .err(),
                    Command::ContainersLoad(load) => containers
                        .load(
                            &asked.script,
                            block_pos(load.at),
                            asked.of_a_refusal,
                            ctx.world,
                        )
                        .err()
                        .map(str::to_owned),
                    command @ (Command::ItemsGive(_)
                    | Command::ItemsTake(_)
                    | Command::ItemsTakeSlot(_)
                    | Command::ItemsSetData(_)
                    | Command::ItemsSetLabel(_)
                    | Command::ContainersSetLabel(_)
                    | Command::ContainersGive(_)
                    | Command::ContainersTake(_)
                    | Command::ContainersTakeSlot(_)
                    | Command::ContainersSetData(_)
                    | Command::ContainersDeposit(_)
                    | Command::ContainersWithdraw(_)
                    | Command::ItemsPutInside(_)
                    | Command::ItemsTakeInside(_)
                    | Command::ContainersPutInside(_)
                    | Command::ContainersTakeInside(_)
                    | Command::ItemsCraft(_)
                    | Command::ContainersCraft(_)
                    | Command::GroundDrop(_)
                    | Command::GroundTake(_)
                    | Command::GroundStore(_)
                    | Command::GroundGive(_)
                    | Command::GroundEjectContainer(_)
                    | Command::GroundEjectPlayer(_)) => {
                        let mut hands = Hands {
                            items: items.as_deref(),
                            inventories: &mut inventories,
                            containers: &mut containers,
                            present: &present,
                            world: ctx.world,
                        };
                        let mut changes = Changes::default();
                        let pack = pack_of(&asked.script);
                        hands
                            .work_out(&mut changes, command, (pack, false), &mut written)
                            .and_then(|()| hands.commit(&mut changes))
                            .err()
                    }
                    command @ (Command::FluidsPut(_)
                    | Command::FluidsTake(_)
                    | Command::FluidsMove(_)) => {
                        // What the blocks set before it replaced held is gone.
                        writes.follow(&mut frame, ctx.registry, inventories.saves());
                        let saving = inventories.saves().accepts_edits();
                        let mut planned = Planned::default();
                        let cells = (&*ctx.world, ctx.registry);
                        let done = writes.pour(&mut planned, cells, command, saving);
                        if done.is_ok() {
                            let saves = inventories.saves();
                            writes.commit(planned, &mut frame, ctx.registry, saves);
                        }
                        done.err()
                    }
                    command @ (Command::CreaturesSpawn(_)
                    | Command::CreaturesRemove(_)
                    | Command::CreaturesAdd(_)
                    | Command::CreaturesHarm(_)
                    | Command::CreaturesSetData(_)) => {
                        let by = match command {
                            Command::CreaturesHarm(harm) => {
                                harm.by.map(|player| present.attacker(player)).transpose()
                            }
                            _ => Ok(None),
                        };
                        let ground = Ground {
                            world: ctx.world,
                            blocks: &blocks,
                            bodies: &present.bodies,
                            areas: &asked_of.1,
                            saving: inventories.saves().accepts_edits(),
                        };
                        let pack = pack_of(&asked.script);
                        let kept = match command {
                            Command::CreaturesSetData(set) => {
                                set.value.as_ref().map_or(0, Vec::len)
                            }
                            _ => 0,
                        };
                        let done = by.map_err(str::to_owned).and_then(|by| {
                            written.0.add(pack, kept, written.1)?;
                            creatures.ask(command, &ground, (pack, by))
                        });
                        match done {
                            Ok(event) => {
                                let told = |event| Happened::Told(asked.script.clone(), event);
                                creatures_made.extend(event.map(told));
                                None
                            }
                            Err(why) => Some(why),
                        }
                    }
                    Command::TimeSet(set) => {
                        sky.set_hour(set.hour, at_tick.0, inventories.saves()).err()
                    }
                    Command::TimeSetRate(set) => sky
                        .set_rate(set.times, at_tick.0, inventories.saves())
                        .err(),
                    Command::WeatherSet(set) => sky
                        .set_weather(&set.weather, set.seconds, at_tick.0, inventories.saves())
                        .err(),
                    Command::WeatherFree => sky.free_weather(at_tick.0, inventories.saves()).err(),
                    Command::GaugesAdd(add) => match thousandths(add.amount) {
                        None => Some("the amount is no number or past a million".to_owned()),
                        Some(amount) => present
                            .set_gauge(add.player, &add.gauge, at_tick.0, |held| {
                                held.saturating_add(amount)
                            })
                            .err(),
                    },
                    Command::GaugesSet(set) => match thousandths(set.value) {
                        None => Some("the value is no number or past a million".to_owned()),
                        Some(value) => present
                            .set_gauge(set.player, &set.gauge, at_tick.0, |_| value)
                            .err(),
                    },
                    Command::StatusesGive(give) => match give.seconds.map(duration).transpose() {
                        Err(why) => Some(why.to_owned()),
                        Ok(lasts) => present
                            .with_lasting(give.player, moment, at_tick.0, |bodies, on| {
                                let kind = status_of(bodies, &give.status)?;
                                let kept = "the player keeps that status as it is, or has too many";
                                on.give(kind, lasts)
                                    .then_some(())
                                    .ok_or_else(|| kept.to_owned())
                            })
                            .err(),
                    },
                    Command::StatusesTake(take) => present
                        .with_lasting(take.player, moment, at_tick.0, |bodies, on| {
                            let kind = status_of(bodies, &take.status)?;
                            (on.end(kind).then_some(()))
                                .ok_or_else(|| "the player does not have that status".to_owned())
                        })
                        .err(),
                    Command::HarmsDeal(deal) => match thousandths(deal.amount) {
                        Some(amount) if amount > 0 => present
                            .with_lasting(deal.player, moment, at_tick.0, |bodies, on| {
                                let kind = (bodies.touch.kind(&deal.harm))
                                    .ok_or_else(|| format!("no harm {:?}", deal.harm))?;
                                on.deal(kind, amount, Source::Script);
                                Ok(())
                            })
                            .err(),
                        _ => Some("a harm takes more than 0, a million at most".to_owned()),
                    },
                    Command::AreasProtect(area) => {
                        let pack = pack_of(&asked.script);
                        let (first, second) = (block_pos(area.first), block_pos(area.second));
                        let rules = AreaRules {
                            usable: area.usable,
                            harmless: area.harmless,
                        };
                        let new = Area::new(first, second, &area.allowed, rules);
                        let saved = new.encode();
                        if asked_of.1.protect(settings.areas, pack, &area.name, new) {
                            inventories.record_mod_data([area_write(
                                pack,
                                &area.name,
                                Some(saved),
                            )]);
                            None
                        } else {
                            Some("the mod protects as many areas as it may".to_owned())
                        }
                    }
                    Command::AreasRelease(area) => {
                        let pack = pack_of(&asked.script);
                        if asked_of.1.release(pack, &area.name) {
                            inventories.record_mod_data([area_write(pack, &area.name, None)]);
                            None
                        } else {
                            Some(format!("no area {:?}", area.name))
                        }
                    }
                    Command::ParticlesEmit(emit) => {
                        let at = block_pos(emit.at);
                        match EffectName::new(&emit.effect) {
                            None => Some("no effect name".to_owned()),
                            Some(_) if !at.is_in_world() => {
                                Some("the cell is past the world's edge".to_owned())
                            }
                            Some(effect) => {
                                let at = StartsAt::Block(at);
                                (!asked_of.0.ask(ParticlesStarted { effect, at }))
                                    .then(|| "too many particles in this tick".to_owned())
                            }
                        }
                    }
                    Command::SoundsPlay(play) => {
                        let at = block_pos(play.at);
                        match SoundName::new(&play.sound) {
                            None => Some("no sound name".to_owned()),
                            Some(_) if !at.is_in_world() => {
                                Some("the cell is past the world's edge".to_owned())
                            }
                            Some(sound) => {
                                let at = StartsAt::Block(at);
                                (!asked_of.3.ask(SoundStarted { sound, at }))
                                    .then(|| "too many sounds in this tick".to_owned())
                            }
                        }
                    }
                    Command::ModesSet(set) => {
                        let asked = (set.player, set.mode.as_str());
                        let mut modes = asked_of.4.p1();
                        match present.set_mode(&mut modes, asked, &mut inventories, ctx.world) {
                            // What later handlers read; its inventory is lent to them again below.
                            Ok((mode, shows)) => {
                                if let Some(seen) = looked.players.get_mut(&set.player) {
                                    seen.mode = Some(mode);
                                    seen.screen = seen.screen.take().filter(|_| shows);
                                }
                                None
                            }
                            Err(why) => Some(why),
                        }
                    }
                    Command::EmotesPlay(play) => match present.entity(play.player) {
                        Some(entity) => {
                            (asked_of.4.p0().play(entity, &play.emote).err()).map(ToOwned::to_owned)
                        }
                        None => Some("the player left".to_owned()),
                    },
                    Command::EmotesOffer(offer) => match present.entity(offer.player) {
                        Some(entity) => (asked_of.4.p0().offer(entity, &offer.emotes).err())
                            .map(ToOwned::to_owned),
                        None => Some("the player left".to_owned()),
                    },
                }
            };
            if changes_sky(&asked.command) {
                looked.sky = sky.view(at_tick.0);
            }
            if let Some(player) = changed_vitals(&asked.command)
                && let Some(seen) = looked.players.get_mut(&player)
            {
                present.read_again(seen, at_tick);
            }
            if let Some(why) = refused {
                refuse(&asked, why, &mut told, &mut trouble);
            }
        }
        for player in &touched {
            if let Some(seen) = looked.players.get_mut(player) {
                seen.inventory = inventories.lend(seen.entity);
            }
        }
        writes.follow(&mut frame, &blocks, inventories.saves());
        looked.world = std::mem::take(world.bypass_change_detection());
        looked.messages = std::mem::take(messages.bypass_change_detection());
        looked.containers = containers.lend();
        looked.fluids = writes.lend();
        looked.ground = inventories.lend_ground();
        looked.creatures = creatures.lend();
        (looked, told)
    });
    host.count_refused(trouble.take_refused());
    let Some(looked) = back else {
        // Only a fault of the engine: what is left in memory is not the world.
        inventories.halt_saves("the script runtime lost the world lent to it");
        return;
    };
    *world.bypass_change_detection() = looked.world;
    *messages.bypass_change_detection() = looked.messages;
    containers.give_back(looked.containers);
    writes.give_back(looked.fluids);
    inventories.give_back_ground(looked.ground);
    creatures.give_back(looked.creatures);
    heard.0.extend(creatures_made);
    for seen in looked.players.into_values() {
        if let Some(inventory) = seen.inventory {
            inventories.give_back(seen.entity, inventory);
        }
    }

    // Saved in this tick's batch, with the blocks and items of the same events.
    let noted = std::mem::take(&mut ran.changes);
    inventories.record_mod_data(noted.into_iter().map(|change| ModWrite {
        pack: change.pack,
        space: match change.space {
            Space::Storage => ModSpace::Storage,
            Space::Timers => ModSpace::Timers,
        },
        key: change.key,
        value: change.value,
    }));

    report(&ran, settings.log_lines_per_tick, &mut trouble);
}

/// `asked` was not made: told to its script and counted for the log.
fn refuse(asked: &Asked, why: String, told: &mut Vec<(String, Event)>, trouble: &mut Trouble) {
    debug!(script = %asked.script, "command refused: {why}");
    let heard = refusal(&asked.command, why.clone());
    trouble.refuse(asked.script.clone(), heard.command.clone(), why);
    // A handler of refusals is told of none of its own, or it could loop for ever.
    if !asked.of_a_refusal {
        told.push((asked.script.clone(), Event::ServerRefused(heard)));
    }
}

/// What the script that asked `command` is told of its refusal.
fn refusal(command: &Command, why: String) -> ServerRefusedEvent {
    let mut told = ServerRefusedEvent {
        command: String::new(),
        why,
        player: None,
        at: None,
        name: None,
        count: None,
    };
    let what = match command {
        Command::BlocksRefuse(_) => "blocks.refuse",
        Command::BlocksSet(set) => {
            (told.at, told.name) = (Some(set.at), Some(set.block.clone()));
            "blocks.set"
        }
        Command::TransactionsOpen(open) => {
            (told.player, told.name) = (open.player, Some(open.tag.clone()));
            "transactions.open"
        }
        Command::ModsSend(send) => {
            told.name = Some(send.to.clone());
            "mods.send"
        }
        Command::BlocksSetData(set) => {
            told.at = Some(set.at);
            "blocks.set_data"
        }
        Command::PlayersTeleport(to) => {
            (told.player, told.at) = (Some(to.player), Some(to.at));
            "players.teleport"
        }
        Command::PlayersTell(tell) => {
            told.player = Some(tell.player);
            "players.tell"
        }
        Command::ScreensOpen(open) => {
            (told.player, told.name) = (Some(open.player), Some(open.screen.clone()));
            "screens.open"
        }
        Command::ScreensClose(close) => {
            (told.player, told.name) = (Some(close.player), Some(close.screen.clone()));
            "screens.close"
        }
        Command::ScreensSetNumber(set) => {
            (told.player, told.name) = (Some(set.player), Some(set.name.clone()));
            "screens.set_number"
        }
        Command::ScreensSetFlag(set) => {
            (told.player, told.name) = (Some(set.player), Some(set.name.clone()));
            "screens.set_flag"
        }
        Command::ScreensSetText(set) => {
            (told.player, told.name) = (Some(set.player), Some(set.name.clone()));
            "screens.set_text"
        }
        Command::ScreensSetItem(set) => {
            (told.player, told.name) = (Some(set.player), Some(set.name.clone()));
            "screens.set_item"
        }
        Command::ScreensSetInput(set) => {
            (told.player, told.name) = (Some(set.player), Some(set.name.clone()));
            "screens.set_input"
        }
        Command::ScreensRefuseOption(set) => {
            (told.player, told.name) = (Some(set.player), Some(set.name.clone()));
            "screens.refuse_option"
        }
        Command::ScreensAllowOption(set) => {
            (told.player, told.name) = (Some(set.player), Some(set.name.clone()));
            "screens.allow_option"
        }
        Command::ContainersRefuse(_) => "containers.refuse",
        Command::ItemsRefuse(_) => "items.refuse",
        Command::ContainersLoad(load) => {
            told.at = Some(load.at);
            "containers.load"
        }
        Command::ContainersGive(give) => {
            (told.at, told.count) = (Some(give.at), Some(give.count));
            told.name = Some(give.item.clone());
            "containers.give"
        }
        Command::ContainersTake(take) => {
            (told.at, told.count) = (Some(take.at), Some(take.count));
            told.name = Some(take.item.clone());
            "containers.take"
        }
        Command::ContainersDeposit(moved) => {
            (told.player, told.at) = (Some(moved.player), Some(moved.at));
            (told.name, told.count) = (Some(moved.item.clone()), Some(moved.count));
            "containers.deposit"
        }
        Command::ContainersWithdraw(moved) => {
            (told.player, told.at) = (Some(moved.player), Some(moved.at));
            (told.name, told.count) = (Some(moved.item.clone()), Some(moved.count));
            "containers.withdraw"
        }
        Command::FluidsPut(put) => {
            (told.at, told.count) = (Some(put.at), Some(put.amount));
            told.name = Some(put.fluid.clone());
            "fluids.put"
        }
        Command::FluidsTake(take) => {
            (told.at, told.count) = (Some(take.at), Some(take.amount));
            told.name = Some(take.fluid.clone());
            "fluids.take"
        }
        Command::FluidsMove(moved) => {
            (told.at, told.count) = (Some(moved.at), Some(moved.amount));
            "fluids.move"
        }
        Command::TimeSet(_) => "time.set",
        Command::TimeSetRate(_) => "time.set_rate",
        Command::WeatherSet(set) => {
            told.name = Some(set.weather.clone());
            "weather.set"
        }
        Command::WeatherFree => "weather.free",
        Command::GaugesAdd(add) => {
            (told.player, told.name) = (Some(add.player), Some(add.gauge.clone()));
            "gauges.add"
        }
        Command::GaugesSet(set) => {
            (told.player, told.name) = (Some(set.player), Some(set.gauge.clone()));
            "gauges.set"
        }
        Command::StatusesGive(give) => {
            (told.player, told.name) = (Some(give.player), Some(give.status.clone()));
            "statuses.give"
        }
        Command::StatusesTake(take) => {
            (told.player, told.name) = (Some(take.player), Some(take.status.clone()));
            "statuses.take"
        }
        Command::HarmsDeal(deal) => {
            (told.player, told.name) = (Some(deal.player), Some(deal.harm.clone()));
            "harms.deal"
        }
        Command::AreasProtect(area) => {
            told.name = Some(area.name.clone());
            "areas.protect"
        }
        Command::AreasRelease(area) => {
            told.name = Some(area.name.clone());
            "areas.release"
        }
        Command::ItemsGive(give) => {
            (told.player, told.count) = (Some(give.player), Some(give.count));
            told.name = Some(give.item.clone());
            "items.give"
        }
        Command::ItemsTake(take) => {
            (told.player, told.count) = (Some(take.player), Some(take.count));
            told.name = Some(take.item.clone());
            "items.take"
        }
        Command::ItemsTakeSlot(take) => {
            (told.player, told.count) = (Some(take.player), Some(take.count));
            "items.take_slot"
        }
        Command::ItemsSetData(set) => {
            told.player = Some(set.player);
            "items.set_data"
        }
        Command::BlocksSetLabel(set) => {
            told.at = Some(set.at);
            "blocks.set_label"
        }
        Command::ItemsSetLabel(set) => {
            told.player = Some(set.player);
            "items.set_label"
        }
        Command::ContainersSetLabel(set) => {
            told.at = Some(set.at);
            "containers.set_label"
        }
        Command::ContainersTakeSlot(take) => {
            (told.at, told.count) = (Some(take.at), Some(take.count));
            "containers.take_slot"
        }
        Command::ContainersSetData(set) => {
            told.at = Some(set.at);
            "containers.set_data"
        }
        Command::ItemsPutInside(put) => {
            (told.player, told.count) = (Some(put.player), Some(put.count));
            "items.put_inside"
        }
        Command::ItemsTakeInside(take) => {
            (told.player, told.count) = (Some(take.player), Some(take.count));
            "items.take_inside"
        }
        Command::ContainersPutInside(put) => {
            (told.at, told.count) = (Some(put.at), Some(put.count));
            "containers.put_inside"
        }
        Command::ContainersTakeInside(take) => {
            (told.at, told.count) = (Some(take.at), Some(take.count));
            "containers.take_inside"
        }
        Command::ItemsCraft(craft) => {
            (told.player, told.count) = (Some(craft.player), Some(craft.times));
            told.name = Some(craft.recipe.clone());
            "items.craft"
        }
        Command::ContainersCraft(craft) => {
            (told.at, told.count) = (Some(craft.at), Some(craft.times));
            told.name = Some(craft.recipe.clone());
            "containers.craft"
        }
        Command::GroundDrop(drop) => {
            (told.at, told.count) = (Some(drop.at), Some(drop.count));
            told.name = Some(drop.item.clone());
            "ground.drop"
        }
        Command::GroundTake(take) => {
            told.count = Some(take.count);
            "ground.take"
        }
        Command::GroundStore(store) => {
            (told.at, told.count) = (Some(store.at), Some(store.count));
            "ground.store"
        }
        Command::GroundGive(give) => {
            (told.player, told.count) = (Some(give.player), Some(give.count));
            "ground.give"
        }
        Command::GroundEjectContainer(eject) => {
            (told.at, told.count) = (Some(eject.at), Some(eject.count));
            "ground.eject_container"
        }
        Command::GroundEjectPlayer(eject) => {
            (told.player, told.count) = (Some(eject.player), Some(eject.count));
            "ground.eject_player"
        }
        Command::CreaturesSpawn(spawn) => {
            (told.at, told.name) = (Some(spawn.at), Some(spawn.kind.clone()));
            "creatures.spawn"
        }
        Command::CreaturesRemove(_) => "creatures.remove",
        Command::CreaturesSetData(_) => "creatures.set_data",
        Command::CreaturesAdd(add) => {
            told.name = Some(add.gauge.clone());
            "creatures.add"
        }
        Command::CreaturesHarm(harm) => {
            (told.player, told.name) = (harm.by, Some(harm.harm.clone()));
            "creatures.harm"
        }
        Command::ParticlesEmit(emit) => {
            (told.at, told.name) = (Some(emit.at), Some(emit.effect.clone()));
            "particles.emit"
        }
        Command::SoundsPlay(play) => {
            (told.at, told.name) = (Some(play.at), Some(play.sound.clone()));
            "sounds.play"
        }
        Command::ModesSet(set) => {
            (told.player, told.name) = (Some(set.player), Some(set.mode.clone()));
            "modes.set"
        }
        Command::EmotesPlay(play) => {
            (told.player, told.name) = (Some(play.player), Some(play.emote.clone()));
            "emotes.play"
        }
        Command::EmotesOffer(offer) => {
            told.player = Some(offer.player);
            "emotes.offer"
        }
    };
    what.clone_into(&mut told.command);
    told
}

/// Puts what the tick's scripts said in the server's log, `lines` of them at most.
fn report(ran: &Tick, lines: usize, trouble: &mut Trouble) {
    for failure in &ran.failures {
        // Once a script: it is stopped.
        warn!(script = %failure.script, "script stopped: {}", failure.why);
    }
    for (script, line) in ran.lines.iter().take(lines) {
        info!(script = %script, "{line}");
    }
    let left = ran.lines.len().saturating_sub(lines);
    trouble.leave_lines(u64::try_from(left).unwrap_or(u64::MAX));
    trouble.drop_events(ran.dropped);
}

fn warn_of(missed: &Missed) {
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

fn changes_sky(command: &Command) -> bool {
    matches!(
        command,
        Command::TimeSet(_)
            | Command::TimeSetRate(_)
            | Command::WeatherSet(_)
            | Command::WeatherFree
    )
}

/// The player whose gauges or statuses `command` changes, its own handlers reading them after.
fn changed_vitals(command: &Command) -> Option<u32> {
    match command {
        Command::GaugesAdd(add) => Some(add.player),
        Command::GaugesSet(set) => Some(set.player),
        Command::StatusesGive(give) => Some(give.player),
        Command::StatusesTake(take) => Some(take.player),
        Command::HarmsDeal(deal) => Some(deal.player),
        _ => None,
    }
}

/// The number of the status of that full name.
fn status_of(bodies: &BodyRules, name: &str) -> Result<u16, String> {
    (bodies.statuses.number(name)).ok_or_else(|| format!("no status {name:?}"))
}

/// `amount` of a gauge in thousandths, `None` for one that is no number or past
/// [`MAX_GAUGE_VALUE`].
pub(super) fn thousandths(amount: f64) -> Option<i32> {
    let parts = (amount * 1000.0).round();
    // Within an `i32` once checked, so the cast keeps it.
    (parts.abs() <= f64::from(MAX_GAUGE_VALUE)).then_some(parts as i32)
}

/// The ticks of a status that lasts `seconds`, more than none and no longer than a file may say.
fn duration(seconds: f64) -> Result<u32, &'static str> {
    let ms = (seconds * 1000.0).ceil();
    // What is no number is in no range.
    if (1.0..=f64::from(MAX_STATUS_MS)).contains(&ms) {
        Ok(status_ticks(ms as u32))
    } else {
        Err("a status lasts more than 0 seconds, a million at most")
    }
}

/// What moves a player to `cell`, its feet in the middle of it: placed there as one who joins
/// is, once the world around is loaded ([`crate::session::Placing`]).
fn put_at(
    cell: BlockPos,
    since: game_sim::Tick,
) -> (SimPos, PrevSimPos, SimVel, Placing, Teleported) {
    let feet = feet_of(cell);
    let mark = Placing {
        since,
        noclip: false,
        at_spawn: false,
    };
    (
        SimPos(feet),
        PrevSimPos(feet),
        SimVel(SubBlockPos::new(0, 0, 0)),
        mark,
        Teleported,
    )
}

/// The saved row of the area `name` of `pack`, `None` once released.
fn area_write(pack: &str, name: &str, value: Option<Vec<u8>>) -> ModWrite {
    ModWrite {
        pack: pack.to_owned(),
        space: ModSpace::Areas,
        key: name.to_owned(),
        value,
    }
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

pub(super) fn script_pos(at: BlockPos) -> Pos {
    Pos {
        x: at.x,
        y: at.y,
        z: at.z,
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

/// The event of `deed`, `None` for a block without a name.
fn event(registry: &BlockRegistry, deed: Deed) -> Option<Event> {
    let player = deed.player.get();
    let (origin, part) = place_in_block(registry, deed.block, deed.pos);
    let (at, origin, part) = (script_pos(deed.pos), script_pos(origin), u32::from(part));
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

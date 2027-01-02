//! The scripts as judges of what players do (ADR 0050): their edits (`blocks.on_breaking`, `on_placing`,
//! `on_using`), what they move, wear, make, draw, throw and pick up, what they do to creatures (`creatures.on_using`,
//! `on_harming`) and whom what they threw strikes (`projectiles.on_striking`) and where they go (`players.on_going`); and as those who change what blocks and
//! creatures give (`items.on_block_gives`, `on_creature_gives`). Asked before it is made. What a script reads of the
//! players then is what [`look`] copied before the frame's requests were applied; of one that walks over a stack, lets go
//! of what it drew, threw what strikes or killed a creature, which no request has looked at, what it is as it does.

use crate::realm::{InRealm, RealmFile, RealmKey, Realms};
use crate::realms::WorldRealms;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use bevy::prelude::*;
use game_content::gauges::GaugeTable;
use game_content::items::HeldItems;
use game_content::modes::ModeTable;
use game_persistence::RealmId;
use game_protocol::CreatureId;
use game_script::{
    Asked, BlocksBreakingEvent, BlocksPlacingEvent, BlocksUsingEvent, Command,
    ContainersPuttingEvent, ContainersTakingEvent, CreaturesHarmingEvent, CreaturesUsingEvent,
    Event, GroundPickingUpEvent, GroundThrowingEvent, Hook, ItemsBlockGivesEvent,
    ItemsCraftingEvent, ItemsCreatureGivesEvent, ItemsDrawingEvent, ItemsGiveMoreCommand,
    ItemsReleasingEvent, ItemsTakingOffEvent, ItemsWearingEvent, PlayersGoingEvent,
    PlayersTellCommand, ProjectilesStrikingEvent, ScriptHost, Stack,
};
use game_sim::{
    Blocks, GaugeNames, Gauges, Items, PlayModes, PlayerInput, PlayerMode, Recipes, SimPos, Skies,
    Statuses, Tick, VoxelWorld,
};
use game_voxel::{BlockPos, BlockRegistry, ItemTypeId};

use super::items::{Written, label_bytes};
use super::known::{LootTables, WorldTables};
use super::lone::{self, MainAlone};
use super::run::{feet_told, place_of};
use super::screens::Shown;
use super::sky::{SkyView, rules};
use super::world::{Land, Lands, Lent, Looked, RecipeIndex, Seen, Vitals, Waits};
use super::{ScriptSettings, Scripts, key_told};
use crate::creatures::{
    ChangesLeft, Creatures, Kinds, Leaving, LetsTouch, TouchesCreature, Touching,
};
use crate::drawing::{Handles, Handling, LetsDraw};
use crate::edit::{Ask, Doing, HeldEdits, Judge, Moving};
use crate::flights::{LetsStrike, Meeting, MeetsBody};
use crate::gauges::{GaugeRules, PlayerGauges};
use crate::inventory::{
    Answer, Carrying, ChangesGives, Crafting, Giving, GroundView, Inventory, InventoryLimits,
    LetsHandle, LetsWear, PickingUp, PlayerNow, SelectedSlot, StackData, Throwing, UiRequests,
    Wearing, WornItems,
};
use crate::item_use::UsingItem;
use crate::loot::Drawn;
use crate::mechanisms::networks::Networks;
use crate::mechanisms::{BlockScripts, BlockUpdates};
use crate::passage::{LetsPass, Passes};
use crate::screens::{Lists, PackScreens, ScreenSession};
use crate::session::SessionPlayer;
use crate::skies::{RealmSky, WorldDay, WorldWeather};
use crate::striking::Striking;
use crate::world::{BlockData, ChunkGenerator, WorldClock};

/// How long a player is told why it was refused.
const WHY_SECONDS: u32 = 4;

/// The hooks asked within an edit.
const EDITS: [Hook; 3] = [Hook::BlocksBreaking, Hook::BlocksPlacing, Hook::BlocksUsing];
/// The hooks asked within an action on a container's slots.
const MOVES: [Hook; 2] = [Hook::ContainersPutting, Hook::ContainersTaking];
/// The hooks asked before something is put on or taken off, by an action on slots or by a use.
const WEARS: [Hook; 2] = [Hook::ItemsWearing, Hook::ItemsTakingOff];
/// The hooks asked before an action on slots makes a recipe or throws something.
const HANDLES: [Hook; 2] = [Hook::ItemsCrafting, Hook::GroundThrowing];
/// The hooks asked of what no request of the frame said: the players are read as they are by then, the rest as it was
/// looked at in the frame.
const BY_THEMSELVES: [Hook; 7] = [
    Hook::GroundPickingUp,
    Hook::GroundThrowing,
    Hook::ItemsDrawing,
    Hook::ItemsReleasing,
    Hook::ProjectilesStriking,
    Hook::CreaturesHarming,
    Hook::PlayersGoing,
];

/// What scripts see of the world beside its cells while an edit is decided.
#[derive(Default)]
pub(super) struct View {
    blocks: Option<Arc<BlockRegistry>>,
    /// The realms something may be decided in: the main one alone, unless a pack knows of others.
    lands: BTreeMap<RealmId, LandView>,
    /// Every realm the packs describe.
    realms: Arc<[String]>,
    skies: Arc<Skies>,
    /// The item types: what tells whether a stack holds stacks.
    items: Arc<Items>,
    /// Where items are worn.
    worn: Arc<HeldItems>,
    scripted: BlockScripts,
    gauge_names: Arc<GaugeTable>,
    modes: Arc<ModeTable>,
    /// The kinds of creatures: what a script reads them by.
    creature_kinds: Arc<Kinds>,
    recipes: Arc<RecipeIndex>,
    loot: Arc<LootTables>,
    /// What says how the gauges of a player go, for one looked at as it is asked about.
    gauge_rules: Arc<Gauges>,
    players: BTreeMap<u32, Seen>,
    now: u64,
    /// The next tick, the first in which anything moves.
    next: Tick,
    /// The bytes of data that one stack carries at most, and that a pack may write on what is given in a tick.
    data_bytes: (usize, usize),
    /// What each pack wrote there in the tick of `now`.
    written: Written,
    /// The runtime kept the world it was lent: a fault of the engine.
    pub(super) lost: bool,
}

/// What is seen of a realm.
struct LandView {
    /// What it is seen of: a realm that closed and is open again is another entity, with other tables.
    of: Entity,
    /// What blocks keep: the realm's own table, shared.
    data: BlockData,
    /// The networks: those the tick keeps.
    networks: Networks,
    generator: Option<ChunkGenerator>,
    file: Option<Arc<str>>,
    key: Option<Arc<str>>,
    day: WorldDay,
    weather: WorldWeather,
    /// Whose rules its sky goes by.
    under: RealmSky,
    /// The sky at a time of the world's clock, worked out when something is first asked there.
    sky: Option<(u64, SkyView)>,
}

impl LandView {
    fn sky(&mut self, skies: &Skies, now: u64) -> SkyView {
        match &self.sky {
            Some((at, sky)) if *at == now => sky.clone(),
            _ => {
                let sky = SkyView::at(
                    &self.day,
                    &self.weather,
                    rules(Some(skies), self.under),
                    now,
                );
                self.sky = Some((now, sky.clone()));
                sky
            }
        }
    }
}

/// The [`View`], shared with the judge.
#[derive(Resource, Clone, Default)]
pub(super) struct Judged(pub(super) Arc<Mutex<View>>);

/// Its copies share one runtime and one view.
#[derive(Clone)]
pub(super) struct ScriptJudge {
    pub(super) host: Arc<Mutex<ScriptHost<Looked>>>,
    pub(super) view: Judged,
    pub(super) alone: MainAlone,
}

impl Judge for ScriptJudge {
    fn allows(&mut self, world: &mut VoxelWorld, ask: &Ask) -> bool {
        let mut host = self.host.lock().unwrap_or_else(PoisonError::into_inner);
        let hook = match ask.doing {
            Doing::Breaking => Hook::BlocksBreaking,
            Doing::Placing => Hook::BlocksPlacing,
            Doing::Using => Hook::BlocksUsing,
        };
        // Of which no script is asked: none would do anything of it there.
        let realm = RealmId::new(world.number()).unwrap_or_default();
        if matches!(ask.doing, Doing::Placing) && !self.alone.lets(ask.block, realm) {
            defer_line(
                &mut host,
                String::new(),
                ask.player.get(),
                lone::TOLD.to_owned(),
            );
            return false;
        }
        if !host.decides(hook) {
            return true;
        }
        let mut view = self.view.0.lock().unwrap_or_else(PoisonError::into_inner);
        // Looked at before any request is applied: without it, what decides cannot be asked.
        let Some(blocks) = view.blocks.clone() else {
            return false;
        };
        let Some(block) = blocks.name(ask.block).map(str::to_owned) else {
            return false;
        };
        let player = ask.player.get();
        let at = place_of(world, ask.at);
        let event = match ask.doing {
            Doing::Breaking => Event::BlocksBreaking(BlocksBreakingEvent { player, at, block }),
            Doing::Placing => Event::BlocksPlacing(BlocksPlacingEvent { player, at, block }),
            Doing::Using => Event::BlocksUsing(BlocksUsingEvent { player, at, block }),
        };
        ask_scripts(
            &mut host,
            &mut view,
            Beside::of(world),
            (player, true),
            &event,
        )
    }

    fn lets_move(&mut self, world: &mut VoxelWorld, moving: &Moving<'_>) -> bool {
        let mut host = self.host.lock().unwrap_or_else(PoisonError::into_inner);
        let hook = if moving.put {
            Hook::ContainersPutting
        } else {
            Hook::ContainersTaking
        };
        if !host.decides(hook) {
            return true;
        }
        let mut view = self.view.0.lock().unwrap_or_else(PoisonError::into_inner);
        let player = moving.player.get();
        let at = place_of(world, moving.at);
        let (item, count) = (moving.item.to_owned(), moving.count);
        // Scripts count slots from 1, as their lists.
        let slot = u32::from(moving.slot) + 1;
        let event = if moving.put {
            Event::ContainersPutting(ContainersPuttingEvent {
                player,
                at,
                item,
                count,
                slot,
            })
        } else {
            Event::ContainersTaking(ContainersTakingEvent {
                player,
                at,
                item,
                count,
                slot,
            })
        };
        ask_scripts(
            &mut host,
            &mut view,
            Beside::of(world),
            (player, true),
            &event,
        )
    }
}

impl LetsTouch for ScriptJudge {
    fn lets_touch(
        &mut self,
        world: &mut VoxelWorld,
        creatures: &mut Creatures,
        touching: &Touching<'_>,
    ) -> bool {
        let mut host = self.host.lock().unwrap_or_else(PoisonError::into_inner);
        let hook = if touching.harm.is_some() {
            Hook::CreaturesHarming
        } else {
            Hook::CreaturesUsing
        };
        if !host.decides(hook) {
            return true;
        }
        let mut view = self.view.0.lock().unwrap_or_else(PoisonError::into_inner);
        // Looked at before any request is applied: without it, what decides cannot be asked.
        if view.blocks.is_none() {
            return false;
        }
        // One that is gone: nothing is done to it anyway.
        let Some(seen) = creatures.seen(touching.id, &view.creature_kinds) else {
            return true;
        };
        let (kind, at) = (seen.kind.to_owned(), place_of(world, seen.cell));
        let item = (touching.item)
            .and_then(|item| view.items.get(item))
            .map(|item| item.name.clone());
        let (player, id) = (touching.player.get(), touching.id.0);
        let event = match touching.harm {
            Some(harm) => Event::CreaturesHarming(CreaturesHarmingEvent {
                player,
                id,
                kind,
                at,
                item,
                harm: harm.to_owned(),
            }),
            None => Event::CreaturesUsing(CreaturesUsingEvent {
                player,
                id,
                kind,
                at,
                item,
            }),
        };
        let beside = Beside {
            creatures: Some(creatures),
            ..Beside::of(world)
        };
        let Some(players) = touching.players else {
            return ask_scripts(&mut host, &mut view, beside, (player, true), &event);
        };
        let others = view.only(beside.world, players);
        let lets = ask_scripts(&mut host, &mut view, beside, (player, true), &event);
        view.players = others;
        lets
    }
}

impl LetsDraw for ScriptJudge {
    fn lets_draw(&mut self, world: &mut VoxelWorld, handling: &Handling<'_>) -> bool {
        let mut host = self.host.lock().unwrap_or_else(PoisonError::into_inner);
        let hook = match handling.does {
            Handles::Draws => Hook::ItemsDrawing,
            Handles::LetsGo { .. } => Hook::ItemsReleasing,
        };
        if !host.decides(hook) {
            return true;
        }
        let mut view = self.view.0.lock().unwrap_or_else(PoisonError::into_inner);
        let (player, item) = (handling.who.player.get(), handling.item.to_owned());
        let event = match handling.does {
            Handles::Draws => Event::ItemsDrawing(ItemsDrawingEvent { player, item }),
            Handles::LetsGo {
                power,
                throws,
                from,
            } => Event::ItemsReleasing(ItemsReleasingEvent {
                player,
                item,
                power: power.into(),
                throws: throws.map(str::to_owned),
                // Scripts count slots from 1, as their lists.
                from_slot: from.map(|from| u32::from(from) + 1),
            }),
        };
        // Answered as the ticks go: no request of this frame had the players looked at for it.
        let others = view.only(world, &[handling.who]);
        let beside = Beside::of(world);
        let lets = ask_scripts(&mut host, &mut view, beside, (player, true), &event);
        view.players = others;
        lets
    }
}

impl LetsPass for ScriptJudge {
    fn lets_pass(&mut self, world: &mut VoxelWorld, passes: &Passes<'_>) -> Answer {
        let mut host = self.host.lock().unwrap_or_else(PoisonError::into_inner);
        if !host.decides(Hook::PlayersGoing) {
            return Answer::Lets;
        }
        let mut view = self.view.0.lock().unwrap_or_else(PoisonError::into_inner);
        let player = passes.who.player.get();
        let event = Event::PlayersGoing(PlayersGoingEvent {
            player,
            to: passes.to.name.clone(),
            key: key_told(&passes.to.key),
        });
        // No request of this frame had the players looked at for it.
        let others = view.only(world, &[passes.who]);
        let beside = Beside::of(world);
        let answer = answer_of(&mut host, &mut view, beside, (player, true), &event);
        view.players = others;
        answer
    }
}

impl LetsStrike for ScriptJudge {
    fn decides_strikes(&self) -> bool {
        let host = self.host.lock().unwrap_or_else(PoisonError::into_inner);
        host.decides(Hook::ProjectilesStriking)
    }

    fn lets_strike(
        &mut self,
        world: &mut VoxelWorld,
        creatures: &mut Creatures,
        meeting: &Meeting<'_>,
    ) -> Answer {
        let mut host = self.host.lock().unwrap_or_else(PoisonError::into_inner);
        if !host.decides(Hook::ProjectilesStriking) {
            return Answer::Lets;
        }
        let mut view = self.view.0.lock().unwrap_or_else(PoisonError::into_inner);
        let flights = view.items.flights();
        // One that no pack knows any more flies no further: nothing of it is asked.
        let Some(projectile) = flights
            .get(meeting.projectile)
            .map(|(name, _)| name.to_owned())
        else {
            return Answer::Lets;
        };
        let (player, creature) = match meeting.body {
            MeetsBody::Player(player) => (Some(player.get()), None),
            MeetsBody::Creature(id) => (None, Some(id.0)),
        };
        let by = meeting.by.map(game_protocol::PlayerId::get);
        let event = Event::ProjectilesStriking(ProjectilesStrikingEvent {
            projectile,
            item: meeting.item.and_then(|item| view.item_name(item)),
            by,
            at: place_of(world, meeting.at),
            player,
            creature,
        });
        let others = view.only(world, meeting.players);
        let beside = Beside {
            creatures: Some(creatures),
            ..Beside::of(world)
        };
        let told = (by.unwrap_or_default(), by.is_some());
        let answer = answer_of(&mut host, &mut view, beside, told, &event);
        view.players = others;
        answer
    }
}

impl LetsWear for ScriptJudge {
    fn lets_wear(&mut self, world: &mut VoxelWorld, wearing: &Wearing<'_>) -> bool {
        let mut host = self.host.lock().unwrap_or_else(PoisonError::into_inner);
        let hook = if wearing.put_on {
            Hook::ItemsWearing
        } else {
            Hook::ItemsTakingOff
        };
        if !host.decides(hook) {
            return true;
        }
        let mut view = self.view.0.lock().unwrap_or_else(PoisonError::into_inner);
        let player = wearing.player.get();
        view.holds(player, wearing.inventory);
        let (item, place) = (wearing.item.to_owned(), wearing.place.to_owned());
        // Scripts count slots from 1, as their lists.
        let slot = u32::from(wearing.slot) + 1;
        let event = if wearing.put_on {
            Event::ItemsWearing(ItemsWearingEvent {
                player,
                item,
                place,
                slot,
                from_slot: wearing.from.map(|from| u32::from(from) + 1),
            })
        } else {
            Event::ItemsTakingOff(ItemsTakingOffEvent {
                player,
                item,
                place,
                slot,
            })
        };
        ask_scripts(
            &mut host,
            &mut view,
            Beside::of(world),
            (player, true),
            &event,
        )
    }
}

impl LetsHandle for ScriptJudge {
    fn lets_craft(&mut self, world: &mut VoxelWorld, crafting: &Crafting<'_>) -> bool {
        let mut host = self.host.lock().unwrap_or_else(PoisonError::into_inner);
        if !host.decides(Hook::ItemsCrafting) {
            return true;
        }
        let mut view = self.view.0.lock().unwrap_or_else(PoisonError::into_inner);
        let player = crafting.player.get();
        view.holds(player, crafting.inventory);
        let event = Event::ItemsCrafting(ItemsCraftingEvent {
            player,
            recipe: crafting.recipe.to_owned(),
            times: crafting.times.into(),
        });
        ask_scripts(
            &mut host,
            &mut view,
            Beside::of(world),
            (player, true),
            &event,
        )
    }

    fn lets_throw(&mut self, world: &mut VoxelWorld, throwing: &Throwing<'_>) -> Answer {
        let mut host = self.host.lock().unwrap_or_else(PoisonError::into_inner);
        if !host.decides(Hook::GroundThrowing) {
            return Answer::Lets;
        }
        let mut view = self.view.0.lock().unwrap_or_else(PoisonError::into_inner);
        let player = throwing.player.get();
        let event = Event::GroundThrowing(GroundThrowingEvent {
            player,
            // Scripts count slots from 1, as their lists.
            from_slot: throwing.from.map(|from| u32::from(from) + 1),
            item: throwing.item.to_owned(),
            count: throwing.count.into(),
        });
        let beside = Beside::of(world);
        let told = (player, !throwing.again);
        let Some(who) = &throwing.who else {
            view.holds(player, throwing.inventory);
            return answer_of(&mut host, &mut view, beside, told, &event);
        };
        // No request of this player had the players looked at in this frame.
        let others = view.only(beside.world, &[*who]);
        let answer = answer_of(&mut host, &mut view, beside, told, &event);
        view.players = others;
        answer
    }

    fn decides_picking_up(&self) -> bool {
        let host = self.host.lock().unwrap_or_else(PoisonError::into_inner);
        host.decides(Hook::GroundPickingUp)
    }

    fn lets_pick_up(
        &mut self,
        world: &mut VoxelWorld,
        ground: &mut GroundView,
        picking: &PickingUp<'_>,
    ) -> Answer {
        let mut host = self.host.lock().unwrap_or_else(PoisonError::into_inner);
        if !host.decides(Hook::GroundPickingUp) {
            return Answer::Lets;
        }
        let mut view = self.view.0.lock().unwrap_or_else(PoisonError::into_inner);
        let (player, what) = (picking.who.player.get(), picking.what);
        let event = Event::GroundPickingUp(GroundPickingUpEvent {
            player,
            id: what.id.0,
            at: place_of(world, what.cell),
            item: what.item.clone(),
            count: what.count,
        });
        // No request of this player had the others looked at: they may be as they were long ago.
        let others = view.only(world, &[picking.who]);
        let beside = Beside {
            ground: Some(ground),
            ..Beside::of(world)
        };
        let told = (player, !picking.again);
        let answer = answer_of(&mut host, &mut view, beside, told, &event);
        view.players = others;
        answer
    }
}

impl View {
    /// What `player` holds now: an action before this one, in the same frame, may have moved what the script
    /// looks at.
    fn holds(&mut self, player: u32, inventory: &Inventory) {
        if let Some(seen) = self.players.get_mut(&player) {
            seen.inventory = Some(inventory.clone());
        }
    }

    /// The only players to be read are `who`, as they are now, all in `world`. Those there were, to be put back.
    fn only(&mut self, world: &VoxelWorld, who: &[PlayerNow<'_>]) -> BTreeMap<u32, Seen> {
        let seen = (who.iter())
            .map(|who| (who.player.get(), self.seen_now(world, who)))
            .collect();
        std::mem::replace(&mut self.players, seen)
    }

    /// A player as it is now. No screen is told to be open: it is not looked at.
    fn seen_now(&self, world: &VoxelWorld, who: &PlayerNow<'_>) -> Seen {
        let at_tick = (self.now, self.next);
        Seen {
            entity: who.entity,
            feet: Some(place_of(world, who.at.0.block())),
            slot: who.slot,
            look: (who.input).map_or((0, 0), |input| (input.0.yaw, input.0.pitch)),
            screen: None,
            inventory: Some(who.inventory.clone()),
            vitals: Vitals::of(who.gauges, who.statuses, Some(&self.gauge_rules), at_tick),
            mode: who.mode,
            waiting: Waits::default(),
        }
    }
}

impl ChangesGives for ScriptJudge {
    fn change_gives(
        &mut self,
        world: &mut VoxelWorld,
        giving: &Giving<'_>,
        drawn: &mut Drawn,
    ) -> Vec<Carrying> {
        let mut host = self.host.lock().unwrap_or_else(PoisonError::into_inner);
        if !host.hears(Hook::ItemsBlockGives) {
            return Vec::new();
        }
        let mut view = self.view.0.lock().unwrap_or_else(PoisonError::into_inner);
        let view = &mut *view;
        let block = (view.blocks.as_ref()).and_then(|blocks| blocks.name(giving.block));
        let Some(block) = block.map(str::to_owned) else {
            return Vec::new();
        };
        let event = ItemsBlockGivesEvent {
            player: giving.breaker.map(|(player, _)| player.get()),
            at: place_of(world, giving.at),
            block,
            way: giving.way.name().to_owned(),
            tool: giving.tool.and_then(|tool| view.item_name(tool)),
            gives: view.stacks(drawn),
        };
        // Who broke it was looked at in this frame, before its edit; the others may be as they were long ago.
        let mut others = std::mem::take(&mut view.players);
        if let Some((player, inventory)) = giving.breaker
            && let Some(mut seen) = others.remove(&player.get())
        {
            seen.inventory = Some(inventory.clone());
            view.players.insert(player.get(), seen);
        }
        let gone = Gone::Block(giving.at, giving.data.cloned());
        let event = Event::ItemsBlockGives(event);
        let carrying = ask_gives(&mut host, view, Beside::of(world), (event, gone), drawn);
        others.append(&mut view.players);
        view.players = others;
        carrying
    }
}

impl ChangesLeft for ScriptJudge {
    fn change_left(
        &mut self,
        world: &mut VoxelWorld,
        creatures: &mut Creatures,
        leaving: &Leaving<'_>,
        drawn: &mut Drawn,
    ) -> Vec<Carrying> {
        let mut host = self.host.lock().unwrap_or_else(PoisonError::into_inner);
        if !host.hears(Hook::ItemsCreatureGives) {
            return Vec::new();
        }
        let mut view = self.view.0.lock().unwrap_or_else(PoisonError::into_inner);
        let view = &mut *view;
        let event = Event::ItemsCreatureGives(ItemsCreatureGivesEvent {
            id: leaving.id.0,
            kind: leaving.kind.to_owned(),
            at: place_of(world, leaving.cell),
            by: leaving.by.map(|by| by.player.get()),
            item: leaving.with.and_then(|with| view.item_name(with)),
            by_creature: leaving.by_creature.map(|by| by.0),
            gives: view.stacks(drawn),
        });
        // The others may be as they were long ago.
        let striker = leaving
            .by
            .map(|by| (by.player.get(), view.seen_now(world, &by)));
        let others = std::mem::replace(&mut view.players, striker.into_iter().collect());
        let beside = Beside {
            creatures: Some(creatures),
            ..Beside::of(world)
        };
        let gone = Gone::Creature(leaving.id, leaving.data.cloned());
        let carrying = ask_gives(&mut host, view, beside, (event, gone), drawn);
        view.players = others;
        carrying
    }
}

impl View {
    fn item_name(&self, item: ItemTypeId) -> Option<String> {
        self.items.get(item).map(|kind| kind.name.clone())
    }

    /// `drawn` as scripts read it.
    fn stacks(&self, drawn: &Drawn) -> Vec<Stack> {
        let some = drawn.iter().filter(|&(_, &count)| count > 0);
        some.filter_map(|(&item, &count)| {
            Some(Stack {
                item: self.item_name(item)?,
                count,
                wear: 0,
            })
        })
        .collect()
    }
}

/// What gives and is there no more, with what mods kept on it: the scripts still read that.
enum Gone {
    Block(BlockPos, Option<Arc<[u8]>>),
    Creature(CreatureId, Option<StackData>),
}

/// What the scripts that hear `event` make of `drawn`, what `gone` gives, and what they add to it with data: within what
/// a stack carries, and what a pack writes in a tick.
fn ask_gives(
    host: &mut ScriptHost<Looked>,
    view: &mut View,
    mut beside: Beside<'_>,
    (event, gone): (Event, Gone),
    drawn: &mut Drawn,
) -> Vec<Carrying> {
    let mut carrying = Vec::new();
    let realm = beside.realm();
    let Some(mut looked) = lend(view, &mut beside) else {
        return carrying;
    };
    match gone {
        Gone::Block(at, data) => looked.gone = Some((at, data)),
        Gone::Creature(id, data) => {
            (looked.remains).extend(data.map(|data| (id, (realm, data))));
        }
    }
    let items = Arc::clone(&view.items);
    let size = |item: &str| Some(u32::from(items.get(items.id_of(item)?)?.max_stack));
    let (stack_bytes, tick_bytes) = view.data_bytes;
    let written = &mut view.written;
    let carry = |pack: &str, more: &ItemsGiveMoreCommand, stacks: u32| {
        let Ok(label) = label_bytes(&more.lines, more.bar) else {
            return false;
        };
        let data = StackData::of_new(pack, more.data.as_deref(), label.as_deref(), stack_bytes);
        let (Some(item), Ok(Some(data))) = (items.id_of(&more.item), data) else {
            return false;
        };
        // On each of the stacks it makes.
        let bytes =
            (data.bytes().len()).saturating_mul(usize::try_from(stacks).unwrap_or(usize::MAX));
        let fits = written.add(pack, bytes, tick_bytes).is_ok();
        if fits {
            carrying.push(Carrying {
                item,
                count: more.count,
                data: data.into_bytes(),
            });
        }
        fits
    };
    let (back, given) = host.change_gives(looked, event, size, carry);
    take_back(back, view, beside);
    *drawn = (given.into_iter())
        .filter_map(|given| Some((items.id_of(&given.item)?, given.count)))
        .collect();
    carrying
}

/// What is lent to the scripts that are asked something, as it stands: the world, and what it is about. What is not
/// lent, their reads give nothing of.
struct Beside<'a> {
    world: &'a mut VoxelWorld,
    creatures: Option<&'a mut Creatures>,
    /// The stacks that lie.
    ground: Option<&'a mut GroundView>,
}

impl<'a> Beside<'a> {
    fn of(world: &'a mut VoxelWorld) -> Self {
        Self {
            world,
            creatures: None,
            ground: None,
        }
    }

    /// Which one the world is.
    fn realm(&self) -> RealmId {
        RealmId::new(self.world.number()).unwrap_or_default()
    }
}

/// What the scripts that are asked something read: `beside` and what `view` holds, both to be given back
/// ([`take_back`]). `None` before the first [`look`].
fn lend(view: &mut View, beside: &mut Beside<'_>) -> Option<Looked> {
    let blocks = view.blocks.clone()?;
    let creature_kinds = if beside.creatures.is_some() {
        Arc::clone(&view.creature_kinds)
    } else {
        Arc::default()
    };
    let (realm, now) = (beside.realm(), view.now);
    // What is being decided holds the messages, and the rest answers nothing.
    let lent = Lent {
        world: std::mem::take(beside.world),
        creatures: (beside.creatures.as_deref_mut())
            .map(std::mem::take)
            .unwrap_or_default(),
        ground: (beside.ground.as_deref_mut())
            .map(std::mem::take)
            .unwrap_or_default(),
        ..Lent::default()
    };
    let land = match view.lands.get_mut(&realm) {
        Some(seen) => Land {
            lent,
            data: seen.data.clone(),
            networks: seen.networks.clone(),
            generator: seen.generator.clone(),
            sky: seen.sky(&view.skies, now),
            file: seen.file.clone(),
            key: seen.key.clone(),
        },
        None => Land {
            lent,
            ..Land::default()
        },
    };
    Some(Looked {
        lands: Lands::only(realm, land),
        // Nor these.
        lists: Lists::default(),
        blocks,
        players: std::mem::take(&mut view.players),
        now: view.now,
        scripted: view.scripted.clone(),
        gauge_names: Arc::clone(&view.gauge_names),
        // Not read while an edit is decided.
        container_slots: Arc::default(),
        items: Arc::clone(&view.items),
        worn: Arc::clone(&view.worn),
        gone: None,
        reservoirs: Arc::default(),
        matches: Arc::default(),
        creature_kinds,
        remains: BTreeMap::new(),
        recipes: Arc::clone(&view.recipes),
        loot: Arc::clone(&view.loot),
        realms: Arc::clone(&view.realms),
        modes: Arc::clone(&view.modes),
    })
}

/// Puts back what [`lend`] lent.
fn take_back(back: Option<Looked>, view: &mut View, beside: Beside<'_>) {
    let back = back.and_then(|looked| Some((looked.lands.into_only()?.lent, looked.players)));
    let Some((lent, players)) = back else {
        view.lost = true;
        return;
    };
    *beside.world = lent.world;
    if let Some(creatures) = beside.creatures {
        *creatures = lent.creatures;
    }
    if let Some(ground) = beside.ground {
        *ground = lent.ground;
    }
    view.players = players;
}

/// Whether the scripts that decide `event` allow it: not either when they could not be asked.
fn ask_scripts(
    host: &mut ScriptHost<Looked>,
    view: &mut View,
    beside: Beside<'_>,
    told: (u32, bool),
    event: &Event,
) -> bool {
    answer_of(host, view, beside, told, event) == Answer::Lets
}

/// What the scripts that decide `event` answer; if it is to be `told`, `player` is told why one refuses.
fn answer_of(
    host: &mut ScriptHost<Looked>,
    view: &mut View,
    mut beside: Beside<'_>,
    (player, told): (u32, bool),
    event: &Event,
) -> Answer {
    // Looked at before any request is applied: without it, what decides cannot be asked.
    let Some(looked) = lend(view, &mut beside) else {
        return Answer::NotAsked;
    };
    let (back, refused) = host.decide(looked, event);
    take_back(back, view, beside);
    let Some(refused) = refused else {
        return Answer::Lets;
    };
    if refused.not_asked {
        return Answer::NotAsked;
    }
    if told && !refused.why.is_empty() {
        defer_line(host, refused.script, player, refused.why);
    }
    Answer::Refuses
}

/// Has `player` told `text` once the scripts run, as `script` asking it.
fn defer_line(host: &mut ScriptHost<Looked>, script: String, player: u32, text: String) {
    let told = PlayersTellCommand {
        player,
        text,
        seconds: WHY_SECONDS,
    };
    host.defer(Asked {
        script,
        command: Command::PlayersTell(told),
        of_a_refusal: true,
        of_a_change: false,
        of_a_network: false,
    });
}

/// What is looked at of a realm.
type SeenLand = (
    Entity,
    (
        &'static WorldDay,
        &'static WorldWeather,
        Option<&'static RealmSky>,
    ),
    Option<&'static BlockData>,
    Option<&'static BlockUpdates>,
    Option<&'static ChunkGenerator>,
    (Option<&'static RealmFile>, Option<&'static RealmKey>),
);

/// Has `seen` be what is there of the realms something may be decided in: the main one, and the others when `all`. What is
/// shared is taken once, the sky again when it changed.
fn look_at_lands(
    seen: &mut BTreeMap<RealmId, LandView>,
    lands: &Realms<'_, '_, SeenLand>,
    all: bool,
) {
    lands.forget_closed(seen);
    for &realm in &*lands.numbers() {
        let Some((of, (day, weather, under), data, updates, generator, (file, key))) =
            (lands.get(realm)).filter(|_| all || realm.is_main())
        else {
            continue;
        };
        if seen.get(&realm).is_some_and(|view| view.of != of) {
            seen.remove(&realm);
        }
        let view = seen.entry(realm).or_insert_with(|| LandView {
            of,
            data: data.cloned().unwrap_or_default(),
            networks: updates.map_or_else(Networks::default, |updates| updates.networks.clone()),
            generator: generator.cloned(),
            file: file.and_then(|file| file.0.clone()),
            key: key.map(|key| Arc::clone(&key.0)),
            day: day.clone(),
            weather: weather.clone(),
            under: under.copied().unwrap_or_default(),
            sky: None,
        });
        if view.day != *day || view.weather != *weather {
            view.day.clone_from(day);
            view.weather.clone_from(weather);
            view.sky = None;
        }
    }
}

/// The names of the realms the packs describe.
pub(super) fn realm_names(named: Option<&WorldRealms>) -> Arc<[String]> {
    let packs = named.map(WorldRealms::packs);
    let names = packs.map(|packs| packs.iter().map(|(name, _)| name.to_owned()).collect());
    names.unwrap_or_default()
}

/// Copies what a judge's scripts may read of the players, when this frame has an edit to
/// decide and a script that decides. What blocks and creatures give is asked later in the frame, of blocks that no player
/// touched too, what is picked up as the stacks move, what is thrown as the ticks go, and whom it strikes long after: what
/// is read beside the players is there for them each frame.
pub(super) fn look(
    scripts: Res<'_, Scripts>,
    judged: Res<'_, Judged>,
    (links, slots, uses, touches, fighters): (
        Query<'_, '_, &HeldEdits>,
        Query<'_, '_, &UiRequests>,
        Query<'_, '_, &UsingItem>,
        Query<'_, '_, &TouchesCreature>,
        Query<'_, '_, &Striking>,
    ),
    players: Query<
        '_,
        '_,
        (
            Entity,
            (&SessionPlayer, &InRealm),
            &SimPos,
            Option<&SelectedSlot>,
            Option<&ScreenSession>,
            Option<&Inventory>,
            Option<&PlayerGauges>,
            Option<&Statuses>,
            Option<&PlayerInput>,
            Option<&PlayerMode>,
        ),
    >,
    (screens, lists): (Res<'_, PackScreens>, Res<'_, Lists>),
    (settings, limits): (Res<'_, ScriptSettings>, Res<'_, InventoryLimits>),
    (clock, tick): (Res<'_, WorldClock>, Res<'_, Tick>),
    (blocks, items, worn): (
        Res<'_, Blocks>,
        Option<Res<'_, Items>>,
        Option<Res<'_, WornItems>>,
    ),
    (scripted, kinds, recipes, tables): (
        Option<Res<'_, BlockScripts>>,
        Option<Res<'_, Kinds>>,
        Option<Res<'_, Recipes>>,
        Option<Res<'_, WorldTables>>,
    ),
    (rules, names, modes): (
        Option<Res<'_, GaugeRules>>,
        Option<Res<'_, GaugeNames>>,
        PlayModes<'_>,
    ),
    (lands, named, skies): (
        Realms<'_, '_, SeenLand>,
        Option<Res<'_, WorldRealms>>,
        Option<Res<'_, Skies>>,
    ),
) {
    let edits = links.iter().any(HeldEdits::has_edit);
    let moves = slots.iter().any(UiRequests::asks_slots);
    let wears = moves || uses.iter().any(UsingItem::puts_on);
    // Only what may be judged before the next look: the players are copied for it.
    let touched = touches.iter().any(|asked| asked.is_due(*tick));
    let next = Tick(tick.0.wrapping_add(1));
    let struck = fighters.iter().any(|striking| striking.has_blow(next));
    let host = scripts.0.lock().unwrap_or_else(PoisonError::into_inner);
    let decided = |hooks: &[Hook]| hooks.iter().any(|&hook| host.decides(hook));
    let gives = host.hears(Hook::ItemsBlockGives);
    let left = host.hears(Hook::ItemsCreatureGives);
    let alone = decided(&BY_THEMSELVES);
    let asked = edits && (gives || decided(&EDITS))
        || moves && decided(&MOVES)
        || wears && decided(&WEARS)
        || moves && decided(&HANDLES)
        || touched && decided(&[Hook::CreaturesUsing])
        || struck && decided(&[Hook::CreaturesHarming]);
    if !(asked || gives || left || alone) {
        return;
    }
    let mut view = judged.0.lock().unwrap_or_else(PoisonError::into_inner);
    // The names scripts read blocks by: copied once, the world's blocks never change.
    if view.blocks.is_none() {
        view.blocks = Some(Arc::new(blocks.0.clone()));
        view.items = Arc::new(items.as_deref().cloned().unwrap_or_default());
        view.worn = worn.map_or_else(Arc::default, |worn| Arc::clone(&worn.0));
        view.scripted = scripted.as_deref().cloned().unwrap_or_default();
        view.realms = realm_names(named.as_deref());
        view.skies = Arc::new(skies.as_deref().cloned().unwrap_or_default());
        view.gauge_names =
            Arc::new(names.map_or_else(GaugeTable::default, |names| names.0.clone()));
        view.modes = Arc::new(modes.table().clone());
        view.creature_kinds = Arc::new(kinds.as_deref().cloned().unwrap_or_default());
        view.gauge_rules = Arc::new(
            rules
                .as_deref()
                .map_or_else(Gauges::default, |rules| rules.0.clone()),
        );
        view.recipes = recipes.map_or_else(Arc::default, |recipes| {
            Arc::new(RecipeIndex::of(&recipes.0))
        });
        view.loot = tables.map_or_else(Arc::default, |tables| Arc::clone(&tables.0));
    }
    if view.now != clock.ticks() {
        view.written = Written::default();
    }
    view.data_bytes = (limits.data_bytes, settings.limits.storage_tick_bytes);
    view.now = clock.ticks();
    view.next = next;
    look_at_lands(&mut view.lands, &lands, host.has_realms());
    if !asked {
        return;
    }
    let rules = rules.as_deref().map(|rules| &rules.0);
    let at_tick = (view.now, next);
    view.players = (players.iter())
        .map(
            |(
                entity,
                (session, &InRealm(realm)),
                at,
                slot,
                screen,
                inventory,
                gauges,
                statuses,
                input,
                mode,
            )| {
                let seen = Seen {
                    entity,
                    feet: feet_told(realm, at.0),
                    slot: slot.map(|slot| slot.0),
                    look: input.map_or((0, 0), |input| (input.0.yaw, input.0.pitch)),
                    // The lists are not lent while an edit is decided.
                    screen: Shown::of(&screens.defs, screen).map(|shown| shown.settled(&lists)),
                    inventory: inventory.cloned(),
                    vitals: Vitals::of(gauges, statuses, rules, at_tick),
                    mode: mode.map(|mode| mode.0),
                    waiting: Waits::default(),
                };
                (session.player.get(), seen)
            },
        )
        .collect();
}

#[cfg(test)]
mod tests;

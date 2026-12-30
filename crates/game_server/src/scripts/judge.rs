//! The scripts as judges of what players do (ADR 0050): their edits (`blocks.on_breaking`, `on_placing`,
//! `on_using`), what they move and wear, and what they do to creatures (`creatures.on_using`, `on_harming`); and as
//! those who change what blocks give (`items.on_block_gives`). Asked before it is made. What a script reads of the
//! players then is what [`look`] copied before the frame's requests were applied.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use bevy::prelude::*;
use game_content::gauges::GaugeTable;
use game_content::items::HeldItems;
use game_content::modes::ModeTable;
use game_script::{
    Asked, BlocksBreakingEvent, BlocksPlacingEvent, BlocksUsingEvent, Command,
    ContainersPuttingEvent, ContainersTakingEvent, CreaturesHarmingEvent, CreaturesUsingEvent,
    Event, Hook, ItemsBlockGivesEvent, ItemsTakingOffEvent, ItemsWearingEvent, PlayersTellCommand,
    Pos, ScriptHost, Stack,
};
use game_sim::{
    Blocks, GaugeNames, Items, PlayModes, PlayerInput, PlayerMode, SimPos, Skies, Statuses, Tick,
    VoxelWorld,
};
use game_voxel::BlockRegistry;

use super::Scripts;
use super::run::script_pos;
use super::screens::Shown;
use super::sky::SkyView;
use super::world::{Lent, Looked, Seen, Vitals};
use crate::creatures::{Creatures, Kinds, LetsTouch, TouchesCreature, Touching};
use crate::edit::{Ask, Doing, HeldEdits, Judge, Moving};
use crate::gauges::{GaugeRules, PlayerGauges};
use crate::inventory::{
    ChangesGives, Giving, Inventory, LetsWear, SelectedSlot, UiRequests, Wearing, WornItems,
};
use crate::item_use::UsingItem;
use crate::loot::Drawn;
use crate::mechanisms::BlockScripts;
use crate::mechanisms::networks::Networks;
use crate::screens::{Lists, PackScreens, ScreenSession};
use crate::session::SessionPlayer;
use crate::skies::{WorldDay, WorldWeather};
use crate::striking::Striking;
use crate::world::{BlockData, WorldClock};

/// How long a player is told why it was refused.
const WHY_SECONDS: u32 = 4;

/// The hooks asked within an edit.
const EDITS: [Hook; 3] = [Hook::BlocksBreaking, Hook::BlocksPlacing, Hook::BlocksUsing];
/// The hooks asked within an action on a container's slots.
const MOVES: [Hook; 2] = [Hook::ContainersPutting, Hook::ContainersTaking];
/// The hooks asked before something is put on or taken off, by an action on slots or by a use.
const WEARS: [Hook; 2] = [Hook::ItemsWearing, Hook::ItemsTakingOff];

/// What scripts see of the world beside its cells while an edit is decided.
#[derive(Default)]
pub(super) struct View {
    blocks: Option<Arc<BlockRegistry>>,
    /// What blocks keep: the world's own table, shared.
    data: BlockData,
    /// The networks: those the tick keeps.
    networks: Networks,
    /// The item types: what tells whether a stack holds stacks.
    items: Arc<Items>,
    /// Where items are worn.
    worn: Arc<HeldItems>,
    scripted: BlockScripts,
    gauge_names: Arc<GaugeTable>,
    modes: Arc<ModeTable>,
    /// The kinds of creatures: what a script reads them by.
    creature_kinds: Arc<Kinds>,
    players: BTreeMap<u32, Seen>,
    now: u64,
    sky: SkyView,
    /// The runtime kept the world it was lent: a fault of the engine.
    pub(super) lost: bool,
}

/// The [`View`], shared with the judge.
#[derive(Resource, Clone, Default)]
pub(super) struct Judged(pub(super) Arc<Mutex<View>>);

/// Its copies share one runtime and one view.
#[derive(Clone)]
pub(super) struct ScriptJudge {
    pub(super) host: Arc<Mutex<ScriptHost<Looked>>>,
    pub(super) view: Judged,
}

impl Judge for ScriptJudge {
    fn allows(&mut self, world: &mut VoxelWorld, ask: &Ask) -> bool {
        let mut host = self.host.lock().unwrap_or_else(PoisonError::into_inner);
        let hook = match ask.doing {
            Doing::Breaking => Hook::BlocksBreaking,
            Doing::Placing => Hook::BlocksPlacing,
            Doing::Using => Hook::BlocksUsing,
        };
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
        let at = Pos {
            x: ask.at.x,
            y: ask.at.y,
            z: ask.at.z,
        };
        let event = match ask.doing {
            Doing::Breaking => Event::BlocksBreaking(BlocksBreakingEvent { player, at, block }),
            Doing::Placing => Event::BlocksPlacing(BlocksPlacingEvent { player, at, block }),
            Doing::Using => Event::BlocksUsing(BlocksUsingEvent { player, at, block }),
        };
        ask_scripts(&mut host, &mut view, world, None, player, &event)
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
        let at = Pos {
            x: moving.at.x,
            y: moving.at.y,
            z: moving.at.z,
        };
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
        ask_scripts(&mut host, &mut view, world, None, player, &event)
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
        let (kind, at) = (seen.kind.to_owned(), script_pos(seen.cell));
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
        ask_scripts(&mut host, &mut view, world, Some(creatures), player, &event)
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
        // What it holds now: an action before this one, in the same frame, may have moved what the script
        // looks at.
        if let Some(seen) = view.players.get_mut(&player) {
            seen.inventory = Some(wearing.inventory.clone());
        }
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
        ask_scripts(&mut host, &mut view, world, None, player, &event)
    }
}

impl ChangesGives for ScriptJudge {
    fn change_gives(&mut self, world: &mut VoxelWorld, giving: &Giving<'_>, drawn: &mut Drawn) {
        let mut host = self.host.lock().unwrap_or_else(PoisonError::into_inner);
        if !host.hears(Hook::ItemsBlockGives) {
            return;
        }
        let mut view = self.view.0.lock().unwrap_or_else(PoisonError::into_inner);
        let view = &mut *view;
        let block = (view.blocks.as_ref()).and_then(|blocks| blocks.name(giving.block));
        let Some(block) = block.map(str::to_owned) else {
            return;
        };
        let items = Arc::clone(&view.items);
        let name = |item| items.get(item).map(|kind| kind.name.clone());
        let gives = (drawn.iter())
            .filter(|&(_, &count)| count > 0)
            .filter_map(|(&item, &count)| {
                let item = name(item)?;
                Some(Stack {
                    item,
                    count,
                    wear: 0,
                })
            })
            .collect();
        let event = ItemsBlockGivesEvent {
            player: giving.breaker.map(|(player, _)| player.get()),
            at: Pos {
                x: giving.at.x,
                y: giving.at.y,
                z: giving.at.z,
            },
            block,
            way: giving.way.name().to_owned(),
            tool: giving.tool.and_then(name),
            gives,
        };
        // Who broke it was looked at in this frame, before its edit; the others may be as they were long ago.
        let mut others = std::mem::take(&mut view.players);
        if let Some((player, inventory)) = giving.breaker
            && let Some(mut seen) = others.remove(&player.get())
        {
            seen.inventory = Some(inventory.clone());
            view.players.insert(player.get(), seen);
        }
        if let Some(mut looked) = lend(view, world, None) {
            looked.gone = Some((giving.at, giving.data.cloned()));
            let size = |item: &str| Some(u32::from(items.get(items.id_of(item)?)?.max_stack));
            let (back, given) = host.give(looked, event, size);
            take_back(back, view, world, None);
            *drawn = (given.into_iter())
                .filter_map(|given| Some((items.id_of(&given.item)?, given.count)))
                .collect();
        }
        others.append(&mut view.players);
        view.players = others;
    }
}

/// What the scripts that are asked something read: `world` as it stands and what `view` holds, both to be given back
/// ([`take_back`]). `creatures` are lent when it is about one of them: without them, the reads of creatures give
/// nothing. `None` before the first [`look`].
fn lend(
    view: &mut View,
    world: &mut VoxelWorld,
    mut creatures: Option<&mut Creatures>,
) -> Option<Looked> {
    let blocks = view.blocks.clone()?;
    let creature_kinds = if creatures.is_some() {
        Arc::clone(&view.creature_kinds)
    } else {
        Arc::default()
    };
    Some(Looked {
        // The world, and the creatures when it is about one: what is being decided holds the
        // messages, and the rest answers nothing.
        lent: Lent {
            world: std::mem::take(world),
            creatures: (creatures.as_deref_mut()).map_or_else(Creatures::default, std::mem::take),
            ..Lent::default()
        },
        blocks,
        players: std::mem::take(&mut view.players),
        now: view.now,
        scripted: view.scripted.clone(),
        gauge_names: Arc::clone(&view.gauge_names),
        sky: view.sky.clone(),
        // Not read while an edit is decided.
        container_slots: Arc::default(),
        items: Arc::clone(&view.items),
        worn: Arc::clone(&view.worn),
        data: view.data.clone(),
        gone: None,
        // Nor these.
        reservoirs: Arc::default(),
        networks: view.networks.clone(),
        matches: Arc::default(),
        creature_kinds,
        remains: BTreeMap::new(),
        recipes: Arc::default(),
        modes: Arc::clone(&view.modes),
    })
}

/// Puts back what [`lend`] lent.
fn take_back(
    back: Option<Looked>,
    view: &mut View,
    world: &mut VoxelWorld,
    creatures: Option<&mut Creatures>,
) {
    match back {
        Some(looked) => {
            *world = looked.lent.world;
            if let Some(creatures) = creatures {
                *creatures = looked.lent.creatures;
            }
            view.players = looked.players;
        }
        None => view.lost = true,
    }
}

/// Whether the scripts that decide `event` allow it; `player` is told why one does not. `creatures` as [`lend`] takes
/// them.
fn ask_scripts(
    host: &mut ScriptHost<Looked>,
    view: &mut View,
    world: &mut VoxelWorld,
    mut creatures: Option<&mut Creatures>,
    player: u32,
    event: &Event,
) -> bool {
    // Looked at before any request is applied: without it, what decides cannot be asked.
    let Some(looked) = lend(view, world, creatures.as_deref_mut()) else {
        return false;
    };
    let (back, refused) = host.decide(looked, event);
    take_back(back, view, world, creatures);
    let Some(refused) = refused else {
        return true;
    };
    if !refused.why.is_empty() {
        let told = PlayersTellCommand {
            player,
            text: refused.why,
            seconds: WHY_SECONDS,
        };
        host.defer(Asked {
            script: refused.script,
            command: Command::PlayersTell(told),
            of_a_refusal: true,
            of_a_change: false,
            of_a_network: false,
        });
    }
    false
}

/// Copies what a judge's scripts may read of the players, when this frame has an edit to
/// decide and a script that decides. What blocks give is asked later in the frame, of blocks that no player touched
/// too: what is read beside the players is there for it each frame.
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
            &SessionPlayer,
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
    (clock, tick): (Res<'_, WorldClock>, Res<'_, Tick>),
    (blocks, items, worn): (
        Res<'_, Blocks>,
        Option<Res<'_, Items>>,
        Option<Res<'_, WornItems>>,
    ),
    (scripted, data, networks, kinds): (
        Option<Res<'_, BlockScripts>>,
        Option<Res<'_, BlockData>>,
        Option<Res<'_, Networks>>,
        Option<Res<'_, Kinds>>,
    ),
    (rules, names, modes): (
        Option<Res<'_, GaugeRules>>,
        Option<Res<'_, GaugeNames>>,
        PlayModes<'_>,
    ),
    (day, weather, skies): (
        Res<'_, WorldDay>,
        Res<'_, WorldWeather>,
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
    let asked = edits && (gives || decided(&EDITS))
        || moves && decided(&MOVES)
        || wears && decided(&WEARS)
        || touched && decided(&[Hook::CreaturesUsing])
        || struck && decided(&[Hook::CreaturesHarming]);
    if !(asked || gives) {
        return;
    }
    let mut view = judged.0.lock().unwrap_or_else(PoisonError::into_inner);
    // The names scripts read blocks by: copied once, the world's blocks never change.
    if view.blocks.is_none() {
        view.blocks = Some(Arc::new(blocks.0.clone()));
        view.items = Arc::new(items.as_deref().cloned().unwrap_or_default());
        view.worn = worn.map_or_else(Arc::default, |worn| Arc::clone(&worn.0));
        view.scripted = scripted.as_deref().cloned().unwrap_or_default();
        view.data = data.as_deref().cloned().unwrap_or_default();
        view.networks = networks.as_deref().cloned().unwrap_or_default();
        view.gauge_names =
            Arc::new(names.map_or_else(GaugeTable::default, |names| names.0.clone()));
        view.modes = Arc::new(modes.table().clone());
        view.creature_kinds = Arc::new(kinds.as_deref().cloned().unwrap_or_default());
    }
    view.now = clock.ticks();
    view.sky = SkyView::at(&day, &weather, skies.as_deref(), view.now);
    if !asked {
        return;
    }
    let rules = rules.as_deref().map(|rules| &rules.0);
    let at_tick = (view.now, Tick(tick.0.wrapping_add(1)));
    view.players = (players.iter())
        .map(
            |(entity, session, at, slot, screen, inventory, gauges, statuses, input, mode)| {
                let feet = at.0.block();
                let seen = Seen {
                    entity,
                    feet: (feet.x, feet.y, feet.z),
                    slot: slot.map(|slot| slot.0),
                    look: input.map_or((0, 0), |input| (input.0.yaw, input.0.pitch)),
                    // The lists are not lent while an edit is decided.
                    screen: Shown::of(&screens.defs, screen).map(|shown| shown.settled(&lists)),
                    inventory: inventory.cloned(),
                    vitals: Vitals::of(gauges, statuses, rules, at_tick),
                    mode: mode.map(|mode| mode.0),
                };
                (session.player.get(), seen)
            },
        )
        .collect();
}

#[cfg(test)]
mod tests;

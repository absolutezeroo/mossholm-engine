//! The world as a script reads it: lent to the runtime for the length of a tick's calls, as it
//! asks to own what it is given.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy::prelude::Entity;
use game_content::blocks::ScriptParam;
use game_content::gauges::GaugeTable;
use game_script::{InnerStack, ScriptWorld, Stack};
use game_sim::{Gauges, Items, Statuses, TICK_HZ, Tick, VoxelWorld};
use game_voxel::registry::PropertyId;
use game_voxel::{BlockId, BlockPos, BlockRegistry};

use crate::gauges::PlayerGauges;
use crate::inventory::{self, Containers, Inventory, StackData};
use crate::mechanisms::BlockScripts;
use crate::mechanisms::ReservoirRules;
use crate::mechanisms::around::first_part;
use crate::mechanisms::networks::Networks;
use crate::mechanisms::reservoirs::Reservoir;
use crate::world::{BlockData, BlockFluids, ChunkMessages};

use super::containers::BlockSlots;
use super::sky::SkyView;

/// A player as scripts see it.
pub(super) struct Seen {
    pub entity: Entity,
    /// The cell its feet are in.
    pub feet: (i32, i32, i32),
    /// Its selected slot.
    pub slot: Option<u16>,
    /// The heading and the pitch its client last sent.
    pub look: (u16, i8),
    /// The screen it has open, `pack:name`.
    pub screen: Option<String>,
    /// What it holds, lent for the length of the calls: `None` for a player without one.
    pub inventory: Option<Inventory>,
    pub vitals: Vitals,
}

/// What a player has of the gauges and the statuses, copied for scripts to read.
#[derive(Default)]
pub(super) struct Vitals {
    /// Each gauge in thousandths, by its number.
    gauges: Vec<i32>,
    /// Each status by name, with the seconds it has left when it ends.
    statuses: Vec<(String, Option<f64>)>,
}

impl Vitals {
    /// Those a player has at `now` of the world's clock, `next` being the first tick it moves in.
    pub fn of(
        gauges: Option<&PlayerGauges>,
        statuses: Option<&Statuses>,
        rules: Option<&Gauges>,
        (now, next): (u64, Tick),
    ) -> Self {
        let gauges = gauges.zip(rules).map_or_else(Vec::new, |(gauges, rules)| {
            (0..)
                .map_while(|number| gauges.value(rules, number, now))
                .collect()
        });
        let statuses = statuses.map_or_else(Vec::new, |held| {
            held.iter()
                .filter(|status| status.holds(next))
                .map(|status| {
                    let left = status.left(next);
                    let seconds = left.map(|ticks| f64::from(ticks) / f64::from(TICK_HZ));
                    (status.name.as_str().to_owned(), seconds)
                })
                .collect()
        });
        Self { gauges, statuses }
    }

    fn status(&self, name: &str) -> Option<&(String, Option<f64>)> {
        self.statuses.iter().find(|(held, _)| held == name)
    }
}

/// A value of a gauge as content writes it, from its thousandths.
fn units(parts: i32) -> f64 {
    f64::from(parts) / 1000.0
}

pub(super) struct Looked {
    /// The server's world itself, moved here and moved back.
    pub world: VoxelWorld,
    /// Its chunks' messages, moved likewise: what numbers the changes of each. None while an edit is
    /// decided, which has them.
    pub messages: ChunkMessages,
    pub blocks: Arc<BlockRegistry>,
    /// The players in the world, by id.
    pub players: BTreeMap<u32, Seen>,
    /// Ticks the world has run for.
    pub now: u64,
    /// What blocks give scripts to read.
    pub scripted: BlockScripts,
    /// The gauges' names and bounds, which [`Vitals`] are numbered by.
    pub gauge_names: Arc<GaugeTable>,
    pub sky: SkyView,
    /// The containers held, lent for the length of the calls; none while an edit is decided.
    pub containers: Containers,
    pub container_slots: BlockSlots,
    /// The item types, which say how many of one a slot holds.
    pub items: Arc<Items>,
    /// What the blocks of the loaded chunks keep.
    pub data: BlockData,
    /// The fluids they hold, lent for the length of the calls; none while an edit is decided.
    pub fluids: BlockFluids,
    /// Which blocks hold one, and how: none either while an edit is decided.
    pub reservoirs: Arc<ReservoirRules>,
    /// The networks of connected blocks: those the tick keeps.
    pub networks: Networks,
}

impl Looked {
    /// The stacks of the container of a cell, once read, with the slots it counts.
    fn container(&self, (x, y, z): (i32, i32, i32)) -> Option<(&Inventory, u16)> {
        let pos = BlockPos::new(x, y, z);
        let cell = pos.is_in_world().then(|| self.world.cell(pos)).flatten()?;
        let slots = *self.container_slots.get(&cell.first)?;
        Some((self.containers.get(pos)?, slots))
    }

    /// The block of a cell that keeps a fluid, and which it holds, by name, and how much.
    fn reservoir(&self, (x, y, z): (i32, i32, i32)) -> Option<(&Reservoir, Option<(&str, u32)>)> {
        let pos = BlockPos::new(x, y, z);
        let cell = pos.is_in_world().then(|| self.world.cell(pos)).flatten()?;
        let own = self.reservoirs.reservoir(cell.first)?;
        let held = self.fluids.get(pos);
        Some((
            own,
            held.map(|held| (held.fluid.as_str(), held.amount.get())),
        ))
    }
}

/// The first cell of the block whose part `id` is at `pos`, and which part that is.
pub(super) fn place_in_block(
    registry: &BlockRegistry,
    id: BlockId,
    pos: BlockPos,
) -> (BlockPos, u8) {
    let (first, _) = first_part(registry, id, pos);
    (first, registry.part_of(id).unwrap_or(0))
}

/// The properties of the state `id`, each a boolean when its values are, a number when they all are
/// one, a text else.
fn properties(registry: &BlockRegistry, id: BlockId) -> Option<ScriptParam> {
    let block = registry.block_type(id)?;
    let properties = (0..).map(PropertyId).zip(registry.properties(block));
    let values = properties.filter_map(|(at, property)| {
        let value = registry.value_name(id, at)?;
        let all = |is: fn(&str) -> bool| property.values.iter().all(|value| is(value));
        let read = if all(|value| matches!(value, "true" | "false")) {
            ScriptParam::Bool(value == "true")
        } else if all(|value| value.parse::<i64>().is_ok()) {
            ScriptParam::Int(value.parse().ok()?)
        } else {
            ScriptParam::Text(value.to_owned())
        };
        Some((property.name.clone(), read))
    });
    Some(ScriptParam::Map(values.collect()))
}

impl ScriptWorld for Looked {
    fn network_at(&self, (x, y, z): (i32, i32, i32), kind: &str) -> Option<u32> {
        self.networks.at(BlockPos::new(x, y, z), kind)
    }

    fn network_count(&self, network: u32, block: Option<&str>) -> u32 {
        match block.map(|name| self.blocks.type_of(name)) {
            None => self.networks.count(network, None),
            // A name of no block is that of none of them.
            Some(found) => found.map_or(0, |block| self.networks.count(network, Some(block))),
        }
    }

    fn network_members(
        &self,
        network: u32,
        block: Option<&str>,
        after: Option<(i32, i32, i32)>,
    ) -> Vec<(i32, i32, i32)> {
        let after = after.map(|(x, y, z)| BlockPos::new(x, y, z));
        let found = match block.map(|name| self.blocks.type_of(name)) {
            None => self.networks.members(network, None, after),
            Some(Some(block)) => self.networks.members(network, Some(block), after),
            Some(None) => Vec::new(),
        };
        found.into_iter().map(|pos| (pos.x, pos.y, pos.z)).collect()
    }

    fn block(&self, (x, y, z): (i32, i32, i32)) -> Option<String> {
        let pos = BlockPos::new(x, y, z);
        let cell = pos.is_in_world().then(|| self.world.cell(pos)).flatten()?;
        self.blocks.name(cell.first).map(str::to_owned)
    }

    fn origin(&self, (x, y, z): (i32, i32, i32)) -> Option<(i32, i32, i32)> {
        let pos = BlockPos::new(x, y, z);
        let cell = pos.is_in_world().then(|| self.world.cell(pos)).flatten()?;
        let (first, _) = place_in_block(&self.blocks, cell.first, pos);
        Some((first.x, first.y, first.z))
    }

    fn revision(&self, (x, y, z): (i32, i32, i32)) -> Option<u32> {
        let pos = BlockPos::new(x, y, z);
        let chunk = pos.is_in_world().then(|| pos.chunk())?;
        self.messages.revision(chunk).map(|revision| revision.0)
    }

    fn properties(&self, block: &str) -> Option<ScriptParam> {
        properties(&self.blocks, self.blocks.id_of(block)?)
    }

    fn position(&self, player: u32) -> Option<(i32, i32, i32)> {
        self.players.get(&player).map(|seen| seen.feet)
    }

    fn held(&self, player: u32) -> Option<String> {
        let seen = self.players.get(&player)?;
        let stack = seen.inventory.as_ref()?.get(seen.slot?)?;
        Some(stack.name.clone())
    }

    fn count(&self, player: u32, item: &str) -> u32 {
        let Some(inventory) = (self.players.get(&player)).and_then(|seen| seen.inventory.as_ref())
        else {
            return 0;
        };
        inventory::plain(inventory, u16::MAX, item)
    }

    fn gauge(&self, player: u32, gauge: &str) -> Option<f64> {
        let number = self.gauge_names.number(gauge)?;
        let values = &self.players.get(&player)?.vitals.gauges;
        values.get(number).copied().map(units)
    }

    fn gauge_max(&self, player: u32, gauge: &str) -> Option<f64> {
        let number = self.gauge_names.number(gauge)?;
        self.players.get(&player)?;
        let (_, bounds) = self.gauge_names.get(number)?;
        Some(units(bounds.max))
    }

    fn has_status(&self, player: u32, status: &str) -> bool {
        (self.players.get(&player)).is_some_and(|seen| seen.vitals.status(status).is_some())
    }

    fn status_left(&self, player: u32, status: &str) -> Option<f64> {
        self.players.get(&player)?.vitals.status(status)?.1
    }

    fn container_count(&self, at: (i32, i32, i32), item: &str) -> Option<u32> {
        let (stacks, slots) = self.container(at)?;
        Some(inventory::plain(stacks, slots, item))
    }

    fn container_space(&self, at: (i32, i32, i32), item: &str) -> Option<u32> {
        let (stacks, slots) = self.container(at)?;
        let kind = self.items.get(self.items.id_of(item)?)?;
        Some(inventory::room(stacks, slots, item, None, kind.max_stack))
    }

    fn container_items(&self, at: (i32, i32, i32)) -> Vec<String> {
        let held = self.container(at);
        held.map_or_else(Vec::new, |(stacks, slots)| names(stacks, slots))
    }

    fn yaw(&self, player: u32) -> Option<f64> {
        let (yaw, _) = self.players.get(&player)?.look;
        Some(f64::from(yaw) * 360.0 / 65_536.0)
    }

    fn pitch(&self, player: u32) -> Option<f64> {
        let (_, pitch) = self.players.get(&player)?.look;
        // 127 is straight up, and -128 counts as -127.
        Some(f64::from(pitch.max(-127)) * 90.0 / 127.0)
    }

    fn slot(&self, player: u32) -> Option<u32> {
        Some(u32::from(self.players.get(&player)?.slot?) + 1)
    }

    fn items(&self, player: u32) -> Vec<String> {
        let seen = self.players.get(&player);
        let inventory = seen.and_then(|seen| seen.inventory.as_ref());
        inventory.map_or_else(Vec::new, |inventory| names(inventory, u16::MAX))
    }

    fn stack(&self, player: u32, slot: u32) -> Option<Stack> {
        let inventory = self.players.get(&player)?.inventory.as_ref()?;
        stack_of(inventory, u16::MAX, slot)
    }

    fn container_stack(&self, at: (i32, i32, i32), slot: u32) -> Option<Stack> {
        let (stacks, slots) = self.container(at)?;
        stack_of(stacks, slots, slot)
    }

    fn inside(&self, player: u32, slot: u32) -> Vec<InnerStack> {
        let inventory = (self.players.get(&player)).and_then(|seen| seen.inventory.as_ref());
        inventory.map_or_else(Vec::new, |inventory| {
            inside_of(&self.items, inventory, u16::MAX, slot)
        })
    }

    fn container_inside(&self, at: (i32, i32, i32), slot: u32) -> Vec<InnerStack> {
        self.container(at).map_or_else(Vec::new, |(stacks, slots)| {
            inside_of(&self.items, stacks, slots, slot)
        })
    }

    fn stack_data(&self, pack: &str, player: u32, slot: u32) -> Option<Vec<u8>> {
        let inventory = self.players.get(&player)?.inventory.as_ref()?;
        data_of(inventory, u16::MAX, pack, slot)
    }

    fn block_data(&self, pack: &str, (x, y, z): (i32, i32, i32)) -> Option<Vec<u8>> {
        let pos = BlockPos::new(x, y, z);
        let data = pos
            .is_in_world()
            .then(|| self.data.get(&self.world, &self.blocks, pos))
            .flatten()?;
        StackData::new(data).compartment(pack).map(<[u8]>::to_vec)
    }

    fn container_data(&self, pack: &str, at: (i32, i32, i32), slot: u32) -> Option<Vec<u8>> {
        let (stacks, slots) = self.container(at)?;
        data_of(stacks, slots, pack, slot)
    }

    fn fluid_held(&self, at: (i32, i32, i32)) -> Option<String> {
        let (_, held) = self.reservoir(at)?;
        held.map(|(fluid, _)| fluid.to_owned())
    }

    fn fluid_amount(&self, at: (i32, i32, i32)) -> Option<u32> {
        let (_, held) = self.reservoir(at)?;
        Some(held.map_or(0, |(_, amount)| amount))
    }

    fn fluid_capacity(&self, at: (i32, i32, i32)) -> Option<u32> {
        self.reservoir(at).map(|(own, _)| own.holds)
    }

    fn fluid_space(&self, at: (i32, i32, i32), fluid: &str) -> Option<u32> {
        let (own, held) = self.reservoir(at)?;
        self.reservoirs.source(fluid)?;
        Some(own.room(held, fluid))
    }

    fn hour(&self) -> f64 {
        self.sky.hour
    }

    fn day(&self) -> u32 {
        self.sky.day
    }

    fn weather(&self) -> Option<String> {
        self.sky.weather.clone()
    }

    fn weather_left(&self) -> Option<f64> {
        self.sky.weather_left
    }

    fn players(&self) -> Vec<u32> {
        self.players.keys().copied().collect()
    }

    fn screen(&self, player: u32) -> Option<String> {
        self.players.get(&player)?.screen.clone()
    }

    fn params(&self, script: &str, block: &str) -> Option<ScriptParam> {
        // Events name a state, `ns:block[lit=true]`: the params are the type's.
        let block = block.split_once('[').map_or(block, |(name, _)| name);
        let scripted = self.scripted.0.get(block)?;
        (scripted.script == script).then(|| scripted.params.clone())
    }

    fn ticks(&self) -> u64 {
        self.now
    }

    fn tick_rate(&self) -> u32 {
        game_sim::TICK_HZ
    }
}

/// The items of the first `slots` of `inventory`, each once.
fn names(inventory: &Inventory, slots: u16) -> Vec<String> {
    let names: BTreeSet<&str> = (inventory.iter())
        .filter(|(slot, _)| *slot < slots)
        .map(|(_, stack)| stack.name.as_str())
        .collect();
    names.into_iter().map(str::to_owned).collect()
}

/// What `pack` keeps on the stack of the slot `slot`, counted from 1, of the first `slots`.
fn data_of(inventory: &Inventory, slots: u16, pack: &str, slot: u32) -> Option<Vec<u8>> {
    let slot = u16::try_from(slot.checked_sub(1)?).ok()?;
    let data = inventory
        .get(slot)
        .filter(|_| slot < slots)?
        .data
        .as_ref()?;
    data.compartment(pack).map(<[u8]>::to_vec)
}

/// The stacks inside the stack in the slot `slot`, counted from 1: none for an item whose type
/// holds none, those it kept included.
fn inside_of(items: &Items, inventory: &Inventory, slots: u16, slot: u32) -> Vec<InnerStack> {
    let held = (slot.checked_sub(1))
        .and_then(|slot| u16::try_from(slot).ok())
        .filter(|slot| *slot < slots)
        .and_then(|slot| inventory.get(slot));
    let Some(held) = held else {
        return Vec::new();
    };
    let holds = (items.id_of(&held.name))
        .and_then(|kind| items.get(kind))
        .is_some_and(|kind| kind.holds.is_some());
    let inside = held.inside.as_deref().filter(|_| holds);
    (inside.into_iter().flatten())
        .map(|(&slot, stack)| InnerStack {
            slot: u32::from(slot) + 1,
            item: stack.name.clone(),
            count: u32::from(stack.quantity.get()),
            wear: u32::from(stack.wear),
        })
        .collect()
}

/// What the slot `slot`, counted from 1, of the first `slots` of `inventory` holds.
fn stack_of(inventory: &Inventory, slots: u16, slot: u32) -> Option<Stack> {
    let slot = u16::try_from(slot.checked_sub(1)?).ok()?;
    let held = inventory.get(slot).filter(|_| slot < slots)?;
    Some(Stack {
        item: held.name.clone(),
        count: u32::from(held.quantity.get()),
        wear: u32::from(held.wear),
    })
}

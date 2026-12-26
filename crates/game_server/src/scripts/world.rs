//! The world as a script reads it: lent to the runtime for the length of a tick's calls, as it
//! asks to own what it is given.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy::prelude::Entity;
use game_content::blocks::ScriptParam;
use game_content::gauges::GaugeTable;
use game_script::ScriptWorld;
use game_sim::{Gauges, Items, Statuses, TICK_HZ, Tick, VoxelWorld};
use game_voxel::{BlockPos, BlockRegistry};

use crate::gauges::PlayerGauges;
use crate::inventory::{self, Containers, Inventory};
use crate::mechanisms::BlockScripts;

use super::containers::BlockSlots;
use super::sky::SkyView;

/// A player as scripts see it.
pub(super) struct Seen {
    pub entity: Entity,
    /// The cell its feet are in.
    pub feet: (i32, i32, i32),
    /// Its selected slot.
    pub slot: Option<u16>,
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
}

impl Looked {
    /// The stacks of the container of a cell, once read, with the slots it counts.
    fn container(&self, (x, y, z): (i32, i32, i32)) -> Option<(&Inventory, u16)> {
        let pos = BlockPos::new(x, y, z);
        let cell = pos.is_in_world().then(|| self.world.cell(pos)).flatten()?;
        let slots = *self.container_slots.get(&cell.first)?;
        Some((self.containers.get(pos)?, slots))
    }
}

impl ScriptWorld for Looked {
    fn block(&self, (x, y, z): (i32, i32, i32)) -> Option<String> {
        let pos = BlockPos::new(x, y, z);
        let cell = pos.is_in_world().then(|| self.world.cell(pos)).flatten()?;
        self.blocks.name(cell.first).map(str::to_owned)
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
        (inventory.iter())
            .filter(|(_, stack)| stack.name == item)
            .fold(0, |sum, (_, stack)| {
                sum.saturating_add(u32::from(stack.quantity.get()))
            })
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
        Some(inventory::held(stacks, slots, item))
    }

    fn container_space(&self, at: (i32, i32, i32), item: &str) -> Option<u32> {
        let (stacks, slots) = self.container(at)?;
        let kind = self.items.get(self.items.id_of(item)?)?;
        Some(inventory::room(stacks, slots, item, kind.max_stack))
    }

    fn container_items(&self, at: (i32, i32, i32)) -> Vec<String> {
        let Some((stacks, slots)) = self.container(at) else {
            return Vec::new();
        };
        let names: BTreeSet<&str> = (stacks.iter())
            .filter(|(slot, _)| *slot < slots)
            .map(|(_, stack)| stack.name.as_str())
            .collect();
        names.into_iter().map(str::to_owned).collect()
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

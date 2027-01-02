//! The containers as scripts ask for them, read them and change them. Their stacks are read
//! from the world when first needed: a script asks, and is told once they are there.

use crate::realm::Realms;
use std::collections::BTreeMap;
use std::sync::Arc;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_content::screens::SlotHolder;
use game_persistence::RealmId;
use game_script::{ContainersLoadedEvent, Event, ServerRefusedEvent};
use game_sim::VoxelWorld;
use game_voxel::{BlockId, BlockPos};

use crate::inventory::{Changes, ContainerBlocks, ContainerSlots, Containers, Takes};
use crate::mechanisms::BlockWorks;
use crate::screens::PackScreens;

use super::run::script_pos_in;

/// Cells scripts wait for at once.
const MAX_WAITING: usize = 64;

/// The slots of each block that holds stacks.
pub(super) type BlockSlots = Arc<BTreeMap<BlockId, u16>>;

/// A cell a script waits for.
pub(super) struct Waiting {
    script: String,
    cell: (RealmId, BlockPos),
    /// Asked by a handler of refusals, which is told of none of its own.
    of_a_refusal: bool,
}

#[derive(SystemParam)]
pub(super) struct ScriptContainers<'w, 's> {
    containers: Realms<'w, 's, &'static mut Containers>,
    blocks: Res<'w, ContainerBlocks>,
    screens: Res<'w, PackScreens>,
    works: Option<Res<'w, BlockWorks>>,
    waiting: Local<'s, Vec<Waiting>>,
    slots: Local<'s, BlockSlots>,
}

impl ScriptContainers<'_, '_> {
    /// What became of the cells waited for: each event with the script it is for.
    pub fn news(&mut self) -> Vec<(String, Event)> {
        let mut news = Vec::new();
        let containers = &self.containers;
        self.waiting.retain(|waiting| {
            let (realm, cell) = waiting.cell;
            let at = script_pos_in(realm, cell);
            // One whose realm closed is read no more.
            let reading = (containers.get(realm)).and_then(|containers| containers.reading(cell));
            let event = match reading {
                Some(true) => return true,
                Some(false) => Event::ContainersLoaded(ContainersLoadedEvent { at }),
                None if waiting.of_a_refusal => return false,
                None => Event::ServerRefused(ServerRefusedEvent {
                    command: "containers.load".to_owned(),
                    why: "the container cannot be read".to_owned(),
                    player: None,
                    at: Some(at),
                    name: None,
                    count: None,
                }),
            };
            news.push((waiting.script.clone(), event));
            false
        });
        news
    }

    /// The slots of each block that holds stacks, worked out again when the content changes.
    pub fn slots(&mut self) -> BlockSlots {
        Arc::clone(self.current_slots())
    }

    fn current_slots(&mut self) -> &BlockSlots {
        if self.slots.is_empty() || self.blocks.is_changed() || self.screens.is_changed() {
            let slots = self.blocks.screens().filter_map(|(block, screen)| {
                let (_, definition) = self.screens.defs.get(screen)?;
                Some((block, definition.slots_of(SlotHolder::Block)))
            });
            *self.slots = Arc::new(slots.collect());
        }
        &self.slots
    }

    /// What is held in `realm`, moved out while the scripts read it: [`Self::give_back`].
    pub fn lend(&mut self, realm: RealmId) -> Containers {
        let containers = self.containers.get_mut(realm);
        containers.map_or_else(Containers::default, |mut containers| {
            std::mem::take(containers.bypass_change_detection())
        })
    }

    pub fn give_back(&mut self, realm: RealmId, lent: Containers) {
        if let Some(mut containers) = self.containers.get_mut(realm) {
            *containers.bypass_change_detection() = lent;
        }
    }

    /// Asks for the stacks of `cell` of `realm`, whose blocks are those of `world`, `script` being told once they are read.
    pub fn load(
        &mut self,
        script: &str,
        (realm, cell): (RealmId, BlockPos),
        of_a_refusal: bool,
        world: &VoxelWorld,
    ) -> Result<(), &'static str> {
        self.slot_count(cell, world)?;
        let asked = |waiting: &Waiting| waiting.cell == (realm, cell) && waiting.script == script;
        if self.waiting.iter().any(asked) {
            return Ok(());
        }
        if self.waiting.len() >= MAX_WAITING {
            return Err("too many containers are being read");
        }
        let containers = self.containers.get_mut(realm);
        containers.ok_or("no container there")?.want(cell);
        self.waiting.push(Waiting {
            script: script.to_owned(),
            cell: (realm, cell),
            of_a_refusal,
        });
        Ok(())
    }

    /// Works `ask` on the copy `changes` holds of the container of `cell`, in the realm they are of, whose stacks have to
    /// be read: [`Self::commit`] makes it so.
    pub fn with(
        &mut self,
        cell: BlockPos,
        world: &VoxelWorld,
        changes: &mut Changes,
        ask: impl FnOnce(ContainerSlots<'_>, &mut Changes) -> Result<(), &'static str>,
    ) -> Result<(), &'static str> {
        let slots = self.slot_count(cell, world)?;
        let screen = (world.cell(cell)).and_then(|held| self.blocks.screen_of(held.first));
        let takes = Takes::of(self.works.as_deref(), screen);
        let held = self.containers.get(changes.realm());
        let held = (held.and_then(|containers| containers.get(cell)))
            .ok_or("its stacks are not read: load it first")?;
        let mut copy = changes.lend_container(cell, held);
        let done = ask(
            ContainerSlots {
                cell,
                slots,
                inventory: &mut copy,
                takes,
            },
            changes,
        );
        changes.put_container(cell, copy);
        done
    }

    /// Makes the containers of `changes` what they hold of them.
    pub fn commit(&mut self, changes: &mut Changes) {
        let copies = changes.take_containers();
        // Looked at first: a mutable access marks them changed.
        if copies.is_empty() {
            return;
        }
        let Some(mut containers) = self.containers.get_mut(changes.realm()) else {
            return;
        };
        for (cell, copy) in copies {
            if let Some(inventory) = containers.get_mut(cell) {
                inventory.take_on(copy);
            }
        }
    }

    fn slot_count(&mut self, cell: BlockPos, world: &VoxelWorld) -> Result<u16, &'static str> {
        let held = cell.is_in_world().then(|| world.cell(cell)).flatten();
        let block = held.ok_or("the cell is not loaded")?.first;
        let slots = self.current_slots().get(&block).copied();
        slots.ok_or("no container there")
    }
}

#[cfg(test)]
mod tests;

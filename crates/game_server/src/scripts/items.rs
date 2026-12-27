//! The commands about items that a script asks: each worked out on copies of what is held
//! ([`Changes`]) and then made. In a handler that writes data all of them are made at once or none
//! is, so that nothing read from a stack is given while what it was read from stays as it was
//! (`docs/specs/mod-data.md`).

use std::collections::BTreeMap;

use game_script::Command;
use game_sim::{Items, VoxelWorld};
use game_voxel::{BlockPos, ItemTypeId};

use super::containers::ScriptContainers;
use super::run::Present;
use crate::inventory::{Changes, ItemSystem};

/// What changing items takes.
pub(super) struct Hands<'a, 'w, 's, 'cw, 'cs, 'pw, 'ps> {
    pub(super) items: Option<&'a Items>,
    pub(super) inventories: &'a mut ItemSystem<'w, 's>,
    pub(super) containers: &'a mut ScriptContainers<'cw, 'cs>,
    pub(super) present: &'a Present<'pw, 'ps>,
    pub(super) world: &'a VoxelWorld,
}

/// The bytes of data each pack's commands wrote on stacks in this tick, held to what its storage
/// may.
#[derive(Default)]
pub(super) struct Written {
    bytes: BTreeMap<String, usize>,
}

impl Written {
    /// `bytes` more written by `pack`, within the `most` it may write in a tick.
    pub(super) fn add(&mut self, pack: &str, bytes: usize, most: usize) -> Result<(), String> {
        if bytes > 0 {
            let total = self.bytes.entry(pack.to_owned()).or_default();
            let after = total.saturating_add(bytes);
            if after > most {
                return Err("too much data written in this tick".to_owned());
            }
            *total = after;
        }
        Ok(())
    }
}

/// Whether `command` changes stacks.
pub(super) fn is_about_items(command: &Command) -> bool {
    matches!(
        command,
        Command::ItemsGive(_)
            | Command::ItemsTake(_)
            | Command::ItemsTakeSlot(_)
            | Command::ItemsSetData(_)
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
    )
}

/// What `command` counts for against the commands of a tick: a move in or out of a holder copies
/// all it holds, which may be a thousand stacks.
pub(super) fn cost(command: &Command) -> usize {
    match command {
        Command::ItemsPutInside(_)
        | Command::ItemsTakeInside(_)
        | Command::ContainersPutInside(_)
        | Command::ContainersTakeInside(_) => 16,
        _ => 1,
    }
}

/// The player whose inventory `command` changes.
pub(super) fn touched_player(command: &Command) -> Option<u32> {
    match command {
        Command::ItemsGive(give) => Some(give.player),
        Command::ItemsTake(take) => Some(take.player),
        Command::ItemsTakeSlot(take) => Some(take.player),
        Command::ItemsSetData(set) => Some(set.player),
        Command::ItemsPutInside(put) => Some(put.player),
        Command::ItemsTakeInside(take) => Some(take.player),
        Command::ContainersDeposit(moved) => Some(moved.player),
        Command::ContainersWithdraw(moved) => Some(moved.player),
        _ => None,
    }
}

impl Hands<'_, '_, '_, '_, '_, '_, '_> {
    /// Makes what `changes` holds: nothing of it while the saves refuse.
    pub(super) fn commit(&mut self, changes: &mut Changes) -> Result<(), String> {
        self.inventories.commit(changes).map_err(str::to_owned)?;
        self.containers.commit(changes);
        Ok(())
    }

    /// Works `command`, asked by a script of `pack`, into `changes`; why it cannot be, in words.
    /// With `whole`, a gift that does not all fit is refused rather than given in part. `written`
    /// is what the packs wrote in this tick, `most` what one may.
    pub(super) fn work_out(
        &mut self,
        changes: &mut Changes,
        command: &Command,
        (pack, whole): (&str, bool),
        (written, most): &mut (Written, usize),
    ) -> Result<(), String> {
        let mark = changes.mark();
        self.work(changes, command, (pack, whole))?;
        // What is written, not what was asked: a gift of several stacks writes its data on each,
        // and a change writes what the other packs keep on the stack again.
        written.add(pack, changes.data_bytes_since(mark), *most)?;
        Ok(())
    }

    fn work(
        &mut self,
        changes: &mut Changes,
        command: &Command,
        (pack, whole): (&str, bool),
    ) -> Result<(), String> {
        match command {
            Command::ItemsGive(give) => {
                let kind = self.kind(&give.item)?;
                let player = (self.present.entity(give.player)).ok_or("the player left")?;
                let data = self.inventories.carried(pack, give.data.as_deref())?;
                let given = self
                    .inventories
                    .give(changes, player, kind, give.count, data.as_ref())
                    .map_err(|why| format!("the items are not given: {why:?}"))?;
                if whole && given < give.count {
                    return Err("no room for them".to_owned());
                }
                Ok(())
            }
            Command::ItemsTake(take) => {
                let kind = self.kind(&take.item)?;
                let player = (self.present.entity(take.player)).ok_or("the player left")?;
                (self.inventories.take(changes, player, kind, take.count)).map_err(str::to_owned)
            }
            Command::ItemsTakeSlot(take) => {
                let player = (self.present.entity(take.player)).ok_or("the player left")?;
                let slot = from_one(take.slot)?;
                (self
                    .inventories
                    .take_slot(changes, player, slot, take.count))
                .map_err(str::to_owned)
            }
            Command::ItemsSetData(set) => {
                let player = (self.present.entity(set.player)).ok_or("the player left")?;
                let slot = from_one(set.slot)?;
                let kept = (pack, set.value.as_deref());
                (self.inventories.set_data(changes, player, slot, kept)).map_err(str::to_owned)
            }
            Command::ContainersGive(give) => {
                let kind = self.kind(&give.item)?;
                let data = self.inventories.carried(pack, give.data.as_deref())?;
                let inventories = &mut *self.inventories;
                (self.containers)
                    .with(cell(give.at), self.world, changes, |into, changes| {
                        inventories.give_into(changes, into, kind, give.count, data.as_ref())
                    })
                    .map_err(str::to_owned)
            }
            Command::ContainersTake(take) => {
                let kind = self.kind(&take.item)?;
                let inventories = &*self.inventories;
                (self.containers)
                    .with(cell(take.at), self.world, changes, |from, changes| {
                        inventories.take_from(changes, from, kind, take.count)
                    })
                    .map_err(str::to_owned)
            }
            Command::ContainersTakeSlot(take) => {
                let slot = from_one(take.slot)?;
                let inventories = &*self.inventories;
                (self.containers)
                    .with(cell(take.at), self.world, changes, |from, changes| {
                        inventories.take_slot_from(changes, from, slot, take.count)
                    })
                    .map_err(str::to_owned)
            }
            Command::ContainersSetData(set) => {
                let slot = from_one(set.slot)?;
                let inventories = &*self.inventories;
                (self.containers)
                    .with(cell(set.at), self.world, changes, |in_, changes| {
                        let kept = (pack, set.value.as_deref());
                        inventories.set_data_in(changes, in_, slot, kept)
                    })
                    .map_err(str::to_owned)
            }
            Command::ItemsPutInside(put) => {
                let player = (self.present.entity(put.player)).ok_or("the player left")?;
                let what = (from_one(put.slot)?, from_one(put.from_slot)?, put.count);
                (self.inventories.put_inside(changes, player, what)).map_err(str::to_owned)
            }
            Command::ItemsTakeInside(take) => {
                let player = (self.present.entity(take.player)).ok_or("the player left")?;
                let what = (from_one(take.slot)?, from_one(take.inner_slot)?, take.count);
                (self.inventories.take_inside(changes, player, what)).map_err(str::to_owned)
            }
            Command::ContainersPutInside(put) => {
                let what = (from_one(put.slot)?, from_one(put.from_slot)?, put.count);
                let inventories = &mut *self.inventories;
                (self.containers)
                    .with(cell(put.at), self.world, changes, |in_, changes| {
                        inventories.put_inside_in(changes, in_, what)
                    })
                    .map_err(str::to_owned)
            }
            Command::ContainersTakeInside(take) => {
                let what = (from_one(take.slot)?, from_one(take.inner_slot)?, take.count);
                let inventories = &mut *self.inventories;
                (self.containers)
                    .with(cell(take.at), self.world, changes, |in_, changes| {
                        inventories.take_inside_in(changes, in_, what)
                    })
                    .map_err(str::to_owned)
            }
            Command::ContainersDeposit(moved) => {
                let what = (moved.player, moved.at, moved.item.as_str(), moved.count);
                self.transfer(changes, what, false)
            }
            Command::ContainersWithdraw(moved) => {
                let what = (moved.player, moved.at, moved.item.as_str(), moved.count);
                self.transfer(changes, what, true)
            }
            _ => Err("not about items".to_owned()),
        }
    }

    /// `count` items named `item`, from `player` to the container at `at`, or `withdraw`n from it.
    fn transfer(
        &mut self,
        changes: &mut Changes,
        (player, at, item, count): (u32, game_script::Pos, &str, u32),
        withdraw: bool,
    ) -> Result<(), String> {
        let kind = self.kind(item)?;
        let player = self.present.living(player)?;
        let inventories = &mut *self.inventories;
        (self.containers)
            .with(cell(at), self.world, changes, |held, changes| {
                inventories.transfer(changes, player, held, kind, count, withdraw)
            })
            .map_err(str::to_owned)
    }

    fn kind(&self, name: &str) -> Result<ItemTypeId, String> {
        (self.items.and_then(|items| items.id_of(name))).ok_or_else(|| format!("no item {name:?}"))
    }
}

/// A slot as a script counts it, from 1.
fn from_one(slot: u32) -> Result<u16, String> {
    (slot.checked_sub(1))
        .and_then(|slot| u16::try_from(slot).ok())
        .ok_or_else(|| "no such slot".to_owned())
}

fn cell(at: game_script::Pos) -> BlockPos {
    BlockPos::new(at.x, at.y, at.z)
}

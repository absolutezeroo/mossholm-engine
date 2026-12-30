//! The commands about items that a script asks: each worked out on copies of what is held
//! ([`Changes`]) and then made. In a handler that writes data all of them are made at once or none
//! is, so that nothing read from a stack is given while what it was read from stays as it was
//! (`docs/specs/mod-data.md`).

use std::collections::BTreeMap;

use game_protocol::{
    BoundedList, BoundedText, LABEL_BAR_FULL, Label, LabelLine, MAX_LABEL_ARGS, MAX_LABEL_LINES,
    printable,
};
use game_script::Command;
use game_sim::{Items, VoxelWorld};
use game_voxel::{BlockPos, ItemTypeId};

use super::containers::ScriptContainers;
use super::run::Present;
use crate::inventory::{Changes, ItemSystem, label_name, write_label};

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
            | Command::GroundEjectPlayer(_)
    )
}

/// What `command` counts for against the commands of a tick: a move in or out of a holder copies
/// all it holds, which may be a thousand stacks.
pub(super) fn cost(command: &Command) -> usize {
    match command {
        Command::ItemsPutInside(_)
        | Command::ItemsTakeInside(_)
        | Command::ContainersPutInside(_)
        | Command::ContainersTakeInside(_)
        // An exchange moves and records every stack.
        | Command::ModesSet(_)
        // A craft reads all that is held, and a look at the ground copies what lies in a chunk.
        | Command::ItemsCraft(_)
        | Command::ContainersCraft(_)
        | Command::GroundDrop(_)
        | Command::GroundTake(_)
        | Command::GroundStore(_)
        | Command::GroundGive(_)
        | Command::GroundEjectContainer(_)
        | Command::GroundEjectPlayer(_)
        // Its body is tried in the land, and its row written.
        | Command::CreaturesSpawn(_) => 16,
        _ => 1,
    }
}

/// The player whose inventory `command` changes.
pub(super) fn touched_player(command: &Command) -> Option<u32> {
    match command {
        // Its stacks may be exchanged for others.
        Command::ModesSet(set) => Some(set.player),
        Command::ItemsGive(give) => Some(give.player),
        Command::ItemsTake(take) => Some(take.player),
        Command::ItemsTakeSlot(take) => Some(take.player),
        Command::ItemsSetData(set) => Some(set.player),
        Command::ItemsSetLabel(set) => Some(set.player),
        Command::ItemsPutInside(put) => Some(put.player),
        Command::ItemsTakeInside(take) => Some(take.player),
        Command::ContainersDeposit(moved) => Some(moved.player),
        Command::ContainersWithdraw(moved) => Some(moved.player),
        Command::ItemsCraft(craft) => Some(craft.player),
        Command::GroundGive(give) => Some(give.player),
        Command::GroundEjectPlayer(eject) => Some(eject.player),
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
                let label = label_bytes(&give.lines, give.bar)?;
                let given = give.data.as_deref();
                let data = self.inventories.carried(pack, given, label.as_deref())?;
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
                let label = label_bytes(&give.lines, give.bar)?;
                let given = give.data.as_deref();
                let data = self.inventories.carried(pack, given, label.as_deref())?;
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
            Command::ItemsSetLabel(set) => {
                let player = (self.present.entity(set.player)).ok_or("the player left")?;
                let slot = from_one(set.slot)?;
                let label = label_bytes(&set.lines, set.bar)?;
                let kept = (label_name(pack), label.as_deref());
                (self.inventories)
                    .set_data(changes, player, slot, (&kept.0, kept.1))
                    .map_err(str::to_owned)
            }
            Command::ContainersSetLabel(set) => {
                let slot = from_one(set.slot)?;
                let label = label_bytes(&set.lines, set.bar)?;
                let name = label_name(pack);
                let inventories = &*self.inventories;
                (self.containers)
                    .with(cell(set.at), self.world, changes, |in_, changes| {
                        let kept = (name.as_str(), label.as_deref());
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
            Command::ItemsCraft(craft) => {
                let player = self.present.living(craft.player)?;
                let what = (craft.recipe.as_str(), craft.times);
                (self.inventories.craft_for(changes, player, what)).map_err(str::to_owned)
            }
            Command::ContainersCraft(craft) => {
                let what = (craft.recipe.as_str(), craft.times);
                let inventories = &mut *self.inventories;
                (self.containers)
                    .with(cell(craft.at), self.world, changes, |in_, changes| {
                        inventories.craft_in(changes, in_, what)
                    })
                    .map_err(str::to_owned)
            }
            Command::GroundDrop(drop) => {
                let kind = self.kind(&drop.item)?;
                let at = self.open_cell(drop.at)?;
                let label = label_bytes(&drop.lines, drop.bar)?;
                let given = drop.data.as_deref();
                let data = self.inventories.carried(pack, given, label.as_deref())?;
                (self.inventories)
                    .drop_down(changes, at, (kind, drop.count), data.as_ref())
                    .map_err(str::to_owned)
            }
            Command::GroundTake(take) => (self.inventories)
                .destroy_lying(changes, take.id, take.count)
                .map_err(str::to_owned),
            Command::GroundStore(store) => {
                let inventories = &mut *self.inventories;
                (self.containers)
                    .with(cell(store.at), self.world, changes, |into, changes| {
                        inventories.store_lying(changes, store.id, into, store.count)
                    })
                    .map_err(str::to_owned)
            }
            Command::GroundGive(give) => {
                let player = self.present.living(give.player)?;
                let to = self.present.waist(player).ok_or("the player left")?;
                (self.inventories)
                    .give_lying(changes, give.id, (player, to), give.count)
                    .map_err(str::to_owned)
            }
            Command::GroundEjectContainer(eject) => {
                let what = (from_one(eject.slot)?, eject.count);
                let to = self.open_cell(eject.to)?;
                let inventories = &mut *self.inventories;
                (self.containers)
                    .with(cell(eject.at), self.world, changes, |from, changes| {
                        inventories.eject_container(changes, from, what, to)
                    })
                    .map_err(str::to_owned)
            }
            Command::GroundEjectPlayer(eject) => {
                let player = self.present.living(eject.player)?;
                let what = (from_one(eject.slot)?, eject.count);
                let to = self.open_cell(eject.to)?;
                (self.inventories)
                    .eject_player(changes, player, what, to)
                    .map_err(str::to_owned)
            }
            _ => Err("not about items".to_owned()),
        }
    }

    /// The cell `at`, if stacks may be made to lie there: in the world and loaded.
    fn open_cell(&self, at: game_script::Pos) -> Result<BlockPos, String> {
        let pos = cell(at);
        let loaded = pos.is_in_world() && self.world.cell(pos).is_some();
        loaded
            .then_some(pos)
            .ok_or_else(|| "the cell is not loaded".to_owned())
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

/// What a script writes on a tooltip, as it is kept: cut to what a tooltip takes; `None` for
/// nothing to show.
pub(super) fn label_bytes(
    lines: &[game_script::LabelLine],
    bar: Option<f64>,
) -> Result<Option<Vec<u8>>, String> {
    fn kept<const MAX: usize>(text: &str) -> BoundedText<MAX> {
        BoundedText::truncated(&printable(text))
    }
    if bar.is_some_and(|bar| !bar.is_finite()) {
        return Err("a bar is a number from 0 to 1".to_owned());
    }
    let lines = (lines.iter().take(MAX_LABEL_LINES)).map(|line| {
        let args = line.args.iter().take(MAX_LABEL_ARGS);
        LabelLine {
            text: kept(&line.text),
            args: BoundedList::new(args.map(|arg| kept(arg)).collect()).unwrap_or_default(),
        }
    });
    let lines = BoundedList::new(lines.collect()).unwrap_or_default();
    // From 0 to the whole bar, so it fits.
    let bar = bar.map(|bar| (bar.clamp(0.0, 1.0) * f64::from(LABEL_BAR_FULL)).round() as u16);
    let label = Label { lines, bar };
    Ok((label != Label::default()).then(|| write_label(&label)))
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

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, args: &[&str]) -> game_script::LabelLine {
        game_script::LabelLine {
            text: text.to_owned(),
            args: args.iter().map(|&arg| arg.to_owned()).collect(),
        }
    }

    #[test]
    fn what_a_script_writes_is_cut_to_what_a_tooltip_takes() {
        assert_eq!(label_bytes(&[], None), Ok(None));
        assert!(label_bytes(&[], Some(f64::NAN)).is_err());
        let long = "x".repeat(200);
        let many = vec![line(&long, &["1", "2", "3", "4", "5"]); 9];
        let kept = |bar| {
            let text = BoundedText::truncated(&long);
            let args = ["1", "2", "3", "4"].map(BoundedText::truncated).to_vec();
            let args = BoundedList::new(args).unwrap();
            let lines = vec![LabelLine { text, args }; MAX_LABEL_LINES];
            let lines = BoundedList::new(lines).unwrap();
            write_label(&Label { lines, bar })
        };
        assert_eq!(
            label_bytes(&many, Some(7.0)),
            Ok(Some(kept(Some(LABEL_BAR_FULL))))
        );
        assert_eq!(label_bytes(&many, Some(-1.0)), Ok(Some(kept(Some(0)))));
    }
}

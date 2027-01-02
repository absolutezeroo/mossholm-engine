//! A call that opens a transaction, or writes data: what it asks of items, fluids and data, and the blocks it sets
//! (those where it writes, without a transaction), is made before the rest of the call, or nothing it asked
//! is (`docs/specs/mod-data.md`). All of it is worked out on copies first ([`Together::plan`]), then made in an order
//! where only what comes first can still be refused ([`Plan::make`]).
//!
//! The blocks are what comes first. A transaction has all of its own set or none; without one they are set one by one,
//! so that when one is refused, those set before it stay, and nothing else the call asked is made.

use game_script::{Asked, Command, Event, TransactionsEndedEvent, made_together};
use game_voxel::{Aabb, BlockRegistry};

use super::super::block_data::{self, BlockWrites, Planned};
use super::super::containers::ScriptContainers;
use super::super::items::{self, Hands, Written, label_bytes};
use super::super::pack_of;
use super::{SetBlock, block_pos, not_set};
use crate::edit::{FlowContext, FrameEdits};
use crate::inventory::{Changes, ItemSystem, label_name};
use game_persistence::RealmId;

/// The command at fault, and why in words.
pub(super) type Refused<'c> = (&'c Asked, String);

/// What a call asks that is made whole or not at all.
pub(super) struct Together {
    /// What opened the transaction: none for a call that only writes data.
    open: Option<Asked>,
    /// It opened more than one.
    reopened: bool,
    commands: Vec<Asked>,
}

impl Together {
    /// Parts `batch`, all that a call asks, from the rest of it, each in the order asked. `None` for a call whose
    /// commands are each made or refused alone.
    pub(super) fn part(mut batch: Vec<Asked>) -> (Option<Self>, Vec<Asked>) {
        let opens = |asked: &Asked| matches!(asked.command, Command::TransactionsOpen(_));
        let open = batch.iter().position(opens).map(|at| batch.remove(at));
        let reopened = batch.iter().any(opens);
        batch.retain(|asked| !opens(asked));
        if open.is_none() && !batch.iter().any(|asked| made_together(&asked.command)) {
            return (None, batch);
        }
        let (commands, rest) = block_data::part(batch, open.is_some());
        let together = Self {
            open,
            reopened,
            commands,
        };
        (Some(together), rest)
    }

    /// All that it asks, what opened it first: it is made in one realm.
    pub(super) fn commands(&self) -> impl Iterator<Item = &Asked> {
        self.open.iter().chain(&self.commands)
    }

    /// Works all of it out in `realm`, whose blocks `hands` holds, without changing anything, or says what cannot be.
    pub(super) fn plan(
        &self,
        realm: RealmId,
        registry: &BlockRegistry,
        hands: &mut Hands<'_, '_, '_, '_, '_, '_, '_>,
        writes: &BlockWrites<'_, '_>,
        written: &mut (Written, usize),
    ) -> Result<Plan<'_>, Refused<'_>> {
        if let Some(open) = &self.open
            && self.reopened
        {
            return Err((open, "a call opens one transaction".to_owned()));
        }
        let saving = hands.inventories.saves().accepts_edits();
        let mut plan = Plan {
            open: self.open.as_ref(),
            sets: Vec::new(),
            changes: Changes::of(realm),
            about_items: None,
            planned: Planned::default(),
        };
        for asked in &self.commands {
            plan.work_out(asked, registry, hands, (writes, saving), written)
                .map_err(|why| (asked, why))?;
        }
        Ok(plan)
    }

    /// What the script is told of the end of its transaction, `why` being said of one that is not made.
    pub(super) fn ended(&self, why: Option<&str>) -> Option<(String, Event)> {
        let open = self.open.as_ref()?;
        let Command::TransactionsOpen(opened) = &open.command else {
            return None;
        };
        let ended = TransactionsEndedEvent {
            tag: opened.tag.clone(),
            done: why.is_none(),
            why: why.map(str::to_owned),
            player: opened.player,
        };
        Some((open.script.clone(), Event::TransactionsEnded(ended)))
    }
}

/// All that a call asks together, worked out and not made yet.
pub(super) struct Plan<'c> {
    open: Option<&'c Asked>,
    sets: Vec<(&'c Asked, SetBlock)>,
    /// The stacks, on copies.
    changes: Changes,
    /// The last command about stacks: what is said to be refused when they cannot be recorded.
    about_items: Option<&'c Asked>,
    /// What is written and poured in blocks.
    planned: Planned,
}

impl<'c> Plan<'c> {
    fn work_out(
        &mut self,
        asked: &'c Asked,
        registry: &BlockRegistry,
        hands: &mut Hands<'_, '_, '_, '_, '_, '_, '_>,
        (writes, saving): (&BlockWrites<'_, '_>, bool),
        written: &mut (Written, usize),
    ) -> Result<(), String> {
        let (pack, realm) = (pack_of(&asked.script), self.changes.realm());
        let cells = (hands.world, registry);
        let planned = &mut self.planned;
        match &asked.command {
            Command::BlocksSet(set) => {
                let set = SetBlock::of(registry, set)?;
                planned.places(cells, set.pos, set.to);
                self.sets.push((asked, set));
                Ok(())
            }
            Command::BlocksSetData(set) => {
                let value = (pack, set.value.as_deref());
                writes.work_out(
                    planned,
                    realm,
                    cells,
                    block_pos(set.at),
                    value,
                    saving,
                    written,
                )
            }
            Command::BlocksSetLabel(set) => {
                let label = label_bytes(&set.lines, set.bar)?;
                let name = label_name(pack);
                let value = (name.as_str(), label.as_deref());
                writes.work_out(
                    planned,
                    realm,
                    cells,
                    block_pos(set.at),
                    value,
                    saving,
                    written,
                )
            }
            command @ (Command::FluidsPut(_) | Command::FluidsTake(_) | Command::FluidsMove(_)) => {
                writes.pour(planned, realm, cells, command, saving)
            }
            command => {
                self.about_items = Some(asked);
                self.changes.quietly(asked.of_a_change);
                hands.work_out(&mut self.changes, command, (pack, true), written)
            }
        }
    }

    /// Makes it: the blocks, which the world may refuse, then the stacks, which halted saves refuse, then what is
    /// kept in blocks, which are there by now and take what was worked out for them.
    pub(super) fn make(
        mut self,
        (frame, ctx, boxes): (&mut FrameEdits, &mut FlowContext<'_>, &[Aabb]),
        writes: &mut BlockWrites<'_, '_>,
        inventories: &mut ItemSystem<'_, '_>,
        containers: &mut ScriptContainers<'_, '_>,
    ) -> Result<(), Refused<'c>> {
        self.set_blocks(frame, ctx, boxes)?;
        let realm = self.changes.realm();
        if let Some(last) = self.about_items {
            items::commit(&mut self.changes, inventories, containers).map_err(|why| (last, why))?;
        }
        writes.commit(
            self.planned,
            frame,
            ctx.registry,
            &mut inventories.saves().of_mut(realm),
        );
        Ok(())
    }

    fn set_blocks(
        &self,
        frame: &mut FrameEdits,
        ctx: &mut FlowContext<'_>,
        boxes: &[Aabb],
    ) -> Result<(), Refused<'c>> {
        let Some(open) = self.open else {
            for (asked, set) in &self.sets {
                frame.quietly(asked.of_a_change, asked.of_a_network);
                let made = set.make(frame, ctx, boxes);
                frame.quietly(false, false);
                made.map_err(|why| (*asked, why))?;
            }
            return Ok(());
        };
        // All of them or none: a block once set is not taken back.
        let places: Vec<_> = (self.sets.iter())
            .map(|(_, set)| (set.pos, (set.was, set.to)))
            .collect();
        frame.quietly(open.of_a_change, open.of_a_network);
        let made = frame.set_blocks(ctx, boxes, &places);
        frame.quietly(false, false);
        made.map_err(|(index, why)| {
            let at_fault = self.sets.get(index).map_or(open, |(asked, _)| *asked);
            (at_fault, not_set(ctx.registry, why))
        })
    }
}

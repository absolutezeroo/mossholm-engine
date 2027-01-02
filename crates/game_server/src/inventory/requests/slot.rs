//! One action of a player on slots: its own, those of the block or the stack it has open. The mods are asked, then
//! it is made or refused whole, then whoever listens is told what the container has more or less of, what was thrown
//! and what was made.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_content::screens::SlotHolder;
use game_persistence::{ItemOwner, RealmId};
use game_protocol::SlotAction;
use game_sim::{Bodies, PlayModes};
use game_voxel::BlockPos;

use super::super::actions::{Made, OpenScreen, Rejected};
use super::super::asked::{Answer, Crafting, StackJudge, Throwing};
use super::super::containers::Containers;
use super::super::lying::GroundUsed;
use super::super::moves;
use super::super::opened::OpenedHolder;
use super::super::system::{Acted, ItemSystem, OpenContainer, Shown};
use super::super::worn::WornJudge;
use super::{ContainerUsed, ItemsCrafted, Standing, open_screen, thrown};
use crate::edit::{EditJudge, Moving};
use crate::mechanisms::BlockWorks;
use crate::realm::{RealmBlocks, Realms};
use crate::screens::{PackScreens, ScreenSession};

/// What an action on slots reads and changes in a realm.
type ActedLand = (&'static mut Containers, Option<&'static mut RealmBlocks>);

/// What an action on slots reads and changes.
#[derive(SystemParam)]
pub(in crate::inventory) struct SlotActions<'w, 's> {
    items: ItemSystem<'w, 's>,
    /// The containers of the realm of who acts, and its blocks, which whoever is asked reads.
    lands: Realms<'w, 's, ActedLand>,
    /// Who else is asked before a container changes...
    edits: Option<ResMut<'w, EditJudge>>,
    /// ...and before something is worn or taken off.
    wears: Option<ResMut<'w, WornJudge>>,
    /// ...and before a recipe is made or something thrown.
    stacks: Option<ResMut<'w, StackJudge>>,
    works: Option<Res<'w, BlockWorks>>,
    bodies: Option<Res<'w, Bodies>>,
}

/// The container of a block that a screen shows: the number of the screen's session, its cell, and how many slots it
/// has there.
type OpenBlock = ((u16, BlockPos), u16);

impl SlotActions<'_, '_> {
    /// Does `action` on what `session` has open, or nothing at all.
    pub(super) fn act(
        &mut self,
        (player, stands): (Entity, Standing<'_>),
        action: &SlotAction,
        session: &mut ScreenSession,
        (screens, modes): (&PackScreens, &PlayModes<'_>),
        commands: &mut Commands<'_, '_>,
    ) -> Result<Acted, Rejected> {
        let recipes = self.items.recipes.as_deref().map(|recipes| &recipes.0);
        let screen = OpenScreen {
            catalogue: modes.rules(stands.4).catalogue,
            ..open_screen(session, screens, recipes, self.works.as_deref())
        };
        let shown = session
            .current()
            .and_then(|screen| screens.defs.get(screen))
            .map(|(_, screen)| screen);
        let open: Option<OpenBlock> =
            (session.container()).zip(shown.map(|screen| screen.slots_of(SlotHolder::Block)));
        // What is inside the stack it opened, taken apart from it.
        let mut holder = session.holder().and_then(|(number, slot, item)| {
            let slots = shown?.slots_of(SlotHolder::Held);
            Some((number, self.items.opened(player, (slot, item), slots)?))
        });
        let realm = self.items.realm_of(player);
        let world = self.lands.get(realm).and_then(|(_, world)| world);
        let thrown = (self.bodies.as_ref().zip(world))
            .and_then(|(bodies, world)| thrown(bodies, world, modes, stands));
        // Asked of the mods before anything changes: one refusal keeps it all.
        let doing = (player, action, thrown.is_some());
        let refused = self.is_refused(realm, doing, &screen, open, holder.as_ref());
        let before = open.and_then(|((_, cell), slots)| {
            let (containers, _) = self.lands.get(realm)?;
            Some(moves::totals(containers.get(cell)?, slots))
        });
        let mut land = self.lands.get_mut(realm);
        let container = match open {
            Some(((number, cell), slots)) => {
                let held = (land.as_mut()).and_then(|(containers, _)| containers.get_mut(cell));
                held.map(|inventory| OpenContainer {
                    session: number,
                    owner: ItemOwner::Block(realm, cell),
                    slots,
                    inventory,
                    takes: None,
                    per_slot: None,
                })
            }
            None => (holder.as_mut()).map(|(number, holder)| holder.open(*number)),
        };
        let done = if refused {
            Err(Rejected::Refused)
        } else {
            self.items.act(player, action, &screen, container, thrown)
        };
        if let Some(((_, cell), slots)) = open
            && let Some((before, (containers, _))) = before.zip(self.lands.get(realm))
            && let Some(now) = containers.get(cell)
        {
            let after = moves::totals(now, slots);
            for (item, count, put) in moves::changes(&before, &after) {
                commands.trigger(ContainerUsed {
                    player,
                    cell,
                    item,
                    count,
                    put,
                });
            }
        }
        match (&done, action) {
            (Ok(Acted::Threw(what)), _) => {
                commands.trigger(GroundUsed {
                    player,
                    what: what.clone(),
                    thrown: true,
                });
            }
            (Ok(Acted::Made(made)), SlotAction::Craft { recipe, .. }) => {
                let recipes = self.items.recipes.as_deref();
                if let Some(recipe) = recipes.and_then(|recipes| recipes.0.get(*recipe)) {
                    commands.trigger(ItemsCrafted {
                        player,
                        recipe: recipe.name.clone(),
                        times: made.times,
                    });
                }
            }
            _ => {}
        }
        if let Some((recipe, made)) = told_of_recipe(action, &done) {
            session.tell_made(recipe, made.times, made.stop);
        }
        done
    }

    /// Whether a judge refuses `action`, one that would change the container open or what `player` wears, make a
    /// recipe, or throw something where it `may_throw`.
    fn is_refused(
        &mut self,
        realm: RealmId,
        (player, action, may_throw): (Entity, &SlotAction, bool),
        screen: &OpenScreen,
        open: Option<OpenBlock>,
        holder: Option<&(u16, OpenedHolder)>,
    ) -> bool {
        let edits = self.edits.as_mut().and_then(|judge| judge.0.as_mut());
        let wears = self.wears.as_mut().and_then(|judge| judge.0.as_mut());
        let stacks = self.stacks.as_mut().and_then(|judge| judge.0.as_mut());
        let unasked = edits.is_none() && wears.is_none() && stacks.is_none();
        if unasked || matches!(action, SlotAction::SelectHotbar { .. }) {
            return false;
        }
        let Some((containers, Some(mut world))) = self.lands.get_mut(realm) else {
            return false;
        };
        let world = world.bypass_change_detection();
        let block = open.and_then(|((number, cell), slots)| {
            Some(Shown {
                session: number,
                owner: ItemOwner::Block(realm, cell),
                slots,
                inventory: containers.get(cell)?,
                takes: None,
                per_slot: None,
            })
        });
        let at = block.as_ref().and(open).map(|((_, cell), _)| cell);
        let container = block.or(holder.map(|(number, holder)| holder.shown(*number)));
        let items = &self.items;
        let Some(would) = items.would_move(player, action, screen, container) else {
            return false;
        };
        // The scripts are asked of the cells of the main realm alone.
        let edits = edits.filter(|_| realm == RealmId::MAIN);
        if let (Some(judge), Some(cell)) = (edits, at) {
            for change in &would.slots {
                let moving = Moving {
                    player: would.player,
                    at: cell,
                    item: &change.item,
                    count: change.count,
                    slot: change.slot,
                    put: change.put,
                };
                if !judge.lets_move(world, &moving) {
                    return true;
                }
            }
        }
        let keeps_worn = wears.is_some_and(|judge| {
            !items.lets_wear(player, &would.worn, |wearing| {
                judge.lets_wear(world, wearing)
            })
        });
        if keeps_worn {
            return true;
        }
        let (Some(judge), Ok((_, inventory))) = (stacks, items.players.get(player)) else {
            return false;
        };
        if let SlotAction::Craft { recipe, .. } = action
            && would.times > 0
        {
            let recipes = items.recipes.as_deref();
            let Some(recipe) = recipes.and_then(|recipes| recipes.0.get(*recipe)) else {
                return false;
            };
            let crafting = Crafting {
                player: would.player,
                recipe: &recipe.name,
                times: would.times,
                inventory,
            };
            return !judge.lets_craft(world, &crafting);
        }
        // Where nothing can lie, nothing is thrown: there is nothing to refuse.
        let Some((from, item, count)) = would.thrown.filter(|_| may_throw) else {
            return false;
        };
        let throwing = Throwing {
            player: would.player,
            from,
            item: &item,
            count,
            inventory,
            who: None,
            again: false,
        };
        judge.lets_throw(world, &throwing) != Answer::Lets
    }
}

/// What the client is told of `action` when it asks for a recipe: which one, and what became of it. Nothing of
/// a grid that was filled, which it sees.
fn told_of_recipe(action: &SlotAction, done: &Result<Acted, Rejected>) -> Option<(u16, Made)> {
    let (SlotAction::Craft { recipe, .. } | SlotAction::FillGrid { recipe, .. }) = action else {
        return None;
    };
    let made = match done {
        Ok(Acted::Made(made)) => *made,
        Ok(_) => return None,
        Err(why) => Made {
            times: 0,
            stop: Some(why.of_recipe()),
        },
    };
    Some((*recipe, made))
}

#[cfg(test)]
mod tests;

//! What a player who dies leaves (ADR 0091), in a world whose `on_death` says so: every stack they hold lies
//! where they died, or where they last stood when that place would destroy it.

use bevy::prelude::*;
use game_persistence::{ItemOp, ItemOwner, MAX_LYING_STACKS, Stack as SavedStack};
use game_sim::{Blocks, Bodies, BodyState, LyingBody, MoveState, SimPos, VoxelWorld};
use game_voxel::{Aabb, SUB_BLOCK_UNITS, SubBlockPos};

use super::super::Inventory;
use super::super::actions::{Sides, apply_across};
use super::super::system::ItemSystem;
use super::{Changing, ItemSlot};
use crate::gauges::Dead;
use crate::lying::LyingRules;
use crate::session::{Placing, SessionPlayer};

/// The world's `on_death` is `Drop`; without it the stacks stay with the player.
#[derive(Resource, Default, Debug)]
pub(crate) struct DropsOnDeath;

/// Where a player last stood on something that does not destroy what lies there.
#[derive(Component, Default, Debug)]
pub(crate) struct Footing(Option<SubBlockPos>);

/// A player who stands somewhere, and what is known of where.
type Standing = (
    &'static SimPos,
    &'static MoveState,
    Option<&'static BodyState>,
    &'static mut Footing,
);

/// Remembers where each player stands: looked at only where they moved to.
pub(crate) fn remember_footing(
    (world, blocks): (Res<'_, VoxelWorld>, Res<'_, Blocks>),
    (rules, bodies): (Res<'_, LyingRules>, Res<'_, Bodies>),
    mut players: Query<'_, '_, Standing, (With<Inventory>, Without<Placing>, Without<Dead>)>,
) {
    for (at, movement, body, mut footing) in &mut players {
        if !movement.on_ground || movement.noclipping() || footing.0 == Some(at.0) {
            continue;
        }
        let body = bodies.of(body);
        let box_ = Aabb::from_feet(at.0, body.half_width, body.height);
        if !rules.destroys((&world, &blocks), (at.0, box_), None) {
            footing.0 = Some(at.0);
        }
    }
}

/// A dead player who may hold something still.
type Fallen = (
    Entity,
    &'static SimPos,
    Option<&'static BodyState>,
    &'static mut Footing,
);

/// The stacks of each dead player are left on the ground. Asked again at every tick until the player comes
/// back: a chunk whose stacks are being read takes none yet. What finds no place stays with the player.
pub(crate) fn leave_stacks(
    mut system: ItemSystem<'_, '_>,
    (world, blocks): (Res<'_, VoxelWorld>, Res<'_, Blocks>),
    (rules, bodies): (Res<'_, LyingRules>, Res<'_, Bodies>),
    mut dead: Query<'_, '_, Fallen, (With<Dead>, Without<Placing>)>,
) {
    for (player, at, body, mut footing) in &mut dead {
        if system.holds_nothing(player) {
            // It comes back elsewhere: where it stood says nothing of its next death.
            if footing.0.is_some() {
                footing.0 = None;
            }
            continue;
        }
        let body = bodies.of(body);
        let box_ = Aabb::from_feet(at.0, body.half_width, body.height);
        let destroyed = rules.destroys((&world, &blocks), (at.0, box_), None);
        // There it lies still: beside what destroys, nothing goes to a side.
        let place = if destroyed {
            footing.0.map(|at| (at, false))
        } else {
            Some((at.0, true))
        };
        if let Some(place) = place.filter(|(at, _)| world.chunk(at.block().chunk()).is_some()) {
            system.leave_all(player, place);
        }
    }
}

impl ItemSystem<'_, '_> {
    fn holds_nothing(&self, player: Entity) -> bool {
        let held = self.players.get(player);
        held.is_ok_and(|(_, inventory): (&SessionPlayer, &Inventory)| {
            inventory.iter().next().is_none()
        })
    }

    /// Every stack of `player` lies at `at` from now on, each going a little to a side of its own when they
    /// `spread`.
    fn leave_all(&mut self, player: Entity, (at, spread): (SubBlockPos, bool)) {
        let Ok((session, mut inventory)) = self.players.get_mut(player) else {
            return;
        };
        let (Some(items), Some(mut floor)) = (&self.items, self.ground.open()) else {
            return;
        };
        let saves = &mut *self.saves;
        if !saves.accepts_edits() {
            return;
        }
        let owner = ItemOwner::Player(session.player);
        let chunk = at.block().chunk();
        let held: Vec<(ItemSlot, _)> = inventory
            .iter()
            .map(|(slot, held)| (ItemSlot { owner, slot }, held.clone()))
            .collect();
        let mut left = false;
        for (slot, held) in held {
            // One whose stacks the chunk cannot take stays with the player.
            if !floor.takes_inside(chunk, &held) {
                continue;
            }
            // Past the settings' limit: a death never finds a full chunk before the engine's own.
            let with = Changing {
                items,
                saves: &mut *saves,
            };
            let Some(to) = floor.slot_among(chunk, MAX_LYING_STACKS, with) else {
                break;
            };
            let from = SavedStack {
                item: held.item,
                at: slot,
                quantity: held.quantity,
            };
            let op = ItemOp::Move { from, to };
            if !saves.record_item_op(op.clone()) {
                break;
            }
            let mut sides = Sides {
                own: (owner, &mut inventory),
                other: None,
                ground: Some((to.owner, floor.inventory(chunk))),
            };
            apply_across(&mut sides, &op);
            left = true;
            let mut body = LyingBody::still(at);
            if spread {
                // Drawn from its id: they do not all go one way.
                let [low, .., high] = held
                    .item
                    .get()
                    .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                    .to_le_bytes();
                body = LyingBody::tossed(at.block(), u32::from_le_bytes([high, low, 0, 0]));
                body.at = SubBlockPos::new(at.x, at.y.saturating_add(SUB_BLOCK_UNITS / 2), at.z);
            }
            let lifetime = floor.lifetime_after_death(&held.name);
            floor.comes((chunk, to.slot), (body, lifetime, None), items, saves);
        }
        if left {
            inventory.revision = inventory.revision.wrapping_add(1);
        }
    }
}

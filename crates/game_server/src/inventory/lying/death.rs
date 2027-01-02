//! What a player who dies leaves (ADR 0091), in a world whose `on_death` says so: every stack they hold lies
//! where they died, or where they last stood when that place would destroy it.

use bevy::prelude::*;
use game_content::pack::OnDeath;
use game_persistence::{ItemOwner, RealmId};
use game_sim::{Blocks, Bodies, BodyMotion, BodyState, LyingBody, MoveState, SimPos, VoxelWorld};
use game_voxel::{Aabb, SUB_BLOCK_UNITS, SubBlockPos};

use super::super::Inventory;
use super::super::system::ItemSystem;
use super::{Changing, tossing};
use crate::gauges::Dead;
use crate::lying::LyingRules;
use crate::realm::{InRealm, RealmBlocks, Realms};
use crate::session::{Placing, SessionPlayer};

/// Whether the `on_death` of a realm, else of its world, is `Drop`; where it is not, the stacks stay with the player.
#[derive(Component, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(crate) struct DropsOnDeath(pub bool);

impl DropsOnDeath {
    pub(crate) fn of(said: OnDeath) -> Self {
        Self(said == OnDeath::Drop)
    }
}

/// Where a player last stood on something that does not destroy what lies there, in the realm it was in.
#[derive(Component, Default, Debug)]
pub(crate) struct Footing(Option<(RealmId, SubBlockPos)>);

/// Where players fall.
type DeathLand = (&'static RealmBlocks, &'static DropsOnDeath);

/// Whether there is a realm where who dies leaves what they held: nothing is looked at where there is none.
pub(crate) fn drops_somewhere(realms: Realms<'_, '_, &'static DropsOnDeath>) -> bool {
    let drops = |&realm: &RealmId| realms.get(realm).is_some_and(|drops| drops.0);
    realms.numbers().iter().any(drops)
}

/// A player who stands somewhere, and what is known of where.
type Standing = (
    &'static SimPos,
    &'static MoveState,
    Option<&'static BodyState>,
    &'static mut Footing,
    &'static InRealm,
);

/// Remembers where each player stands: looked at only where they moved to.
pub(crate) fn remember_footing(
    (realms, blocks): (Realms<'_, '_, DeathLand>, Res<'_, Blocks>),
    (rules, bodies): (Res<'_, LyingRules>, Res<'_, Bodies>),
    mut players: Query<'_, '_, Standing, (With<Inventory>, Without<Placing>, Without<Dead>)>,
) {
    for (at, movement, body, mut footing, realm) in &mut players {
        if !movement.on_ground || movement.noclipping() || footing.0 == Some((realm.0, at.0)) {
            continue;
        }
        let Some((world, _)) = realms.get(realm.0).filter(|(_, drops)| drops.0) else {
            continue;
        };
        if !destroys_at(&rules, (world, &blocks), at.0, bodies.of(body)) {
            footing.0 = Some((realm.0, at.0));
        }
    }
}

/// Whether what lies anywhere in the body `body` whose feet are `at` is destroyed there.
fn destroys_at(
    rules: &LyingRules,
    land: (&VoxelWorld, &Blocks),
    at: SubBlockPos,
    body: BodyMotion,
) -> bool {
    let box_ = Aabb::from_feet(at, body.half_width, body.height);
    rules.destroys((land.0, land.1), (at, box_), None)
}

/// A dead player who may hold something still.
type Fallen = (
    Entity,
    &'static SimPos,
    Option<&'static BodyState>,
    &'static mut Footing,
    &'static InRealm,
);

/// The stacks of each dead player are left on the ground. Asked again at every tick until the player comes
/// back: a chunk whose stacks are being read takes none yet. What finds no place stays with the player.
pub(crate) fn leave_stacks(
    mut system: ItemSystem<'_, '_>,
    (realms, blocks): (Realms<'_, '_, DeathLand>, Res<'_, Blocks>),
    (rules, bodies): (Res<'_, LyingRules>, Res<'_, Bodies>),
    mut dead: Query<'_, '_, Fallen, (With<Dead>, Without<Placing>)>,
) {
    for (player, at, body, mut footing, realm) in &mut dead {
        let Some((world, _)) = realms.get(realm.0).filter(|(_, drops)| drops.0) else {
            continue;
        };
        if system.holds_nothing(player) {
            // It comes back elsewhere: where it stood says nothing of its next death.
            if footing.0.is_some() {
                footing.0 = None;
            }
            continue;
        }
        let destroyed = destroys_at(&rules, (world, &blocks), at.0, bodies.of(body));
        // There it lies still: beside what destroys, nothing goes to a side.
        let place = if destroyed {
            let stood = footing.0.filter(|(there, _)| *there == realm.0);
            stood.map(|(_, at)| (at, false))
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
            inventory.all().next().is_none()
        })
    }

    /// Every stack of `player` lies at `at` from now on, each going a little to a side of its own when they
    /// `spread`.
    fn leave_all(&mut self, player: Entity, (at, spread): (SubBlockPos, bool)) {
        let realm = self.realm_of(player);
        let Ok((session, mut inventory)) = self.players.get_mut(player) else {
            return;
        };
        let (Some(items), Some(mut floor)) = (&self.items, self.ground.open(realm)) else {
            return;
        };
        let saves = &mut *self.saves;
        if !saves.accepts_edits() {
            return;
        }
        let owner = ItemOwner::Player(session.player);
        let with = Changing { items, saves };
        floor.take_all(
            (owner, &mut *inventory),
            // Its own things, which it had from anywhere: no source is right for them.
            (at.block().chunk(), None),
            with,
            |floor, held| {
                let mut body = LyingBody::still(at);
                if spread {
                    body = LyingBody::tossed(at.block(), tossing(held.item));
                    body.at =
                        SubBlockPos::new(at.x, at.y.saturating_add(SUB_BLOCK_UNITS / 2), at.z);
                }
                (body, floor.lifetime_after_death(&held.name))
            },
        );
    }
}

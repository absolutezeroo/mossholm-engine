//! The items whose last use was taken, for those near their player to see and hear it ([`crate::effects`]): what
//! that is, each client's packs say.

use crate::realm::{InRealm, Realms};
use bevy::prelude::*;
use game_protocol::ItemBroke;
use game_sim::{Bodies, BodyState, SimPos};
use game_voxel::{ItemTypeId, SubBlockPos};

use crate::effects::BreaksAsked;

/// The items that broke since they were last told, by player.
#[derive(Resource, Default, Debug)]
pub(crate) struct ItemsBroken(Vec<(Entity, ItemTypeId)>);

impl ItemsBroken {
    /// The last use of an item of type `kind` of `player` was taken.
    pub(super) fn note(&mut self, player: Entity, kind: ItemTypeId) {
        self.0.push((player, kind));
    }

    #[cfg(test)]
    pub(super) fn take(&mut self) -> Vec<(Entity, ItemTypeId)> {
        std::mem::take(&mut self.0)
    }
}

/// Asks for what broke to be told, about where the hand of each player is: three quarters of the way to its eyes.
/// Nothing for a player who is gone.
pub(super) fn tell_broken(
    mut broken: ResMut<'_, ItemsBroken>,
    mut asked: Realms<'_, '_, &'static mut BreaksAsked>,
    bodies: Option<Res<'_, Bodies>>,
    players: Query<'_, '_, (&SimPos, Option<&BodyState>, Option<&InRealm>)>,
) {
    // Read first: a mutable access marks it changed.
    if broken.0.is_empty() {
        return;
    }
    for (player, item) in std::mem::take(&mut broken.0) {
        let Some((bodies, (feet, body, shown))) = bodies.as_ref().zip(players.get(player).ok())
        else {
            continue;
        };
        let Some(mut asked) = asked.get_mut(shown.copied().unwrap_or_default().0) else {
            continue;
        };
        let eyes = bodies.of(body).eyes;
        let at = SubBlockPos {
            y: feet.0.y.saturating_add(eyes - eyes / 4),
            ..feet.0
        };
        asked.ask(ItemBroke { item, at });
    }
}

#[cfg(test)]
mod tests {
    use crate::realm::MainState as _;
    use bevy::ecs::system::RunSystemOnce as _;

    use super::*;

    #[test]
    fn what_broke_is_told_once_at_the_hand_of_who_is_there() {
        let mut app = App::new();
        app.init_resource::<ItemsBroken>()
            .init_main::<BreaksAsked>()
            .init_resource::<Bodies>();
        let feet = SubBlockPos::new(4096, 8192, -4096);
        let here = app.world_mut().spawn(SimPos(feet)).id();
        let gone = app.world_mut().spawn_empty().id();
        let mut broken = app.world_mut().resource_mut::<ItemsBroken>();
        broken.note(gone, ItemTypeId(1));
        broken.note(here, ItemTypeId(2));
        for _ in 0..2 {
            app.world_mut().run_system_once(tell_broken).unwrap();
        }
        let eyes = app.world().resource::<Bodies>().of(None).eyes;
        let at = SubBlockPos::new(4096, 8192 + eyes - eyes / 4, -4096);
        let told = ItemBroke {
            item: ItemTypeId(2),
            at,
        };
        assert!(app.world().main_state::<BreaksAsked>().unwrap().is(&[told]));
    }
}

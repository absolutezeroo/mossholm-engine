//! Player entities replicated by the server, made visible. Every player becomes a
//! [`Character`] (modular voxel model, see `crate::character`); the one this client predicts
//! (`Predicted`: the server predicts a player for its owner only) becomes the local player:
//! simulated by game_sim, followed by the camera, drawn interpolated between ticks. The others
//! are drawn at their last replicated position.

use bevy::prelude::*;
use game_sim::{PlayerInput, PrevSimPos, SimPos};
use lightyear::prelude::{Controlled, Predicted};

use crate::character::Character;
use crate::coords::sub_block_to_vec3;
use crate::player::camera::CameraTarget;
use crate::player::control::LocalPlayer;

pub fn plugin(app: &mut App) {
    app.add_observer(show_player)
        .add_observer(attach_local_player)
        .add_systems(
            Update,
            place_remote_players
                .in_set(crate::schedule::ClientSet::Scene)
                // The model turns under a player already in its place.
                .before(crate::character::animate),
        );
}

/// replicon inserts a received entity's components as one bundle, so these observers see
/// `SimPos` and `Predicted` together (bevy_replicon 0.45 `DeferredEntity`).
fn show_player(
    trigger: On<'_, '_, Add<SimPos>>,
    players: Query<'_, '_, &SimPos>,
    mut commands: Commands<'_, '_>,
) {
    let Ok(pos) = players.get(trigger.entity) else {
        return;
    };
    commands.entity(trigger.entity).insert((
        Transform::from_translation(sub_block_to_vec3(pos.0)),
        Visibility::default(),
        Character,
    ));
}

/// The predicted player this client controls is ours (only players are predicted today, but
/// a predicted projectile must not become the camera target): game_sim moves it
/// (`PlayerInput`, filled from the input lightyear sends, see `player::control`), the camera
/// follows it, and it is drawn between `PrevSimPos` and `SimPos`. `PrevSimPos` needs no
/// rollback registration: `save_prev_pos` rewrites it at the start of every tick, replayed
/// ticks included.
fn attach_local_player(
    trigger: On<'_, '_, Add<Predicted>>,
    players: Query<'_, '_, &SimPos, With<Controlled>>,
    mut commands: Commands<'_, '_>,
) {
    let Ok(feet) = players.get(trigger.entity).map(|pos| pos.0) else {
        return;
    };
    commands.entity(trigger.entity).insert((
        LocalPlayer,
        CameraTarget,
        PlayerInput::default(),
        PrevSimPos(feet),
    ));
}

// ponytail: remote players jump from one replicated position to the next (30 Hz at best);
// register lightyear interpolation (`Interpolated`, `add_linear_interpolation`) when it shows.
fn place_remote_players(
    mut players: Query<
        '_,
        '_,
        (&SimPos, &mut Transform),
        (Changed<SimPos>, Without<LocalPlayer>, Without<Predicted>),
    >,
) {
    for (pos, mut transform) in &mut players {
        transform.translation = sub_block_to_vec3(pos.0);
    }
}

#[cfg(test)]
mod tests {
    use game_voxel::SubBlockPos;

    use super::*;

    #[test]
    fn the_controlled_predicted_player_is_drawn_from_its_position() {
        let mut world = World::new();
        world.add_observer(attach_local_player);
        let feet = SubBlockPos::new(100, 200, 300);
        let local = world.spawn((SimPos(feet), Predicted, Controlled)).id();
        let other = world.spawn((SimPos(feet), Predicted)).id();
        world.flush();

        assert_eq!(world.get::<PrevSimPos>(local), Some(&PrevSimPos(feet)));
        assert!(world.get::<LocalPlayer>(local).is_some());
        assert!(world.get::<CameraTarget>(local).is_some());
        assert!(world.get::<PlayerInput>(local).is_some());
        assert!(
            world.get::<LocalPlayer>(other).is_none(),
            "predicted but not controlled: not the local player"
        );
    }
}

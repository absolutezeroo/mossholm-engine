//! Player entities replicated by the server, made visible. Every player becomes a
//! [`Character`] (modular voxel model, see `crate::character`); the one this client predicts
//! (`Predicted`: the server predicts a player for its owner only) becomes the local player:
//! simulated by game_sim, followed by the camera, drawn interpolated between ticks. The others
//! are drawn a little in the past, between the states received ([`smoothing`]).

pub mod smoothing;

use bevy::prelude::*;
use game_sim::{PlayerInput, PrevSimPos, SimPos};
use lightyear::prelude::{Controlled, Predicted};

use crate::character::Character;
use crate::coords::sub_block_to_vec3;
use crate::player::camera::CameraTarget;
use crate::player::control::LocalPlayer;
use smoothing::{DrawnClock, OtherPlayer, OtherPlayersSettings, draw_other_players};

pub fn plugin(app: &mut App) {
    // A session's ticks: the next server counts its own.
    crate::session::reset_on_leave::<DrawnClock>(app);
    app.init_resource::<OtherPlayersSettings>()
        .init_resource::<DrawnClock>()
        .add_observer(show_player)
        .add_observer(attach_local_player)
        .add_systems(
            Update,
            draw_other_players
                .in_set(crate::schedule::ClientSet::Scene)
                // The model turns under a player already in its place.
                .before(crate::character::animate),
        );
}

/// replicon inserts a received entity's components as one bundle, so these observers see
/// `SimPos` and `Predicted` together (bevy_replicon 0.45 `DeferredEntity`).
fn show_player(
    trigger: On<'_, '_, Add<SimPos>>,
    players: Query<'_, '_, (&SimPos, Has<Predicted>)>,
    mut commands: Commands<'_, '_>,
) {
    let Ok((pos, predicted)) = players.get(trigger.entity) else {
        return;
    };
    let mut player = commands.entity(trigger.entity);
    player.insert((
        Transform::from_translation(sub_block_to_vec3(pos.0)),
        Visibility::default(),
        Character,
    ));
    if !predicted {
        player.insert(OtherPlayer::default());
    }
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

/// Whether players may harm one another in this world, as the server says: not until it does.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(crate) struct PlayersHarmPlayers(pub bool);

#[cfg(test)]
mod tests {
    use game_voxel::SubBlockPos;

    use super::*;

    /// The states a player's updates give are kept for the others alone.
    #[test]
    fn only_a_player_this_client_does_not_predict_is_smoothed() {
        let mut world = World::new();
        world.add_observer(show_player);
        let pos = SimPos(SubBlockPos::new(100, 200, 300));
        let own = world.spawn((pos, Predicted)).id();
        let other = world.spawn(pos).id();
        world.flush();

        assert!(world.get::<OtherPlayer>(own).is_none());
        assert!(world.get::<OtherPlayer>(other).is_some());
        for player in [own, other] {
            let drawn = world.get::<Transform>(player).unwrap().translation;
            assert_eq!(drawn, sub_block_to_vec3(pos.0));
        }
    }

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

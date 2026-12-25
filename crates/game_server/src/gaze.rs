//! Where each player looks, told to the players who see it (ADR 0074): its last input's yaw and
//! pitch as a `PlayerGaze`, a few times a second, each player at its own tick so that a crowd is
//! never sent at once. What looks at the same place costs nothing.

use std::ops::RangeInclusive;

use bevy::prelude::*;
use game_net::PlayerGaze;
use game_sim::{PlayerInput, Tick};

/// Default of `gaze_update_ticks` in `server.ron`: ten times a second. The others are drawn that
/// far in the past, so a head turns on without a stop.
pub const DEFAULT_GAZE_UPDATE_TICKS: u32 = 3;
/// Range of `gaze_update_ticks`.
pub const GAZE_UPDATE_TICKS_RANGE: RangeInclusive<u32> = 1..=30;

/// How often looks are updated (`ServerConfig::gaze_limits`).
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct GazeLimits {
    /// Ticks between two updates of a player; 0 counts as 1.
    pub every: u32,
}

impl Default for GazeLimits {
    fn default() -> Self {
        Self {
            every: DEFAULT_GAZE_UPDATE_TICKS,
        }
    }
}

pub(crate) fn plugin(app: &mut App) {
    // Every tick, those simulated together in a late frame included: none skips a player's turn.
    app.init_resource::<GazeLimits>()
        .add_systems(FixedPostUpdate, show_gazes);
}

fn show_gazes(
    tick: Res<'_, Tick>,
    limits: Res<'_, GazeLimits>,
    mut players: Query<'_, '_, (Entity, &PlayerInput, &mut PlayerGaze)>,
) {
    let every = limits.every.max(1);
    for (player, input, mut look) in &mut players {
        if (tick.0.wrapping_add(player.index_u32())).is_multiple_of(every) {
            look.set_if_neq(PlayerGaze::of(input.0));
        }
    }
}

#[cfg(test)]
mod tests {
    use game_protocol::MoveInput;

    use super::*;

    fn turned(yaw: u16) -> PlayerInput {
        PlayerInput(MoveInput {
            yaw,
            pitch: 20,
            ..MoveInput::default()
        })
    }

    /// Runs one tick; whose look was written.
    fn written(app: &mut App) -> Vec<Entity> {
        app.world_mut().resource_mut::<Tick>().0 += 1;
        app.world_mut().clear_trackers();
        app.world_mut().run_schedule(FixedPostUpdate);
        let world = app.world_mut();
        let mut looks = world.query::<(Entity, Ref<'_, PlayerGaze>)>();
        looks
            .iter(world)
            .filter(|(_, look)| look.is_changed())
            .map(|(player, _)| player)
            .collect()
    }

    #[test]
    fn each_player_is_told_of_in_turn_and_only_when_it_looks_elsewhere() {
        let mut app = App::new();
        app.init_resource::<Tick>().add_plugins(plugin);
        let mut players: Vec<Entity> = (0..6)
            .map(|_| {
                let player = (turned(0x4000), PlayerGaze::default());
                app.world_mut().spawn(player).id()
            })
            .collect();
        let mut told = Vec::new();
        for _ in 0..DEFAULT_GAZE_UPDATE_TICKS {
            let now = written(&mut app);
            assert_eq!(now.len(), 2, "a share of the players a tick");
            told.extend(now);
        }
        told.sort_unstable();
        players.sort_unstable();
        assert_eq!(told, players);
        let look = app.world().get::<PlayerGaze>(told[0]);
        assert_eq!(
            look,
            Some(&PlayerGaze {
                yaw: 0x40,
                pitch: 20
            })
        );
        for _ in 0..10 {
            assert_eq!(written(&mut app), [], "nobody turned");
        }
    }
}

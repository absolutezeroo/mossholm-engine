//! Where each player looks and what it holds, told to the players who see it (ADR 0074): its last
//! input's yaw and pitch as a `PlayerGaze`, the item its client last said ([`SaidHand`]) as a
//! `PlayerHand`, a few times a second, each player at its own tick so that a crowd is never sent
//! at once. What does not change costs nothing, and a client that says it holds something else at
//! every message is heard no more often than one that turns its head.

use std::ops::RangeInclusive;

use bevy::prelude::*;
use game_net::{PlayerGaze, PlayerHand};
use game_sim::{Items, PlayerInput, Tick};
use game_voxel::ItemTypeId;

/// On a player: what its client last said it holds (`ClientIntent::Hold`), any number.
#[derive(Component, Clone, Copy, PartialEq, Eq, Default, Debug)]
#[require(PlayerHand, ImprovedHand)]
pub(crate) struct SaidHand(pub Option<ItemTypeId>);

/// On a player: the item in the slot it picked, if that stack is improved (ADR 0107), as the server holds it.
#[derive(Component, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(crate) struct ImprovedHand(pub Option<ItemTypeId>);

/// Where what hands hold is shown to the others.
#[derive(SystemSet, Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct ShowsHands;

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
        .add_systems(FixedPostUpdate, (show_gazes, show_hands.in_set(ShowsHands)));
}

/// Whether it is the turn of `player` at `tick`.
pub(crate) fn is_turn(player: Entity, tick: Tick, every: u32) -> bool {
    (tick.0.wrapping_add(player.index_u32())).is_multiple_of(every.max(1))
}

/// A number that names no item of the world is an empty hand.
fn show_hands(
    tick: Res<'_, Tick>,
    limits: Res<'_, GazeLimits>,
    items: Option<Res<'_, Items>>,
    mut players: Query<'_, '_, (Entity, &SaidHand, &ImprovedHand, &mut PlayerHand)>,
) {
    for (player, said, improved, mut hand) in &mut players {
        if is_turn(player, *tick, limits.every) {
            let known = |item: &ItemTypeId| {
                items
                    .as_ref()
                    .is_some_and(|items| items.get(*item).is_some())
            };
            let item = said.0.filter(known);
            hand.set_if_neq(PlayerHand {
                item,
                improved: item.is_some() && item == improved.0,
            });
        }
    }
}

fn show_gazes(
    tick: Res<'_, Tick>,
    limits: Res<'_, GazeLimits>,
    mut players: Query<'_, '_, (Entity, &PlayerInput, &mut PlayerGaze)>,
) {
    for (player, input, mut look) in &mut players {
        if is_turn(player, *tick, limits.every) {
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

    /// Whatever its client says and however often: an item of the world or nothing, told to the
    /// others at the player's turn only.
    #[test]
    fn a_hand_is_told_at_its_turn_and_holds_an_item_that_exists() {
        let mut app = App::new();
        app.init_resource::<Tick>().add_plugins(plugin);
        let shipped = game_content::test_support::shipped();
        let last = u16::try_from(shipped.items.len()).unwrap() - 1;
        app.insert_resource(Items(shipped.items));
        let player = app.world_mut().spawn(SaidHand::default()).id();
        let told = |app: &mut App, said: Option<u16>| {
            app.world_mut()
                .entity_mut(player)
                .insert(SaidHand(said.map(ItemTypeId)));
            app.world_mut().resource_mut::<Tick>().0 += 1;
            app.world_mut().clear_trackers();
            app.world_mut().run_schedule(FixedPostUpdate);
            let hand = app.world().entity(player).get_ref::<PlayerHand>().unwrap();
            (hand.is_changed(), hand.item)
        };
        let changes = (0..30_u16)
            .filter(|&item| told(&mut app, Some(item % 2)).0)
            .count();
        assert!(
            changes <= 30 / DEFAULT_GAZE_UPDATE_TICKS as usize,
            "{changes}"
        );
        for (said, shown) in [
            (Some(last), Some(ItemTypeId(last))),
            (Some(last + 1), None),
            (Some(0), Some(ItemTypeId(0))),
            (Some(u16::MAX), None),
            (None, None),
        ] {
            let hands = (0..DEFAULT_GAZE_UPDATE_TICKS).map(|_| told(&mut app, said).1);
            assert_eq!(hands.last(), Some(shown), "{said:?}");
        }
        // Improved as the server holds it, for that item alone: an empty hand never is.
        let improved = ImprovedHand(Some(ItemTypeId(1)));
        app.world_mut().entity_mut(player).insert(improved);
        for (said, shown) in [(Some(1), true), (Some(0), false), (None, false)] {
            for _ in 0..DEFAULT_GAZE_UPDATE_TICKS {
                told(&mut app, said);
            }
            let hand = app.world().get::<PlayerHand>(player).unwrap();
            assert_eq!(hand.improved, shown, "{said:?}");
        }
    }
}

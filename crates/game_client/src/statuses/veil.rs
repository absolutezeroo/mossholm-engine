//! What a player's statuses and the harm that struck it do to its own view: a colour laid over it
//! ([`lay`]) and how it leans ([`lean`]). As much of both as the player's settings leave.

use std::f32::consts::TAU;

use bevy::prelude::*;
use game_content::status_looks::{Shake, StatusLooks};
use game_sim::{MoveAbilities, Statuses, Tick};

use super::looks::Looks;
use super::struck::Struck;
use super::{Laid, StatusSettings, left};
use crate::ClientPhase;
use crate::player::camera::Lean;
use crate::player::control::LocalPlayer;

/// The colour over the whole view, there only while there is some.
#[derive(Component)]
pub(super) struct Veil;

/// How many times a view struck goes from one side to the other and back until it is still.
const SWINGS: f32 = 1.5;

type OwnPlayer<'w, 's> = Query<
    'w,
    's,
    (
        Option<&'static Statuses>,
        Option<&'static Struck>,
        Option<&'static MoveAbilities>,
    ),
    With<LocalPlayer>,
>;

pub(super) fn lay(
    time: Res<'_, Time>,
    tick: Res<'_, Tick>,
    looks: Res<'_, Looks>,
    settings: Res<'_, StatusSettings>,
    players: OwnPlayer<'_, '_>,
    mut veils: Query<'_, '_, (Entity, &mut BackgroundColor), With<Veil>>,
    mut commands: Commands<'_, '_>,
) {
    let mut laid = Laid::default();
    for (statuses, struck, abilities) in &players {
        // Its statuses are over; the harm that killed it is still seen.
        let alive = !abilities.is_some_and(|abilities| abilities.inert);
        let statuses = statuses.filter(|_| alive);
        laid = veil(
            &looks.0,
            statuses,
            *tick,
            struck,
            time.elapsed_secs_wrapped(),
        );
    }
    let strength = laid.strength * settings.veil.clamp(0.0, 1.0);
    if strength <= 0.0 {
        for (veil, _) in &veils {
            commands.entity(veil).despawn();
        }
        return;
    }
    let Vec3 { x, y, z } = laid.color;
    let color = Color::linear_rgba(x, y, z, strength);
    if veils.is_empty() {
        commands.spawn((
            Veil,
            Node {
                position_type: PositionType::Absolute,
                width: percent(100),
                height: percent(100),
                ..default()
            },
            BackgroundColor(color),
            // Under all that the screen says (`crate::looks`).
            GlobalZIndex(-2),
            Pickable::IGNORE,
            DespawnOnExit(ClientPhase::InGame),
        ));
    }
    for (_, mut background) in &mut veils {
        background.set_if_neq(BackgroundColor(color));
    }
}

fn veil(
    looks: &StatusLooks,
    statuses: Option<&Statuses>,
    now: Tick,
    struck: Option<&Struck>,
    seconds: f32,
) -> Laid {
    let held = statuses.into_iter().flat_map(Statuses::iter);
    let laid = held
        .filter(|status| status.holds(now))
        .filter_map(|status| looks.statuses.get(status.name.as_str())?.veil.as_ref())
        .fold(Laid::default(), |laid, veil| laid.tint(veil, seconds));
    let harm = struck
        .and_then(Struck::last)
        .and_then(|(by, ago)| Some((looks.harms.get(by)?.veil.as_ref()?, ago)));
    harm.map_or(laid, |(veil, ago)| laid.flash(veil, ago))
}

pub(super) fn lean(
    looks: Res<'_, Looks>,
    settings: Res<'_, StatusSettings>,
    players: Query<'_, '_, &Struck, With<LocalPlayer>>,
    mut lean: ResMut<'_, Lean>,
) {
    let shaken = (players.iter())
        .filter_map(Struck::last)
        .filter_map(|(by, ago)| Some((looks.0.harms.get(by)?.shake?, ago)))
        .map(|(shake, ago)| angle(shake, ago))
        .sum::<f32>();
    lean.set_if_neq(Lean(shaken * settings.lean.clamp(0.0, 1.0)));
}

/// How far a view leans `ago` seconds after it was struck, in radians.
fn angle(shake: Shake, ago: f32) -> f32 {
    let swing = (ago / shake.for_s * SWINGS * TAU).cos();
    shake.degrees.to_radians() * swing * left(ago, shake.for_s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_view_struck_leans_less_and_less_until_it_is_still() {
        let shake = Shake {
            degrees: 10.0,
            for_s: 0.5,
        };
        assert!((angle(shake, 0.0) - 10_f32.to_radians()).abs() < 1e-6);
        let mut most = angle(shake, 0.0);
        for step in 1..50 {
            let ago = step as f32 / 100.0;
            most = most.min(10_f32.to_radians() * left(ago, 0.5));
            assert!(angle(shake, ago).abs() <= most + 1e-6, "{ago}");
        }
        for ago in [0.5, 0.6, 1e9] {
            assert_eq!(angle(shake, ago), 0.0, "{ago}");
        }
    }
}

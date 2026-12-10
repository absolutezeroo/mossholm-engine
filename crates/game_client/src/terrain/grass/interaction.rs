//! Characters bending the grass (step G3, first part: no trails yet): each frame, the feet of
//! the local player and of the characters nearest the camera, at most
//! [`GrassSettings::max_interactors`], gathered into [`Interactors`]. The material writes them
//! into its `GrassInteraction` uniform (`super::material`), and `grass.wesl` bends every card
//! within reach of one away from it.
//!
//! Client-side look only: the positions are where the characters are drawn (their
//! `Transform`, at the feet: the local player interpolated between ticks, the others at their
//! replicated `SimPos`), never sent anywhere. Bounded: a fixed array of
//! [`INTERACTOR_CAPACITY`], filled without allocating, in a fixed order (local player first,
//! then by distance to the camera, ties by position), so the same scene always gives the same
//! list whatever the query order.

use std::cmp::Ordering;

use bevy::prelude::*;

use super::GrassSettings;
use super::field::sane_radius;
use super::reach::GrassReach;
use crate::character::Character;
use crate::player::camera::OrbitCamera;
use crate::player::control::LocalPlayer;

/// Most interactors the shader reads: the length of the interactor array of
/// `GrassInteraction` (`INTERACTOR_CAPACITY` in `grass.wesl`, checked by a test). A hard bound
/// of the uniform's layout, not a tunable: [`GrassSettings::max_interactors`] picks how many
/// of these slots are used. Every card loops over the used slots, so keep it small.
pub const INTERACTOR_CAPACITY: usize = 16;

/// The characters bending the grass this frame: feet positions in world space (blocks), the
/// local player first, then the others nearest the camera.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct Interactors {
    feet: [Vec3; INTERACTOR_CAPACITY],
    /// Used slots of `feet`, at most [`INTERACTOR_CAPACITY`].
    len: usize,
}

impl Interactors {
    /// The feet positions in use, in order.
    pub fn feet(&self) -> &[Vec3] {
        &self.feet[..self.len]
    }

    fn push(&mut self, feet: Vec3) {
        if let Some(slot) = self.feet.get_mut(self.len) {
            *slot = feet;
            self.len += 1;
        }
    }
}

/// A character as [`gather`] ranks it: squared distance to the camera, then feet position.
type Ranked = (f32, Vec3);

/// Total order of [`Ranked`] entries: nearest first, ties broken by position (x, y, z), so
/// the result never depends on the order the characters come in.
fn rank_order(a: &Ranked, b: &Ranked) -> Ordering {
    a.0.total_cmp(&b.0)
        .then(a.1.x.total_cmp(&b.1.x))
        .then(a.1.y.total_cmp(&b.1.y))
        .then(a.1.z.total_cmp(&b.1.z))
}

/// The interactors among `characters` (feet position, whether it is the local player), at
/// most `max` (and [`INTERACTOR_CAPACITY`]): the local player first, whatever its distance (it
/// is the character the player watches), then the others nearest `camera`, skipping those
/// farther than `reach` from it (they cannot touch a card that is drawn). Non-finite
/// positions are skipped. No allocation: the nearest are kept in a fixed sorted array.
pub fn gather(
    camera: Vec3,
    characters: impl IntoIterator<Item = (Vec3, bool)>,
    max: usize,
    reach: f32,
) -> Interactors {
    let max = max.min(INTERACTOR_CAPACITY);
    let mut local = None;
    let mut nearest: [Ranked; INTERACTOR_CAPACITY] = [(0.0, Vec3::ZERO); INTERACTOR_CAPACITY];
    let mut len = 0;
    for (feet, is_local) in characters {
        if !feet.is_finite() {
            continue;
        }
        if is_local && local.is_none() {
            local = Some(feet);
            continue;
        }
        let distance = camera.distance_squared(feet);
        // False for a NaN distance or reach: the character is skipped.
        let within = distance <= reach * reach;
        if !within {
            continue;
        }
        let entry = (distance, feet);
        let at = nearest[..len].partition_point(|other| rank_order(other, &entry).is_le());
        if at >= max {
            continue;
        }
        // Full: the farthest falls off the end.
        if len < max {
            len += 1;
        }
        nearest.copy_within(at..len - 1, at + 1);
        nearest[at] = entry;
    }

    let mut interactors = Interactors::default();
    if max == 0 {
        return interactors;
    }
    if let Some(feet) = local {
        interactors.push(feet);
    }
    for &(_, feet) in nearest[..len].iter().take(max - interactors.len) {
        interactors.push(feet);
    }
    interactors
}

/// How far from the camera a character can still touch a drawn card: the cards are gone at
/// the build radius ([`GrassReach::radius`]), and a character reaches
/// [`GrassSettings::interact_radius`] around it.
fn reach(settings: &GrassSettings, grass: GrassReach) -> f32 {
    sane_radius(grass.radius) + sane_radius(settings.interact_radius)
}

pub fn plugin(app: &mut App) {
    app.init_resource::<Interactors>()
        // After `Update`, where the remote players are placed (the local player and the orbit
        // camera are placed before it, in `RunFixedMainLoop`): this frame's positions.
        .add_systems(PostUpdate, gather_interactors);
}

/// Gathers this frame's [`Interactors`]; none while grass is hidden or without a camera.
pub(super) fn gather_interactors(
    settings: Res<'_, GrassSettings>,
    grass: Res<'_, GrassReach>,
    // The orbit camera, or the F4 free camera (the same entity).
    cameras: Query<'_, '_, &Transform, With<OrbitCamera>>,
    // A character is a top-level entity whose `Transform` is at its feet.
    characters: Query<'_, '_, (&Transform, Has<LocalPlayer>), With<Character>>,
    mut interactors: ResMut<'_, Interactors>,
) {
    let next = match cameras.single() {
        Ok(camera) if settings.enabled => gather(
            camera.translation,
            characters
                .iter()
                .map(|(transform, local)| (transform.translation, local)),
            settings.max_interactors,
            reach(&settings, *grass),
        ),
        _ => Interactors::default(),
    };
    // No change detection while nobody moves.
    interactors.set_if_neq(next);
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAR: f32 = 1000.0;

    fn others(positions: &[Vec3]) -> Vec<(Vec3, bool)> {
        positions.iter().map(|&feet| (feet, false)).collect()
    }

    #[test]
    fn the_nearest_come_first_and_the_cap_holds() {
        let characters = others(&[
            Vec3::new(5.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(3.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(4.0, 0.0, 0.0),
        ]);
        let gathered = gather(Vec3::ZERO, characters.clone(), 3, FAR);
        let xs: Vec<f32> = gathered.feet().iter().map(|feet| feet.x).collect();
        assert_eq!(xs, [1.0, 2.0, 3.0]);
        // The order the characters come in does not matter.
        let mut reversed = characters;
        reversed.reverse();
        assert_eq!(gather(Vec3::ZERO, reversed, 3, FAR), gathered);
    }

    #[test]
    fn the_local_player_is_always_first() {
        let mut characters = others(&[Vec3::new(1.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 0.0)]);
        // The farthest, and beyond the reach (a free camera far away): still kept, first.
        let local = Vec3::new(500.0, 0.0, 0.0);
        characters.push((local, true));
        let gathered = gather(Vec3::ZERO, characters.clone(), 2, 10.0);
        assert_eq!(gathered.feet(), [local, Vec3::new(1.0, 0.0, 0.0)]);
        // A single slot is the local player's.
        assert_eq!(gather(Vec3::ZERO, characters, 1, 10.0).feet(), [local]);
    }

    #[test]
    fn out_of_reach_and_broken_positions_are_skipped() {
        let characters = others(&[
            Vec3::new(3.0, 4.0, 0.0),
            Vec3::new(30.0, 0.0, 0.0),
            Vec3::new(f32::NAN, 0.0, 0.0),
            Vec3::new(0.0, f32::INFINITY, 0.0),
        ]);
        let gathered = gather(Vec3::ZERO, characters.clone(), 8, 5.0);
        assert_eq!(gathered.feet(), [Vec3::new(3.0, 4.0, 0.0)]);
        assert!(
            gather(Vec3::ZERO, characters, 8, f32::NAN)
                .feet()
                .is_empty()
        );
        let local = vec![(Vec3::new(f32::NAN, 0.0, 0.0), true)];
        assert!(gather(Vec3::ZERO, local, 8, FAR).feet().is_empty());
    }

    #[test]
    fn the_capacity_bounds_any_setting() {
        let crowd: Vec<_> = (0..100)
            .map(|i| (Vec3::new(i as f32, 0.0, 0.0), false))
            .collect();
        let gathered = gather(Vec3::ZERO, crowd.clone(), usize::MAX, FAR);
        assert_eq!(gathered.feet().len(), INTERACTOR_CAPACITY);
        assert_eq!(gathered.feet()[INTERACTOR_CAPACITY - 1].x, 15.0);
        assert!(gather(Vec3::ZERO, crowd, 0, FAR).feet().is_empty());
        let local = vec![(Vec3::ONE, true)];
        assert!(gather(Vec3::ZERO, local, 0, FAR).feet().is_empty());
    }

    #[test]
    fn ties_are_broken_by_position() {
        let a = Vec3::new(1.0, 0.0, 0.0);
        let b = Vec3::new(-1.0, 0.0, 0.0);
        let c = Vec3::new(0.0, 0.0, 1.0);
        for order in [[a, b, c], [c, b, a], [b, c, a]] {
            assert_eq!(gather(Vec3::ZERO, others(&order), 2, FAR).feet(), [b, c]);
        }
    }

    /// The system reads characters (not other entities), the local player first, and clears
    /// the list while grass is hidden.
    #[test]
    fn the_system_gathers_characters_around_the_camera() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<GrassSettings>()
            .init_resource::<GrassReach>()
            .add_plugins(plugin);
        let world = app.world_mut();
        world.spawn((OrbitCamera::default(), Transform::from_xyz(0.0, 10.0, 0.0)));
        let local = Vec3::new(20.0, 0.0, 0.0);
        let other = Vec3::new(2.0, 0.0, 0.0);
        world.spawn((Character, LocalPlayer, Transform::from_translation(local)));
        world.spawn((Character, Transform::from_translation(other)));
        // Not a character: ignored.
        world.spawn(Transform::from_xyz(1.0, 0.0, 0.0));
        app.update();
        assert_eq!(app.world().resource::<Interactors>().feet(), [local, other]);

        app.world_mut().resource_mut::<GrassSettings>().enabled = false;
        app.update();
        assert!(app.world().resource::<Interactors>().feet().is_empty());
    }
}

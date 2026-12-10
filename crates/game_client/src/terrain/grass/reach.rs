//! How far the grass reaches (step G5 refinement): a share of the view distance, so a player
//! who sees farther also sees grass farther, within bounds for its cost.
//!
//! [`GrassReach`] holds the radius in use (grass is built for every chunk whose box comes
//! within it of the camera, `super::field`) and where the fade starts (grass shrinks to
//! nothing between the two, `super::material::GrassShape`; blades also thin down to
//! `min_density` there, `super::blades::Density`). Its target is
//! `clamp(view distance in blocks × radius_share, min_radius, max_radius)`
//! ([`GrassReach::target`]); when the view distance changes, the radius moves toward the new
//! target at [`GrassSettings::radius_speed`] blocks per second instead of jumping. No mesh is
//! rebuilt for it as a whole (the reach is not part of `field::MeshParams`): the fade slides
//! with the radius, so grass grows in at the edge or shrinks away before its chunk is dropped
//! (never a pop), chunks entering the radius are built and leaving ones dropped as when the
//! camera moves, and blade sections change density step by step, asynchronously.

use bevy::prelude::*;
use game_voxel::CHUNK_SIZE;

use super::GrassSettings;
use super::cards::clamp_or_min;
use super::field::sane_radius;

/// The view distance, in chunks, until the view distance setting is on this branch: the
/// default of `crate::settings::view::ViewDistance` (8 chunks, the default
/// `streaming_radius`). MERGE: delete it with the body of [`view_distance_chunks`].
const VIEW_DISTANCE_STAND_IN: u8 = 8;

/// The effective view distance, in chunks: the server's granted radius, or the request
/// until it answers. The grass's **only** read of the view distance (an adapter).
///
/// MERGE (view distance branch): give this function the view distance resources and call
/// `crate::net::view_distance::effective_view_distance(*view, *granted)` (or the merged
/// API's equivalent, `ViewDistance::chunks` being a field or a method), add the same
/// `Res<ViewDistance>` and `Res<GrantedViewDistance>` parameters to [`follow_view_distance`]
/// and pass them here, then delete [`VIEW_DISTANCE_STAND_IN`].
fn view_distance_chunks() -> u8 {
    VIEW_DISTANCE_STAND_IN
}

/// How far the grass reaches now, in blocks from the camera. Written only by
/// `follow_view_distance` (and by tests); read by the field, the material and the
/// interactors.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct GrassReach {
    /// Grass is built for every chunk whose box comes within it; every card and blade has
    /// shrunk to nothing there. Within `0..=field::MAX_RADIUS`.
    pub radius: f32,
    /// Where the fade starts, within `0..=radius`.
    pub fade_start: f32,
}

impl Default for GrassReach {
    /// The target of the default settings at the default view distance (48 and 36 blocks).
    fn default() -> Self {
        Self::target(&GrassSettings::default(), VIEW_DISTANCE_STAND_IN)
    }
}

impl GrassReach {
    /// The reach for a view distance of `chunks`: `chunks × CHUNK_SIZE × radius_share`
    /// within `min_radius..=max_radius`, the fade starting at `fade_start_share` of it. Every
    /// setting clamped (a NaN share gives the smallest radius).
    pub fn target(settings: &GrassSettings, chunks: u8) -> Self {
        let min = sane_radius(settings.min_radius);
        let max = sane_radius(settings.max_radius).max(min);
        let blocks = f32::from(chunks) * CHUNK_SIZE as f32;
        let share = clamp_or_min(settings.radius_share, 0.0, 1.0);
        let radius = (blocks * share).clamp(min, max);
        Self {
            radius,
            fade_start: radius * clamp_or_min(settings.fade_start_share, 0.0, 1.0),
        }
    }

    /// This reach moved toward `target` by at most `max_step` blocks of radius (all the way
    /// for a step that is not positive, NaN included), the fade keeping `target`'s share of
    /// the radius.
    pub fn toward(self, target: Self, max_step: f32) -> Self {
        let radius = if max_step > 0.0 {
            self.radius + (target.radius - self.radius).clamp(-max_step, max_step)
        } else {
            target.radius
        };
        let share = if target.radius > 0.0 {
            target.fade_start / target.radius
        } else {
            0.0
        };
        Self {
            radius,
            fade_start: radius * share,
        }
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<GrassReach>()
        // In `Update`: the field, the interactors and the material read it in `PostUpdate`.
        .add_systems(Update, follow_view_distance);
}

/// Moves [`GrassReach`] toward the target of the view distance, at
/// [`GrassSettings::radius_speed`] blocks per second. Writes only when it changes, so a
/// settled reach is never marked changed.
fn follow_view_distance(
    settings: Res<'_, GrassSettings>,
    time: Res<'_, Time>,
    mut reach: ResMut<'_, GrassReach>,
) {
    let target = GrassReach::target(&settings, view_distance_chunks());
    let next = reach.toward(target, settings.radius_speed * time.delta_secs());
    reach.set_if_neq(next);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The radius is a share of the view distance within its bounds, the fade a share of the
    /// radius.
    #[test]
    fn the_reach_follows_the_view_distance_within_bounds() {
        let settings = GrassSettings::default();
        let default = GrassReach::target(&settings, 8);
        assert_eq!(default, GrassReach::default());
        assert_eq!(default.radius, 48.0);
        assert_eq!(default.fade_start, 36.0);
        // 12 chunks: 384 × 3/16 = 72 blocks.
        assert_eq!(GrassReach::target(&settings, 12).radius, 72.0);
        // Capped for cost, and never below the floor.
        assert_eq!(
            GrassReach::target(&settings, 32).radius,
            settings.max_radius
        );
        assert_eq!(GrassReach::target(&settings, 2).radius, settings.min_radius);
        // Longer view, longer reach.
        let radii: Vec<f32> = (2..=32)
            .map(|c| GrassReach::target(&settings, c).radius)
            .collect();
        assert!(radii.is_sorted(), "{radii:?}");
    }

    #[test]
    fn broken_settings_give_a_sane_reach() {
        let broken = GrassSettings {
            radius_share: f32::NAN,
            min_radius: -5.0,
            max_radius: f32::NAN,
            fade_start_share: 7.0,
            ..GrassSettings::default()
        };
        let reach = GrassReach::target(&broken, 8);
        assert_eq!(
            reach,
            GrassReach {
                radius: 0.0,
                fade_start: 0.0
            }
        );
        let crossed = GrassSettings {
            min_radius: 60.0,
            max_radius: 20.0,
            fade_start_share: f32::NAN,
            ..GrassSettings::default()
        };
        let reach = GrassReach::target(&crossed, 8);
        assert_eq!(reach.radius, 60.0);
        assert_eq!(reach.fade_start, 0.0);
        let huge = GrassSettings {
            min_radius: 1e9,
            max_radius: 1e9,
            ..GrassSettings::default()
        };
        assert_eq!(
            GrassReach::target(&huge, 8).radius,
            super::super::field::MAX_RADIUS
        );
    }

    /// The radius eases toward the target, the fade keeping its share; no step jumps.
    #[test]
    fn the_reach_eases_toward_its_target() {
        let start = GrassReach {
            radius: 48.0,
            fade_start: 36.0,
        };
        let target = GrassReach {
            radius: 72.0,
            fade_start: 54.0,
        };
        let step = start.toward(target, 4.0);
        assert_eq!(step.radius, 52.0);
        assert_eq!(step.fade_start, 39.0);
        // Down as well, and never past the target.
        assert_eq!(target.toward(start, 4.0).radius, 68.0);
        assert_eq!(step.toward(target, 100.0), target);
        // No speed: at once.
        for speed in [0.0, -1.0, f32::NAN] {
            assert_eq!(start.toward(target, speed), target, "{speed}");
        }
    }

    /// The system moves the reach to the view distance's target and keeps it there.
    #[test]
    fn the_system_settles_on_the_target() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<GrassSettings>()
            .add_plugins(plugin);
        app.world_mut().insert_resource(GrassReach {
            radius: 10.0,
            fade_start: 1.0,
        });
        // Instant: one update reaches the target.
        app.world_mut().resource_mut::<GrassSettings>().radius_speed = 0.0;
        app.update();
        assert_eq!(*app.world().resource::<GrassReach>(), GrassReach::default());
        app.update();
        assert_eq!(*app.world().resource::<GrassReach>(), GrassReach::default());
    }
}

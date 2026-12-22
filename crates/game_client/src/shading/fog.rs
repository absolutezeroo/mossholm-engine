//! The distance fog follows the view distance (ADR 0014, amendment of 2026-12-10): it hides
//! the edge of the drawn world, wherever the server puts it.
//!
//! The server streams a cylinder of radius `R` chunks around the player's chunk; the client
//! meshes a chunk only once its 26 neighbours are loaded, so it draws `R - 2`
//! (`Interest::drawn`). The nearest chunk it does not draw is then `R - 1.5` chunks from the
//! centre of the player's chunk, so at least `(R - 2) × 32` blocks from a player anywhere in
//! it: the fog is opaque there, and starts at a fraction of that. `R` is the radius the
//! server granted, or the request until it answers ([`effective_view_distance`]). The
//! camera sits behind the player, so the edge ahead is a little farther than the fog's end.
//!
//! With a far view granted (ADR 0046), the far tiles draw the land beyond the full chunks: the
//! fog is opaque at the far view's edge instead, its start scaled by the same fraction, and the
//! border of the full chunks is a change of detail, not a fog wall ([`fog_range_with_far_view`]).

use bevy::prelude::*;
use game_voxel::CHUNK_SIZE;

use crate::net::far_view::GrantedFarView;
use crate::net::view_distance::{GrantedViewDistance, effective_view_distance};
use crate::settings::ViewDistance;

use super::finite_clamp;

/// The fog tunables (INV-22): `Default` is the code default, the `fog` section of the client's
/// `client.ron` (`crate::settings`) overrides it. Values are clamped where used
/// ([`fog_range`]).
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct FogSettings {
    /// Where the fog starts, as a fraction of where it is opaque (0 to 1).
    pub start_fraction: f32,
    /// The fog is opaque no nearer than this, in blocks, whatever the view distance (at the
    /// smallest one, 2 chunks, only the player's own chunk column is drawn).
    pub min_end: f32,
}

impl Default for FogSettings {
    /// 0.45: at the default view distance (8 chunks), fog from about 86 to 192 blocks, close
    /// to the 90 to 250 the camera had before it followed the view distance.
    fn default() -> Self {
        Self {
            start_fraction: 0.45,
            min_end: 24.0,
        }
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<FogSettings>()
        .add_systems(PostUpdate, fit_fog);
}

/// The linear fog `(start, end)`, in blocks, for a view distance of `chunks`.
pub fn fog_range(chunks: u8, settings: &FogSettings) -> (f32, f32) {
    let drawn = f32::from(chunks.saturating_sub(2)) * CHUNK_SIZE as f32;
    let end = drawn.max(finite_clamp(settings.min_end, 1.0, f32::MAX));
    (end * finite_clamp(settings.start_fraction, 0.0, 1.0), end)
}

/// The linear fog `(start, end)`, in blocks, for a view distance of `chunks` and the far view
/// granted, `far` chunks: [`fog_range`] without a far view (`None` or 0), else opaque at the
/// far view's edge (never nearer than without it), starting at the same fraction of that.
pub fn fog_range_with_far_view(chunks: u8, far: Option<u8>, settings: &FogSettings) -> (f32, f32) {
    let near = fog_range(chunks, settings);
    let Some(far) = far.filter(|&far| far > 0) else {
        return near;
    };
    let end = (f32::from(far) * CHUNK_SIZE as f32).max(near.1);
    (end * finite_clamp(settings.start_fraction, 0.0, 1.0), end)
}

/// Sets every camera's linear fog to [`fog_range_with_far_view`] of the effective view
/// distance and the far view granted. Writes only when the range differs, so an unchanged fog
/// is never marked changed.
pub(crate) fn fit_fog(
    view: Res<'_, ViewDistance>,
    granted: Res<'_, GrantedViewDistance>,
    far: Option<Res<'_, GrantedFarView>>,
    settings: Res<'_, FogSettings>,
    mut fogs: Query<'_, '_, &mut DistanceFog>,
) {
    let (start, end) = fog_range_with_far_view(
        effective_view_distance(*view, *granted),
        far.and_then(|far| far.0),
        &settings,
    );
    for mut fog in &mut fogs {
        let fitted = matches!(
            fog.falloff,
            FogFalloff::Linear { start: s, end: e } if s == start && e == end
        );
        if !fitted {
            fog.falloff = FogFalloff::Linear { start, end };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fog_ends_where_the_drawn_world_may_end() {
        let settings = FogSettings::default();
        let (start, end) = fog_range(8, &settings);
        assert_eq!(end, 6.0 * 32.0);
        assert!((start - 0.45 * 192.0).abs() < 1e-3);
        assert_eq!(fog_range(24, &settings).1, 22.0 * 32.0);
        // The smallest view distance draws only the player's column: the floor applies.
        assert_eq!(fog_range(2, &settings).1, 24.0);
        assert!(fog_range(3, &settings).1 >= 24.0);
    }

    #[test]
    fn bad_settings_never_make_a_broken_fog() {
        let bad = FogSettings {
            start_fraction: f32::NAN,
            min_end: -5.0,
        };
        let (start, end) = fog_range(2, &bad);
        assert!(start.is_finite() && end.is_finite());
        assert!(0.0 <= start && start <= end && end >= 1.0);
        let over = FogSettings {
            start_fraction: 3.0,
            ..FogSettings::default()
        };
        let (start, end) = fog_range(8, &over);
        assert_eq!(start, end);
    }

    /// A far view granted moves the opaque end to its edge, the start scaled alike; none (or 0)
    /// leaves the fog of the full chunks; a far view nearer than the full chunks never pulls the
    /// fog in.
    #[test]
    fn the_fog_follows_the_far_view_when_one_is_granted() {
        let settings = FogSettings::default();
        assert_eq!(
            fog_range_with_far_view(12, None, &settings),
            fog_range(12, &settings)
        );
        assert_eq!(
            fog_range_with_far_view(12, Some(0), &settings),
            fog_range(12, &settings)
        );
        let (start, end) = fog_range_with_far_view(12, Some(128), &settings);
        assert_eq!(end, 128.0 * 32.0);
        assert!((start - 0.45 * end).abs() < 1e-3);
        assert_eq!(
            fog_range_with_far_view(32, Some(4), &settings),
            fog_range(32, &settings),
            "4 chunks of far view, 30 of full chunks drawn"
        );
    }

    /// The camera's fog follows the request, then the server's answer.
    #[test]
    fn the_camera_fog_follows_the_effective_view_distance() {
        let mut app = App::new();
        app.init_resource::<ViewDistance>()
            .init_resource::<GrantedViewDistance>()
            .add_plugins(plugin);
        let camera = app.world_mut().spawn(DistanceFog::default()).id();
        let end = |app: &App| match app.world().get::<DistanceFog>(camera).unwrap().falloff {
            FogFalloff::Linear { end, .. } => end,
            _ => panic!("not linear"),
        };
        app.update();
        assert_eq!(end(&app), 6.0 * 32.0, "the default request, 8");
        *app.world_mut().resource_mut::<ViewDistance>() = ViewDistance::from_clamped(24);
        app.update();
        assert_eq!(
            end(&app),
            22.0 * 32.0,
            "the request until the server answers"
        );
        app.world_mut().resource_mut::<GrantedViewDistance>().0 = Some(12);
        app.update();
        assert_eq!(end(&app), 10.0 * 32.0, "the server's cap");
        app.insert_resource(GrantedFarView(Some(64)));
        app.update();
        assert_eq!(end(&app), 64.0 * 32.0, "the far view granted");
        app.insert_resource(GrantedFarView(None));
        app.update();
        assert_eq!(end(&app), 10.0 * 32.0, "no far view any more");
    }
}

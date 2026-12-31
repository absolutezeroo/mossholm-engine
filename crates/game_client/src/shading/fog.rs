//! The distance fog's range ([`fog_range`]): opaque where the drawn world ends, from a share of that.
//! `scene_light::fog` fits it to what the server grants, in [`FitsFog`]; the shaders end each pixel
//! with it (`with_fog` in `lighting.wesl`), of the sky's colour in each direction (ADR 0080).

use bevy::prelude::*;
use game_voxel::CHUNK_SIZE;

use super::finite_clamp;
use crate::video_options::view_distance::ViewDistance;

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
    /// 0.60: at the default view distance (8 chunks), fog from about 115 to 192 blocks. Clear
    /// weather has to be clear for the fog of another to be felt (ADR 0080).
    fn default() -> Self {
        Self {
            start_fraction: 0.6,
            min_end: 24.0,
        }
    }
}

/// The fog of a sky that says nothing of its own, in the view of the last frame.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct OpenFog {
    /// Where it starts, a share of [`Self::end`].
    pub start: f32,
    /// Where it hides everything, in blocks.
    pub end: f32,
}

impl Default for OpenFog {
    fn default() -> Self {
        let view = ViewDistance::default().clamped();
        let (start, end) = fog_range(view, &FogSettings::default());
        Self {
            start: start / end,
            end,
        }
    }
}

/// Says which sky the frame draws, and gives every camera its fog: what reads either this frame runs after
/// it, what they are made of before.
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct FitsFog;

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fog_ends_where_the_drawn_world_may_end() {
        let settings = FogSettings::default();
        let (start, end) = fog_range(8, &settings);
        assert_eq!(end, 6.0 * 32.0);
        assert!((start - 0.6 * 192.0).abs() < 1e-3);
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
        assert!((start - 0.6 * end).abs() < 1e-3);
        assert_eq!(
            fog_range_with_far_view(32, Some(4), &settings),
            fog_range(32, &settings),
            "4 chunks of far view, 30 of full chunks drawn"
        );
    }
}

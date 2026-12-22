//! The camera's far plane follows the far view (ADR 0046, stage L7). Bevy 0.20.1's
//! `PerspectiveProjection` stops at 1,000 blocks by default and its far plane bounds the
//! culling frustum (the clip matrix itself is infinite reverse-Z), so the far view's tiles past
//! it would never be drawn. With a far view granted, the plane goes past the farthest tile the
//! server can send; without one it stays Bevy's default.

use bevy::prelude::*;
use game_voxel::{CHUNK_SIZE, MAX_TILE_LEVEL, TILE_SAMPLES, WORLD_MAX_Y, WORLD_MIN_Y};

use crate::net::far_view::GrantedFarView;

pub fn plugin(app: &mut App) {
    app.add_systems(
        Update,
        fit_far_plane.in_set(crate::schedule::ClientSet::Scene),
    );
}

/// The far plane, in blocks, for a granted far view of `far` chunks (`None` or 0: none).
/// The farthest tile corner from the camera: a ring of `far` chunks around the player's chunk,
/// cut along whole tiles (a coarsest tile spans `32 × 2^MAX_TILE_LEVEL` blocks past it at
/// most), its corner `√2` that far along the diagonal, plus the world's height for a camera at
/// one end of it. Never nearer than Bevy's default.
pub fn far_plane(far: Option<u8>) -> f32 {
    let default = PerspectiveProjection::default().far;
    let Some(far) = far.filter(|&far| far > 0) else {
        return default;
    };
    let tile = (TILE_SAMPLES << MAX_TILE_LEVEL) as f32;
    let reach = (f32::from(far) + 1.0) * CHUNK_SIZE as f32 + tile;
    let height = (WORLD_MAX_Y - WORLD_MIN_Y) as f32;
    (reach * std::f32::consts::SQRT_2 + height).max(default)
}

/// Sets every perspective camera's far plane to [`far_plane`] of the granted far view, when it
/// differs (a projection marked changed recomputes the frustum).
pub(crate) fn fit_far_plane(
    granted: Option<Res<'_, GrantedFarView>>,
    mut projections: Query<'_, '_, &mut Projection, With<Camera3d>>,
) {
    let far = far_plane(granted.and_then(|granted| granted.0));
    for mut projection in &mut projections {
        let current = match &*projection {
            Projection::Perspective(perspective) => perspective.far,
            _ => continue,
        };
        if current != far
            && let Projection::Perspective(perspective) = &mut *projection
        {
            perspective.far = far;
        }
    }
}

//! Gizmo debug views, each in its own `GizmoConfigGroup`, drawn while the player wants it ([`Seen`]):
//! - chunk borders (F3+G too): the player's 32³ chunk and its neighbours within
//!   `DebugSettings::chunk_border_radius`;
//! - collision boxes (F3+B too): the simulation box (its body's, ADR 0055) of every entity
//!   with a `SimPos`. Drawn at `SimPos`, the position the simulation collides with: on the
//!   local player it steps at the tick rate while the model is interpolated between ticks; on
//!   another player it is ahead of the model, drawn a little in the past
//!   (`net::players::smoothing`).
//!
//! Immediate mode: at the default radius that is 27 boxes (324 segments) per frame, which
//! Bevy's docs put on the side where `Gizmos` beats a retained `GizmoAsset`.

use bevy::prelude::*;
use game_sim::{Bodies, BodyState, SimPos};
use game_voxel::{CHUNK_SIZE, ChunkPos};

use super::seen::Seen;
use crate::coords::{chunk_origin, sub_block_to_vec3};
use crate::debug_options::DebugSettings;
use crate::debug_options::shown::Entry;
use crate::local_player::LocalPlayer;

#[derive(Default, Reflect, GizmoConfigGroup)]
pub struct ChunkBorderGizmos;

#[derive(Default, Reflect, GizmoConfigGroup)]
pub struct CollisionBoxGizmos;

pub fn plugin(app: &mut App) {
    app.init_gizmo_group::<ChunkBorderGizmos>()
        .init_gizmo_group::<CollisionBoxGizmos>()
        .add_systems(
            Update,
            (
                draw_chunk_borders.run_if(|seen: Seen<'_>| seen.has(Entry::ChunkBorders)),
                draw_collision_boxes.run_if(|seen: Seen<'_>| seen.has(Entry::CollisionBoxes)),
            )
                .in_set(crate::schedule::ClientSet::Debug),
        );
}

fn draw_chunk_borders(
    mut gizmos: Gizmos<'_, '_, ChunkBorderGizmos>,
    players: Query<'_, '_, &SimPos, With<LocalPlayer>>,
    settings: Res<'_, DebugSettings>,
) {
    let Ok(pos) = players.single() else {
        return;
    };
    let center = pos.0.block().chunk();
    let r = settings.chunk_border_radius.max(0);
    for dy in -r..=r {
        for dz in -r..=r {
            for dx in -r..=r {
                if (dx, dy, dz) != (0, 0, 0) {
                    let chunk = center.offset(dx, dy, dz);
                    gizmos.cube(chunk_box(chunk), settings.chunk_border_color);
                }
            }
        }
    }
    // Last, so its edges are drawn over the neighbours' shared ones.
    gizmos.cube(chunk_box(center), settings.current_chunk_color);
}

/// The transform that turns Bevy's unit cube into chunk `pos`.
pub fn chunk_box(pos: ChunkPos) -> Transform {
    let size = CHUNK_SIZE as f32;
    let min = chunk_origin(pos);
    Transform::from_translation(min + Vec3::splat(size / 2.0)).with_scale(Vec3::splat(size))
}

fn draw_collision_boxes(
    mut gizmos: Gizmos<'_, '_, CollisionBoxGizmos>,
    bodies: Res<'_, Bodies>,
    players: Query<'_, '_, (&SimPos, Option<&BodyState>)>,
    settings: Res<'_, DebugSettings>,
) {
    for (pos, body) in &players {
        let aabb = bodies.of(body).aabb(pos.0);
        let (min, max) = (sub_block_to_vec3(aabb.min), sub_block_to_vec3(aabb.max));
        let transform = Transform::from_translation((min + max) / 2.0).with_scale(max - min);
        gizmos.cube(transform, settings.collision_box_color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunk_box_covers_the_chunk_including_negative_ones() {
        let t = chunk_box(ChunkPos::new(-1, 2, 0));
        assert_eq!(t.translation, Vec3::new(-16.0, 80.0, 16.0));
        assert_eq!(t.scale, Vec3::splat(32.0));
    }
}

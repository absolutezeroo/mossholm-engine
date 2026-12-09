//! Gizmo debug views, each in its own `GizmoConfigGroup` toggled by its chord (off at start):
//! - F3+G chunk borders: the player's 32³ chunk and its neighbours within
//!   `DebugSettings::chunk_border_radius`;
//! - F3+B collision boxes: the simulation box (`game_sim::player_aabb`) of every entity
//!   with a `SimPos`. Drawn at `SimPos`, the position the simulation collides with: on the
//!   local player it steps at the tick rate while the model is interpolated between ticks.
//!
//! Immediate mode: at the default radius that is 27 boxes (324 segments) per frame, which
//! Bevy's docs put on the side where `Gizmos` beats a retained `GizmoAsset`.
//!
//! F3+V toggles the grass cards (`terrain::grass`, `GrassSettings::enabled`, on at start), to
//! compare the look and the cost with and without them.

use bevy::prelude::*;
use game_sim::{SimPos, player_aabb};
use game_voxel::{CHUNK_SIZE, ChunkPos};

use super::{DebugAction, DebugSettings};
use crate::player::control::{LocalPlayer, to_vec3};
use crate::terrain::grass::GrassSettings;

#[derive(Default, Reflect, GizmoConfigGroup)]
pub struct ChunkBorderGizmos;

#[derive(Default, Reflect, GizmoConfigGroup)]
pub struct CollisionBoxGizmos;

pub fn plugin(app: &mut App) {
    let off = || GizmoConfig {
        enabled: false,
        ..default()
    };
    app.insert_gizmo_config(ChunkBorderGizmos, off())
        .insert_gizmo_config(CollisionBoxGizmos, off())
        .add_systems(
            Update,
            (
                (toggle_views, toggle_grass),
                (
                    draw_chunk_borders.run_if(enabled::<ChunkBorderGizmos>),
                    draw_collision_boxes.run_if(enabled::<CollisionBoxGizmos>),
                ),
            )
                .chain(),
        );
}

fn enabled<T: GizmoConfigGroup>(store: Res<'_, GizmoConfigStore>) -> bool {
    store.config::<T>().0.enabled
}

fn toggle_views(
    mut actions: MessageReader<'_, '_, DebugAction>,
    mut store: ResMut<'_, GizmoConfigStore>,
) {
    for action in actions.read() {
        let config = match action {
            DebugAction::ChunkBorders => store.config_mut::<ChunkBorderGizmos>().0,
            DebugAction::CollisionBoxes => store.config_mut::<CollisionBoxGizmos>().0,
            _ => continue,
        };
        config.enabled = !config.enabled;
    }
}

/// F3+V. No grass settings (headless): nothing to toggle.
fn toggle_grass(
    mut actions: MessageReader<'_, '_, DebugAction>,
    grass: Option<ResMut<'_, GrassSettings>>,
) {
    let toggles = actions
        .read()
        .filter(|&&action| action == DebugAction::Grass)
        .count();
    if let Some(mut grass) = grass
        && toggles % 2 == 1
    {
        grass.enabled = !grass.enabled;
        info!("grass cards {}", if grass.enabled { "on" } else { "off" });
    }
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
                    let chunk = ChunkPos::new(center.x + dx, center.y + dy, center.z + dz);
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
    let min = Vec3::new(pos.x as f32, pos.y as f32, pos.z as f32) * size;
    Transform::from_translation(min + Vec3::splat(size / 2.0)).with_scale(Vec3::splat(size))
}

fn draw_collision_boxes(
    mut gizmos: Gizmos<'_, '_, CollisionBoxGizmos>,
    bodies: Query<'_, '_, &SimPos>,
    settings: Res<'_, DebugSettings>,
) {
    for pos in &bodies {
        let aabb = player_aabb(pos.0);
        let (min, max) = (to_vec3(aabb.min), to_vec3(aabb.max));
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

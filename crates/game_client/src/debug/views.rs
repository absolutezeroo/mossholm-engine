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
//! compare the look and the cost with and without them. F3+T switches to the next toon
//! preset and F3+O toggles the toon outlines (`toon::ToonSettings`, step P7), to compare the
//! looks from one camera.

use bevy::prelude::*;
use game_sim::{SimPos, player_aabb};
use game_voxel::{CHUNK_SIZE, ChunkPos};

use super::{DebugAction, DebugSettings};
use crate::player::control::{LocalPlayer, to_vec3};
use crate::terrain::grass::GrassSettings;
use crate::toon::ToonSettings;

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
                (toggle_views, toggle_grass, toggle_toon),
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

/// F3+T and F3+O. No toon settings (headless): nothing to change.
fn toggle_toon(
    mut actions: MessageReader<'_, '_, DebugAction>,
    toon: Option<ResMut<'_, ToonSettings>>,
) {
    let Some(mut toon) = toon else {
        actions.clear();
        return;
    };
    for action in actions.read() {
        match action {
            DebugAction::ToonPreset => {
                let next = toon.preset.next();
                toon.switch_to(next);
                info!("toon preset {}", next.name());
            }
            DebugAction::Outlines => {
                toon.outline.enabled = !toon.outline.enabled;
                info!(
                    "toon outlines {}",
                    if toon.outline.enabled { "on" } else { "off" }
                );
            }
            _ => {}
        }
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

    /// F3+T walks the presets in order (outlines kept), F3+O toggles the outlines.
    #[test]
    fn toon_chords_cycle_presets_and_toggle_outlines() {
        use crate::toon::ToonPreset;

        let mut app = App::new();
        app.add_message::<DebugAction>()
            .init_resource::<ToonSettings>()
            .add_systems(Update, toggle_toon);
        let send = |app: &mut App, action: DebugAction| {
            app.world_mut().write_message(action);
            app.update();
        };
        // Outlines are on by default: off, then on again.
        assert!(app.world().resource::<ToonSettings>().outline.enabled);
        send(&mut app, DebugAction::Outlines);
        assert!(!app.world().resource::<ToonSettings>().outline.enabled);
        send(&mut app, DebugAction::Outlines);
        assert!(app.world().resource::<ToonSettings>().outline.enabled);
        let mut expected = ToonPreset::DEFAULT;
        for _ in ToonPreset::ALL {
            expected = expected.next();
            send(&mut app, DebugAction::ToonPreset);
            let settings = app.world().resource::<ToonSettings>();
            assert_eq!(settings.preset, expected);
            assert!(settings.outline.enabled);
        }
        assert_eq!(expected, ToonPreset::DEFAULT, "back to the start");
        send(&mut app, DebugAction::Outlines);
        assert!(!app.world().resource::<ToonSettings>().outline.enabled);
    }
}

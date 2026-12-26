//! Which terrain meshes need their pipeline chosen again, found without looking every one up.
//!
//! Bevy 0.20.1 asks it each frame of every entity of a material
//! (`check_entities_needing_specialization`): did its `Mesh3d` change, or the mesh asset behind it
//! (`AssetChanged<Mesh3d>`)? The second question looks the mesh up in a hash map, and is asked as
//! soon as any mesh of the game changed: while chunks arrive, thousands of lookups a frame, for the
//! few meshes that came. With `calculate_bounds`, which asks the same (see
//! [`fixed_bounds`](super::culling::fixed_bounds)), it held the main thread 2 to 3 ms in the long
//! frames of a flight at view distance 32.
//!
//! It is also asked for nothing: a mesh replaced in place has its entities' `Mesh3d` marked changed
//! just before (`mark_3d_meshes_as_changed_if_their_assets_changed`), and a new one comes with a new
//! `Mesh3d`. So the terrain's check is replaced by [`find_changed`], which asks the first question
//! only: a comparison of two numbers per entity.
//!
//! In Rust terms: a schedule keeps its systems as boxed trait objects, and lets the box of one be
//! exchanged until the schedule is first built. The new one takes the old one's place, sets and
//! order (as `game_profiler_bevy` does to time them); `App::remove_systems_in_set` would build the
//! schedule at once, and the profiler could no longer time it.

use bevy::ecs::schedule::{Schedules, SystemWithAccess};
use bevy::ecs::system::{IntoSystem, System};
use bevy::pbr::{EntitiesNeedingSpecialization, check_entities_needing_specialization};
use bevy::prelude::*;

use super::material::TerrainMaterial;

/// Bevy's check, without `AssetChanged<Mesh3d>`. On one thread: sharing so little between several
/// costs more than doing it.
fn find_changed(
    changed: Query<
        '_,
        '_,
        Entity,
        (
            Or<(
                Changed<Mesh3d>,
                Changed<MeshMaterial3d<TerrainMaterial>>,
                AssetChanged<MeshMaterial3d<TerrainMaterial>>,
            )>,
            With<MeshMaterial3d<TerrainMaterial>>,
        ),
    >,
    mut found: ResMut<'_, EntitiesNeedingSpecialization<TerrainMaterial>>,
    mut no_mesh: RemovedComponents<'_, '_, Mesh3d>,
    mut no_material: RemovedComponents<'_, '_, MeshMaterial3d<TerrainMaterial>>,
) {
    found.changed.clear();
    found.removed.clear();
    found.changed.extend(&changed);
    found.removed.extend(no_mesh.read());
    found.removed.extend(no_material.read());
}

/// Puts [`find_changed`] in the place of Bevy's check of the terrain material: after
/// `MaterialPlugin` added it, before the first update. Without Bevy's (another version of it), says
/// so and changes nothing: the terrain is drawn the same, slower.
pub fn plugin(app: &mut App) {
    if !replace_check(app.world_mut()) {
        warn!("Bevy's check of changed terrain meshes was not found: it stays as it is");
    }
}

fn replace_check(world: &mut World) -> bool {
    let theirs = IntoSystem::into_system(check_entities_needing_specialization::<TerrainMaterial>)
        .system_type();
    let Some(mut schedules) = world.get_resource_mut::<Schedules>() else {
        return false;
    };
    let Some(schedule) = schedules.get_mut(PostUpdate) else {
        return false;
    };
    // Built already: Bevy holds what each system reads, and would not have it of a new one.
    if schedule.systems().is_ok() {
        return false;
    }
    let systems = &mut schedule.graph_mut().systems;
    let key = systems
        .iter()
        .find(|(_, system, ..)| system.system_type() == theirs)
        .map(|(key, ..)| key);
    let Some(place) = key.and_then(|key| systems.get_mut(key)) else {
        return false;
    };
    *place = SystemWithAccess::new(Box::new(IntoSystem::into_system(find_changed)));
    true
}

#[cfg(test)]
mod tests;

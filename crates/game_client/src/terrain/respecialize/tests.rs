//! The terrain's check finds what Bevy's finds, in its place in the schedule.

use bevy::asset::AssetEventSystems;
use bevy::mesh::{MeshPlugin, mark_3d_meshes_as_changed_if_their_assets_changed};

use super::*;

/// An app with Bevy's check, exchanged for ours or not.
fn app(ours: bool) -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default(), MeshPlugin))
        .init_asset::<TerrainMaterial>()
        .init_resource::<EntitiesNeedingSpecialization<TerrainMaterial>>()
        // As `MaterialPlugin` adds it (bevy_pbr 0.20.1).
        .add_systems(
            PostUpdate,
            check_entities_needing_specialization::<TerrainMaterial>
                .after(AssetEventSystems)
                .after(mark_3d_meshes_as_changed_if_their_assets_changed),
        );
    if ours {
        assert!(replace_check(app.world_mut()));
        assert!(!replace_check(app.world_mut()), "Bevy's is gone");
    }
    app
}

fn mesh() -> Mesh {
    Mesh::from(Cuboid::default())
}

/// What the last frame found: changed, removed.
fn found(app: &mut App) -> (Vec<Entity>, Vec<Entity>) {
    app.update();
    let found = app
        .world()
        .resource::<EntitiesNeedingSpecialization<TerrainMaterial>>();
    let (mut changed, mut removed) = (found.changed.clone(), found.removed.clone());
    changed.sort_unstable();
    removed.sort_unstable();
    // The one that lost its material and its mesh is told twice.
    removed.dedup();
    (changed, removed)
}

/// What happens to the terrain's meshes, a frame each, and what was found of it.
fn story(app: &mut App) -> Vec<(Vec<Entity>, Vec<Entity>)> {
    let mut told = Vec::new();
    let meshes: Vec<Handle<Mesh>> = {
        let mut meshes = app.world_mut().resource_mut::<Assets<Mesh>>();
        (0..4).map(|_| meshes.add(mesh())).collect()
    };
    let chunks: Vec<Entity> = meshes
        .iter()
        .map(|mesh| {
            app.world_mut()
                .spawn((
                    Mesh3d(mesh.clone()),
                    MeshMaterial3d(Handle::<TerrainMaterial>::default()),
                ))
                .id()
        })
        .collect();
    // Of another material: never the terrain's.
    app.world_mut().spawn(Mesh3d(meshes[0].clone()));
    told.push(found(app));
    told.push(found(app));
    // Replaced in place, as a chunk is meshed again.
    let _ = app
        .world_mut()
        .resource_mut::<Assets<Mesh>>()
        .insert(meshes[1].id(), mesh());
    told.push(found(app));
    told.push(found(app));
    // A mesh nobody shows arrives.
    let late = app.world_mut().resource_mut::<Assets<Mesh>>().add(mesh());
    told.push(found(app));
    // Another mesh for an entity.
    app.world_mut().entity_mut(chunks[2]).insert(Mesh3d(late));
    told.push(found(app));
    app.world_mut().entity_mut(chunks[3]).despawn();
    told.push(found(app));
    told.push(found(app));
    told
}

#[test]
fn it_finds_what_the_engines_own_finds() {
    let (mut bevy, mut ours) = (app(false), app(true));
    let expected = story(&mut bevy);
    assert_eq!(story(&mut ours), expected);
    let counts: Vec<(usize, usize)> = expected
        .iter()
        .map(|(changed, removed)| (changed.len(), removed.len()))
        .collect();
    assert_eq!(
        counts,
        [
            (4, 0),
            (0, 0),
            (1, 0),
            (0, 0),
            (0, 0),
            (1, 0),
            (0, 1),
            (0, 0)
        ],
        "each once, in its own frame"
    );
}

/// Nothing to exchange, and no panic: another version of Bevy, or a schedule built already.
#[test]
fn without_the_engines_own_nothing_changes() {
    let mut bare = App::new();
    assert!(!replace_check(bare.world_mut()));
    let mut built = app(false);
    built.update();
    assert!(!replace_check(built.world_mut()));
}

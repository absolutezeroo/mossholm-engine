//! The body a player sees from its own eyes is given to the renderer placed from them, not from the
//! world's origin: a 32-bit number steps by a thousandth of a block a few thousand blocks away, and
//! the arm in front of the eyes is drawn a quarter of a block from them
//! (`animation::first_person`), so that each step was several pixels: the hand trembled.
//!
//! Only what the renderer reads changes, and only while it reads it: after the last schedule of the
//! frame, the `GlobalTransform`s of that model (its meshes, its bones, what it wears and holds) are
//! computed again from the eyes; before the first one of the next frame the true ones are back, so that
//! no other system ever meets them. `vertex.wesl` places these meshes from the eyes too: it knows
//! them by `NoFrustumCulling`, which nothing else drawn by the characters' materials may have. For the
//! same reason their boxes are replaced by one that hides behind nothing
//! (`terrain::covered`): the card would look for them at the world's origin.

use bevy::app::MainScheduleOrder;
use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::ecs::schedule::ScheduleLabel;
use bevy::prelude::*;

use super::spawn::CharacterModel;
use crate::player::camera::OrbitCamera;
use crate::player::control::LocalPlayer;
use crate::terrain::covered::everywhere;

/// The first schedule of a frame.
#[derive(ScheduleLabel, Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct BackInTheWorld;

/// The last one, just before the renderer reads the scene.
#[derive(ScheduleLabel, Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct FromTheEyes;

/// A mesh that `vertex.wesl` places from the eyes.
#[derive(Component, Clone, Copy, Debug)]
struct SeenFromEyes;

/// What was replaced, until the next frame: where each one is in the world, and the box of a mesh.
#[derive(Resource, Default, Debug)]
struct Replaced(Vec<(Entity, GlobalTransform, Option<Aabb>)>);

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<Replaced>()
        .add_systems(BackInTheWorld, put_back)
        .add_systems(FromTheEyes, place_from_eyes);
    let mut order = app.world_mut().resource_mut::<MainScheduleOrder>();
    order.insert_before(First, BackInTheWorld);
    // After `Last`, and after what other plugins put behind it.
    order.labels.push(FromTheEyes.intern());
}

fn put_back(
    mut replaced: ResMut<'_, Replaced>,
    mut placed: Query<'_, '_, (&mut GlobalTransform, Option<&mut Aabb>)>,
) {
    for (entity, place, bounds) in replaced.0.drain(..) {
        // Despawned since: nothing to put back.
        let Ok((mut now, now_bounds)) = placed.get_mut(entity) else {
            continue;
        };
        *now = place;
        if let (Some(mut now), Some(bounds)) = (now_bounds, bounds) {
            *now = bounds;
        }
    }
}

fn place_from_eyes(
    mut commands: Commands<'_, '_>,
    mut replaced: ResMut<'_, Replaced>,
    (cameras, players): (
        Query<'_, '_, &OrbitCamera>,
        Query<'_, '_, &Transform, With<LocalPlayer>>,
    ),
    models: Query<'_, '_, (Entity, &ChildOf), With<CharacterModel>>,
    (children, locals): (Query<'_, '_, &Children>, Query<'_, '_, &Transform>),
    mut placed: Query<
        '_,
        '_,
        (
            &mut GlobalTransform,
            Option<&mut Aabb>,
            Has<Mesh3d>,
            Has<SeenFromEyes>,
        ),
    >,
    seen: Query<'_, '_, Entity, With<SeenFromEyes>>,
) {
    if let Some(eyes) = cameras.iter().find_map(OrbitCamera::eyes) {
        for (model, parent) in &models {
            let Ok(player) = players.get(parent.parent()) else {
                continue;
            };
            // The eyes are given from the player's feet: its place in the world is not needed.
            let feet = GlobalTransform::from(player.with_translation(-eyes));
            let mut left = vec![(model, feet)];
            while let Some((entity, above)) = left.pop() {
                let (Ok(local), Ok((mut place, bounds, is_mesh, was_seen))) =
                    (locals.get(entity), placed.get_mut(entity))
                else {
                    continue;
                };
                let here = above.mul_transform(*local);
                let mut kept = None;
                // Without bounds, it is not loaded yet: nothing is drawn of it.
                if let Some(mut bounds) = bounds.filter(|_| is_mesh) {
                    kept = Some(*bounds);
                    *bounds = everywhere();
                    if !was_seen {
                        commands
                            .entity(entity)
                            .try_insert((SeenFromEyes, NoFrustumCulling));
                    }
                }
                replaced.0.push((entity, *place, kept));
                *place = here;
                if let Ok(children) = children.get(entity) {
                    left.extend(children.into_iter().map(|&child| (child, here)));
                }
            }
        }
    }
    // Seen from outside again, or let go by the hand.
    for entity in &seen {
        if !replaced.0.iter().any(|&(kept, ..)| kept == entity) {
            commands
                .entity(entity)
                .try_remove::<(SeenFromEyes, NoFrustumCulling)>();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EYES: Vec3 = Vec3::new(0.03, 1.62, -0.01);

    /// A player at `at` seen from its eyes, its arm and the mesh at its end.
    fn world(at: Vec3) -> (App, Entity, [Entity; 2]) {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, TransformPlugin));
        plugin(&mut app);
        let world = app.world_mut();
        let mut camera = OrbitCamera::default();
        camera.see_from(Some(EYES));
        let camera = world.spawn(camera).id();
        let player = world.spawn((LocalPlayer, Transform::from_translation(at)));
        let player = player.id();
        let model = Transform::from_rotation(Quat::from_rotation_y(0.7));
        let model = world.spawn((CharacterModel, model, ChildOf(player))).id();
        let arm = Transform::from_xyz(0.1003, 1.5, -0.2).with_scale(Vec3::splat(0.25));
        let arm = world.spawn((arm, ChildOf(model))).id();
        let mesh = Transform::from_xyz(0.0, -0.61, 0.0);
        let mesh = world
            .spawn((mesh, Mesh3d::default(), bounds(), ChildOf(arm)))
            .id();
        (app, camera, [arm, mesh])
    }

    fn bounds() -> Aabb {
        Aabb::from_min_max(Vec3::ZERO, Vec3::ONE)
    }

    fn place(app: &App, entity: Entity) -> GlobalTransform {
        *app.world().get::<GlobalTransform>(entity).unwrap()
    }

    /// The hand trembled far from the world's origin: what the renderer reads is now the same to the
    /// last bit wherever the player stands.
    #[test]
    fn the_own_body_is_drawn_alike_wherever_it_stands() {
        let drawn = |at: Vec3| {
            let (mut app, _, parts) = world(at);
            app.update();
            parts.map(|part| place(&app, part))
        };
        let near = drawn(Vec3::ZERO);
        assert_eq!(near, drawn(Vec3::new(-9193.13, 28.4, -9934.77)));
        assert_eq!(near, drawn(Vec3::new(200_000.3, 100.0, 7.1)));
        let model = Transform::from_translation(-EYES).with_rotation(Quat::from_rotation_y(0.7));
        let arm = model.transform_point(Vec3::new(0.1003, 1.5, -0.2));
        assert!(near[0].translation().distance(arm) < 1e-5);
    }

    /// The systems of a frame read where the body is in the world.
    #[test]
    fn every_system_reads_the_place_in_the_world() {
        #[derive(Resource, Default)]
        struct Read(Vec<GlobalTransform>);
        let at = Vec3::new(64.0, 3.0, -32.0);
        let (mut app, _, [_, mesh]) = world(at);
        let read = move |places: Query<'_, '_, &GlobalTransform>, mut read: ResMut<'_, Read>| {
            read.0.push(*places.get(mesh).unwrap());
        };
        app.init_resource::<Read>()
            .add_systems(First, read)
            .add_systems(Update, read)
            .add_systems(Last, read);
        app.update();
        app.world_mut().resource_mut::<Read>().0.clear();
        app.update();
        let read = &app.world().resource::<Read>().0;
        assert_eq!(read.len(), 3);
        for place in read {
            assert!(place.translation().distance(at) < 2.0, "{place:?}");
        }
        assert!(place(&app, mesh).translation().length() < 2.0);
    }

    /// Its meshes alone are never culled while they are placed from the eyes, and are as before once
    /// it is seen from outside.
    #[test]
    fn a_body_seen_from_outside_is_drawn_as_any_other() {
        let (mut app, camera, [arm, mesh]) = world(Vec3::ONE);
        app.update();
        let marked = |app: &App, entity| app.world().get::<NoFrustumCulling>(entity).is_some();
        assert!(marked(&app, mesh) && !marked(&app, arm));
        assert_eq!(app.world().get::<Aabb>(mesh), Some(&everywhere()));
        app.world_mut()
            .get_mut::<OrbitCamera>(camera)
            .unwrap()
            .see_from(None);
        app.update();
        assert!(!marked(&app, mesh));
        assert_eq!(app.world().get::<Aabb>(mesh), Some(&bounds()));
        assert!(place(&app, mesh).translation().distance(Vec3::ONE) < 2.0);
    }

    /// What was in the hand goes away between two frames.
    #[test]
    fn what_is_gone_is_not_put_back() {
        let (mut app, _, [arm, mesh]) = world(Vec3::ONE);
        app.update();
        app.world_mut().entity_mut(mesh).despawn();
        app.update();
        assert!(place(&app, arm).translation().length() < 2.0);
    }

    /// The shader knows these meshes by the mark they are given, and adds no place in the world to what
    /// it draws.
    #[test]
    fn the_vertex_stage_places_them_from_the_eyes() {
        let source = include_str!("vertex.wesl");
        for part in [
            "mesh[instance_index].flags & MESH_FLAGS_NO_FRUSTUM_CULLING_BIT",
            "out.position = eyes_to_clip(place.xyz);",
            "+ view_bindings::view.clip_from_view[3];",
            "skinning::skin_model(",
        ] {
            assert!(source.contains(part), "vertex.wesl lost `{part}`");
        }
    }
}

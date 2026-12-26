//! Hides from this client's player what its eyes are in: the head of its own model, in first person
//! (`animation::first_person` places the rest). A model that has no head (its
//! file says which bone it is), or whose clips cannot be
//! played, is hidden whole: nothing says where its eyes are.

use bevy::prelude::*;

use super::animation::Animator;
use super::spawn::{CharacterModel, KeyBones};
use crate::player::camera::OrbitCamera;
use crate::player::control::LocalPlayer;

/// On a model seen from its own eyes.
#[derive(Component)]
struct FromItsEyes;

pub(super) fn plugin(app: &mut App) {
    app.add_systems(
        Update,
        hide_own_head
            .in_set(crate::schedule::ClientSet::Scene)
            // Through `Commands`: never a model going away.
            .after(super::spawn::drop_models)
            .after(super::spawn::spawn_models),
    );
}

fn hide_own_head(
    mut commands: Commands<'_, '_>,
    cameras: Query<'_, '_, &OrbitCamera>,
    models: Query<
        '_,
        '_,
        (Entity, &ChildOf, &KeyBones, Has<Animator>, Has<FromItsEyes>),
        With<CharacterModel>,
    >,
    players: Query<'_, '_, (), With<LocalPlayer>>,
) {
    let first_person = cameras.iter().any(|camera| camera.eyes().is_some());
    for (model, parent, bones, animated, before) in &models {
        let now = first_person && players.contains(parent.parent());
        if now == before {
            continue;
        }
        let head = bones.head.filter(|_| animated);
        commands.entity(head.unwrap_or(model)).insert(if now {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        });
        if now {
            commands.entity(model).insert(FromItsEyes);
        } else {
            commands.entity(model).remove::<FromItsEyes>();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The head goes in first person and comes back out of it, its own player's alone; a model whose
    /// eyes nobody knows goes whole.
    #[test]
    fn only_ones_own_head_is_hidden_in_first_person() {
        let mut app = App::new();
        plugin(&mut app);
        let mut camera = OrbitCamera::default();
        camera.see_from(Some(Vec3::Y));
        let camera = app.world_mut().spawn(camera).id();
        let own = app.world_mut().spawn(LocalPlayer).id();
        let other = app.world_mut().spawn_empty().id();
        let mut model = |player: Entity, animated: bool| {
            let world = app.world_mut();
            let head = world.spawn(Visibility::default()).id();
            let bones = KeyBones {
                head: Some(head),
                hand: None,
            };
            let model = world
                .spawn((
                    CharacterModel,
                    Visibility::default(),
                    bones,
                    ChildOf(player),
                ))
                .id();
            if animated {
                world.entity_mut(model).insert(Animator::new(Vec::new()));
            }
            (model, head)
        };
        let (own_model, own_head) = model(own, true);
        let (still_model, still_head) = model(own, false);
        let (_, other_head) = model(other, true);
        let hidden = |app: &App, entity: Entity| {
            app.world().get::<Visibility>(entity) == Some(&Visibility::Hidden)
        };
        app.update();
        assert!(hidden(&app, own_head) && !hidden(&app, own_model));
        assert!(hidden(&app, still_model) && !hidden(&app, still_head));
        assert!(!hidden(&app, other_head), "another player's");

        let mut seen = app.world_mut().get_mut::<OrbitCamera>(camera).unwrap();
        seen.see_from(None);
        app.update();
        for entity in [own_model, own_head, still_model, still_head, other_head] {
            assert!(!hidden(&app, entity));
        }
    }
}

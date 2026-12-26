//! Characters lit by the terrain (ADR 0042): each [`Character`]'s meshes carry, in their
//! `MeshTag`, the light of the cell at the character's eyes (`TerrainLight`), which
//! `character.wesl` reads; with the local held light they light as the terrain
//! does, dark in a cave, lit by a light-emitting block. One material per source material stays (never per
//! player): the tag is per mesh entity. Written only when a character's light or look changes,
//! or when its model is assembled (its meshes come with its glb, after the character).

use bevy::mesh::MeshTag;
use bevy::prelude::*;
use game_sim::{Bodies, BodyState};
use game_voxel::light::{Light, MAX_LIGHT_LEVEL, SKY};

use super::Character;
use super::looks::LookSlot;
use super::spawn::CharacterBones;
use crate::coords::block_at;
use crate::net::players::smoothing::OtherPlayer;
use crate::terrain::light::TerrainLight;
use crate::units::to_blocks_f32;

/// The tag a character's meshes were last given (light and look row).
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
struct TaggedLight(u32);

/// A character's mesh tag: its look's row (`looks::LookSlot`) in the high 16 bits, its
/// light ([`pack_light`]) in the low 16.
#[must_use]
pub fn mesh_tag(look_row: u16, light: u32) -> u32 {
    u32::from(look_row) << 16 | (light & 0xFFFF)
}

/// `light` as `character.wesl`'s `tag_light` reads it: red, green, blue, then 15 minus the
/// sky, 4 bits each in the low 16 bits (the high 16 are the look's row, [`mesh_tag`]). A light
/// not known (its chunk not held) is the open sky, as a tag of 0.
#[must_use]
pub fn pack_light(light: Option<Light>) -> u32 {
    let Some(light) = light else {
        return 0;
    };
    let level = |value: u8| u32::from(value.min(MAX_LIGHT_LEVEL));
    level(light[0])
        | level(light[1]) << 4
        | level(light[2]) << 8
        | (u32::from(MAX_LIGHT_LEVEL) - level(light[SKY])) << 12
}

pub(super) fn plugin(app: &mut App) {
    app.add_systems(
        PostUpdate,
        light_characters
            // Lit where the player is this frame.
            .after(TransformSystems::Propagate)
            // It only marks meshes changed; this reads which ones were added.
            .ambiguous_with(bevy::mesh::mark_3d_meshes_as_changed_if_their_assets_changed),
    )
    .add_observer(tag_the_assembled);
}

/// A model just assembled (`spawn::assemble`) has meshes without a tag: its character is tagged
/// again. Never on `Added<Mesh3d>`: the terrain adds meshes at every frame while it loads.
fn tag_the_assembled(
    assembled: On<'_, '_, Add<CharacterBones>>,
    models: Query<'_, '_, &ChildOf>,
    mut commands: Commands<'_, '_>,
) {
    if let Ok(model) = models.get(assembled.entity) {
        tag_again(&mut commands, model.parent());
    }
}

/// The meshes of `character` changed: they are tagged again.
pub(super) fn tag_again(commands: &mut Commands<'_, '_>, character: Entity) {
    commands.entity(character).try_remove::<TaggedLight>();
}

/// Tags each character's meshes with the light at its eyes and its look's row, when either
/// changed or when they have no tag yet.
fn light_characters(
    mut commands: Commands<'_, '_>,
    light: Option<Res<'_, TerrainLight>>,
    bodies: Res<'_, Bodies>,
    characters: Query<
        '_,
        '_,
        (
            Entity,
            &GlobalTransform,
            Option<&TaggedLight>,
            Option<&LookSlot>,
            Option<&BodyState>,
            Option<&OtherPlayer>,
        ),
        With<Character>,
    >,
    children: Query<'_, '_, &Children>,
    meshes: Query<'_, '_, (), With<Mesh3d>>,
) {
    for (character, transform, tagged, slot, held, other) in &characters {
        // Its body as it is drawn: another player's model stands a little in the past.
        let drawn = other.and_then(OtherPlayer::drawn);
        let body = drawn.map_or(held.copied(), |drawn| drawn.held);
        let eyes = transform.translation() + Vec3::Y * to_blocks_f32(bodies.of(body.as_ref()).eyes);
        let cell = block_at(eyes);
        let value = mesh_tag(
            slot.map_or(0, |slot| slot.0),
            pack_light(light.as_ref().and_then(|light| light.light(cell))),
        );
        if tagged.is_some_and(|tagged| tagged.0 == value) {
            continue;
        }
        commands.entity(character).insert(TaggedLight(value));
        for part in children.iter_descendants(character) {
            if meshes.contains(part) {
                commands.entity(part).insert(MeshTag::new(value));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The packing `character.wesl` reads: nibbles red, green, blue, then 15 minus the sky; an
    /// unknown light is the open sky, the tag a mesh has without one.
    #[test]
    fn a_light_packs_into_the_low_nibbles_with_the_sky_inverted() {
        assert_eq!(pack_light(None), 0);
        assert_eq!(pack_light(Some([0, 0, 0, 15])), 0);
        assert_eq!(pack_light(Some([1, 2, 3, 15])), 0x0321);
        assert_eq!(pack_light(Some([15, 0, 0, 0])), 0xF00F);
        assert_eq!(
            pack_light(Some([99, 0, 0, 99])),
            0x000F,
            "levels past 15 clamp"
        );
        for shader in [include_str!("character.wesl"), include_str!("skin.wesl")] {
            for part in [
                "tag & 15u",
                "(tag >> 4u) & 15u",
                "(tag >> 8u) & 15u",
                "15.0 - f32((tag >> 12u) & 15u)",
            ] {
                assert!(shader.contains(part), "the shader must unpack `{part}`");
            }
        }
    }

    /// A character's meshes are tagged with the light at its eyes (the open sky where none is
    /// held), and those of its model once it is assembled. A mesh of anything else tags nothing
    /// again: failed before, every chunk mesh tagged every character.
    #[test]
    fn a_characters_meshes_carry_the_light_at_its_eyes() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins).init_resource::<Bodies>();
        plugin(&mut app);
        let part = app.world_mut().spawn(Mesh3d::default()).id();
        let character = app
            .world_mut()
            .spawn((
                Character,
                GlobalTransform::from_translation(Vec3::new(0.5, 3.0, 0.5)),
            ))
            .add_child(part)
            .id();
        app.update();
        let tag =
            |app: &App, entity: Entity| app.world().get::<MeshTag>(entity).map(|tag| tag.value);
        // No terrain light held: the open sky.
        assert_eq!(tag(&app, part), Some(0));
        let written = |app: &App| {
            let part = app.world().entity(part);
            part.get_ref::<MeshTag>().unwrap().last_changed()
        };
        let first = written(&app);
        app.world_mut().spawn(Mesh3d::default());
        app.update();
        assert_eq!(written(&app), first, "a mesh of the terrain");

        let model = app.world_mut().spawn(ChildOf(character)).id();
        let late = app
            .world_mut()
            .spawn((Mesh3d::default(), ChildOf(model)))
            .id();
        app.world_mut()
            .entity_mut(model)
            .insert(CharacterBones(std::collections::BTreeMap::new()));
        app.update();
        assert_eq!(tag(&app, late), Some(0), "the assembled model's");
    }
}

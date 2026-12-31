//! Characters lit by the terrain (ADR 0042): each [`Character`]'s meshes carry, in their
//! `MeshTag`, the light of the cell at the character's eyes (`TerrainLight`), which
//! `character.wesl` reads, with the rows of the colour laid over it ([`Tinted`], ADR 0086) and of its
//! look; with the local held light they light as the terrain
//! does, dark in a cave, lit by a light-emitting block. One material per source material stays (never per
//! player): the tag is per mesh entity. Written only when one of the three changes,
//! or when its model is assembled (its meshes come with its glb, after the character).

use bevy::mesh::MeshTag;
use bevy::prelude::*;
use game_sim::{Bodies, BodyState};

use super::looks::LookSlot;
use super::spawn::CharacterBones;
use crate::coords::block_at;
use crate::net::players::Character;
use crate::net::players::smoothing::OtherPlayer;
use crate::shading::frame_light::write_frame_light;
use crate::shading::tints::{Tinted, Tints};
use crate::terrain::light::{TerrainLight, pack_light};
use crate::units::to_blocks_f32;

/// The tag a character's meshes were last given (light and look row).
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
struct TaggedLight(u32);

/// An item that lies in the world: lit as a character is, by the cell it is in, with no look nor colour of
/// its own.
#[derive(Component, Clone, Copy, Debug)]
pub(super) struct ItemInWorld;

/// A creature: lit as a character is, by the cell at its eyes, so many blocks above its feet.
#[derive(Component, Clone, Copy, Debug)]
pub(super) struct CreatureInWorld {
    pub eyes: f32,
}

/// How many rows of looks a mesh tag may name.
pub const LOOK_ROWS: usize = 1 << 11;

/// A character's mesh tag: its look's row (`looks::LookSlot`, under [`LOOK_ROWS`]) in the high 11 bits,
/// the row of its tint ([`Tints`]) in the next 5, its light ([`pack_light`]) in the low 16.
#[must_use]
pub fn mesh_tag(look_row: u16, tint_row: u8, light: u32) -> u32 {
    u32::from(look_row) << 21 | (u32::from(tint_row) & 31) << 16 | (light & 0xFFFF)
}

pub(super) fn plugin(app: &mut App) {
    app.add_systems(
        PostUpdate,
        light_characters
            // Lit where the player is this frame.
            .after(TransformSystems::Propagate)
            // What it holds of the tints is drawn in this frame.
            .before(write_frame_light)
            // It only marks meshes changed; this reads which ones were added.
            .ambiguous_with(bevy::mesh::mark_3d_meshes_as_changed_if_their_assets_changed),
    )
    .init_resource::<Tints>()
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

/// Tags each character's meshes with the light at its eyes, its tint's row and its look's, when one
/// changed or when they have no tag yet.
fn light_characters(
    mut commands: Commands<'_, '_>,
    light: Option<Res<'_, TerrainLight>>,
    bodies: Res<'_, Bodies>,
    mut tints: ResMut<'_, Tints>,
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
            Option<&Tinted>,
            Has<ItemInWorld>,
            Option<&CreatureInWorld>,
        ),
        Or<(With<Character>, With<ItemInWorld>, With<CreatureInWorld>)>,
    >,
    children: Query<'_, '_, &Children>,
    meshes: Query<'_, '_, (), With<Mesh3d>>,
) {
    let wanted: Vec<Tinted> = (characters.iter())
        .filter_map(|(.., tint, _, _)| tint.copied().filter(|tint| !tint.is_none()))
        .collect();
    if !wanted.is_empty() {
        tints.hold(&wanted);
    }
    for (character, transform, tagged, slot, held, other, tint, item, creature) in &characters {
        // Its body as it is drawn: another player's model stands a little in the past.
        let drawn = other.and_then(OtherPlayer::drawn);
        let body = drawn.map_or(held.copied(), |drawn| drawn.held);
        let eyes = match creature {
            Some(creature) => creature.eyes,
            // An item is placed by its middle.
            None if item => 0.0,
            None => to_blocks_f32(bodies.of(body.as_ref()).eyes),
        };
        let cell = block_at(transform.translation() + Vec3::Y * eyes);
        let value = mesh_tag(
            slot.map_or(0, |slot| slot.0),
            tint.map_or(0, |tint| tints.row(*tint)),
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

    #[test]
    fn a_tag_names_the_look_the_tint_and_the_light() {
        assert_eq!(mesh_tag(0, 0, 0), 0);
        let last = u16::try_from(LOOK_ROWS - 1).unwrap();
        assert_eq!(mesh_tag(last, 0, 0), 0xFFE0_0000);
        assert_eq!(mesh_tag(0, 31, 0), 0x001F_0000);
        assert_eq!(mesh_tag(3, 1, 0xF_FFFF), 0x0061_FFFF, "each in its bits");
    }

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

        // Laid over all of it, until it is taken away.
        let red = Tinted::new(Vec3::X, 1.0);
        app.world_mut().entity_mut(character).insert(red);
        app.update();
        assert_eq!([tag(&app, part), tag(&app, late)], [Some(1 << 16); 2]);
        assert_eq!(app.world().resource::<Tints>().row(red), 1);
        app.world_mut()
            .entity_mut(character)
            .insert(Tinted::default());
        app.update();
        assert_eq!(tag(&app, part), Some(0));
    }
}

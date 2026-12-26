//! The item in each player's hand (ADR 0023, ADR 0074): a child of the bone that holds it
//! (`item_r`), so that it follows every layer of the pose. This client's player holds what its slot
//! says (`LocalHand`), the others what they are drawn holding (`OtherPlayer::item`).
//!
//! An item is drawn from what its pack says (`assets/items/`): a model, a picture given thickness
//! ([`shape::of_picture`]), else the block it places ([`shape::of_block`]). Each is built once, when
//! first held, and shared by every hand ([`Drawn`]); what the packs' files or the world's content
//! change builds them all again. Lit as the character is (`super::material`, `super::light`).

mod icons;
mod shape;

use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
use bevy::world_serialization::WorldInstanceReady;
use game_content::item_looks::{HandPlace, ItemDrawn};
use game_sim::{Blocks, Items};
use game_voxel::ItemTypeId;

use super::light::tag_again;
use super::material::{CharacterMaterial, LitMaterials};
use super::spawn::{CharacterBones, CharacterModel, NotShapes};
use crate::content::ItemsInHand;
use crate::net::players::smoothing::OtherPlayer;
use crate::player::control::{LocalHand, LocalPlayer};
use crate::terrain::chunks::Appearances;
use crate::terrain::textures::BlockPixels;
use shape::Shape;

/// The bone an item hangs from.
const HAND: &str = "item_r";

/// See [`Drawn::emptied`].
const EMPTIED_FRAMES: u8 = 2;

/// What the packs say their items look like.
#[derive(Resource, Clone, Default, Debug)]
pub(super) struct ItemLooks(pub ItemsInHand);

/// The item a character's model holds, or none: what was last put in its hand.
#[derive(Component, Clone, Copy, Debug, Default)]
struct InModel {
    item: Option<ItemTypeId>,
    /// What draws it, a child of [`HAND`].
    drawn: Option<Entity>,
}

/// An item built, for any hand.
#[derive(Clone, Debug)]
enum Look {
    Mesh {
        mesh: Handle<Mesh>,
        source: AssetId<StandardMaterial>,
        material: Handle<CharacterMaterial>,
    },
    Model(Handle<WorldAsset>),
}

/// The items built so far.
#[derive(Resource, Default, Debug)]
struct Drawn {
    /// `None`: one that cannot be drawn, told once.
    items: HashMap<ItemTypeId, Option<(Look, Transform)>>,
    /// The materials the models among them came with, once spawned.
    imported: HashSet<AssetId<StandardMaterial>>,
    /// The frames hands stay empty: until the asset server let go of what was drawn, it would give
    /// it again rather than read its file.
    emptied: u8,
}

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<Drawn>()
        .init_resource::<ItemLooks>()
        .add_systems(
            Update,
            (forget_items, hold_items, icons::draw_icons)
                .chain()
                .in_set(crate::schedule::ClientSet::Scene)
                .after(super::reload::take_again)
                // Through `Commands`, which no test sees: an item never hangs from a bone going away.
                .after(super::spawn::drop_models)
                // Which then writes the look of what was just built, if it changed too.
                .before(crate::shading::lighting::sync_materials),
        );
}

/// The items are of another world, or drawn otherwise: each is built again when held.
fn forget_items(
    looks: Res<'_, ItemLooks>,
    (items, blocks, appearances): (
        Option<Res<'_, Items>>,
        Option<Res<'_, Blocks>>,
        Option<Res<'_, Appearances>>,
    ),
    mut had_items: Local<'_, bool>,
    mut drawn: ResMut<'_, Drawn>,
    mut held: Query<'_, '_, &mut InModel>,
    mut materials: LitMaterials<'_>,
    mut commands: Commands<'_, '_>,
) {
    let changed = looks.is_changed()
        || std::mem::replace(&mut *had_items, items.is_some()) != items.is_some()
        || items.is_some_and(|items| items.is_changed())
        || blocks.is_some_and(|blocks| blocks.is_changed())
        || appearances.is_some_and(|appearances| appearances.is_changed());
    if !changed {
        return;
    }
    let Drawn {
        items: built,
        imported,
        emptied,
    } = &mut *drawn;
    let made = built.drain().filter_map(|(_, built)| match built?.0 {
        Look::Mesh { source, .. } => Some(source),
        Look::Model(_) => None,
    });
    for source in made.chain(imported.drain()) {
        materials.forget(source);
    }
    *emptied = EMPTIED_FRAMES;
    for mut held in &mut held {
        if let Some(drawn) = std::mem::take(&mut *held).drawn {
            commands.entity(drawn).try_despawn();
        }
    }
}

/// What items are built from.
#[derive(bevy::ecs::system::SystemParam)]
struct Workshop<'w> {
    looks: Res<'w, ItemLooks>,
    items: Option<Res<'w, Items>>,
    blocks: Option<Res<'w, Blocks>>,
    appearances: Option<Res<'w, Appearances>>,
    pixels: Option<Res<'w, BlockPixels>>,
    server: Option<Res<'w, AssetServer>>,
    meshes: ResMut<'w, Assets<Mesh>>,
    images: ResMut<'w, Assets<Image>>,
    materials: LitMaterials<'w>,
}

impl Workshop<'_> {
    /// `item` as any hand holds it; `None` when it has no look and places no block.
    fn build(&mut self, item: ItemTypeId) -> Option<(Look, Transform)> {
        let item = self.items.as_ref()?.0.get(item)?;
        let look = self.looks.0.looks.get(&item.name);
        let hand = look.map(|look| look.hand).unwrap_or_default();
        let shape = match look.map(|look| &look.drawn) {
            Some(ItemDrawn::Model(model)) => {
                let scene = GltfAssetLabel::Scene(0).from_asset(model.clone());
                let scene = self.server.as_ref()?.load(scene);
                return Some((Look::Model(scene), place(hand, UPRIGHT)));
            }
            Some(ItemDrawn::Picture(picture)) => {
                shape::of_picture(self.looks.0.pictures.get(picture)?)
            }
            Some(ItemDrawn::Block) | None => {
                let blocks = &self.blocks.as_ref()?.0;
                let block = blocks.default_state(blocks.type_of(item.places.as_ref()?)?)?;
                let looks = &self.appearances.as_ref()?.0;
                let shape = shape::of_block(blocks, looks, self.pixels.as_ref()?, block)?;
                return Some((self.mesh(shape), place(hand, BLOCK)));
            }
        };
        Some((self.mesh(shape), place(hand, UPRIGHT)))
    }

    fn mesh(&mut self, shape: Shape) -> Look {
        let (source, material) = self.materials.lit(StandardMaterial {
            base_color_texture: Some(self.images.add(shape.image)),
            alpha_mode: shape.alpha,
            perceptual_roughness: 1.0,
            ..default()
        });
        Look::Mesh {
            mesh: self.meshes.add(shape.mesh),
            source,
            material,
        }
    }
}

/// How the hand holds what its look says nothing of: degrees, blocks, and times as large as drawn.
struct Held {
    turn: [f32; 3],
    offset: [f32; 3],
    size: f32,
}

/// Its head forward and its edge down, for an arm that hangs: up and forward once the arm is raised.
const UPRIGHT: Held = Held {
    turn: [-90.0, 0.0, 0.0],
    offset: [0.0; 3],
    size: 1.0,
};
/// In front of the fist, an edge towards who faces the player.
const BLOCK: Held = Held {
    turn: [0.0, 45.0, 0.0],
    offset: [0.0, 0.0, -0.2],
    size: 0.3,
};

fn place(said: HandPlace, own: Held) -> Transform {
    let [x, y, z] = said.turn.unwrap_or(own.turn).map(f32::to_radians);
    Transform {
        translation: said.offset.unwrap_or(own.offset).into(),
        rotation: Quat::from_rotation_z(z) * Quat::from_rotation_y(y) * Quat::from_rotation_x(x),
        scale: Vec3::splat(said.size.unwrap_or(own.size)),
    }
}

/// Puts in each hand what it holds, when that changed.
fn hold_items(
    mut commands: Commands<'_, '_>,
    mut models: Query<
        '_,
        '_,
        (Entity, &ChildOf, &CharacterBones, Option<&mut InModel>),
        With<CharacterModel>,
    >,
    characters: Query<'_, '_, (Option<&OtherPlayer>, Has<LocalPlayer>)>,
    hand: Option<Res<'_, LocalHand>>,
    mut drawn: ResMut<'_, Drawn>,
    mut workshop: Workshop<'_>,
) {
    if drawn.emptied > 0 {
        drawn.emptied -= 1;
        return;
    }
    for (model, parent, bones, in_model) in &mut models {
        let character = parent.parent();
        let item = match characters.get(character) {
            Ok((Some(other), _)) => other.item(),
            Ok((None, true)) => hand.as_ref().and_then(|hand| hand.item),
            _ => None,
        };
        let before = in_model.as_deref().copied().unwrap_or_default();
        if before.item == item {
            continue;
        }
        if let Some(gone) = before.drawn {
            commands.entity(gone).try_despawn();
        }
        // The world's items are not known yet: tried again.
        if item.is_some() && workshop.items.is_none() {
            continue;
        }
        let look = item.and_then(|item| {
            let built = drawn.items.entry(item).or_insert_with(|| {
                let built = workshop.build(item);
                if built.is_none() {
                    debug!("{item:?} has no look: an empty hand is drawn");
                }
                built
            });
            built.clone()
        });
        let child = look
            .zip(bones.0.get(HAND).copied())
            .map(|((look, transform), bone)| put(&mut commands, character, bone, look, transform));
        let now = InModel { item, drawn: child };
        match in_model {
            Some(mut in_model) => *in_model = now,
            None => {
                commands.entity(model).insert(now);
            }
        }
        tag_again(&mut commands, character);
    }
}

fn put(
    commands: &mut Commands<'_, '_>,
    character: Entity,
    bone: Entity,
    look: Look,
    transform: Transform,
) -> Entity {
    let mut child = commands.spawn((transform, Visibility::default(), ChildOf(bone)));
    match look {
        Look::Mesh { mesh, material, .. } => {
            child.insert((Mesh3d(mesh), MeshMaterial3d(material)));
        }
        Look::Model(scene) => {
            child.insert(WorldAssetRoot(scene)).observe(
                move |ready: On<'_, '_, WorldInstanceReady>, mut commands: Commands<'_, '_>| {
                    commands.run_system_cached_with(light_model, (ready.entity, character));
                },
            );
        }
    }
    child.id()
}

/// The model of an item just spawned under `item`: its meshes are lit as the character's, and what
/// its editor left beside them goes.
fn light_model(
    In((item, character)): In<(Entity, Entity)>,
    children: Query<'_, '_, &Children>,
    imported: Query<'_, '_, &MeshMaterial3d<StandardMaterial>>,
    mut drawn: ResMut<'_, Drawn>,
    mut materials: LitMaterials<'_>,
    mut commands: Commands<'_, '_>,
) {
    for part in children.iter_descendants(item) {
        commands.entity(part).try_remove::<NotShapes>();
        if let Ok(source) = imported.get(part) {
            drawn.imported.insert(source.0.id());
            let lit = materials.lit_of(&source.0);
            commands
                .entity(part)
                .remove::<MeshMaterial3d<StandardMaterial>>()
                .insert(MeshMaterial3d(lit));
        }
    }
    tag_again(&mut commands, character);
}

#[cfg(test)]
mod tests;

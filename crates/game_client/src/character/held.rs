//! The item in each player's hand (ADR 0023, ADR 0074): a child of the bone that holds it
//! (`item_r`), so that it follows every layer of the pose. This client's player holds what its slot
//! says (`LocalHand`), the others what they are drawn holding (`OtherPlayer::item`). The stacks that lie in the
//! world are drawn from the same ([`lying`]).
//!
//! An item is drawn from what its pack says (`assets/items/`): a model, a picture given thickness
//! ([`shape::of_picture`]), else the block it places ([`shape::of_block`]). Each is built once, when
//! first held, and shared by every hand ([`Drawn`]); what the packs' files or the world's content
//! change builds them all again. In first person its own player sees an arm raised before the eyes, not
//! one that hangs: the same item is held another way there ([`Places`]). One that is drawn before it is let go
//! (ADR 0106) goes through the pictures its pack gives for its power, and one that is improved (ADR 0107) may have its own ([`Stage`]). Lit as the character is
//! (`super::material`, `super::light`).

mod icons;
mod lying;
mod modelled;
mod moments;
pub(super) mod shape;

use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
use bevy::world_serialization::WorldInstanceReady;
use game_content::item_looks::{HandPlace, ItemDrawn, ItemLook};
use game_sim::{Blocks, Items, Tick};
use game_voxel::ItemTypeId;
use game_voxel::light::Emission;

use super::light::tag_again;
use super::material::{CharacterMaterial, LitMaterials, Spawned};
use super::spawn::{CharacterModel, KeyBones};
use crate::block_textures::BlockPixels;
use crate::content::ItemsInHand;
use crate::local_player::{LocalHand, LocalPlayer};
use crate::net::BreaksTold;
use crate::net::players::smoothing::OtherPlayer;
use crate::player::camera::OrbitCamera;
use crate::player::control::{Consuming, power_after};
use crate::terrain::chunks::Appearances;
use shape::Shape;

/// See [`Drawn::emptied`].
const EMPTIED_FRAMES: u8 = 2;

/// What the packs say their items look like.
#[derive(Resource, Clone, Default, Debug)]
pub(crate) struct ItemLooks(pub ItemsInHand);

/// Which of the pictures of its look an item is shown as.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, Debug)]
enum Stage {
    /// As it always is.
    #[default]
    Plain,
    /// As one that is improved (`ItemLook::improved`).
    Improved,
    /// While it gathers power: the place of the picture in `ItemLook::by_power`.
    Power(usize),
}

/// The item a character's model holds, or none: what was last put in its hand.
#[derive(Component, Clone, Copy, Debug, Default)]
struct InModel {
    item: Option<ItemTypeId>,
    stage: Stage,
    /// What draws it, a child of [`KeyBones::hand`].
    drawn: Option<Entity>,
    /// It is held as its own player sees it in first person.
    first_person: bool,
}

/// How one item is held, as the others see it and as its own player does in first person.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Places {
    hand: Transform,
    first_person: Transform,
}

impl Places {
    /// As `look` says, and as `own` does where it says nothing. What a file says of the hand holds in first
    /// person too, unless it says otherwise there.
    fn new(look: Option<&ItemLook>, own: [Held; 2]) -> Self {
        let hand = look.map(|look| look.hand).unwrap_or_default();
        let first_person = look.map(|look| look.first_person).unwrap_or_default();
        let first_person = HandPlace {
            turn: first_person.turn.or(hand.turn),
            offset: first_person.offset.or(hand.offset),
            size: first_person.size.or(hand.size),
        };
        let [own_hand, own_first_person] = own;
        Self {
            hand: place(hand, own_hand),
            first_person: place(first_person, own_first_person),
        }
    }

    fn seen(&self, first_person: bool) -> Transform {
        if first_person {
            self.first_person
        } else {
            self.hand
        }
    }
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
    items: HashMap<(ItemTypeId, Stage), Option<(Look, Places)>>,
    /// The materials the models among them came with, once spawned.
    imported: HashSet<AssetId<StandardMaterial>>,
    /// The frames hands stay empty: until the asset server let go of what was drawn, it would give
    /// it again rather than read its file.
    emptied: u8,
}

/// The systems that put items in hands.
#[derive(SystemSet, Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct HoldsItems;

impl ItemLooks {
    /// The light an item of type `kind` gives in the hand, when it says one.
    pub(crate) fn light_of(&self, kind: ItemTypeId, items: &Items) -> Option<Emission> {
        self.0.looks.get(&items.0.get(kind)?.name)?.light
    }
}

pub(super) fn plugin(app: &mut App) {
    crate::session::land::reset_with_land::<BreaksTold>(app);
    app.init_resource::<Drawn>()
        .init_resource::<ItemLooks>()
        .init_resource::<BreaksTold>()
        .init_resource::<lying::ShownLying>()
        .init_resource::<crate::screens::WantedIcons>()
        .init_resource::<crate::screens::ItemWords>()
        .init_resource::<crate::screens::EmptySlots>()
        .configure_sets(Update, HoldsItems.before(crate::terrain::fall::Falls))
        .add_systems(
            Update,
            // What lies in the world before the hands: they count the frames nothing is held.
            (
                forget_items,
                lying::draw_lying
                    .after(crate::lying::follow)
                    .after(crate::flying::follow)
                    // Never the same entities, which their queries cannot say.
                    .after(super::PosesCharacters),
                hold_items,
                icons::draw_icons,
                icons::say_words,
                icons::show_empty_slots,
            )
                .chain()
                .in_set(HoldsItems)
                .in_set(crate::schedule::ClientSet::Scene)
                .after(super::reload::take_again)
                // Through `Commands`, which no test sees: an item never hangs from a bone going away.
                .after(super::spawn::drop_models)
                .after(super::spawn::spawn_models)
                // Which then writes the look of what was just built, if it changed too.
                .before(crate::shading::lighting::WritesLook),
        )
        .add_systems(
            Update,
            (lying::give, moments::show_breaks)
                .chain()
                .run_if(resource_exists::<Blocks>)
                .in_set(crate::schedule::ClientSet::Scene)
                .after(HoldsItems)
                // Each writes what starts.
                .after(super::statuses::show)
                .before(crate::particles::play),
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
    /// Which picture `item` is shown as, drawn for `ticks` ticks if it is, and improved or not.
    fn stage(&self, item: ItemTypeId, ticks: Option<u32>, improved: bool) -> Stage {
        let item = self.items.as_ref().and_then(|items| items.0.get(item));
        let look = item.and_then(|item| self.looks.0.looks.get(&item.name));
        let Some((item, look)) = item.zip(look) else {
            return Stage::Plain;
        };
        let power = ticks.and_then(|ticks| {
            let power = power_after(item.drawn?, ticks).unwrap_or(0);
            look.at_power(power)
        });
        match power {
            Some(place) => Stage::Power(place),
            None if improved && look.improved.is_some() => Stage::Improved,
            None => Stage::Plain,
        }
    }

    /// `item` as any hand holds it at `stage`; `None` when it has no look and places no block.
    fn build(&mut self, item: ItemTypeId, stage: Stage) -> Option<(Look, Places)> {
        let item = self.items.as_ref()?.0.get(item)?;
        let look = self.looks.0.looks.get(&item.name);
        let picture = match stage {
            Stage::Plain => None,
            Stage::Improved => Some(look?.improved.as_ref()?),
            Stage::Power(place) => Some(&look?.by_power.get(place)?.1),
        };
        if let Some(picture) = picture {
            let shape = shape::of_picture(self.looks.0.pictures.get(picture)?);
            let places = Places::new(look, UPRIGHT);
            return Some((self.mesh(shape), places));
        }
        let shape = match look.map(|look| &look.drawn) {
            Some(ItemDrawn::Model(model)) => {
                let scene = GltfAssetLabel::Scene(0).from_asset(model.clone());
                let scene = self.server.as_ref()?.load(scene);
                return Some((Look::Model(scene), Places::new(look, UPRIGHT)));
            }
            Some(ItemDrawn::Picture(picture)) => {
                shape::of_picture(self.looks.0.pictures.get(picture)?)
            }
            Some(ItemDrawn::Block) | None => {
                let blocks = &self.blocks.as_ref()?.0;
                let block = blocks.default_state(blocks.type_of(item.places.as_ref()?)?)?;
                let looks = &self.appearances.as_ref()?.0;
                let shape = shape::of_block(blocks, looks, self.pixels.as_ref()?, block)?;
                let places = Places::new(look, BLOCK);
                return Some((self.mesh(shape), places));
            }
        };
        let places = Places::new(look, UPRIGHT);
        Some((self.mesh(shape), places))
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
#[derive(Clone, Copy)]
struct Held {
    turn: [f32; 3],
    offset: [f32; 3],
    size: f32,
}

/// Its head forward and its edge down, for an arm that hangs: up and forward once the arm is raised.
/// In first person, leaning ahead: drawn back to strike, it never goes behind the eyes.
const UPRIGHT: [Held; 2] = [
    Held {
        turn: [-90.0, 0.0, 0.0],
        offset: [0.0; 3],
        size: 1.0,
    },
    Held {
        turn: [-125.0, 12.0, 0.0],
        offset: [0.0; 3],
        size: 1.0,
    },
];
/// In front of the fist, an edge towards who faces the player. In first person, its top up and two of
/// its sides seen while the raised arm is still (`player.ron`'s first-person clips turn the hand).
const BLOCK: [Held; 2] = [
    Held {
        turn: [0.0, 45.0, 0.0],
        offset: [0.0, 0.0, -0.2],
        size: 0.3,
    },
    Held {
        turn: [-96.3, -7.8, -50.6],
        offset: [0.0, -0.02, -0.2],
        size: 0.3,
    },
];

fn place(said: HandPlace, own: Held) -> Transform {
    let [x, y, z] = said.turn.unwrap_or(own.turn).map(f32::to_radians);
    Transform {
        translation: said.offset.unwrap_or(own.offset).into(),
        rotation: Quat::from_rotation_z(z) * Quat::from_rotation_y(y) * Quat::from_rotation_x(x),
        scale: Vec3::splat(said.size.unwrap_or(own.size)),
    }
}

/// Puts in each hand what it holds, when that changed, or how it is seen.
fn hold_items(
    mut commands: Commands<'_, '_>,
    mut models: Query<
        '_,
        '_,
        (Entity, &ChildOf, &KeyBones, Option<&mut InModel>),
        With<CharacterModel>,
    >,
    characters: Query<'_, '_, (Option<&OtherPlayer>, Has<LocalPlayer>)>,
    (hand, consuming, tick): (
        Option<Res<'_, LocalHand>>,
        Option<Res<'_, Consuming>>,
        Option<Res<'_, Tick>>,
    ),
    cameras: Query<'_, '_, &OrbitCamera>,
    mut drawn: ResMut<'_, Drawn>,
    mut workshop: Workshop<'_>,
) {
    if drawn.emptied > 0 {
        drawn.emptied -= 1;
        return;
    }
    let from_eyes = cameras.iter().any(|camera| camera.eyes().is_some());
    for (model, parent, bones, in_model) in &mut models {
        let character = parent.parent();
        // With each, for how many ticks it has been drawn.
        let (item, improved, drawn_for, first_person) = match characters.get(character) {
            Ok((Some(other), _)) => {
                let drawn_for = other.consuming().map(|act| act.elapsed as u32);
                (other.item(), other.improved(), drawn_for, false)
            }
            Ok((None, true)) => {
                let own = consuming.as_ref().zip(tick.as_deref());
                let own = own.and_then(|(consuming, tick)| consuming.under_way(*tick));
                let hand = hand.as_deref().copied().unwrap_or_default();
                let drawn_for = own.map(|own| own.spent);
                (hand.item, hand.improved, drawn_for, from_eyes)
            }
            _ => (None, false, None, false),
        };
        let stage = item.map_or(Stage::Plain, |item| {
            workshop.stage(item, drawn_for, improved)
        });
        let before = in_model.as_deref().copied().unwrap_or_default();
        if (before.item, before.stage) == (item, stage) {
            // The same item, seen from elsewhere.
            if before.first_person != first_person
                && let Some(mut in_model) = in_model
            {
                in_model.first_person = first_person;
                let built = item.and_then(|item| drawn.items.get(&(item, stage))?.as_ref());
                if let (Some((_, places)), Some(child)) = (built, before.drawn) {
                    commands.entity(child).try_insert(places.seen(first_person));
                }
            }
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
            let built = drawn.items.entry((item, stage)).or_insert_with(|| {
                let built = workshop.build(item, stage);
                if built.is_none() {
                    debug!("{item:?} has no look: an empty hand is drawn");
                }
                built
            });
            built.clone()
        });
        let child = look.zip(bones.hand).map(|((look, places), bone)| {
            let transform = places.seen(first_person);
            put(&mut commands, character, bone, look, transform)
        });
        let now = InModel {
            item,
            stage,
            drawn: child,
            first_person,
        };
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

/// The model of an item just spawned under `item` is lit as `character` is.
fn light_model(
    In((item, character)): In<(Entity, Entity)>,
    spawned: Spawned<'_, '_>,
    mut drawn: ResMut<'_, Drawn>,
    mut materials: LitMaterials<'_>,
    mut commands: Commands<'_, '_>,
) {
    let sources = materials.light_model(&mut commands, &spawned, item);
    drawn.imported.extend(sources);
    tag_again(&mut commands, character);
}

#[cfg(test)]
mod tests;

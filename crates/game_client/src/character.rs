//! Player characters (ADR 0043): the body shape's glb is spawned once per player through
//! `WorldAssetRoot`, its meshes drawn by the one skin material every player shares, and its bones
//! posed by our own layers of clips from its simulated motion (ADR 0074).
//!
//! - `assets`: loads the default body shape's glb (asset root = the content dir), then builds
//!   the tables of its clips and the skin material once it is loaded.
//! - `spawn`: gives each [`Character`](crate::net::players::Character) its model and switches its meshes to the skin material.
//! - `skin`: the data the shader reads (layer array, ramp table, look rows), proven equal to
//!   `game_content`'s reference compositing.
//! - `skin_material`: that material and `skin.wesl`.
//! - `animation`: picks the clip from `SimVel`/`MoveState`, faces the movement direction, lays
//!   the arm that holds, mines and uses over it.
//! - `own_view`: hides its own head from this client's player in first person.
//! - `from_eyes`: places that body from the eyes for the renderer, so that it does not tremble far
//!   from the world's origin.
//! - `held`: the item in each hand, a child of the bone that holds it.
//! - `parts`: the models a look wears, hung from its bones (ADR 0082).
//! - `portrait`: this client's player drawn in a screen (`Figure`), on the CPU (`raster`).
//! - `creatures`: the models of the creatures near the player (ADR 0096).
//! - `material`: the lit material of held items and parts, shared per source material.
//! - `statuses`: the colour, the particles and the sounds of its statuses and of what strikes it
//!   (ADR 0086).
//! - `light`: each character's meshes tagged with the terrain light at its eyes (ADR 0042);
//!   the tag's high bits name its look's row (`looks`) and that of the colour laid over it.
//! - `looks`: the items each player wears over its look, the look this player declares (`client.ron`'s `appearance`) and the row of the
//!   looks buffer each player's replicated look is drawn with.

mod animation;
mod assets;
mod creatures;
mod from_eyes;
mod held;
pub mod light;
pub(crate) mod looks;
pub(crate) mod material;
mod own_view;
mod particles;
mod parts;
mod pieces;
mod portrait;
mod raster;
mod reload;
mod skin;
pub(crate) mod skin_material;
mod sounds;
mod spawn;
mod statuses;

use std::collections::BTreeSet;

use bevy::prelude::*;

use game_sim::Items;

use crate::content::ContentDir;
use crate::content::{ItemsInHand, PlayerCharacter, PlayerCharacters};
use crate::net::ServerPacks;

pub(crate) use animation::{AnimationSettings, PosesCharacters};
#[cfg(test)]
pub(crate) use animation::{carrying_hand, shipped_clips};
pub(crate) use assets::CharacterKit;
pub(crate) use held::ItemLooks;

/// Adds the player characters, built from the definition of the world's game: the first until a
/// world says which (`follow_the_worlds_game`).
pub struct CharacterPlugin(pub PlayerCharacters);

/// Those of every game installed, each as its game alone draws it.
#[derive(Resource)]
struct KnownCharacters(PlayerCharacters);

/// The character every model is built from: its file, decoded layers, the pack its paths are in, and
/// what the world's packs bring to it.
#[derive(Resource)]
struct PlayerSkins(PlayerCharacter);

impl Plugin for CharacterPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(PlayerSkins(self.0.first.clone()))
            .insert_resource(held::ItemLooks(self.0.items.clone()))
            .insert_resource(KnownCharacters(self.0.clone()))
            .add_systems(
                Update,
                follow_the_worlds_game
                    .run_if(resource_exists_and_changed::<ServerPacks>)
                    .in_set(crate::schedule::ClientSet::Scene)
                    .before(spawn::drop_models)
                    .before(looks::declare_look)
                    .before(looks::wear_looks),
            )
            .add_systems(
                Update,
                tell_what_plays_for_nothing
                    .run_if(resource_exists::<Items>)
                    .in_set(crate::schedule::ClientSet::Scene)
                    .after(follow_the_worlds_game)
                    .after(reload::take_again),
            )
            .add_plugins((
                material::plugin,
                skin_material::plugin,
                assets::plugin,
                spawn::plugin,
                animation::plugin,
                light::plugin,
                from_eyes::plugin,
                held::plugin,
                looks::plugin,
                own_view::plugin,
                particles::plugin,
                parts::plugin,
                reload::plugin,
                sounds::plugin,
                statuses::plugin,
            ))
            .add_plugins((
                creatures::plugin,
                creatures::gives::plugin,
                creatures::struck::plugin,
                portrait::plugin,
            ));
    }
}

/// Takes the items' looks of another content folder, the characters staying as they are.
pub(crate) fn replace_items(world: &mut World, items: ItemsInHand) {
    let Some(mut known) = world.get_resource_mut::<KnownCharacters>() else {
        return;
    };
    known.0.items = items.clone();
    world.insert_resource(held::ItemLooks(items));
}

/// Takes the characters and items of another content folder: what the next world entered is
/// drawn with.
pub(crate) fn replace(world: &mut World, characters: PlayerCharacters) {
    if !world.contains_resource::<KnownCharacters>() {
        return;
    }
    world.insert_resource(PlayerSkins(characters.first.clone()));
    world.insert_resource(held::ItemLooks(characters.items.clone()));
    world.insert_resource(KnownCharacters(characters));
}

/// A world entered: its game's character, when this client has it and draws another (ADR 0072). Its
/// model is then loaded, and the look this player declares made from it, before any player appears.
/// What the world's other packs bring to it is read from the disk on a task: players are drawn as
/// the game alone says until then, and for good if it does not hold.
fn follow_the_worlds_game(
    packs: Res<'_, ServerPacks>,
    known: Res<'_, KnownCharacters>,
    content: Option<Res<'_, ContentDir>>,
    mut skins: ResMut<'_, PlayerSkins>,
    mut reading: ResMut<'_, reload::Reading>,
) {
    // What was being read was for another world. The files asked for again are still to read.
    let again = reading.stop();
    let (own, wanted) = match known.0.of_world(&packs.0) {
        Some(own) => (own, &packs.0),
        // A game this client has not: the one drawn until now, without what the last world's packs
        // brought to it.
        None => match known.0.of_game(&skins.0.pack) {
            Some(own) => (own, &own.packs),
            None => return,
        },
    };
    let here: BTreeSet<_> = wanted.intersection(&known.0.installed).cloned().collect();
    let drawn = skins.0.pack == own.pack && skins.0.packs == here;
    if drawn && !again {
        return;
    }
    if !drawn && (skins.0.pack != own.pack || skins.0.packs != own.packs) {
        info!("players are drawn as `{}` says", own.pack);
        skins.0 = own.clone();
    }
    if let Some(content) = content.filter(|_| again || own.packs != here) {
        reading.start(content.0.clone(), own.pack.clone(), wanted.clone(), again);
    }
}

/// A clip for an item or a class of items this world has none of, or an item worn as something the character has
/// not: a name misspelt. Again when what the world's packs bring has been read.
fn tell_what_plays_for_nothing(
    items: Res<'_, Items>,
    skins: Res<'_, PlayerSkins>,
    looks: Res<'_, ItemLooks>,
) {
    if !items.is_changed() && !skins.is_changed() && !looks.is_changed() {
        return;
    }
    for (_, item) in items.0.iter() {
        let Some(look) = looks.0.looks.get(&item.name) else {
            continue;
        };
        // What a pack brings to the character is there once it was read with that pack.
        let here = |pack: &str| skins.0.packs.contains(pack);
        let own = item
            .name
            .split_once(':')
            .is_some_and(|(pack, _)| here(pack));
        let improved = look.worn_improved.as_ref();
        let both = [("worn", Some(&look.worn)), ("worn_improved", improved)];
        for (field, worn) in both {
            let Some(worn) = worn.filter(|_| own) else {
                continue;
            };
            if game_content::skins::packs_of(worn).all(here) {
                for line in skins.0.def.unknown_to(worn) {
                    warn!("{}: `{field}`: {line}", look.file);
                }
            }
        }
    }
    for line in skins.0.animations.about_nothing(&items.0) {
        warn!("{line} of this world");
    }
}

#[cfg(test)]
mod tests;

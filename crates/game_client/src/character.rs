//! Player characters (ADR 0043): the body shape's glb is spawned once per player through
//! `WorldAssetRoot`, its meshes drawn by the one skin material every player shares, and its bones
//! posed by our own layers of clips from its simulated motion (ADR 0074).
//!
//! - `assets`: loads the default body shape's glb (asset root = the content dir), then builds
//!   the tables of its clips and the skin material once it is loaded.
//! - `spawn`: gives each [`Character`] its model and switches its meshes to the skin material.
//! - `skin`: the data the shader reads (layer array, ramp table, look rows), proven equal to
//!   `game_content`'s reference compositing.
//! - `skin_material`: that material and `skin.wesl`.
//! - `animation`: picks the clip from `SimVel`/`MoveState`, faces the movement direction, lays
//!   the arm that holds, mines and uses over it.
//! - `own_view`: hides its own head from this client's player in first person.
//! - `held`: the item in each hand, a child of the bone that holds it.
//! - `material`: the lit material of held items and equipment, shared per source material.
//! - `light`: each character's meshes tagged with the terrain light at its eyes (ADR 0042);
//!   the tag's high 16 bits name its look's row (`looks`).
//! - `looks`: the look this player declares (`client.ron`'s `appearance`) and the row of the
//!   looks buffer each player's replicated look is drawn with.

mod animation;
mod assets;
mod held;
pub mod light;
pub(crate) mod looks;
pub(crate) mod material;
mod own_view;
mod reload;
mod skin;
pub(crate) mod skin_material;
mod spawn;

use bevy::prelude::*;

use game_sim::{Blocks, Items};

use crate::content::{PlayerCharacter, PlayerCharacters};

#[cfg(test)]
pub(crate) use animation::shipped_clips;
pub(crate) use animation::{AnimationSettings, animate};
pub(crate) use assets::CharacterKit;
pub use spawn::Character;

/// Adds the player characters, built from the definition of the world's game: the first until a
/// world says which (`follow_the_worlds_game`).
pub struct CharacterPlugin(pub PlayerCharacters);

/// Those of every game installed.
#[derive(Resource)]
struct KnownCharacters(PlayerCharacters);

/// The character every model is built from: its file, decoded layers, and the pack its
/// paths are in.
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
                    .run_if(resource_exists_and_changed::<Blocks>)
                    .in_set(crate::schedule::ClientSet::Scene)
                    .before(spawn::drop_models)
                    .before(looks::declare_look)
                    .before(looks::wear_looks),
            )
            .add_systems(
                Update,
                tell_what_plays_for_nothing
                    .run_if(resource_exists_and_changed::<Items>)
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
                held::plugin,
                looks::plugin,
                own_view::plugin,
                reload::plugin,
            ));
    }
}

/// A world entered (its blocks just arrived): its game's character, when this client has it and
/// draws another (ADR 0072). Its model is then loaded, and the look this player declares made
/// from it, before any player appears.
fn follow_the_worlds_game(
    blocks: Res<'_, Blocks>,
    known: Res<'_, KnownCharacters>,
    mut skins: ResMut<'_, PlayerSkins>,
) {
    if let Some(character) = known.0.of_world(&blocks.0)
        && character.pack != skins.0.pack
    {
        info!("players are drawn as `{}` says", character.pack);
        skins.0 = character.clone();
    }
}

/// A clip for an item or a class of items this world has none of: a pack it is without, or a
/// name misspelt.
fn tell_what_plays_for_nothing(items: Res<'_, Items>, skins: Res<'_, PlayerSkins>) {
    for line in skins.0.animations.about_nothing(&items.0) {
        warn!("{line} of this world");
    }
}

#[cfg(test)]
mod tests {
    use game_content::blocks::PackSource;

    use super::*;
    use crate::content::{default_content_dir, load_player_characters};

    /// The registry of a game `id` built on `needs`, each pack with one block.
    fn world_of(id: &str, needs: &[&str]) -> Blocks {
        let on = |deps: &[&str]| -> String {
            deps.iter()
                .map(|dep| format!(r#"(id: "{dep}", version: "*"), "#))
                .collect()
        };
        let manifest = |id: &str, depends: String| {
            format!(r#"(id: "{id}", version: "1.0.0", api_version: 1, depends: [{depends}])"#)
        };
        let mut all = vec!["mossholm"];
        all.extend(needs);
        let mut packs = vec![("mossholm", manifest("mossholm", String::new()))];
        packs.extend(
            needs
                .iter()
                .map(|&dep| (dep, manifest(dep, on(&["mossholm"])))),
        );
        packs.push((id, manifest(id, on(&all))));
        let air = [(
            "air.ron",
            "(solid: false, opaque: false, breakable: false, placeable: false, color: (0, 0, 0))",
        )];
        let block = [("thing.ron", "(color: (1, 2, 3))")];
        let sources: Vec<PackSource<'_, &str>> = packs
            .iter()
            .map(|(id, manifest)| PackSource {
                dir: id,
                manifest,
                block_files: if *id == "mossholm" { &air } else { &block },
                tag_files: &[],
                item_files: &[],
                body_files: &[],
                screen_files: &[],
                sky_files: &[],
            })
            .collect();
        Blocks(game_content::blocks::load_packs(&sources).unwrap().registry)
    }

    /// Audit 2, COMPOSANTS-01b: with several games installed, players are drawn as the world's
    /// game says, once its blocks are known; a game built on another before that other; one this
    /// client has not changes nothing. Failed before: two games kept the client from starting.
    #[test]
    fn players_are_drawn_as_the_worlds_game_says() {
        let shipped = load_player_characters(&default_content_dir())
            .unwrap()
            .first;
        let of = |pack: &str| PlayerCharacter {
            pack: pack.to_owned(),
            ..shipped.clone()
        };
        let mut app = App::new();
        app.insert_resource(PlayerSkins(of("deluxe")))
            .insert_resource(KnownCharacters(PlayerCharacters {
                first: of("deluxe"),
                others: vec![of("creative"), of("survival")],
                items: crate::content::ItemsInHand::default(),
            }))
            .add_systems(
                Update,
                follow_the_worlds_game.run_if(resource_exists_and_changed::<Blocks>),
            );
        let mut drawn = |world: Option<Blocks>| {
            if let Some(blocks) = world {
                app.insert_resource(blocks);
            }
            app.update();
            app.world().resource::<PlayerSkins>().0.pack.clone()
        };
        assert_eq!(drawn(None), "deluxe");
        assert_eq!(drawn(Some(world_of("survival", &[]))), "survival");
        assert_eq!(drawn(Some(world_of("elsewhere", &[]))), "survival");
        assert_eq!(drawn(Some(world_of("creative", &[]))), "creative");
        assert_eq!(drawn(Some(world_of("deluxe", &["survival"]))), "deluxe");
    }
}

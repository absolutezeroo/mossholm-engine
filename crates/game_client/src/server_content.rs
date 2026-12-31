//! Makes the client draw from another content folder: a server's, for the session
//! ([`FilesReady`]), then the program's again when the session ends.
//!
//! The block textures and their looks, the pictures and models of the items, and the words are
//! read again from the folder; the screens, their pictures ([`PictureSource`]) and the skies
//! read it as they are asked. The menus and their theme stay the program's: a server does not
//! change what the title looks like. Characters and items that need a file no server sends (a
//! model this program has not) stay as they were: the player still joins.

use std::path::{Path, PathBuf};

use bevy::asset::AssetApp as _;
use bevy::asset::io::AssetSourceBuilder;
use bevy::ecs::system::RunSystemOnce;
use bevy::prelude::*;

use crate::app_state::AppState;
use crate::content;
use crate::content::ContentDir;
use crate::net::{FilesReady, ServerFiles, SessionFolder, end_for_files};
use crate::screens::PictureSource;
use crate::terrain;

/// The name of the asset source rooted where the session folders are made.
const PICTURE_SOURCE: &str = "session";

/// Makes [`PICTURE_SOURCE`] of the folder of the sessions, when there is one. A type of its own, not
/// a closure: Bevy tells plugins apart by the names of their types, and every closure of one function
/// has the same, so that a second one is refused as the game starts.
pub(crate) struct SessionPictures(pub(crate) Option<PathBuf>);

impl Plugin for SessionPictures {
    fn build(&self, app: &mut App) {
        if let Some(sessions) = &self.0 {
            app.register_asset_source(
                PICTURE_SOURCE,
                AssetSourceBuilder::platform_default(&sessions.to_string_lossy(), None),
            );
        }
    }
}

/// A session draws from this folder of a server's.
#[derive(Resource, Debug)]
struct Applied(
    #[expect(dead_code, reason = "held for its `Drop`: the folder goes with it")] SessionFolder,
);

pub(crate) fn plugin(app: &mut App) {
    app.add_observer(draw_from).add_systems(
        OnExit(AppState::Session),
        restore
            .run_if(resource_exists::<Applied>)
            // It changes the whole world: once everything of the session is back as it was.
            .after(crate::session::SessionReset)
            .after(crate::player::camera::release_cursor),
    );
}

/// It changes the whole world: once the handshake's system is over.
fn draw_from(mut ready: On<'_, '_, FilesReady>, mut commands: Commands<'_, '_>) {
    let Some(folder) = ready.event_mut().0.take() else {
        return;
    };
    commands.queue(move |world: &mut World| {
        if let Err(error) = apply(world, folder) {
            end_for_files(world, &error);
        }
    });
}

/// Draws the session from `folder`. An error leaves what was drawn until now, and removes it.
fn apply(world: &mut World, folder: SessionFolder) -> anyhow::Result<()> {
    read(world, folder.path())?;
    if let Some(name) = folder.path().file_name().and_then(|name| name.to_str()) {
        world.insert_resource(PictureSource(format!("{PICTURE_SOURCE}://{name}/")));
    }
    world.insert_resource(Applied(folder));
    Ok(())
}

fn restore(world: &mut World) {
    world.remove_resource::<Applied>();
    world.remove_resource::<PictureSource>();
    let Some(program) = world
        .get_resource::<ServerFiles>()
        .map(|files| files.program.clone())
    else {
        return;
    };
    if let Err(error) = read(world, &program) {
        error!(%error, "the program's content is not read again after the server's");
    }
}

fn read(world: &mut World, folder: &Path) -> anyhow::Result<()> {
    // Read before anything changes.
    let textures = content::load_block_textures(folder)?;
    world.insert_resource(ContentDir(folder.to_path_buf()));
    crate::texts::read(world, folder);
    match content::load_player_characters(folder) {
        Ok(characters) => crate::character::replace(world, characters),
        Err(error) => {
            warn!("the characters of the folder are not read, those here stay: {error:#}");
            match content::load_server_items_in_hand(folder) {
                Ok(items) => crate::character::replace_items(world, items),
                Err(error) => warn!("the items' looks of the folder are not read: {error:#}"),
            }
        }
    }
    terrain::replace_textures(world, textures);
    if let Err(error) = world.run_system_once(terrain::material::upload_again) {
        // Only an app without the terrain's materials (headless).
        debug!(%error, "no terrain material to give the block textures to");
    }
    Ok(())
}

//! Makes the client draw from another content folder: a server's, for the session
//! ([`super::Fetch::session_folder`]), then the program's again when the session ends.
//!
//! The block textures and their looks, the pictures and models of the items, and the words are
//! read again from the folder; the screens and the skies read it as they are asked. The menus
//! and their theme stay the program's: a server does not change what the title looks like.

use std::path::{Path, PathBuf};

use bevy::ecs::system::RunSystemOnce;
use bevy::prelude::*;

use crate::app_state::AppState;
use crate::content;
use crate::screens::ContentDir;
use crate::terrain;

/// Where the server's files are kept and how much of them stays, and the content folder the
/// program started with. Without a place to keep them, a server with files cannot be joined.
#[derive(Resource, Clone, Debug)]
pub(crate) struct ServerFiles {
    pub(crate) program: PathBuf,
    pub(crate) store: Option<PathBuf>,
}

/// A session draws from a server's folder.
#[derive(Resource, Debug)]
struct Applied;

pub(super) fn plugin(app: &mut App) {
    app.add_systems(
        OnExit(AppState::Session),
        restore
            .run_if(resource_exists::<Applied>)
            .in_set(crate::session::SessionReset),
    );
}

/// Draws the session from `folder`. An error leaves what was drawn until now.
pub(crate) fn apply(world: &mut World, folder: &Path) -> anyhow::Result<()> {
    read(world, folder)?;
    world.insert_resource(Applied);
    Ok(())
}

fn restore(world: &mut World) {
    world.remove_resource::<Applied>();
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
    // Both read before anything changes.
    let textures = content::load_block_textures(folder)?;
    let characters = content::load_player_characters(folder)?;
    world.insert_resource(ContentDir(folder.to_path_buf()));
    crate::texts::read(world, folder);
    crate::character::replace(world, characters);
    terrain::replace_textures(world, textures);
    if let Err(error) = world.run_system_once(terrain::material::upload_again) {
        // Only an app without the terrain's materials (headless).
        debug!(%error, "no terrain material to give the block textures to");
    }
    Ok(())
}

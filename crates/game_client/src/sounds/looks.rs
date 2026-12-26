//! What the packs say of their sounds ([`Looks`]) and their recordings ([`Files`]): read before the first
//! frame, then on a task when asked (F3+A, [`ReadAgain`]) and when a world is entered, from its packs alone
//! ([`WorldPacks`]), all of them again once it is left. When a file does not hold, everything stays as it was and the log says why.

use std::path::Path;

use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{IoTaskPool, Task};
use game_content::sounds::Sounds;

use super::recordings::Recordings;
use crate::content::{SoundLooks, load_sound_looks};
use crate::screens::ContentDir;
use crate::skies::looks::{ReadAgain, WorldPacks};

/// The sounds, the sets, the ambiences and what the blocks say.
#[derive(Resource, Default)]
pub(crate) struct Looks(pub Sounds);

/// The recordings.
#[derive(Resource, Default)]
pub(crate) struct Files(pub Recordings);

/// The files being read again.
#[derive(Resource, Default)]
pub(crate) struct Reading(Option<Task<anyhow::Result<SoundLooks>>>);

/// Gives the app the sounds of the packs of `content`, before its first frame.
pub(crate) fn install(app: &mut App, content: &Path) {
    match load_sound_looks(content, None) {
        Ok(read) => {
            app.insert_resource(Looks(read.sounds))
                .insert_resource(Files(Recordings::new(read.recordings)));
        }
        Err(error) => error!("no sound is heard: {error:#}"),
    }
}

pub(crate) fn ask_again(
    mut asks: MessageReader<'_, '_, ReadAgain>,
    content: Option<Res<'_, ContentDir>>,
    packs: Res<'_, WorldPacks>,
    mut reading: ResMut<'_, Reading>,
) {
    let entered = packs.is_changed() && packs.0.is_some();
    let asked = asks.read().count() > 0;
    let Some(content) = content.filter(|_| asked || entered) else {
        return;
    };
    let (folder, packs) = (content.0.clone(), packs.0.clone());
    // What was being read, for the world before perhaps, is dropped.
    reading.0 =
        Some(IoTaskPool::get().spawn(async move { load_sound_looks(&folder, packs.as_ref()) }));
}

/// The world is left: a server's sounds and recordings go with it, and the menus have their own again.
pub(super) fn leave_world(content: Option<Res<'_, ContentDir>>, mut reading: ResMut<'_, Reading>) {
    let Some(content) = content else {
        return;
    };
    let folder = content.0.clone();
    reading.0 = Some(IoTaskPool::get().spawn(async move { load_sound_looks(&folder, None) }));
}

pub(super) fn take_again(
    mut reading: ResMut<'_, Reading>,
    (mut looks, mut files): (ResMut<'_, Looks>, ResMut<'_, Files>),
) {
    let Some(read) = reading.0.as_mut().and_then(check_ready) else {
        return;
    };
    reading.0 = None;
    match read {
        Ok(read) => {
            info!("the sounds are read again");
            looks.0 = read.sounds;
            files.0 = Recordings::new(read.recordings);
        }
        Err(error) => error!("the sounds are not read again, they stay as they were: {error:#}"),
    }
}

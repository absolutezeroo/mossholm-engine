//! What the packs say of how creatures look ([`Looks`], ADR 0096): read before the first frame,
//! then on a task when asked (F3+A, [`ReadAgain`]) and when a world is entered, from its packs alone
//! ([`WorldPacks`]). When a file does not hold, everything stays as it was and the log says why.

use std::path::Path;

use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{IoTaskPool, Task};
use game_content::creature_looks::CreatureLooks;

use crate::content::ContentDir;
use crate::content::load_creature_looks;
use crate::skies::looks::{ReadAgain, WorldPacks};

/// The looks, by the name of the creature.
#[derive(Resource, Default)]
pub(crate) struct Looks(pub CreatureLooks);

/// The files being read again.
#[derive(Resource, Default)]
pub(crate) struct Reading(Option<Task<anyhow::Result<CreatureLooks>>>);

/// Gives the app the looks of the packs of `content`, before its first frame.
pub(crate) fn install(app: &mut App, content: &Path) {
    match load_creature_looks(content, None) {
        Ok(read) => {
            app.insert_resource(Looks(read));
        }
        Err(error) => error!("creatures have no look: {error:#}"),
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
        Some(IoTaskPool::get().spawn(async move { load_creature_looks(&folder, packs.as_ref()) }));
}

pub(super) fn take_again(mut reading: ResMut<'_, Reading>, mut looks: ResMut<'_, Looks>) {
    let Some(read) = reading.0.as_mut().and_then(check_ready) else {
        return;
    };
    reading.0 = None;
    match read {
        Ok(read) => {
            info!("the looks of creatures are read again");
            looks.0 = read;
        }
        Err(error) => {
            error!("the looks of creatures are not read again, they stay as they were: {error:#}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::default_content_dir;

    /// Those of the repository hold, their models with them, and each creature of its packs has one.
    #[test]
    fn the_shipped_looks_are_read() {
        let looks = load_creature_looks(&default_content_dir(), None).unwrap();
        for (file, _) in game_content::test_support::GAME_CREATURE_FILES.iter() {
            let name = format!("mossholm_survival:{}", file.trim_end_matches(".ron"));
            assert!(looks.contains_key(&name), "{name}");
        }
    }
}

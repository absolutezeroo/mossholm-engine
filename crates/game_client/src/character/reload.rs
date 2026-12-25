//! Reads the player characters again while the game runs, for who draws them: F3+A
//! ([`DebugAction::Characters`]) takes the character's file, its skins, its model and the clips
//! of the packs (`assets/animations/`), and what their items look like (`assets/items/`), as they are on
//! the disk now. On a task; when a file does not
//! hold, everything stays as it was and the log says why.

use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{IoTaskPool, Task};

use super::held::ItemLooks;
use super::{KnownCharacters, PlayerSkins};
use crate::content::{PlayerCharacters, load_player_characters};
use crate::debug::DebugAction;
use crate::screens::ContentDir;

#[derive(Resource, Default)]
pub(super) struct Reading(Option<Task<anyhow::Result<PlayerCharacters>>>);

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<Reading>()
        .add_message::<DebugAction>()
        .add_systems(
            Update,
            (ask_again, take_again)
                .chain()
                .in_set(crate::schedule::ClientSet::Scene)
                .after(super::follow_the_worlds_game)
                .before(super::spawn::drop_models)
                .before(super::looks::declare_look)
                .before(super::looks::wear_looks),
        );
}

fn ask_again(
    mut actions: MessageReader<'_, '_, DebugAction>,
    content: Option<Res<'_, ContentDir>>,
    mut reading: ResMut<'_, Reading>,
) {
    let asked = actions
        .read()
        .filter(|&&action| action == DebugAction::Characters)
        .count()
        > 0;
    let Some(content) = content.filter(|_| asked && reading.0.is_none()) else {
        return;
    };
    let folder = content.0.clone();
    let read = IoTaskPool::get().spawn(async move { load_player_characters(&folder) });
    reading.0 = Some(read);
}

pub(super) fn take_again(
    mut reading: ResMut<'_, Reading>,
    mut known: ResMut<'_, KnownCharacters>,
    mut skins: ResMut<'_, PlayerSkins>,
    mut looks: ResMut<'_, ItemLooks>,
) {
    let Some(read) = reading.0.as_mut().and_then(check_ready) else {
        return;
    };
    reading.0 = None;
    let read = read.and_then(|read| {
        let character = read.of_pack(&skins.0.pack).cloned();
        let gone = || anyhow::anyhow!("`{}` names no player character any more", skins.0.pack);
        Ok((character.ok_or_else(gone)?, read))
    });
    match read {
        Ok((character, read)) => {
            info!("the player characters are read again");
            for line in character.animations.report() {
                info!("  {line}");
            }
            looks.0 = read.items.clone();
            known.0 = read;
            skins.0 = character;
        }
        Err(error) => {
            error!("the player characters are not read again, they stay as they were: {error:#}");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use bevy::tasks::TaskPool;

    use super::*;
    use crate::content::default_content_dir;

    fn app(content: std::path::PathBuf) -> App {
        IoTaskPool::get_or_init(TaskPool::new);
        let mut known = load_player_characters(&default_content_dir()).unwrap();
        // As if the files had changed since.
        known.first.animations.mine.clear();
        let mut app = App::new();
        app.insert_resource(PlayerSkins(known.first.clone()))
            .insert_resource(KnownCharacters(known))
            .insert_resource(ItemLooks::default())
            .insert_resource(ContentDir(content))
            .init_resource::<Reading>()
            .add_message::<DebugAction>()
            .add_systems(Update, (ask_again, take_again).chain());
        app.world_mut().write_message(DebugAction::Characters);
        app.update();
        let started = Instant::now();
        while app.world().resource::<Reading>().0.is_some() {
            assert!(started.elapsed() < Duration::from_secs(20), "never read");
            std::thread::yield_now();
            app.update();
        }
        app
    }

    #[test]
    fn the_files_are_taken_as_they_are_now() {
        let app = app(default_content_dir());
        let world = app.world();
        assert!(!world.resource::<PlayerSkins>().0.animations.mine.is_empty());
        let known = &world.resource::<KnownCharacters>().0;
        assert!(!known.first.animations.mine.is_empty());
        assert!(!world.resource::<ItemLooks>().0.looks.is_empty());
    }

    #[test]
    fn files_that_do_not_hold_change_nothing() {
        let app = app(default_content_dir().join("none"));
        let world = app.world();
        assert!(world.resource::<PlayerSkins>().0.animations.mine.is_empty());
    }
}

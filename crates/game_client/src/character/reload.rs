//! Reads the player characters again while the game runs, for who draws them: F3+A
//! ([`DebugAction::Characters`]) takes the character's file, its skins, its model and the clips
//! of the packs (`assets/animations/`), and what their items look like (`assets/items/`), as they are on
//! the disk now. On a task; when a file does not
//! hold, everything stays as it was and the log says why.
//!
//! The same task reads the character of a world just entered, when some of its packs may bring
//! something to it.

use std::collections::BTreeSet;
use std::path::PathBuf;

use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{IoTaskPool, Task};

use super::held::ItemLooks;
use super::{KnownCharacters, PlayerSkins};
use crate::content::ContentDir;
use crate::content::{
    PlayerCharacter, PlayerCharacters, load_player_character, load_player_characters,
};
use crate::debug_options::DebugAction;
use crate::net::ServerPacks;

/// What a task reads: the character of a world, and with F3+A those of every game too.
struct Read {
    character: PlayerCharacter,
    all: Option<PlayerCharacters>,
}

/// The characters being read, one reading at most: the last one asked for.
#[derive(Resource, Default)]
pub(super) struct Reading {
    task: Option<Task<anyhow::Result<Read>>>,
    /// Whether it reads everything again.
    all: bool,
}

impl Reading {
    /// Reads the character of `game` with what `packs` bring to it, and with `all` those of every
    /// game again, in place of what was being read.
    pub(super) fn start(
        &mut self,
        folder: PathBuf,
        game: String,
        packs: BTreeSet<String>,
        all: bool,
    ) {
        self.all = all;
        self.task = Some(IoTaskPool::get().spawn(async move {
            let every_game = all.then(|| load_player_characters(&folder)).transpose()?;
            Ok(Read {
                character: load_player_character(&folder, &game, &packs)?,
                all: every_game,
            })
        }));
    }

    /// Stops what is being read; whether it was everything.
    pub(super) fn stop(&mut self) -> bool {
        self.task.take().is_some() && self.all
    }

    #[cfg(test)]
    pub(super) fn is_reading(&self) -> bool {
        self.task.is_some()
    }
}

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
    skins: Res<'_, PlayerSkins>,
    world: Option<Res<'_, ServerPacks>>,
    mut reading: ResMut<'_, Reading>,
) {
    let asked = actions
        .read()
        .filter(|&&action| action == DebugAction::Characters)
        .count()
        > 0;
    let Some(content) = content.filter(|_| asked && reading.task.is_none()) else {
        return;
    };
    let skins = &skins.0;
    // The world's, rather than those the character is made from: one of them may not have held
    // until now. Unless it is of a game that is not installed.
    let packs = world
        .as_ref()
        .map(|world| &world.0)
        .filter(|packs| packs.contains(&skins.pack))
        .unwrap_or(&skins.packs);
    reading.start(content.0.clone(), skins.pack.clone(), packs.clone(), true);
}

pub(super) fn take_again(
    mut reading: ResMut<'_, Reading>,
    mut known: ResMut<'_, KnownCharacters>,
    mut skins: ResMut<'_, PlayerSkins>,
    mut looks: ResMut<'_, ItemLooks>,
) {
    let Some(read) = reading.task.as_mut().and_then(check_ready) else {
        return;
    };
    reading.task = None;
    match read {
        Ok(Read { character, all }) => {
            let packs: Vec<_> = character.packs.iter().map(String::as_str).collect();
            info!("the player character is read from {}", packs.join(", "));
            for line in character.animations.report() {
                info!("  {line}");
            }
            if let Some(all) = all {
                looks.0 = all.items.clone();
                known.0 = all;
            }
            skins.0 = character;
        }
        Err(error) => {
            error!("the player character is not read, it stays as it was: {error:#}");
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
        while app.world().resource::<Reading>().is_reading() {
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

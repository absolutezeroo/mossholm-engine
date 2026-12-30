//! Reads what the interface is drawn from again while the game runs, for who draws it: F3+R
//! ([`DebugAction::Menus`]) takes the menus, the displays over the game, the styles, the components and the theme
//! of the packs as they are on the disk now, and the pictures of the interface. On a task; when a file does not
//! hold, everything stays as it was and the log says why. The player is told which it was.

use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{IoTaskPool, Task};

use crate::content::ContentDir;
use crate::debug_options::DebugAction;
use crate::looks::again::draw_again;
use crate::looks::{self, Huds, Menus};
use crate::messages::{PlayerMessage, Tell};
use crate::schedule::ClientSet;
use crate::ui::theme::{self, UiTheme};

/// Where the pictures of the interface are in a pack.
const PICTURES: &str = "assets/textures/gui/";

/// What a task read, and what of it does not hold.
struct Read {
    menus: Menus,
    huds: Huds,
    theme: UiTheme,
    errors: Vec<String>,
}

impl Read {
    fn of(folder: &std::path::Path) -> Self {
        let (menus, huds, mut errors) = looks::load(folder);
        let (theme, left_out) = theme::load(folder);
        errors.extend(left_out);
        Self {
            menus,
            huds,
            theme,
            errors,
        }
    }
}

#[derive(Resource, Default)]
struct Reading(Option<Task<Read>>);

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<Reading>()
        .add_message::<DebugAction>()
        .add_systems(
            Update,
            (ask_again, take_again).chain().in_set(ClientSet::Controls),
        );
}

fn ask_again(
    mut actions: MessageReader<'_, '_, DebugAction>,
    content: Option<Res<'_, ContentDir>>,
    mut reading: ResMut<'_, Reading>,
) {
    let asked = actions
        .read()
        .filter(|&&action| action == DebugAction::Menus)
        .count()
        > 0;
    let Some(content) = content.filter(|_| asked) else {
        return;
    };
    // In the place of one that goes on, dropped with what it read: a file may have changed since it began.
    let folder = content.0.clone();
    reading.0 = Some(IoTaskPool::get().spawn(async move { Read::of(&folder) }));
}

fn take_again(mut reading: ResMut<'_, Reading>, mut commands: Commands<'_, '_>) {
    if let Some(read) = reading.0.as_mut().and_then(check_ready) {
        reading.0 = None;
        commands.queue(move |world: &mut World| keep(world, read));
    }
}

/// Takes what a read gave and draws it, or keeps all of it when a file does not hold.
fn keep(world: &mut World, read: Read) {
    let Read {
        menus,
        huds,
        theme,
        errors,
    } = read;
    if !errors.is_empty() {
        for error in &errors {
            error!("the menus are not read again, they stay as they were: {error}");
        }
        let problems = errors.len();
        world.trigger(Tell(PlayerMessage::MenusNotRead { problems }));
        return;
    }
    info!("the menus are read again");
    world.insert_resource(menus);
    world.insert_resource(huds);
    world.insert_resource(theme);
    read_pictures(world);
    draw_again(world);
    world.trigger(Tell(PlayerMessage::MenusRead));
}

/// Reads the pictures of the interface that are held again: one keeps its name when it is drawn over.
fn read_pictures(world: &World) {
    let (Some(server), Some(images)) = (
        world.get_resource::<AssetServer>(),
        world.get_resource::<Assets<Image>>(),
    ) else {
        return;
    };
    for id in images.ids() {
        let path = server.get_path(id).map(|path| path.clone_owned());
        if let Some(path) = path
            && path.path().to_string_lossy().contains(PICTURES)
        {
            server.reload(path);
        }
    }
}

#[cfg(test)]
mod tests;

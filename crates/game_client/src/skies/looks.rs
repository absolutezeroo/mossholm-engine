//! What the skies look like ([`SkyLooks`], `assets/skies/` of the packs, ADR 0080): read before the
//! first frame, and again on F3+A ([`DebugAction::Characters`]), on a task. When a file does not
//! hold, every sky stays as it was and the log says why.

use std::collections::BTreeMap;
use std::path::Path;

use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{IoTaskPool, Task};
use game_content::skies::looks::SkyLook;

use crate::content::load_sky_looks;
use crate::debug::DebugAction;
use crate::schedule::ClientSet;
use crate::screens::ContentDir;

/// What each sky of the installed packs looks like, by its name.
#[derive(Resource, Default, Debug)]
pub struct SkyLooks(pub BTreeMap<String, SkyLook>);

/// The files being read again.
#[derive(Resource, Default)]
struct Reading(Option<Task<anyhow::Result<BTreeMap<String, SkyLook>>>>);

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<SkyLooks>()
        .init_resource::<Reading>()
        .add_message::<DebugAction>()
        .add_systems(
            Update,
            (ask_again, take_again).chain().in_set(ClientSet::Controls),
        );
}

/// Gives the app the looks of the packs of `content`, before its first frame.
pub(crate) fn install(app: &mut App, content: &Path) {
    match load_sky_looks(content) {
        Ok(looks) => {
            app.insert_resource(SkyLooks(looks));
        }
        Err(error) => error!("the skies are drawn without their looks: {error:#}"),
    }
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
    reading.0 = Some(IoTaskPool::get().spawn(async move { load_sky_looks(&folder) }));
}

pub(super) fn take_again(mut reading: ResMut<'_, Reading>, mut looks: ResMut<'_, SkyLooks>) {
    let Some(read) = reading.0.as_mut().and_then(check_ready) else {
        return;
    };
    reading.0 = None;
    match read {
        Ok(read) => {
            info!("what the skies look like is read again");
            looks.0 = read;
        }
        Err(error) => {
            error!("the skies are not read again, they stay as they were: {error:#}");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    use bevy::tasks::TaskPool;

    use super::*;
    use crate::content::default_content_dir;

    fn read_again(content: PathBuf) -> SkyLooks {
        IoTaskPool::get_or_init(TaskPool::new);
        let old = BTreeMap::from([("a:old".to_owned(), SkyLook::default())]);
        let mut app = App::new();
        app.add_plugins(plugin)
            .insert_resource(SkyLooks(old))
            .insert_resource(ContentDir(content));
        app.world_mut().write_message(DebugAction::Characters);
        app.update();
        let started = Instant::now();
        while app.world().resource::<Reading>().0.is_some() {
            assert!(started.elapsed() < Duration::from_secs(20), "never read");
            std::thread::yield_now();
            app.update();
        }
        std::mem::take(&mut *app.world_mut().resource_mut::<SkyLooks>())
    }

    #[test]
    fn the_files_are_taken_as_they_are_now() {
        let looks = read_again(default_content_dir()).0;
        assert!(!looks.contains_key("a:old"));
        assert!(!looks.is_empty());
    }

    #[test]
    fn a_wrong_file_keeps_the_last_good_skies() {
        let dir = std::env::temp_dir().join(format!("game_client_skies_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let pack = dir.join("a");
        std::fs::create_dir_all(pack.join("assets/skies")).unwrap();
        let manifest = "(id: \"a\", version: \"0.1.0\", api_version: 1)";
        std::fs::write(pack.join("pack.ron"), manifest).unwrap();
        std::fs::write(pack.join("assets/skies/new.ron"), "(darkness: 2.0)").unwrap();
        let looks = read_again(dir.clone()).0;
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(looks.keys().collect::<Vec<_>>(), ["a:old"]);
    }
}

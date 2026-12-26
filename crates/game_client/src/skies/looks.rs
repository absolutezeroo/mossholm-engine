//! What the skies look like ([`SkyLooks`], `assets/skies/` of the packs, ADR 0080): read before the
//! first frame, then on a task when asked ([`ReadAgain`], F3+A) and when a world is entered, from its
//! packs alone ([`WorldPacks`]): what an installed pack adds to a sky is not seen in a world without
//! it. When a file does not hold, every sky stays as it was and the log says why.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{IoTaskPool, Task};

use crate::content::{DrawnLook, load_sky_looks};
use crate::schedule::ClientSet;
use crate::screens::ContentDir;

/// What each sky of the installed packs looks like, by its name.
#[derive(Resource, Default)]
pub struct SkyLooks(pub BTreeMap<String, DrawnLook>);

/// The packs of the world the player is in, installed here or not, as its server names them; `None`
/// before the first one: every installed pack.
#[derive(Resource, Clone, PartialEq, Eq, Default, Debug)]
pub struct WorldPacks(pub Option<BTreeSet<String>>);

/// Asks for the files to be read again.
#[derive(Message, Clone, Copy, Debug)]
pub struct ReadAgain;

/// The files being read again.
#[derive(Resource, Default)]
pub(crate) struct Reading(Option<Task<anyhow::Result<BTreeMap<String, DrawnLook>>>>);

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<SkyLooks>()
        .init_resource::<Reading>()
        .init_resource::<WorldPacks>()
        .add_message::<ReadAgain>()
        .add_systems(
            Update,
            (ask_again, take_again).chain().in_set(ClientSet::Controls),
        );
}

/// Gives the app the looks of the packs of `content`, before its first frame.
pub(crate) fn install(app: &mut App, content: &Path) {
    match load_sky_looks(content, None) {
        Ok(looks) => {
            app.insert_resource(SkyLooks(looks));
        }
        Err(error) => error!("the skies are drawn without their looks: {error:#}"),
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
        Some(IoTaskPool::get().spawn(async move { load_sky_looks(&folder, packs.as_ref()) }));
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
    use game_content::skies::looks::SkyLook;

    use super::*;
    use crate::content::default_content_dir;

    /// The skies read for the world of `packs`, or because the player asks.
    fn read_again(content: PathBuf, packs: Option<&[&str]>) -> SkyLooks {
        IoTaskPool::get_or_init(TaskPool::new);
        let old = BTreeMap::from([("a:old".to_owned(), DrawnLook::default())]);
        let mut app = App::new();
        app.add_plugins(plugin)
            .insert_resource(SkyLooks(old))
            .insert_resource(ContentDir(content));
        if let Some(packs) = packs {
            let packs = packs.iter().map(|&id| id.to_owned()).collect();
            app.insert_resource(WorldPacks(Some(packs)));
        } else {
            app.world_mut().write_message(ReadAgain);
        }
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
        let looks = read_again(default_content_dir(), None).0;
        assert!(!looks.contains_key("a:old"));
        assert!(!looks.is_empty());
    }

    /// A content folder of `packs`, each with one look.
    fn content(name: &str, packs: &[(&str, &str)]) -> PathBuf {
        let name = format!("game_client_skies_{name}_{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        for (id, look) in packs {
            let pack = dir.join(id);
            std::fs::create_dir_all(pack.join("assets/skies")).unwrap();
            let depends = if *id == "a" {
                ""
            } else {
                r#"(id: "a", version: "*")"#
            };
            let manifest =
                format!(r#"(id: "{id}", version: "0.1.0", api_version: 1, depends: [{depends}])"#);
            std::fs::write(pack.join("pack.ron"), manifest).unwrap();
            std::fs::write(pack.join("assets/skies/new.ron"), look).unwrap();
        }
        dir
    }

    #[test]
    fn a_wrong_file_keeps_the_last_good_skies() {
        let dir = content("wrong", &[("a", "(darkness: 2.0)")]);
        let looks = read_again(dir.clone(), None).0;
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(looks.keys().collect::<Vec<_>>(), ["a:old"]);
    }

    /// A pack the world does not play with shows nothing in it, and what is wrong in it harms
    /// nothing; one this client has not is left.
    #[test]
    fn a_world_is_drawn_by_its_packs_alone() {
        let added = "(extends: \"a:new\", horizon_degrees: 50.0)";
        let packs = [
            ("a", "(darkness: 0.1)"),
            ("b", added),
            ("c", "(darkness: 2.0)"),
        ];
        let dir = content("world", &packs);
        let horizon = |packs: &[&str]| {
            let looks = read_again(dir.clone(), Some(packs)).0;
            looks["a:new"].look.horizon_degrees
        };
        let alone = horizon(&["a", "elsewhere"]);
        assert_eq!(alone, SkyLook::default().horizon_degrees);
        assert_eq!(horizon(&["a", "b"]), 50.0);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

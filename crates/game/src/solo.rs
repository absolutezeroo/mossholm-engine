//! The Solo screen's adapter (step M0-6 of `reports/First game menu M0.md`, ADR 0028): the
//! client's menu asks ([`SoloRequest`]), this answers with the server's world store
//! (`game_server::world_store`) and the integrated server, and fills the client's
//! [`WorldList`]. The client never touches world files: it may not depend on the server crate
//! (ADR 0018).
//!
//! A Play opens the chosen world and never creates one (`WorldSettings::existing_only`): a
//! world deleted since the list was shown is refused, not made again. Its configuration
//! (`SoloWorld::config`, a few KiB of environment and optional files) is read on the main
//! thread, once per Play.
//!
//! The store's calls are blocking file I/O: each runs as a task on Bevy's `IoTaskPool`, never
//! on the main thread, **one at a time**, and a Play waits until none runs: the store tries
//! worlds' locks (`list`, `delete`), and a world starting while it does could find its lock
//! briefly taken and be refused as already open.
//!
//! The pictures of the worlds (`game_client::WorldPreviews`) are read apart, one at a time too: they
//! take no lock and open no world, so they never wait for the list nor a Play for them.

use std::collections::{BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{IoTaskPool, Task};
use game_client::{
    AppState, DamagedSummary, GameChoice, InstalledGames, MissingSummary, NewLandSummary,
    PlayerMessage, PreviewKey, PreviewPicture, PreviewStamp, Said, SoloRequest, Tell, WorldEntry,
    WorldList, WorldPreviews, WorldStatus, decode_preview,
};
use game_content::{blocks::PackChoice, missing::ConsentToken};
use game_server::ServerConfig;
use game_server::missing_content::{ContentStatus, content_status};
use game_server::new_land::new_land;
use game_server::spawn_repair::damaged_spawn;
use game_server::world_store;
use game_voxel::BlockRegistry;

use crate::contents::{Content, Contents};
use crate::integrated::{self, Consent};

/// What Solo needs, kept for the whole run.
#[derive(Resource)]
pub struct SoloWorld {
    /// The server's configuration, read again at each start: `ServerConfig` holds the netcode
    /// key and is not `Clone` (the integrated server never uses that key).
    pub config: Box<dyn Fn() -> anyhow::Result<ServerConfig> + Send + Sync>,
    /// The content folder, each world's own packs loaded from it (ADR 0072).
    pub contents: Contents,
    /// The worlds folder the store lists (the configuration's `worlds_dir`).
    pub worlds_dir: PathBuf,
}

/// The requests waiting, and the store call running.
#[derive(Resource, Default)]
struct StoreQueue {
    pending: VecDeque<SoloRequest>,
    task: Option<Task<StoreAnswer>>,
}

/// What a store task brings back: the list read after it, and what it did, or why it failed.
struct StoreAnswer {
    worlds: Result<Vec<WorldEntry>, String>,
    done: Result<Done, String>,
}

/// What a request that went well did, beyond the list read again.
#[derive(Default)]
struct Done {
    /// What the player is told.
    tells: Option<PlayerMessage>,
    /// The world made, to bring in sight.
    made: Option<String>,
}

/// The picture being read, and what it came to.
#[derive(Resource, Default)]
struct PreviewReading(Option<(PreviewKey, Task<Result<PreviewPicture, String>>)>);

pub fn plugin(app: &mut App) {
    // The client's menu plugin inits it too; a headless client has no menu.
    app.init_resource::<StoreQueue>()
        .init_resource::<WorldList>()
        .init_resource::<InstalledGames>()
        .init_resource::<WorldPreviews>()
        .init_resource::<PreviewReading>()
        .add_observer(queue_request)
        .add_systems(
            Update,
            (run_store, read_previews)
                .chain()
                .run_if(in_state(AppState::Title))
                .run_if(resource_exists::<SoloWorld>),
        );
}

/// Queues a request; a Refresh already waiting is not queued twice. The list is busy at
/// once (an observer runs before the frame's systems): the screen never offers an action on
/// a list a waiting request is about to change.
///
/// Asking for the list again forgets the last failure, here and not once the list is read: the screen asks for it as it comes
/// back from the form of a new world, whose failure may be told in between.
fn queue_request(
    request: On<'_, '_, SoloRequest>,
    mut queue: ResMut<'_, StoreQueue>,
    mut list: ResMut<'_, WorldList>,
) {
    let request = request.event().clone();
    // It neither reads nor changes the list.
    if matches!(request, SoloRequest::ShowFolder(_)) {
        return;
    }
    if request == SoloRequest::Refresh {
        if list.error.is_some() {
            list.error = None;
        }
        if queue.pending.contains(&request) {
            return;
        }
    }
    queue.pending.push_back(request);
    if !list.busy {
        list.busy = true;
    }
}

/// Collects a finished store task into the list, then starts the next request when none
/// runs. Exclusive: a Play starts the world on the client `World` (`integrated::play`).
fn run_store(world: &mut World) {
    let answer = world
        .resource_mut::<StoreQueue>()
        .task
        .as_mut()
        .and_then(check_ready);
    if let Some(answer) = answer {
        world.resource_mut::<StoreQueue>().task = None;
        let mut list = world.resource_mut::<WorldList>();
        match answer.worlds {
            Ok(worlds) => {
                list.worlds = worlds;
                list.loaded = true;
            }
            Err(error) => list.error = Some(error.clone()),
        }
        list.copying = false;
        match answer.done {
            Ok(done) => {
                list.made = done.made;
                if let Some(message) = done.tells {
                    world.trigger(Tell(message));
                }
            }
            Err(error) => {
                warn!("a request about the worlds failed: {error}");
                list.error = Some(error);
            }
        }
    }
    let idle = world.resource::<StoreQueue>().task.is_none();
    if idle && let Some(request) = world.resource_mut::<StoreQueue>().pending.pop_front() {
        let Some(solo) = world.get_resource::<SoloWorld>() else {
            return;
        };
        let (worlds_dir, contents) = (solo.worlds_dir.clone(), solo.contents.clone());
        let installed = world.resource::<InstalledGames>().clone();
        match request {
            SoloRequest::Play(id) => play(world, id, None),
            // The tokens came from this binary's own list: a bad one is refused by the server
            // like a stale one.
            SoloRequest::PlayRemovingMissing { id, token } => {
                let consent = ConsentToken::parse(&token).ok().map(Consent::RemoveMissing);
                play(world, id, consent);
            }
            SoloRequest::PlayRegeneratingSpawn { id, token } => {
                let consent = ConsentToken::parse(&token)
                    .ok()
                    .map(Consent::RegenerateSpawn);
                play(world, id, consent);
            }
            SoloRequest::PlayWithNewLand { id, token } => {
                let consent = ConsentToken::parse(&token).ok().map(Consent::AcceptNewLand);
                play(world, id, consent);
            }
            SoloRequest::Refresh => {
                spawn_task(world, move || {
                    world_store::remove_stale_copies(&worlds_dir);
                    let done = Ok(Done::default());
                    (done, listed(&worlds_dir, &contents, &installed))
                });
            }
            SoloRequest::Create {
                name,
                seed,
                allow_cheats,
                mode,
                on_death,
                game,
                packs,
            } => {
                world.resource_mut::<WorldList>().error = None;
                spawn_task(world, move || {
                    let choice = PackChoice {
                        game,
                        add_ons: packs.into_iter().collect(),
                    };
                    let done = match contents.of(&choice) {
                        Ok(content) => world_store::create(&world_store::NewWorld {
                            worlds_dir: &worlds_dir,
                            name: &name,
                            seed,
                            allow_cheats,
                            on_death,
                            mode,
                            registry: &content.0,
                            pack: &content.1,
                        })
                        .map(|_| Done::default())
                        .map_err(|error| format!("{error}")),
                        Err(error) => Err(format!("{error:#}")),
                    };
                    (done, listed(&worlds_dir, &contents, &installed))
                });
            }
            SoloRequest::Delete(id) => {
                let mut list = world.resource_mut::<WorldList>();
                list.error = None;
                let deleted = list.worlds.iter().find(|world| world.id == id);
                let name = deleted.map_or_else(|| id.clone(), |world| world.name.clone());
                spawn_task(world, move || {
                    let done = world_store::delete(&worlds_dir, &id)
                        .map(|()| Done {
                            tells: Some(PlayerMessage::WorldDeleted { name }),
                            made: None,
                        })
                        .map_err(|error| format!("{error}"));
                    (done, listed(&worlds_dir, &contents, &installed))
                });
            }
            SoloRequest::Rename { id, name } => {
                world.resource_mut::<WorldList>().error = None;
                spawn_task(world, move || {
                    let done = world_store::rename(&worlds_dir, &id, &name)
                        .map(|()| Done::default())
                        .map_err(|error| format!("{error}"));
                    (done, listed(&worlds_dir, &contents, &installed))
                });
            }
            SoloRequest::Copy(id) => {
                let mut list = world.resource_mut::<WorldList>();
                list.error = None;
                list.copying = true;
                spawn_task(world, move || {
                    let done = world_store::copy(&worlds_dir, &id)
                        .map(|copied| Done {
                            tells: Some(PlayerMessage::WorldCopied { name: copied.name }),
                            made: Some(copied.id),
                        })
                        .map_err(|error| format!("{error}"));
                    (done, listed(&worlds_dir, &contents, &installed))
                });
            }
            // Asked of `folder`, never queued.
            SoloRequest::ShowFolder(_) => {}
        }
    }
    // Written only when it changes: the screen rebuilds its rows on every change.
    let queue = world.resource::<StoreQueue>();
    let busy = queue.task.is_some() || !queue.pending.is_empty();
    let mut list = world.resource_mut::<WorldList>();
    if list.busy != busy {
        list.busy = busy;
    }
}

/// Gives back the picture that was read, then reads the next one wanted.
fn read_previews(
    solo: Res<'_, SoloWorld>,
    mut reading: ResMut<'_, PreviewReading>,
    mut previews: ResMut<'_, WorldPreviews>,
) {
    if let Some((key, task)) = &mut reading.0 {
        let Some(picture) = check_ready(task) else {
            return;
        };
        previews.answer(key.clone(), picture);
        reading.0 = None;
    }
    if previews.wants()
        && let Some(key) = previews.take_wanted()
    {
        let (worlds_dir, wanted) = (solo.worlds_dir.clone(), key.clone());
        let task = IoTaskPool::get().spawn(async move { read_picture(&worlds_dir, &wanted) });
        reading.0 = Some((key, task));
    }
}

/// The picture `key` of a world of `worlds_dir`, read and judged; the reason names no path.
fn read_picture(worlds_dir: &Path, key: &PreviewKey) -> Result<PreviewPicture, String> {
    let listed = world_store::PreviewStamp {
        modified: key.stamp.modified,
        bytes: key.stamp.bytes,
    };
    let bytes = world_store::read_preview(worlds_dir, &key.id, listed)
        .map_err(|error| error.to_string())?;
    decode_preview(&bytes)
}

/// Plays the world `id`, with what the player agreed to for it.
fn play(world: &mut World, id: String, consent: Option<Consent>) {
    let Some(solo) = world.get_resource::<SoloWorld>() else {
        return;
    };
    let config = (solo.config)().map(|mut config| {
        config.choose_world(id);
        config
    });
    let contents = solo.contents.clone();
    integrated::play(world, config, contents, consent);
}

fn spawn_task(
    world: &mut World,
    call: impl FnOnce() -> (Result<Done, String>, Result<Vec<WorldEntry>, String>) + Send + 'static,
) {
    let task = IoTaskPool::get().spawn(async move {
        let (done, worlds) = call();
        StoreAnswer { worlds, done }
    });
    world.resource_mut::<StoreQueue>().task = Some(task);
}

/// The store's list as the client shows it, each world looked at with its own packs (ADR 0072): one
/// whose game or packs do not load is listed unreadable with the reason, its content never
/// looked at (against another game's blocks every block of its own would read as missing, ADR
/// 0039).
fn listed(
    worlds_dir: &Path,
    contents: &Contents,
    installed: &InstalledGames,
) -> Result<Vec<WorldEntry>, String> {
    let worlds = world_store::list(worlds_dir).map_err(|error| format!("{error}"))?;
    Ok(worlds
        .into_iter()
        .map(|world| {
            let choice = PackChoice {
                game: world.game_pack,
                add_ons: world.packs,
            };
            let (status, content) = match world.status {
                // A world ready to open: what its content needs, read-only.
                world_store::WorldStatus::Ready => {
                    content_of(&worlds_dir.join(&world.id), &choice, contents)
                }
                world_store::WorldStatus::Locked => (WorldStatus::Locked, None),
                world_store::WorldStatus::Unreadable(reason) => {
                    (WorldStatus::Unreadable(reason.into()), None)
                }
                world_store::WorldStatus::PartlyDeleted => (WorldStatus::PartlyDeleted, None),
            };
            // By the ids of today once loaded: a pack may have been renamed since.
            let packs = match &content {
                Some(content) => titles(
                    Some(content.1.pack.as_str()),
                    &content.1.packs.add_ons,
                    &installed.0,
                ),
                None => titles(choice.game.as_deref(), &choice.add_ons, &installed.0),
            };
            // One made before there were modes is in the one its rules were those of.
            let mode = match (&content, world.mode) {
                (Some(content), Some(mode)) => Some(content.1.packs.former.renamed(&mode)),
                (Some(content), None) => {
                    let modes = &content.1.content.modes;
                    (modes.of_unnamed_world(world.allow_cheats))
                        .and_then(|number| modes.get(number))
                        .map(|(name, _)| name.to_owned())
                }
                (None, mode) => mode,
            };
            WorldEntry {
                mode,
                packs,
                status,
                id: world.id,
                name: world.name,
                last_played: world.last_played,
                allow_cheats: world.allow_cheats,
                cheats_used: world.cheats_used,
                preview: world.preview.map(|stamp| PreviewStamp {
                    modified: stamp.modified,
                    bytes: stamp.bytes,
                }),
            }
        })
        .collect())
}

/// What tells this world from the others: its game when several are installed, then its packs, by
/// title (the id of one that is not installed).
fn titles(game: Option<&str>, add_ons: &BTreeSet<String>, games: &[GameChoice]) -> Vec<String> {
    let game = games
        .iter()
        .find(|installed| games.len() > 1 && Some(installed.id.as_str()) == game)
        .map(|game| game.title.clone());
    let packs = add_ons.iter().map(|id| {
        games
            .iter()
            .flat_map(|game| &game.add_ons)
            .find(|pack| pack.id == *id)
            .map_or_else(|| id.clone(), |pack| pack.title.clone())
    });
    game.into_iter().chain(packs).collect()
}

/// What the world in `dir`, playing with `choice`, needs before it opens, and the content it was
/// judged by when its packs load.
fn content_of(
    dir: &Path,
    choice: &PackChoice,
    contents: &Contents,
) -> (WorldStatus, Option<Arc<Content>>) {
    match contents.of(choice) {
        Ok(content) => (needs_of(dir, &content.0), Some(content)),
        Err(error) => {
            let game = choice.game.as_deref().unwrap_or_default();
            let reason = Said::with(
                "mossholm.solo.packs_not_loaded",
                &[&game, &format!("{error:#}")],
            );
            (WorldStatus::Unreadable(reason), None)
        }
    }
}

/// What the world in `dir` needs before it opens with `registry`'s blocks (ADR 0037).
fn needs_of(dir: &Path, registry: &BlockRegistry) -> WorldStatus {
    match content_status(dir, registry) {
        Ok(ContentStatus::Complete) => land_status(dir),
        Ok(ContentStatus::Missing { missing, token }) => {
            WorldStatus::MissingContent(MissingSummary {
                packs: missing
                    .packs()
                    .into_iter()
                    .map(|(pack, blocks)| (pack.to_owned(), blocks))
                    .collect(),
                blocks: missing
                    .block_names()
                    .into_iter()
                    .map(str::to_owned)
                    .collect(),
                token: token.to_string(),
            })
        }
        Ok(ContentStatus::RemovalInterrupted) => WorldStatus::RemovalInterrupted,
        Err(error) => WorldStatus::Unreadable(format!("{error}").into()),
    }
}

/// The status of a world whose content is complete: its land may be another version of the
/// generator's, to agree to before anything else of it is asked.
fn land_status(dir: &Path) -> WorldStatus {
    match new_land(dir) {
        Ok(None) => spawn_status(dir),
        Ok(Some(land)) => WorldStatus::NewLand(NewLandSummary {
            token: land.token.to_string(),
        }),
        Err(error) => WorldStatus::Unreadable(format!("{error}").into()),
    }
}

/// The status of a world whose content is complete and its land this build's: ready, unless its last start stopped at
/// chunks around its spawn point it could not read.
fn spawn_status(dir: &Path) -> WorldStatus {
    match damaged_spawn(dir) {
        Ok(None) => WorldStatus::Ready,
        Ok(Some(damaged)) => WorldStatus::DamagedSpawn(DamagedSummary {
            chunks: damaged.chunks,
            token: damaged.token.to_string(),
        }),
        Err(error) => WorldStatus::Unreadable(format!("{error}").into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_client::texts::Texts;

    fn shipped() -> Contents {
        Contents::new(PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../content"
        )))
    }

    /// A world started before whose database is gone is listed unreadable with what to do, so
    /// it is never played. Failed before: it was listed as any other, and playing it
    /// made a new, empty database.
    #[test]
    fn a_world_whose_database_is_gone_is_listed_with_what_to_do() {
        let dir = std::env::temp_dir().join(format!("voxel-solo-lost-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let contents = shipped();
        let content = contents.of(&PackChoice::default()).unwrap();
        let (registry, pack) = &*content;
        let id = world_store::create(&world_store::NewWorld {
            worlds_dir: &dir,
            name: "Lost",
            seed: Some(1),
            allow_cheats: false,
            on_death: None,
            mode: None,
            registry,
            pack,
        })
        .unwrap();
        let never_started = listed(&dir, &contents, &InstalledGames::default());
        std::fs::write(dir.join(id).join(game_server::STARTED_FILE), b"").unwrap();
        let started = listed(&dir, &contents, &InstalledGames::default());
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(never_started.unwrap()[0].status, WorldStatus::Ready);
        let started = started.unwrap();
        let WorldStatus::Unreadable(reason) = &started[0].status else {
            panic!("{:?}", started[0].status);
        };
        let reason = reason.word(&Texts::default());
        assert!(reason.contains("world.sqlite is missing"), "{reason}");
    }

    /// ADR 0039 (review): a world made with another game is listed unreadable with
    /// the reason, its content never scanned against this game's blocks (which would offer to
    /// back up and remove all of them); a world of the loaded game is ready.
    #[test]
    fn a_world_of_another_game_is_listed_with_the_reason() {
        let dir =
            std::env::temp_dir().join(format!("voxel-solo-other-game-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let contents = shipped();
        let content = contents.of(&PackChoice::default()).unwrap();
        let (registry, pack) = &*content;
        for name in ["Ours", "Theirs"] {
            world_store::create(&world_store::NewWorld {
                worlds_dir: &dir,
                name,
                seed: Some(1),
                allow_cheats: false,
                on_death: None,
                mode: None,
                registry,
                pack,
            })
            .unwrap();
        }
        let theirs = dir.join("theirs").join(game_server::WORLD_FILE);
        let text = std::fs::read_to_string(&theirs).unwrap();
        let game_line = format!("game_pack: \"{}\"", pack.pack);
        assert!(text.contains(&game_line), "{text}");
        std::fs::write(&theirs, text.replace(&game_line, "game_pack: \"creative\"")).unwrap();
        let worlds = listed(&dir, &contents, &InstalledGames::default());
        std::fs::remove_dir_all(&dir).unwrap();
        let worlds = worlds.unwrap();
        let status = |id: &str| &worlds.iter().find(|w| w.id == id).unwrap().status;
        assert_eq!(status("ours"), &WorldStatus::Ready);
        let WorldStatus::Unreadable(reason) = status("theirs") else {
            panic!("{:?}", status("theirs"));
        };
        let reason = reason.word(&Texts::default());
        assert!(reason.contains("made with `creative`"), "{reason}");
    }
}

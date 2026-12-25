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

use std::collections::VecDeque;
use std::path::PathBuf;

use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{IoTaskPool, Task};
use game_client::{
    AppState, DamagedSummary, MissingSummary, SoloRequest, WorldEntry, WorldList, WorldStatus,
};
use game_content::ConsentToken;
use game_server::ServerConfig;
use game_server::missing_content::{ContentStatus, content_status};
use game_server::spawn_repair::damaged_spawn;
use game_server::world_store;

use crate::integrated::{self, Consent, Content};

/// What Solo needs, kept for the whole run.
#[derive(Resource)]
pub struct SoloWorld {
    /// The server's configuration, read again at each start: `ServerConfig` holds the netcode
    /// key and is not `Clone` (the integrated server never uses that key).
    pub config: Box<dyn Fn() -> anyhow::Result<ServerConfig> + Send + Sync>,
    /// The content, read once but for the bodies: each Play reads them again, so an author tries a
    /// value without starting the game again.
    pub content: Content,
    /// The worlds folder the store lists (the configuration's `worlds_dir`).
    pub worlds_dir: PathBuf,
}

/// The requests waiting, and the store call running.
#[derive(Resource, Default)]
struct StoreQueue {
    pending: VecDeque<SoloRequest>,
    task: Option<Task<StoreAnswer>>,
}

/// What a store task brings back: the list read after it, and why it failed if it did.
struct StoreAnswer {
    worlds: Result<Vec<WorldEntry>, String>,
    error: Option<String>,
}

pub fn plugin(app: &mut App) {
    // The client's menu plugin inits it too; a headless client has no menu.
    app.init_resource::<StoreQueue>()
        .init_resource::<WorldList>()
        .add_observer(queue_request)
        .add_systems(
            Update,
            run_store
                .run_if(in_state(AppState::Title))
                .run_if(resource_exists::<SoloWorld>),
        );
}

/// Queues a request; a Refresh already waiting is not queued twice. The list is busy at
/// once (an observer runs before the frame's systems): the screen never offers an action on
/// a list a waiting request is about to change.
fn queue_request(
    request: On<'_, '_, SoloRequest>,
    mut queue: ResMut<'_, StoreQueue>,
    mut list: ResMut<'_, WorldList>,
) {
    let request = request.event().clone();
    if request == SoloRequest::Refresh && queue.pending.contains(&request) {
        return;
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
        if answer.error.is_some() {
            list.error = answer.error;
        }
    }
    let idle = world.resource::<StoreQueue>().task.is_none();
    if idle && let Some(request) = world.resource_mut::<StoreQueue>().pending.pop_front() {
        let Some(solo) = world.get_resource::<SoloWorld>() else {
            return;
        };
        let worlds_dir = solo.worlds_dir.clone();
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
            SoloRequest::Refresh => {
                let (registry, game) = (solo.content.0.clone(), solo.content.1.pack.clone());
                world.resource_mut::<WorldList>().error = None;
                spawn_task(world, move || (None, listed(&worlds_dir, &registry, &game)));
            }
            SoloRequest::Create {
                name,
                seed,
                allow_cheats,
            } => {
                let (registry, pack) = solo.content.clone();
                world.resource_mut::<WorldList>().error = None;
                spawn_task(world, move || {
                    let created = world_store::create(&world_store::NewWorld {
                        worlds_dir: &worlds_dir,
                        name: &name,
                        seed,
                        allow_cheats,
                        registry: &registry,
                        pack: &pack,
                    });
                    let error = created.err().map(|error| format!("{error}"));
                    (error, listed(&worlds_dir, &registry, &pack.pack))
                });
            }
            SoloRequest::Delete(id) => {
                let (registry, game) = (solo.content.0.clone(), solo.content.1.pack.clone());
                world.resource_mut::<WorldList>().error = None;
                spawn_task(world, move || {
                    let error = world_store::delete(&worlds_dir, &id)
                        .err()
                        .map(|error| format!("{error}"));
                    (error, listed(&worlds_dir, &registry, &game))
                });
            }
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

/// Plays the world `id`, with what the player agreed to for it.
fn play(world: &mut World, id: String, consent: Option<Consent>) {
    let Some(solo) = world.get_resource::<SoloWorld>() else {
        return;
    };
    let (registry, mut pack) = solo.content.clone();
    let config = (solo.config)().and_then(|mut config| {
        config.choose_world(id);
        // The bodies alone (ADR 0055): nothing the client read at start depends on them, while it
        // drew the blocks' looks for the blocks it had then.
        let (_, fresh) =
            game_server::load_content(&config.content_dir.value, Some(pack.pack.as_str()))?;
        pack.bodies = fresh.bodies;
        Ok(config)
    });
    integrated::play(world, config, (registry, pack), consent);
}

fn spawn_task(
    world: &mut World,
    call: impl FnOnce() -> (Option<String>, Result<Vec<WorldEntry>, String>) + Send + 'static,
) {
    let task = IoTaskPool::get().spawn(async move {
        let (error, worlds) = call();
        StoreAnswer { worlds, error }
    });
    world.resource_mut::<StoreQueue>().task = Some(task);
}

/// The store's list as the client shows it. A world of another game than `game` (the one this
/// binary loaded) is listed unreadable with the reason, its content never looked at: against
/// this game's blocks every block of its own would read as missing (ADR 0039).
fn listed(
    worlds_dir: &std::path::Path,
    content: &game_voxel::BlockRegistry,
    game: &str,
) -> Result<Vec<WorldEntry>, String> {
    let worlds = world_store::list(worlds_dir).map_err(|error| format!("{error}"))?;
    Ok(worlds
        .into_iter()
        .map(|world| WorldEntry {
            status: match world.status {
                world_store::WorldStatus::Ready
                    if world
                        .game_pack
                        .as_deref()
                        .is_some_and(|world| world != game) =>
                {
                    WorldStatus::Unreadable(
                        game_server::world::Mismatch::GamePack {
                            world: world.game_pack.clone().unwrap_or_default(),
                            loaded: game.to_owned(),
                        }
                        .to_string(),
                    )
                }
                // A world ready to open: what its content needs (ADR 0037), read-only.
                world_store::WorldStatus::Ready => {
                    match content_status(&worlds_dir.join(&world.id), content) {
                        Ok(ContentStatus::Complete) => spawn_status(&worlds_dir.join(&world.id)),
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
                        Err(error) => WorldStatus::Unreadable(format!("{error}")),
                    }
                }
                world_store::WorldStatus::Locked => WorldStatus::Locked,
                world_store::WorldStatus::Unreadable(reason) => WorldStatus::Unreadable(reason),
                world_store::WorldStatus::PartlyDeleted => WorldStatus::PartlyDeleted,
            },
            id: world.id,
            name: world.name,
            last_played: world.last_played,
            allow_cheats: world.allow_cheats,
            cheats_used: world.cheats_used,
        })
        .collect())
}

/// The status of a world whose content is complete: ready, unless its last start stopped at
/// chunks around its spawn point it could not read.
fn spawn_status(dir: &std::path::Path) -> WorldStatus {
    match damaged_spawn(dir) {
        Ok(None) => WorldStatus::Ready,
        Ok(Some(damaged)) => WorldStatus::DamagedSpawn(DamagedSummary {
            chunks: damaged.chunks,
            token: damaged.token.to_string(),
        }),
        Err(error) => WorldStatus::Unreadable(format!("{error}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A world started before whose database is gone is listed unreadable with what to do, so
    /// it is never played. Failed before (audit A09): it was listed as any other, and playing it
    /// made a new, empty database.
    #[test]
    fn a_world_whose_database_is_gone_is_listed_with_what_to_do() {
        let dir = std::env::temp_dir().join(format!("voxel-solo-lost-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (registry, pack) = game_server::load_content(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content")),
            None,
        )
        .unwrap();
        let id = world_store::create(&world_store::NewWorld {
            worlds_dir: &dir,
            name: "Lost",
            seed: Some(1),
            allow_cheats: false,
            registry: &registry,
            pack: &pack,
        })
        .unwrap();
        let never_started = listed(&dir, &registry, &pack.pack);
        std::fs::write(dir.join(id).join(game_server::world::STARTED_FILE), b"").unwrap();
        let started = listed(&dir, &registry, &pack.pack);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(never_started.unwrap()[0].status, WorldStatus::Ready);
        let started = started.unwrap();
        let WorldStatus::Unreadable(reason) = &started[0].status else {
            panic!("{:?}", started[0].status);
        };
        assert!(reason.contains("world.sqlite is missing"), "{reason}");
    }

    /// ADR 0039 step E2c (review): a world made with another game is listed unreadable with
    /// the reason, its content never scanned against this game's blocks (which would offer to
    /// back up and remove all of them); a world of the loaded game is ready.
    #[test]
    fn a_world_of_another_game_is_listed_with_the_reason() {
        let dir =
            std::env::temp_dir().join(format!("voxel-solo-other-game-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (registry, pack) = game_server::load_content(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content")),
            None,
        )
        .unwrap();
        for name in ["Ours", "Theirs"] {
            world_store::create(&world_store::NewWorld {
                worlds_dir: &dir,
                name,
                seed: Some(1),
                allow_cheats: false,
                registry: &registry,
                pack: &pack,
            })
            .unwrap();
        }
        let theirs = dir.join("theirs").join(game_server::world::WORLD_FILE);
        let text = std::fs::read_to_string(&theirs).unwrap();
        let game_line = format!("game_pack: \"{}\"", pack.pack);
        assert!(text.contains(&game_line), "{text}");
        std::fs::write(&theirs, text.replace(&game_line, "game_pack: \"creative\"")).unwrap();
        let worlds = listed(&dir, &registry, &pack.pack);
        std::fs::remove_dir_all(&dir).unwrap();
        let worlds = worlds.unwrap();
        let status = |id: &str| &worlds.iter().find(|w| w.id == id).unwrap().status;
        assert_eq!(status("ours"), &WorldStatus::Ready);
        let WorldStatus::Unreadable(reason) = status("theirs") else {
            panic!("{:?}", status("theirs"));
        };
        assert!(reason.contains("made with `creative`"), "{reason}");
    }
}

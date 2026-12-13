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
use game_client::{AppState, SoloRequest, WorldEntry, WorldList, WorldStatus};
use game_server::ServerConfig;
use game_server::world_store;

use crate::integrated::{self, Content};

/// What Solo needs, kept for the whole run.
#[derive(Resource)]
pub struct SoloWorld {
    /// The server's configuration, read again at each start: `ServerConfig` holds the netcode
    /// key and is not `Clone` (the integrated server never uses that key).
    pub config: Box<dyn Fn() -> anyhow::Result<ServerConfig> + Send + Sync>,
    /// The content, read once.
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
            SoloRequest::Play(id) => {
                let config = (solo.config)().map(|mut config| {
                    config.choose_world(id);
                    config
                });
                let content = solo.content.clone();
                integrated::play(world, config, content);
            }
            SoloRequest::Refresh => {
                world.resource_mut::<WorldList>().error = None;
                spawn_task(world, move || (None, listed(&worlds_dir)));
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
                    (error, listed(&worlds_dir))
                });
            }
            SoloRequest::Delete(id) => {
                world.resource_mut::<WorldList>().error = None;
                spawn_task(world, move || {
                    let error = world_store::delete(&worlds_dir, &id)
                        .err()
                        .map(|error| format!("{error}"));
                    (error, listed(&worlds_dir))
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

/// The store's list as the client shows it.
fn listed(worlds_dir: &std::path::Path) -> Result<Vec<WorldEntry>, String> {
    let worlds = world_store::list(worlds_dir).map_err(|error| format!("{error}"))?;
    Ok(worlds
        .into_iter()
        .map(|world| WorldEntry {
            id: world.id,
            name: world.name,
            last_played: world.last_played,
            allow_cheats: world.allow_cheats,
            cheats_used: world.cheats_used,
            status: match world.status {
                world_store::WorldStatus::Ready => WorldStatus::Ready,
                world_store::WorldStatus::Locked => WorldStatus::Locked,
                world_store::WorldStatus::Unreadable(reason) => WorldStatus::Unreadable(reason),
                world_store::WorldStatus::PartlyDeleted => WorldStatus::PartlyDeleted,
            },
        })
        .collect())
}

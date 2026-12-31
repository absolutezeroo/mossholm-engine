//! A script whose instance is lost is loaded again (ADR 0104), on the I/O pool as a reload is: compiling one is
//! never done in a tick (INV-09). One at a time, so that a pack that fails at will never holds more than one of the
//! pool's threads.

use std::sync::{Mutex, PoisonError};

use bevy::log::info;
use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{IoTaskPool, Task};
use game_script::{Back, LoadedAgain};

use super::Scripts;
use super::log::say_stopped;
use super::tell::Lines;
use super::world::Looked;

/// The one being loaded. Behind a `Mutex` as a [`Reload`](super::reload::Reload)'s, only so that the resource may be
/// shared.
#[derive(Resource, Default)]
pub(super) struct Loading(Option<Task<Mutex<LoadedAgain<Looked>>>>);

/// Takes the script that is ready, then begins with the next one.
pub(super) fn load_again(
    scripts: ResMut<'_, Scripts>,
    mut loading: ResMut<'_, Loading>,
    mut lines: ResMut<'_, Lines>,
) {
    let loading = &mut loading.bypass_change_detection().0;
    let mut host = scripts.0.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(task) = loading {
        let Some(done) = check_ready(task) else {
            return;
        };
        *loading = None;
        let done = done.into_inner().unwrap_or_else(PoisonError::into_inner);
        let name = done.name().to_owned();
        match host.loaded_again(done) {
            Back::Loaded => info!(script = %name, "script loaded again"),
            Back::Stopped(failure) => say_stopped(&failure, &mut lines),
            // Said by what came in between.
            Back::Left => {}
        }
    }
    if let Some(script) = host.to_load_again() {
        *loading = Some(IoTaskPool::get().spawn(async move { Mutex::new(script.run()) }));
    }
}

//! The server thread's handle, shared by the client app and `main`: whoever comes first joins it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use bevy::log::error;
use bevy::prelude::Resource;

/// The server thread, shared by its entity in the client app and by `main` (ADR 0028: `main`
/// keeps a slot to stop a server still running when the window closes, whatever the runner
/// does with the app). Joined once, by whoever comes first. Its error is kept for `main` only
/// when no title can show it any more (the window closed): a failure the player was told of, and
/// played on after, is not the game's.
#[derive(Clone)]
pub struct ServerSlot(pub(super) Arc<SlotInner>);

pub(super) struct SlotInner {
    pub(super) stop: Arc<AtomicBool>,
    pub(super) state: Mutex<SlotState>,
}

#[derive(Default)]
pub(super) struct SlotState {
    /// `None` once joined.
    pub(super) thread: Option<JoinHandle<anyhow::Result<()>>>,
    pub(super) error: Option<anyhow::Error>,
}

impl ServerSlot {
    fn state(&self) -> std::sync::MutexGuard<'_, SlotState> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Asks the thread to stop: a server still opening or generating its world finishes that
    /// first, then stops at its first frame; it saves and closes the world whatever happened.
    pub(super) fn request_stop(&self) {
        self.0.stop.store(true, Ordering::Relaxed);
    }

    /// Whether the thread ended (or was joined): joining it then does not wait.
    pub(super) fn is_finished(&self) -> bool {
        self.state()
            .thread
            .as_ref()
            .is_none_or(JoinHandle::is_finished)
    }

    /// Raises the stop flag and joins the thread, once; its error, logged, if it failed.
    pub(super) fn join(&self) -> Option<anyhow::Error> {
        self.request_stop();
        let mut state = self.state();
        let error = match state.thread.take().map(JoinHandle::join)? {
            Ok(Ok(())) => return None,
            Ok(Err(error)) => error,
            Err(_) => anyhow::anyhow!("the integrated server thread panicked"),
        };
        error!("integrated server: {error:#}");
        Some(error)
    }

    /// [`join`](Self::join) when no title will show the error: kept for `main`.
    pub(super) fn join_untold(&self) {
        if let Some(error) = self.join() {
            self.state().error = Some(error);
        }
    }

    /// For `main` once the client app returned: stops and joins the thread if nothing did
    /// (the world is then saved, closed and unlocked), and returns the error no title showed.
    pub fn finish(&self) -> anyhow::Result<()> {
        self.join_untold();
        self.state().error.take().map_or(Ok(()), Err)
    }
}

/// Every server thread started in this process, for `main` once the client app returned
/// (ADR 0028: `main` keeps a slot to stop a server still running when the window closes).
#[derive(Resource, Clone, Default)]
pub struct ServerSlots(pub(super) Arc<Mutex<Vec<ServerSlot>>>);

impl ServerSlots {
    /// Stops and joins every thread nothing collected, and returns the first error no title
    /// showed.
    pub fn finish(&self) -> anyhow::Result<()> {
        let slots = std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner));
        slots
            .iter()
            .map(ServerSlot::finish)
            .fold(Ok(()), anyhow::Result::and)
    }
}

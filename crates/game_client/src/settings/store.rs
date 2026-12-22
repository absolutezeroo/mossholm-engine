//! [`SettingsStore`]: `client.ron` while the game runs (ADR 0048, options menu stage O-1).
//!
//! The start-up reads the file once (`disk.rs`); the store keeps what the game needs to write
//! it again: the file's own values (the layer: a value the environment forces is never in it),
//! where it is, and whether it may be written at all (an unreadable path, a read-only file and
//! a file written by a newer game never are). A setting changed in game updates the layer and
//! asks the [`SettingsWriter`] to save the whole file, off the main thread; the first save of a
//! session that replaces an existing file keeps it as `client.ron.bak` (once a session, so the
//! backup stays the player's last good file, whatever the game writes later). The game exits
//! with its last change saved: [`flush_on_exit`] waits for the writer (at most
//! [`EXIT_FLUSH_TIMEOUT`]), and dropping the writer writes what is pending.
//!
//! Saved today: the view distance (the F3+F/N chords), unless an environment variable forces
//! it. The options menu's setter (stage O-2) saves every setting through [`SettingsStore`].

use std::path::PathBuf;
use std::time::Duration;

use bevy::prelude::*;

use super::layer::{ClientSettingsLayer, write_file};
use super::view::ViewDistance;
use super::writer::{SettingsWriter, WriteFn};
use crate::schedule::ClientSet;

/// How long the last frame waits for the settings to be written when the game exits. Not a
/// player setting: a write lasts milliseconds; past it the writer's drop still finishes it.
pub(crate) const EXIT_FLUSH_TIMEOUT: Duration = Duration::from_secs(2);

/// Where the start-up found `client.ron`, and whether the game may write it (`disk.rs`).
#[derive(Clone, Debug)]
pub(crate) struct StoreInfo {
    pub path: PathBuf,
    /// `None` when the game may write the file, else why not (shown, never retried).
    pub read_only: Option<String>,
    /// The file exists after the start-up (it was there, or the start-up wrote it).
    pub exists: bool,
    /// The start-up already kept the previous file as `.bak` (a repaired file).
    pub backed_up: bool,
}

/// `client.ron` while the game runs: its values, its guards, its writer and the outcome of the
/// last save. Inserted only when the settings came from a file (`ClientSettings::insert_into`):
/// tests and tools without one save nothing.
#[derive(Resource)]
pub struct SettingsStore {
    info: StoreInfo,
    /// The file's own values, as the game would write them.
    layer: ClientSettingsLayer,
    /// The view distance is forced by an environment variable: its changes are never saved.
    view_distance_forced: bool,
    write: WriteFn,
    /// Started at the first save (no thread for a session that changes nothing).
    writer: Option<SettingsWriter>,
    /// A save that asked for the backup is in flight or done.
    backup_asked: bool,
    status: SaveStatus,
}

/// The outcome of the saves, for the options menu (stage O-4) and the log.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SaveStatus {
    /// Saves written since start-up.
    pub saved: u64,
    /// Why the last save failed; `None` once one succeeds again.
    pub error: Option<String>,
}

impl SettingsStore {
    pub(crate) fn new(
        info: StoreInfo,
        layer: ClientSettingsLayer,
        view_distance_forced: bool,
        write: WriteFn,
    ) -> Self {
        Self {
            backup_asked: info.backed_up,
            info,
            layer,
            view_distance_forced,
            write,
            writer: None,
            status: SaveStatus::default(),
        }
    }

    /// The outcome of the saves so far.
    pub fn status(&self) -> &SaveStatus {
        &self.status
    }

    /// Why the game may not write the file, if so.
    pub fn read_only(&self) -> Option<&str> {
        self.info.read_only.as_deref()
    }

    /// Records the view distance the player chose and saves it; nothing when the environment
    /// forces it or the file already holds it.
    pub fn set_view_distance(&mut self, view: ViewDistance) {
        if self.view_distance_forced || self.layer.view_distance == Some(view.chunks()) {
            return;
        }
        self.layer.view_distance = Some(view.chunks());
        self.save();
    }

    /// Asks the writer to write the whole file from the layer. Nothing when the file may not
    /// be written; a failure to start the writer or to format the file is the status' error.
    fn save(&mut self) {
        if self.info.read_only.is_some() {
            return;
        }
        let text = match write_file(&self.layer) {
            Ok(text) => text,
            Err(errors) => {
                self.fail(format!("cannot format the settings: {errors}"));
                return;
            }
        };
        if self.writer.is_none() {
            match SettingsWriter::start(self.info.path.clone(), self.write.clone()) {
                Ok(writer) => self.writer = Some(writer),
                Err(error) => {
                    self.fail(format!("cannot start the settings writer: {error}"));
                    return;
                }
            }
        }
        // The first save replacing an existing file keeps it; never twice a session.
        let backup = self.info.exists && !self.backup_asked;
        self.backup_asked |= backup;
        if let Some(writer) = &mut self.writer {
            writer.request(text, backup);
        }
    }

    /// Takes the writer's outcomes into the status (one `warn` when saves start failing, one
    /// `info` when they work again).
    fn collect(&mut self) {
        let Some(writer) = &self.writer else {
            return;
        };
        for outcome in writer.outcomes() {
            match outcome.error {
                None => {
                    self.info.exists = true;
                    self.status.saved += 1;
                    if self.status.error.take().is_some() {
                        info!(
                            "client settings saved to {} again",
                            self.info.path.display()
                        );
                    }
                }
                Some(error) => {
                    // A failed backup is asked for again by the next save.
                    if outcome.backup {
                        self.backup_asked = false;
                    }
                    self.fail(error);
                }
            }
        }
    }

    fn fail(&mut self, error: String) {
        if self.status.error.is_none() {
            warn!(
                "cannot save the client settings to {}: {error}",
                self.info.path.display()
            );
        }
        self.status.error = Some(error);
    }

    /// Waits for the pending save, at most `timeout`; `true` when nothing is left to write.
    pub(crate) fn flush(&mut self, timeout: Duration) -> bool {
        let idle = self
            .writer
            .as_ref()
            .is_none_or(|writer| writer.flush(timeout));
        self.collect();
        idle
    }
}

pub(crate) fn plugin(app: &mut App) {
    app.add_systems(
        Update,
        (save_view_distance, collect_outcomes)
            .chain()
            .in_set(ClientSet::Send)
            .run_if(resource_exists::<SettingsStore>),
    )
    .add_systems(Last, flush_on_exit.run_if(resource_exists::<SettingsStore>));
}

/// A view distance changed in game (the F3+F/N chords, later the options menu) is saved; the
/// value inserted at start-up (`is_added`) is not a change.
fn save_view_distance(view: Res<'_, ViewDistance>, mut store: ResMut<'_, SettingsStore>) {
    if view.is_changed() && !view.is_added() {
        store.set_view_distance(*view);
    }
}

fn collect_outcomes(mut store: ResMut<'_, SettingsStore>) {
    store.collect();
}

/// The frame the game exits in waits for the last save (at most [`EXIT_FLUSH_TIMEOUT`]).
fn flush_on_exit(mut exits: MessageReader<'_, '_, AppExit>, mut store: ResMut<'_, SettingsStore>) {
    if exits.read().count() > 0 && !store.flush(EXIT_FLUSH_TIMEOUT) {
        warn!("the client settings were still being written when the game exited");
    }
}

#[cfg(test)]
mod tests;

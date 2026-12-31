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
//! Changed by the options menu's setter (`edit.rs`, every setting) and by the F3+F/N chords
//! (the view distance); never a value an environment variable forces ([`Forced`]). A change that
//! must be confirmed ([`FieldMeta::confirm`]) stays out of every save until
//! [`SettingsStore::confirm`]: the file keeps what it said before, so a game killed or crashed
//! meanwhile starts with that.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use bevy::app::OnAppExitSystems;
use bevy::prelude::*;

use super::edit::{Save, SettingError};
use super::layer::{ClientSettingsLayer, write_file};
use super::packs::PackSetting;
use super::top_level;
use super::writer::{SettingsWriter, WriteFn};
use crate::fields::{FieldMeta, FieldType, FieldValue, SettingKey};
use crate::messages::{PlayerMessage, Tell};
use crate::schedule::ClientSet;
use crate::video_options::view_distance::ViewDistance;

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
    /// The start-up repaired the file and kept the player's own apart: the repaired one is no
    /// file to go back to, and never takes the place of an older `.bak`.
    pub repaired: bool,
}

/// A setting an environment variable forces: shown with its value, never changed nor written.
#[derive(Clone, Debug)]
pub(crate) struct Forced {
    pub key: SettingKey,
    pub variable: &'static str,
    pub value: FieldValue,
}

/// `client.ron` while the game runs: its values, its guards, its writer and the outcome of the
/// last save. Inserted only when the settings came from a file (`ClientSettings::insert_into`):
/// tests and tools without one save nothing.
#[derive(Resource)]
pub struct SettingsStore {
    info: StoreInfo,
    /// The file's own values, as the game would write them.
    layer: ClientSettingsLayer,
    forced: Vec<Forced>,
    /// The settings the packs add; their values are in the layer's `mods`.
    packs: Vec<PackSetting>,
    /// What the file said of them that does not hold, to log once logging is up.
    faulty: Vec<String>,
    /// The settings changed and not confirmed yet ([`FieldMeta::confirm`]), each with what the
    /// file says of it meanwhile (`None`: nothing).
    unconfirmed: Vec<(SettingKey, Option<FieldValue>)>,
    /// The layer holds a change not yet handed to the writer ([`Save::Later`]).
    unsaved: bool,
    write: WriteFn,
    /// Started at the first save (no thread for a session that changes nothing).
    writer: Option<SettingsWriter>,
    /// The backup was asked for (the writer owes it until a write succeeds).
    backup_asked: bool,
    status: SaveStatus,
    /// A save failed, and the player was not told.
    untold: bool,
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
        forced: Vec<Forced>,
        write: WriteFn,
    ) -> Self {
        Self {
            backup_asked: info.repaired,
            info,
            layer,
            forced,
            packs: Vec::new(),
            faulty: Vec::new(),
            unconfirmed: Vec::new(),
            unsaved: false,
            write,
            writer: None,
            status: SaveStatus::default(),
            untold: false,
        }
    }

    /// Adds the settings of the packs. A value of the file that one refuses is back to its
    /// default, as for the game's own.
    pub(crate) fn declare(&mut self, packs: Vec<PackSetting>) {
        for pack in &packs {
            let Some(value) = pack.own_value(&self.layer.mods).cloned() else {
                continue;
            };
            let checked = pack.kind.check(value).map_err(|reason| {
                self.faulty
                    .push(format!("{}: {reason}; reset to its default", pack.meta.key));
            });
            pack.put(&mut self.layer.mods, checked.ok());
        }
        self.packs = packs;
    }

    /// Every setting, the game's in file order, then the packs'.
    pub fn fields(&self) -> Vec<FieldMeta> {
        let mut fields = ClientSettingsLayer::fields();
        fields.extend(self.packs.iter().map(|pack| pack.meta.clone()));
        fields
    }

    fn pack_setting(&self, key: SettingKey) -> Option<&PackSetting> {
        self.packs.iter().find(|pack| pack.meta.key == key)
    }

    /// The outcome of the saves so far.
    pub fn status(&self) -> &SaveStatus {
        &self.status
    }

    /// Why the game may not write the file, if so.
    pub fn read_only(&self) -> Option<&str> {
        self.info.read_only.as_deref()
    }

    /// The environment variable that forces `key`, if one does.
    pub fn forced_by(&self, key: SettingKey) -> Option<&'static str> {
        self.forced(key).map(|forced| forced.variable)
    }

    /// The value of `key`: the environment's, else the file's, else the code default (for a
    /// setting that waits for a restart, the value it will have then). `None` if there is no
    /// such setting.
    pub fn value(&self, key: SettingKey) -> Option<FieldValue> {
        match self.forced(key) {
            Some(forced) => Some(forced.value.clone()),
            None => self
                .pack_setting(key)
                .and_then(|pack| pack.own_value(&self.layer.mods).cloned())
                .or_else(|| self.layer.value_of(key))
                .or_else(|| self.default_value(key)),
        }
    }

    /// What the file itself says of `key` (or will, once a change is confirmed), `None` when it
    /// leaves the default: what `change_setting` takes to come back to this state.
    pub fn own_value(&self, key: SettingKey) -> Option<FieldValue> {
        if let Some(pack) = self.pack_setting(key) {
            return pack.own_value(&self.layer.mods).cloned();
        }
        let mut without = self.layer.clone();
        // Clearing a field is always accepted.
        let _ = without.set_field(key, None)?;
        (without != self.layer)
            .then(|| self.layer.value_of(key))
            .flatten()
    }

    /// The code default of `key`; `None` if there is no such setting.
    pub fn default_value(&self, key: SettingKey) -> Option<FieldValue> {
        match self.pack_setting(key) {
            Some(pack) => Some(pack.kind.default_value()),
            None => ClientSettingsLayer::default().value_of(key),
        }
    }

    #[cfg(test)]
    pub(super) fn set_layer(&mut self, layer: ClientSettingsLayer) {
        self.layer = layer;
    }

    #[cfg(test)]
    pub(super) fn faulty(&self) -> &[String] {
        &self.faulty
    }

    pub(super) fn layer(&self) -> &ClientSettingsLayer {
        &self.layer
    }

    fn forced(&self, key: SettingKey) -> Option<&Forced> {
        self.forced.iter().find(|forced| forced.key == key)
    }

    /// The layer as the file holds it: a setting not confirmed is what it was before.
    fn filed(&self) -> ClientSettingsLayer {
        let mut layer = self.layer.clone();
        for (key, value) in &self.unconfirmed {
            // A value the layer had: accepted again.
            let _ = layer.set_field(*key, value.clone());
        }
        layer
    }

    /// The player keeps the changes that waited for it ([`FieldMeta::confirm`]): the file is
    /// saved with them. Nothing when none does.
    pub(crate) fn confirm(&mut self) {
        if !std::mem::take(&mut self.unconfirmed).is_empty() {
            self.unsaved = true;
            self.save();
        }
    }

    /// Whether a change of `key` waits for [`confirm`](Self::confirm).
    fn is_confirmed_first(&self, key: SettingKey) -> bool {
        self.fields()
            .iter()
            .any(|field| field.key == key && field.confirm)
    }

    /// Records `value` for `key` (`None`: back to the default) and saves the file, unless
    /// `save` leaves that for later. A value already there is not written again, nor one that
    /// must be confirmed first.
    pub(super) fn change(
        &mut self,
        key: SettingKey,
        value: Option<FieldValue>,
        save: Save,
    ) -> Result<(), SettingError> {
        if let Some(variable) = self.forced_by(key) {
            return Err(SettingError::Forced { key, variable });
        }
        let filed = self.filed();
        let (own, shown) = (self.own_value(key), self.value(key));
        let refused = |reason| SettingError::Refused { key, reason };
        if let Some(pack) = self.packs.iter().find(|pack| pack.meta.key == key) {
            let value = value.map(|value| pack.kind.check(value)).transpose();
            pack.put(&mut self.layer.mods, value.map_err(refused)?);
        } else {
            self.layer
                .set_field(key, value)
                .ok_or(SettingError::Unknown(key))?
                .map_err(refused)?;
        }
        if self.is_confirmed_first(key) {
            let mut held = std::mem::take(&mut self.unconfirmed);
            // The same value written another way (a default) changes nothing to confirm.
            let same = self.value(key) == shown;
            if !same && !held.iter().any(|(changed, _)| *changed == key) {
                held.push((key, own));
            }
            // Changed back to what the file says: nothing left to confirm.
            held.retain(|(changed, before)| self.own_value(*changed) != *before);
            self.unconfirmed = held;
        }
        self.unsaved |= self.filed() != filed;
        if save == Save::Now && self.is_owed() {
            self.save();
        }
        Ok(())
    }

    /// Records a view distance changed by the debug chords and saves it; nothing when the
    /// environment forces it or it is already the store's (the options menu's own change).
    fn follow_view_distance(&mut self, view: ViewDistance) {
        let value = view.chunks().to_value();
        let key = top_level::VIEW_DISTANCE;
        if self.forced_by(key).is_some() || self.value(key).as_ref() == Some(&value) {
            return;
        }
        if let Err(error) = self.change(key, Some(value), Save::Now) {
            warn!("the view distance is not saved: {error}");
        }
    }

    /// Whether the file lacks something of the layer: a change left for later, or a failed save.
    fn is_owed(&self) -> bool {
        self.unsaved || self.status.error.is_some()
    }

    /// Asks the writer to write the whole file, as [`filed`](Self::filed) says it. Nothing when
    /// the file may not be written; a failure to start the writer or to format the file is the
    /// status' error.
    fn save(&mut self) {
        self.unsaved = false;
        if self.info.read_only.is_some() {
            return;
        }
        let text = match write_file(&self.filed()) {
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
    /// `info` when they work again). `true` when there was one.
    fn collect(&mut self) -> bool {
        let Some(writer) = &self.writer else {
            return false;
        };
        let outcomes = writer.outcomes();
        let any = !outcomes.is_empty();
        for outcome in outcomes {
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
                Some(error) => self.fail(error),
            }
        }
        any
    }

    fn fail(&mut self, error: String) {
        if self.status.error.is_none() {
            warn!(
                "cannot save the client settings to {}: {error}",
                self.info.path.display()
            );
        }
        self.status.error = Some(error);
        self.untold = true;
    }

    /// Waits for the writer, then writes once more what it still owes (a change left for later,
    /// a save that failed), at most `timeout` in all; `true` when no write is left waiting.
    pub(crate) fn flush(&mut self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut idle = self.settle(deadline);
        if idle && self.is_owed() {
            self.save();
            idle = self.settle(deadline);
        }
        idle
    }

    /// Waits for the writer until `deadline` and takes its outcomes; `true` when it is idle.
    fn settle(&mut self, deadline: Instant) -> bool {
        let left = deadline.saturating_duration_since(Instant::now());
        let idle = self.writer.as_ref().is_none_or(|writer| writer.flush(left));
        self.collect();
        idle
    }
}

pub(crate) fn plugin(app: &mut App) {
    app.add_systems(
        Startup,
        warn_of_faulty.run_if(resource_exists::<SettingsStore>),
    )
    .add_systems(
        Update,
        (save_view_distance, collect_outcomes, tell_failure)
            .chain()
            .in_set(ClientSet::Send)
            .run_if(resource_exists::<SettingsStore>),
    )
    .add_systems(
        Last,
        flush_on_exit
            // After the window's close button asked to exit, in the same frame: the last one.
            .in_set(OnAppExitSystems)
            .run_if(resource_exists::<SettingsStore>),
    );
}

fn warn_of_faulty(mut store: ResMut<'_, SettingsStore>) {
    for warning in std::mem::take(&mut store.bypass_change_detection().faulty) {
        warn!("client settings: {warning}");
    }
}

/// A view distance changed by the F3+F/N chords is saved; the
/// value inserted at start-up (`is_added`) is not a change.
fn save_view_distance(view: Res<'_, ViewDistance>, mut store: ResMut<'_, SettingsStore>) {
    if view.is_changed() && !view.is_added() {
        store.follow_view_distance(*view);
    }
}

/// Marks the store changed only when a save ended: the options menu follows its changes.
fn collect_outcomes(mut store: ResMut<'_, SettingsStore>) {
    if store.bypass_change_detection().collect() {
        store.set_changed();
    }
}

/// Each save that fails is told, not only the first: the player just changed something.
fn tell_failure(mut store: ResMut<'_, SettingsStore>, mut commands: Commands<'_, '_>) {
    let store = store.bypass_change_detection();
    if std::mem::take(&mut store.untold)
        && let Some(reason) = store.status.error.clone()
    {
        commands.trigger(Tell(PlayerMessage::SettingsNotSaved { reason }));
    }
}

/// The frame the game exits in waits for the last save (at most [`EXIT_FLUSH_TIMEOUT`]).
fn flush_on_exit(mut exits: MessageReader<'_, '_, AppExit>, mut store: ResMut<'_, SettingsStore>) {
    if exits.read().count() > 0 && !store.flush(EXIT_FLUSH_TIMEOUT) {
        warn!("the client settings were still being written when the game exited");
    }
}

#[cfg(test)]
mod tests;

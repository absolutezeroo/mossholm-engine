//! The one way a setting changes in game (ADR 0048, stage O-2): [`change_setting`] checks the
//! value with the file reader's own rule, records it in the [`SettingsStore`], gives it to the
//! running game and saves the file. Reset is the same call without a value.
//!
//! A setting read once at start-up ([`Apply::Restart`]) is only recorded and saved: its
//! resource keeps the value the game runs with, so nothing reads half of a change.

use bevy::prelude::*;

#[cfg(test)]
use super::fields::FieldMeta;
use super::fields::{Apply, FieldValue, SettingKey};
#[cfg(test)]
use super::layer::ClientSettingsLayer;
use super::store::SettingsStore;

/// Whether a change is written to the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Save {
    Now,
    /// A slider still dragged: applied, saved by the change that ends the drag (or at exit).
    Later,
}

/// Why a setting did not change. Nothing was applied nor recorded.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SettingError {
    #[error("{0} is not a setting")]
    Unknown(SettingKey),
    #[error("{key} is set by the environment variable {variable}")]
    Forced {
        key: SettingKey,
        variable: &'static str,
    },
    #[error("{key}: {reason}")]
    Refused { key: SettingKey, reason: String },
    /// No [`SettingsStore`]: a tool or a test that loaded no file.
    #[error("the settings have no file")]
    NoStore,
}

/// Every setting of the game itself, in file order.
#[cfg(test)]
pub(crate) fn setting_fields() -> Vec<FieldMeta> {
    ClientSettingsLayer::fields()
}

/// Changes the setting `key` to `value`, or back to its default with `None`.
pub fn change_setting(
    world: &mut World,
    key: SettingKey,
    value: Option<FieldValue>,
    save: Save,
) -> Result<(), SettingError> {
    let apply = world
        .get_resource::<SettingsStore>()
        .ok_or(SettingError::NoStore)?
        .fields()
        .into_iter()
        .find(|field| field.key == key)
        .ok_or(SettingError::Unknown(key))?
        .apply;
    world.resource_scope(|world, mut store: Mut<'_, SettingsStore>| {
        store.change(key, value, save)?;
        if apply != Apply::Restart {
            store.layer().apply_field(key, world);
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests;

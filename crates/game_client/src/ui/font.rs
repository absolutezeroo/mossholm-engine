//! The font of every text that names none: Fira Mono, whole. Bevy's own default is a subset of
//! it cut to ASCII, so a world or a player named with an accent showed holes. Same metrics: the
//! layouts and the overlay's columns do not move.

use bevy::asset::AssetId;
use bevy::prelude::*;

/// Latin, Greek and Cyrillic. Third party (`THIRD_PARTY_NOTICES.md`), its licence beside it.
const FIRA_MONO: &[u8] = include_bytes!("../../assets/fonts/FiraMono-Medium.ttf");

/// Takes the default font's place: `DefaultPlugins` comes first. An app without text (the
/// headless tests) has no fonts.
pub fn plugin(app: &mut App) {
    if let Some(mut fonts) = app.world_mut().get_resource_mut::<Assets<Font>>()
        && let Err(error) = fonts.insert(AssetId::default(), Font::from_bytes(FIRA_MONO.to_vec()))
    {
        error!("the default font keeps Bevy's ASCII subset: {error}");
    }
}

#[cfg(test)]
mod tests;

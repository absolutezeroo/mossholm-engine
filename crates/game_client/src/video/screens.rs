//! What the screen the game is on can show (stage O-6b of `docs/specs/options-menu.md`): the
//! sizes offered for exclusive fullscreen, and the video mode of a chosen one.
//!
//! A size is shown at its highest refresh rate; a lower frame rate is the frame limit's job.
//! The screen's own mode is the one it had when first seen: once the game has changed it,
//! "the current mode" is the game's.

use bevy::prelude::*;
use bevy::window::{
    Monitor, OnMonitor, PrimaryMonitor, PrimaryWindow, VideoMode, VideoModeSelection,
};
use serde::{Deserialize, Serialize};

use crate::settings::fields::{FieldKind, FieldType, FieldValue};

/// The size of exclusive fullscreen in pixels, or the screen's own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ScreenSize(pub Option<UVec2>);

const AUTO: &str = "auto";

impl From<ScreenSize> for String {
    fn from(size: ScreenSize) -> Self {
        size.0
            .map_or_else(|| AUTO.to_owned(), |size| format!("{}x{}", size.x, size.y))
    }
}

impl TryFrom<String> for ScreenSize {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        let text = text.trim();
        if text == AUTO {
            return Ok(Self(None));
        }
        text.split_once('x')
            .and_then(|(x, y)| Some(UVec2::new(x.trim().parse().ok()?, y.trim().parse().ok()?)))
            .filter(|size| size.min_element() > 0)
            .map(|size| Self(Some(size)))
            .ok_or_else(|| format!("`{text}` is neither \"{AUTO}\" nor a size (\"1920x1080\")"))
    }
}

impl FieldType for ScreenSize {
    fn to_value(&self) -> FieldValue {
        FieldValue::Text((*self).into())
    }

    fn from_value(value: FieldValue) -> Result<Self, String> {
        match value {
            FieldValue::Text(text) => text.try_into(),
            _ => Err("expected a text".to_owned()),
        }
    }

    fn kind(_: Option<(Self, Self)>) -> FieldKind {
        FieldKind::ScreenSize
    }
}

/// The screen the game is on, and the own mode of every screen seen.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct Screens {
    own_modes: Vec<(Option<String>, Option<VideoMode>)>,
    /// Of the game's screen.
    own_mode: Option<VideoMode>,
    modes: Vec<VideoMode>,
}

impl Screens {
    /// A screen showing `sizes`.
    #[cfg(test)]
    pub(crate) fn showing(sizes: &[UVec2]) -> Self {
        let mode = |size: &UVec2| VideoMode {
            physical_size: *size,
            bit_depth: 32,
            refresh_rate_millihertz: 60_000,
        };
        Self {
            modes: sizes.iter().map(mode).collect(),
            ..Self::default()
        }
    }

    /// The sizes to choose from, the largest first.
    pub fn sizes(&self) -> Vec<UVec2> {
        let mut sizes: Vec<UVec2> = self.modes.iter().map(|mode| mode.physical_size).collect();
        sizes.sort_by_key(|size| std::cmp::Reverse((size.x, size.y)));
        sizes.dedup();
        sizes
    }

    /// The mode for `size`; one this screen does not have is the screen's own.
    pub(super) fn mode_for(&self, size: ScreenSize) -> VideoModeSelection {
        self.modes
            .iter()
            .filter(|mode| Some(mode.physical_size) == size.0)
            .max_by_key(|mode| (mode.bit_depth, mode.refresh_rate_millihertz))
            .copied()
            .or(self.own_mode)
            .map_or(VideoModeSelection::Current, VideoModeSelection::Specific)
    }
}

/// The mode `screen` is in now.
fn mode_of(screen: &Monitor) -> Option<VideoMode> {
    screen
        .video_modes
        .iter()
        .filter(|mode| mode.physical_size == screen.physical_size())
        .max_by_key(|mode| {
            let same_rate = Some(mode.refresh_rate_millihertz) == screen.refresh_rate_millihertz;
            (same_rate, mode.bit_depth, mode.refresh_rate_millihertz)
        })
        .copied()
}

pub(super) fn follow_screens(
    added: Query<'_, '_, (), Added<Monitor>>,
    moved: Query<'_, '_, (), (With<PrimaryWindow>, Changed<OnMonitor>)>,
    all: Query<'_, '_, (&Monitor, Has<PrimaryMonitor>)>,
    windows: Query<'_, '_, &OnMonitor, With<PrimaryWindow>>,
    mut screens: ResMut<'_, Screens>,
) {
    if added.is_empty() && moved.is_empty() {
        return;
    }
    let mut next = screens.clone();
    for (screen, _) in &all {
        if !next.own_modes.iter().any(|(name, _)| *name == screen.name) {
            next.own_modes.push((screen.name.clone(), mode_of(screen)));
        }
    }
    let here = windows
        .single()
        .ok()
        .and_then(|on| all.get(on.0).ok())
        .or_else(|| all.iter().max_by_key(|(_, main)| *main));
    if let Some((screen, _)) = here {
        next.modes.clone_from(&screen.video_modes);
        next.own_mode = next
            .own_modes
            .iter()
            .find(|(name, _)| *name == screen.name)
            .and_then(|(_, mode)| *mode);
    }
    screens.set_if_neq(next);
}

#[cfg(test)]
mod tests;

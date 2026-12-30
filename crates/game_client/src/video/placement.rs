//! Where the window is when it covers no whole screen (stage O-6b of
//! `docs/specs/options-menu.md`, the `window` section of `client.ron`): the game opens it where
//! the player left it, and saves its size, place and maximized state once it has settled.
//!
//! Its settings are read at start-up only: the running window is the player's to move. A place
//! that is on no screen any more (one was unplugged) gives way to the middle of the main one.

use std::time::Duration;

use bevy::ecs::system::NonSendMarker;
use bevy::prelude::*;
use bevy::window::{Monitor, MonitorSelection, PrimaryWindow, WindowMode, WindowPosition};
use bevy::winit::WINIT_WINDOWS;
use serde::{Deserialize, Serialize};

use crate::fields::SettingKey;
use crate::fields::{FieldKind, FieldType, FieldValue};
use crate::settings::{Save, SettingsStore, change_setting};

/// The window's top-left corner in the desktop's pixels, or the system's choice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct WindowPlace(pub Option<IVec2>);

const AUTO: &str = "auto";

impl From<WindowPlace> for String {
    fn from(place: WindowPlace) -> Self {
        place
            .0
            .map_or_else(|| AUTO.to_owned(), |at| format!("{},{}", at.x, at.y))
    }
}

impl TryFrom<String> for WindowPlace {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        let text = text.trim();
        if text == AUTO {
            return Ok(Self(None));
        }
        text.split_once(',')
            .and_then(|(x, y)| Some(IVec2::new(x.trim().parse().ok()?, y.trim().parse().ok()?)))
            .map(|at| Self(Some(at)))
            .ok_or_else(|| format!("`{text}` is neither \"{AUTO}\" nor a place (\"x,y\")"))
    }
}

impl FieldType for WindowPlace {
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
        FieldKind::Text
    }
}

/// The `window` section (INV-22): `Default` is the code default.
#[derive(Resource, Clone, Debug, PartialEq, Eq)]
pub struct WindowSettings {
    /// Whether the game writes the others as the player moves the window.
    pub remember: bool,
    /// Size inside the borders, in logical pixels.
    pub width: u32,
    pub height: u32,
    pub position: WindowPlace,
    pub maximized: bool,
}

impl Default for WindowSettings {
    fn default() -> Self {
        Self {
            remember: true,
            width: 1280,
            height: 720,
            position: WindowPlace(None),
            maximized: false,
        }
    }
}

impl WindowSettings {
    /// Gives `window` its remembered size and place.
    pub(super) fn place(&self, window: &mut Window) {
        let size = UVec2::new(self.width, self.height).as_vec2();
        window.resolution.set(size.x, size.y);
        if let Some(at) = self.position.0 {
            window.position = WindowPosition::At(at);
        }
        if self.maximized {
            window.set_maximized(true);
        }
    }
}

/// Enough of a title bar to see it and drag it, in pixels.
const GRIP: IVec2 = IVec2::new(64, 16);
const TITLE_BAR: i32 = 32;

/// Whether the title bar of a window at `at`, `width` pixels wide, can be reached on a screen.
fn reachable<'a>(at: IVec2, width: u32, mut screens: impl Iterator<Item = &'a Monitor>) -> bool {
    let bar = IRect::from_corners(
        at,
        at + IVec2::new(UVec2::new(width, 0).as_ivec2().x, TITLE_BAR),
    );
    screens.any(|screen| {
        let from = screen.physical_position;
        let seen = bar.intersect(IRect::from_corners(
            from,
            from + screen.physical_size().as_ivec2(),
        ));
        seen.size().cmpge(GRIP).all()
    })
}

/// Brings `window` back to the main screen if its place is on none.
pub(super) fn bring_back<'a>(window: &mut Window, screens: impl Iterator<Item = &'a Monitor>) {
    if let WindowPosition::At(at) = window.position
        && !reachable(at, window.physical_width(), screens)
    {
        window.position = WindowPosition::Centered(MonitorSelection::Primary);
    }
}

/// Once, when the screens are first known: the window opened before.
pub(super) fn bring_back_first_window(
    mut done: Local<'_, bool>,
    screens: Query<'_, '_, &Monitor>,
    mut windows: Query<'_, '_, &mut Window, With<PrimaryWindow>>,
) {
    if *done || screens.is_empty() {
        return;
    }
    *done = true;
    for mut window in &mut windows {
        if window.mode == WindowMode::Windowed {
            bring_back(&mut window, screens.iter());
        }
    }
}

/// What of the window is remembered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Placement {
    /// Its size and place are the screen's: those of before are kept.
    Maximized,
    At {
        size: UVec2,
        /// `None` until the system has told it.
        position: Option<IVec2>,
    },
}

/// `None` while the window has no place of its own: over a whole screen, minimized.
fn placement(window: &Window, maximized: bool, minimized: bool) -> Option<Placement> {
    if window.mode != WindowMode::Windowed || minimized || window.physical_size().min_element() == 0
    {
        return None;
    }
    if maximized {
        return Some(Placement::Maximized);
    }
    Some(Placement::At {
        size: window.resolution.size().round().as_uvec2(),
        position: match window.position {
            WindowPosition::At(at) => Some(at),
            _ => None,
        },
    })
}

/// How long the window must stay still. Not a player setting: long enough for a drag or a mode
/// change to be over, short enough not to be noticed.
const SETTLED: Duration = Duration::from_millis(500);

#[derive(Default)]
pub(super) struct Following {
    seen: Option<Placement>,
    still: Duration,
    /// The last settled one; the first is only where the window opened.
    known: Option<Placement>,
}

pub(super) fn remember_placement(
    time: Res<'_, Time<Real>>,
    settings: Res<'_, WindowSettings>,
    windows: Query<'_, '_, (Entity, &Window), With<PrimaryWindow>>,
    mut following: Local<'_, Following>,
    mut commands: Commands<'_, '_>,
    // The system's windows are the main thread's.
    _main_thread: NonSendMarker,
) {
    let Ok((entity, window)) = windows.single() else {
        return;
    };
    let (maximized, minimized) = WINIT_WINDOWS.with_borrow(|windows| {
        windows.get_window(entity).map_or((false, false), |window| {
            (window.is_maximized(), window.is_minimized() == Some(true))
        })
    });
    let now = placement(window, maximized, minimized);
    if following.seen != now {
        following.seen = now;
        following.still = Duration::ZERO;
        return;
    }
    following.still = following.still.saturating_add(time.delta());
    let Some(now) = now.filter(|now| following.still >= SETTLED && following.known != Some(*now))
    else {
        return;
    };
    if following.known.replace(now).is_some() && settings.remember {
        commands.queue(move |world: &mut World| save(world, now));
    }
}

/// Writes what differs, in one save.
fn save(world: &mut World, now: Placement) {
    let mut values = vec![("maximized", FieldValue::Bool(now == Placement::Maximized))];
    if let Placement::At { size, position } = now {
        values.push(("width", FieldValue::Int(size.x.into())));
        values.push(("height", FieldValue::Int(size.y.into())));
        if position.is_some() {
            values.push(("position", WindowPlace(position).to_value()));
        }
    }
    let Some(store) = world.get_resource::<SettingsStore>() else {
        return;
    };
    let mut changes: Vec<(SettingKey, FieldValue)> = values
        .into_iter()
        .map(|(field, value)| (SettingKey::new("window", field), value))
        .filter(|(key, value)| store.value(*key).as_ref() != Some(value))
        .collect();
    let last = changes.pop();
    let changes = changes.into_iter().map(|change| (change, Save::Later));
    for ((key, value), when) in changes.chain(last.map(|change| (change, Save::Now))) {
        if let Err(error) = change_setting(world, key, Some(value), when) {
            debug!("the window's place is not remembered: {error}");
        }
    }
}

#[cfg(test)]
mod tests;

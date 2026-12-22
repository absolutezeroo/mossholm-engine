//! The picture's settings (stages O-5 to O-7 of `docs/specs/options-menu.md`, the `video`
//! section of `client.ron`): the field of view, the window's mode, VSync and the frame cap,
//! each applied in the running game when its setting changes.
//!
//! - Field of view: vertical, written into every 3D camera's `Projection`.
//! - Window mode: "fullscreen" is a borderless window over the monitor the game is on; the
//!   exclusive mode is apart, as it may leave a black screen: `menu::keep_display` goes back
//!   unless the player confirms it.
//! - Frame cap: `bevy_framepace` 0.23.0. The author withdrew 0.23.1 "pending a macOS
//!   investigation" (pull request 83 of its repository), not for a security reason.

use std::time::Duration;

use bevy::prelude::*;
use bevy::render::RenderApp;
use bevy::window::{MonitorSelection, PresentMode, PrimaryWindow, VideoModeSelection, WindowMode};
use bevy_framepace::{FramepacePlugin, FramepaceSettings, Limiter};

use crate::schedule::ClientSet;
use crate::settings::fields::choices;

choices! {
    /// How the window covers the screen.
    pub enum DisplayMode {
        #[default]
        Windowed = "windowed", "Windowed";
        Fullscreen = "fullscreen", "Fullscreen";
        Exclusive = "exclusive", "Exclusive fullscreen";
    }
}

choices! {
    /// What limits the frame rate, besides VSync.
    pub enum FrameCap {
        #[default]
        Off = "off", "No limit";
        Display = "display", "The screen's rate";
        Custom = "custom", "Chosen below";
    }
}

/// The `video` section (INV-22): `Default` is the code default.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct VideoSettings {
    /// Vertical field of view, in degrees.
    pub fov_degrees: f32,
    pub display_mode: DisplayMode,
    pub vsync: bool,
    pub frame_cap: FrameCap,
    /// Frames per second at most, with [`FrameCap::Custom`].
    pub max_fps: u32,
}

impl Default for VideoSettings {
    fn default() -> Self {
        Self {
            fov_degrees: 70.0,
            display_mode: DisplayMode::default(),
            vsync: true,
            frame_cap: FrameCap::default(),
            max_fps: 120,
        }
    }
}

impl VideoSettings {
    fn window_mode(&self) -> WindowMode {
        match self.display_mode {
            DisplayMode::Windowed => WindowMode::Windowed,
            DisplayMode::Fullscreen => WindowMode::BorderlessFullscreen(MonitorSelection::Current),
            DisplayMode::Exclusive => {
                WindowMode::Fullscreen(MonitorSelection::Current, VideoModeSelection::Current)
            }
        }
    }

    /// The `Auto` modes fall back to one the machine has; the others may panic.
    fn present_mode(&self) -> PresentMode {
        if self.vsync {
            PresentMode::AutoVsync
        } else {
            PresentMode::AutoNoVsync
        }
    }

    fn limiter(&self) -> Limiter {
        match self.frame_cap {
            FrameCap::Off => Limiter::Off,
            FrameCap::Display => Limiter::Auto,
            // The setting's range keeps it above zero; a value set in code may not.
            FrameCap::Custom => Limiter::Manual(Duration::from_secs(1) / self.max_fps.max(1)),
        }
    }

    /// The window the game opens with.
    pub fn first_window(&self) -> Window {
        Window {
            mode: self.window_mode(),
            present_mode: self.present_mode(),
            ..default()
        }
    }
}

/// Writes only what differs: the window's other values are the system's and the player's.
fn apply_to_window(
    settings: Res<'_, VideoSettings>,
    mut windows: Query<'_, '_, &mut Window, With<PrimaryWindow>>,
) {
    for mut window in &mut windows {
        let (mode, present_mode) = (settings.window_mode(), settings.present_mode());
        if window.mode != mode {
            window.mode = mode;
        }
        if window.present_mode != present_mode {
            window.present_mode = present_mode;
        }
    }
}

/// Every frame, so that a camera spawned later has it too; writes only a difference (a
/// projection marked changed recomputes its frustum).
pub(crate) fn apply_fov(
    settings: Res<'_, VideoSettings>,
    mut projections: Query<'_, '_, &mut Projection, With<Camera3d>>,
) {
    let fov = settings.fov_degrees.to_radians();
    for mut projection in &mut projections {
        let differs =
            matches!(&*projection, Projection::Perspective(perspective) if perspective.fov != fov);
        if differs && let Projection::Perspective(perspective) = &mut *projection {
            perspective.fov = fov;
        }
    }
}

fn apply_frame_cap(
    settings: Res<'_, VideoSettings>,
    framepace: Option<ResMut<'_, FramepaceSettings>>,
) {
    if let Some(mut framepace) = framepace {
        framepace.limiter = settings.limiter();
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<VideoSettings>();
    // It limits the render world's frames: without one (the schedule tests) it cannot be added.
    if app.get_sub_app(RenderApp).is_some() {
        app.add_plugins(FramepacePlugin);
    }
    app.add_systems(
        Update,
        (
            apply_to_window.run_if(resource_changed::<VideoSettings>),
            apply_fov.before(crate::terrain::far::camera::fit_far_plane),
        )
            .in_set(ClientSet::Scene),
    )
    // Out of `Update`, where the limiter's own (private) systems read it in no set order.
    .add_systems(
        Last,
        apply_frame_cap.run_if(resource_changed::<VideoSettings>),
    );
}

#[cfg(test)]
mod tests;

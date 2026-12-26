//! The picture's settings (stages O-5 to O-7 of `docs/specs/options-menu.md`, the `video`
//! section of `client.ron`): the field of view, the window's mode, VSync and the frame cap,
//! each applied in the running game when its setting changes.
//!
//! - Field of view: vertical, written into every 3D camera's `Projection`.
//! - Brightness: taken into every lit material by `shading::lighting::sync_materials`.
//! - Window mode: "fullscreen" is a borderless window over the monitor the game is on; the
//!   exclusive mode is apart, as it may leave a black screen: `menu::keep_display` goes back
//!   unless the player confirms it. Its size is one of the screen's (`screens`).
//! - Anti-aliasing: the [`Msaa`] of every 3D camera. The interface is drawn after it, once a
//!   pixel.
//! - The graphics API: `renderer`, read at start-up.
//! - A renderer that failed (a lost card, its memory full): `failure`.
//! - What a frame held on the card, given back behind the next one: `give_back`.
//! - The memory the game takes from the card, and the view lowered before it is full: `memory`.
//! - The window's size and place, when it covers no whole screen: `placement`.
//! - Frame cap: `bevy_framepace` 0.23.0. The author withdrew 0.23.1 "pending a macOS
//!   investigation" (pull request 83 of its repository), not for a security reason.

pub mod failure;
mod give_back;
mod memory;
pub mod placement;
pub mod renderer;
pub mod screens;

use std::time::Duration;

use bevy::prelude::*;
use bevy::render::RenderApp;
use bevy::window::{Monitor, MonitorSelection, PresentMode, PrimaryWindow, WindowMode};
use bevy_framepace::{FramepacePlugin, FramepaceSettings, Limiter};

use self::placement::WindowSettings;
use self::renderer::Renderer;
use self::screens::{ScreenSize, Screens};
use crate::schedule::ClientSet;
use crate::settings::fields::choices;

choices! {
    /// How the window covers the screen.
    pub enum DisplayMode {
        #[default]
        Windowed = "windowed";
        Fullscreen = "fullscreen";
        Exclusive = "exclusive";
    }
}

choices! {
    /// What limits the frame rate, besides VSync.
    pub enum FrameCap {
        #[default]
        Off = "off";
        Display = "display";
        Custom = "custom";
    }
}

choices! {
    /// How the edges of what is drawn are smoothed. Only what every graphics card must be able
    /// to do is offered: one sample a pixel, or four (two and eight are up to the card).
    pub enum AntiAliasing {
        Off = "off";
        #[default]
        Samples4 = "4x";
    }
}

impl AntiAliasing {
    fn msaa(self) -> Msaa {
        match self {
            Self::Off => Msaa::Off,
            Self::Samples4 => Msaa::Sample4,
        }
    }
}

/// The `video` section (INV-22): `Default` is the code default.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct VideoSettings {
    /// Vertical field of view, in degrees.
    pub fov_degrees: f32,
    /// How much what is dark is lifted, 0 (as the world is made) to 1 (`shading::lighting`).
    pub brightness: f32,
    pub display_mode: DisplayMode,
    /// With [`DisplayMode::Exclusive`].
    pub exclusive_size: ScreenSize,
    pub vsync: bool,
    pub frame_cap: FrameCap,
    /// Frames per second at most, with [`FrameCap::Custom`].
    pub max_fps: u32,
    pub anti_aliasing: AntiAliasing,
    /// The blocks' animated textures play; off, each stays on one image.
    pub animated_textures: bool,
    /// The blocks' moving parts move (ADR 0059); off, each stays as it is held.
    pub animated_blocks: bool,
    /// What hides behind the land is not drawn (`terrain::covered`).
    pub skip_covered: bool,
    /// The faces of the land that look away are not sent to the card (`terrain::facing`).
    pub skip_turned: bool,
    pub renderer: Renderer,
    /// Memory, in MiB, the game may take from the graphics card before the view distance is
    /// lowered (`video::memory`).
    pub memory_limit_mib: u32,
    /// Seconds the player is told so.
    pub memory_notice_s: u32,
}

impl Default for VideoSettings {
    /// 3 GiB of the graphics card's memory: what is left of a 4 GiB one, the owner's target,
    /// beside the desktop; the farthest view takes 2.5 GiB (`reports/Performance baseline.md`,
    /// 2026-12-24).
    fn default() -> Self {
        Self {
            fov_degrees: 70.0,
            brightness: 0.0,
            display_mode: DisplayMode::default(),
            exclusive_size: ScreenSize::default(),
            vsync: true,
            frame_cap: FrameCap::default(),
            max_fps: 120,
            anti_aliasing: AntiAliasing::default(),
            animated_textures: true,
            animated_blocks: true,
            skip_covered: true,
            skip_turned: true,
            renderer: Renderer::default(),
            memory_limit_mib: 3_072,
            memory_notice_s: 20,
        }
    }
}

impl VideoSettings {
    fn window_mode(&self, screen: MonitorSelection, screens: &Screens) -> WindowMode {
        match self.display_mode {
            DisplayMode::Windowed => WindowMode::Windowed,
            DisplayMode::Fullscreen => WindowMode::BorderlessFullscreen(screen),
            DisplayMode::Exclusive => {
                WindowMode::Fullscreen(screen, screens.mode_for(self.exclusive_size))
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
}

/// The window the game opens with. A window being made is on no screen yet: over a whole screen,
/// it takes the main one ("the current one" would lose the exclusive mode).
pub fn first_window(video: &VideoSettings, place: &WindowSettings) -> Window {
    let mut window = Window {
        title: crate::GAME_TITLE.to_owned(),
        mode: video.window_mode(MonitorSelection::Primary, &Screens::default()),
        present_mode: video.present_mode(),
        ..default()
    };
    if window.mode == WindowMode::Windowed {
        place.place(&mut window);
    }
    window
}

/// Writes only what differs: the window's other values are the system's and the player's.
fn apply_to_window(
    settings: Res<'_, VideoSettings>,
    place: Res<'_, WindowSettings>,
    screens: Res<'_, Screens>,
    monitors: Query<'_, '_, &Monitor>,
    mut was_windowed: Local<'_, bool>,
    mut windows: Query<'_, '_, &mut Window, With<PrimaryWindow>>,
) {
    if !settings.is_changed() && !screens.is_changed() {
        return;
    }
    let mode = settings.window_mode(MonitorSelection::Current, &screens);
    let present_mode = settings.present_mode();
    for mut window in &mut windows {
        if window.mode != mode {
            window.mode = mode;
            // Later the system puts the window back where it was before the whole screen.
            if mode == WindowMode::Windowed && !*was_windowed {
                place.place(&mut window);
                placement::bring_back(&mut window, monitors.iter());
            }
        }
        *was_windowed |= mode == WindowMode::Windowed;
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

/// Every frame, so that a camera spawned later has it too; writes only a difference (Bevy
/// compiles the pipelines again for a camera whose sample count changed).
fn apply_anti_aliasing(
    settings: Res<'_, VideoSettings>,
    mut cameras: Query<'_, '_, &mut Msaa, With<Camera3d>>,
) {
    for mut msaa in &mut cameras {
        msaa.set_if_neq(settings.anti_aliasing.msaa());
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
    app.init_resource::<VideoSettings>()
        .init_resource::<WindowSettings>()
        .init_resource::<Screens>();
    // It limits the render world's frames: without one (the schedule tests) it cannot be added.
    if app.get_sub_app(RenderApp).is_some() {
        app.add_plugins(FramepacePlugin);
    }
    app.add_plugins((failure::plugin, give_back::plugin, memory::plugin));
    app.add_systems(Startup, renderer::warn_of_another).add_systems(
        Update,
        (
            (
                screens::follow_screens,
                placement::bring_back_first_window,
                apply_to_window,
                placement::remember_placement,
            )
                .chain(),
            apply_fov.before(crate::terrain::far::camera::fit_far_plane),
            // Bevy's check that no camera has both samples and order-independent transparency, which
            // none of ours has: a private system, in no set, that reads the same component.
            apply_anti_aliasing.ambiguous_with_all(),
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

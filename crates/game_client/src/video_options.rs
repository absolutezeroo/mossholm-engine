//! What the player chose of the picture: the `video` and `window` sections of `client.ron`.
//! `video` applies them, above; the terrain and the light read theirs.

pub mod view_distance;

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::fields::{FieldKind, FieldType, FieldValue, choices};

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

choices! {
    /// The graphics API.
    pub enum Renderer {
        #[default]
        Auto = "auto";
        Vulkan = "vulkan";
        Dx12 = "dx12";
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

/// How `client.ron` writes "the system's choice" of a size or of a place.
const AUTO: &str = "auto";

/// The size of exclusive fullscreen in pixels, or the screen's own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ScreenSize(pub Option<UVec2>);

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

/// The window's top-left corner in the desktop's pixels, or the system's choice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct WindowPlace(pub Option<IVec2>);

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

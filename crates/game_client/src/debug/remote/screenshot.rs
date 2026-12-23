//! `game/screenshot {"name"?: "..."}`: captures the window (or, without one, the
//! image the game draws into: [`super::offscreen`]) to
//! `<capture_dir>/<name>.png` and returns that absolute path at once. The capture lands a
//! frame or more later: the PNG is encoded on `AsyncComputeTaskPool` into `<name>.png.tmp`,
//! then renamed, so the final path appears only once the file is complete. Poll for it.
//!
//! An existing file of the same name is deleted first, so polling never sees an old image.

use std::path::{Path, PathBuf};

use bevy::{
    prelude::*,
    render::view::screenshot::{Screenshot, ScreenshotCaptured},
    tasks::AsyncComputeTaskPool,
};
use bevy_remote::{BrpError, BrpResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::offscreen::Offscreen;
use super::{RemoteSettings, add_method, invalid_params, parse_params, to_result};

pub const METHOD: &str = "game/screenshot";
/// Longest name. Not a tunable: a file-name bound.
pub const MAX_NAME_LEN: usize = 64;

pub fn plugin(app: &mut App) {
    add_method(app, METHOD, screenshot);
}

#[derive(Deserialize, Debug, Default)]
#[serde(deny_unknown_fields)]
struct Params {
    /// File name without extension: ASCII letters, digits, `-` and `_`. Default:
    /// `screenshot-<unix ms>`.
    name: Option<String>,
}

#[derive(Serialize, Debug)]
struct Answer {
    /// Absolute path of the PNG once written.
    path: PathBuf,
}

#[derive(thiserror::Error, Debug, PartialEq, Eq)]
pub enum ScreenshotError {
    #[error("`name` must be 1 to {MAX_NAME_LEN} ASCII letters, digits, '-' or '_'")]
    InvalidName,
    #[error("cannot prepare {path}: {error}")]
    Io { path: String, error: String },
}

impl From<ScreenshotError> for BrpError {
    fn from(error: ScreenshotError) -> Self {
        match error {
            ScreenshotError::InvalidName => invalid_params(error),
            ScreenshotError::Io { .. } => BrpError::internal(error),
        }
    }
}

/// Checks a requested name (no path separators, no `..`, no extension).
pub fn validate_name(name: &str) -> Result<(), ScreenshotError> {
    let valid = !name.is_empty()
        && name.len() <= MAX_NAME_LEN
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if valid {
        Ok(())
    } else {
        Err(ScreenshotError::InvalidName)
    }
}

fn screenshot(
    In(params): In<Option<Value>>,
    settings: Res<'_, RemoteSettings>,
    offscreen: Option<Res<'_, Offscreen>>,
    mut commands: Commands<'_, '_>,
) -> BrpResult {
    let params: Params = parse_params(params)?;
    let name = match params.name {
        Some(name) => {
            validate_name(&name)?;
            name
        }
        None => format!("screenshot-{}", unix_millis()),
    };
    let path = prepare(&settings.capture_dir, &name)?;
    let tmp = path.with_extension("png.tmp");
    let target = path.clone();
    // Without a window, the image the game draws into: a capture of the window that only exists
    // as data would never come.
    let screenshot = offscreen.map_or_else(Screenshot::primary_window, |offscreen| {
        Screenshot::image(offscreen.0.clone())
    });
    commands
        .spawn(screenshot)
        .observe(move |captured: On<'_, '_, ScreenshotCaptured>| {
            let image = captured.image.clone();
            let (tmp, target) = (tmp.clone(), target.clone());
            AsyncComputeTaskPool::get()
                .spawn(async move {
                    match write_png(image, &tmp, &target) {
                        Ok(()) => info!("debug remote: screenshot written to {}", target.display()),
                        Err(error) => warn!(
                            "debug remote: screenshot {} failed: {error}",
                            target.display()
                        ),
                    }
                })
                .detach();
        });
    to_result(&Answer { path })
}

/// Creates the folder, deletes a previous file of that name, and returns the absolute path.
fn prepare(dir: &Path, name: &str) -> Result<PathBuf, ScreenshotError> {
    let io = |path: &Path, error: std::io::Error| ScreenshotError::Io {
        path: path.display().to_string(),
        error: error.to_string(),
    };
    std::fs::create_dir_all(dir).map_err(|e| io(dir, e))?;
    let path = std::path::absolute(dir.join(format!("{name}.png"))).map_err(|e| io(dir, e))?;
    match std::fs::remove_file(&path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(io(&path, error)),
    }
    Ok(path)
}

/// Encodes `image` as an 8-bit RGB PNG into `tmp`, then renames it to `target` (same folder,
/// so the rename is atomic: a reader never sees a partial PNG).
pub fn write_png(image: Image, tmp: &Path, target: &Path) -> Result<(), String> {
    let dynamic = image.try_into_dynamic().map_err(|e| e.to_string())?;
    // Like Bevy's `save_to_disk`: the alpha channel of a window capture is meaningless.
    dynamic
        .to_rgb8()
        .save_with_format(tmp, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    std::fs::rename(tmp, target).map_err(|e| e.to_string())
}

pub(super) fn unix_millis() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis())
}

#[cfg(test)]
mod tests {
    use bevy::asset::RenderAssetUsages;
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
    use serde_json::json;

    use super::*;

    #[test]
    fn names_are_restricted_to_a_safe_file_name() {
        assert_eq!(validate_name("before-fix_2"), Ok(()));
        for bad in [
            "",
            "../x",
            "a/b",
            "a\\b",
            "a.png",
            "é",
            &"x".repeat(MAX_NAME_LEN + 1),
        ] {
            assert_eq!(
                validate_name(bad),
                Err(ScreenshotError::InvalidName),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn a_bad_name_is_an_invalid_params_error() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<RemoteSettings>();
        let id = app.world_mut().register_system(screenshot);
        let error = app
            .world_mut()
            .run_system_with(id, Some(json!({"name": "../escape"})))
            .unwrap()
            .unwrap_err();
        assert_eq!(error.code, bevy_remote::error_codes::INVALID_PARAMS);
        let error = app
            .world_mut()
            .run_system_with(id, Some(json!({"nmae": "typo"})))
            .unwrap()
            .unwrap_err();
        assert_eq!(error.code, bevy_remote::error_codes::INVALID_PARAMS);
    }

    #[test]
    fn the_png_is_complete_under_its_final_name() {
        let dir =
            std::env::temp_dir().join(format!("voxel-screenshot-test-{}", std::process::id()));
        let target = prepare(&dir, "shot").unwrap();
        assert!(target.is_absolute());
        let tmp = target.with_extension("png.tmp");
        let image = Image::new_fill(
            Extent3d {
                width: 4,
                height: 2,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            &[255, 0, 0, 255],
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::default(),
        );
        write_png(image, &tmp, &target).unwrap();
        assert!(!tmp.exists());
        let decoded = image::open(&target).unwrap().to_rgb8();
        assert_eq!(decoded.dimensions(), (4, 2));
        assert_eq!(decoded.get_pixel(0, 0).0, [255, 0, 0]);
        // A second request for the same name deletes the old file first.
        assert_eq!(prepare(&dir, "shot").unwrap(), target);
        assert!(!target.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

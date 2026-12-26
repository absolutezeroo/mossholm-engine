//! `cargo xtask bench-world [SCENE] [--worlds DIR]`: makes the world of a scene of `perf/scenes/`
//! (machines that never stop, falling water, shapes, lamps), that `cargo xtask fly-bench --world
//! SCENE` then flies over. The world is the work of `game`'s `bench_world` example (this crate is std
//! only, it cannot write one), built as the game a flight measures: only the example compiles.
//!
//! It is kept in `target/fly-bench/scenes/`, never played: a game changes the world it runs, so
//! each flight takes a copy ([`fresh_copy`]) and begins from the same one. `--worlds` puts one
//! elsewhere, to walk in it by hand.

use std::fs;
use std::path::{Path, PathBuf};

use crate::content_report::absolute;
use crate::{Result, cargo, workspace_root};

/// The scene of a command that names none.
const DEFAULT_SCENE: &str = "machines";

pub const USAGE: &str = "cargo xtask bench-world [SCENE] [--worlds DIR]
  Makes the world of perf/scenes/SCENE.ron (default machines: signals, pistons, falling
  water, dark halls with blinking lamps, houses, on flat ground around the spawn), again if it
  was made before; `fly-bench --world SCENE` flies over a copy of it. Scene `land` is the
  generated land as it is the day it is made, for flights over terrain that streams in: later
  changes of the generator's settings do not reach it.
  --worlds DIR       makes it there instead, as world bench-SCENE, to play in it by hand; refused
                     when DIR has one already";

/// Where the scenes' worlds are kept, as they were made.
fn scenes(root: &Path) -> PathBuf {
    root.join("target").join("fly-bench").join("scenes")
}

/// The folder of a scene's world.
pub fn world_of(scene: &str) -> String {
    format!("bench-{scene}")
}

/// Whether `name` can be a scene's: a world's folder has it, and a path never does.
pub fn is_scene_name(name: &str) -> bool {
    (1..=24).contains(&name.len())
        && name
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}

pub fn run(args: &[String]) -> Result<()> {
    let (scene, worlds) = parse(args)?;
    let root = workspace_root();
    let file = root.join("perf/scenes").join(format!("{scene}.ron"));
    if !file.is_file() {
        return Err(format!("no scene {}", file.display()));
    }
    let worlds = if let Some(folder) = worlds {
        let cwd = std::env::current_dir().map_err(|e| format!("current folder: {e}"))?;
        absolute(&folder, &cwd)
    } else {
        // Only what this command made is there.
        let old = scenes(&root).join(world_of(&scene));
        if old.exists() {
            fs::remove_dir_all(&old).map_err(|e| format!("removing {}: {e}", old.display()))?;
        }
        scenes(&root).display().to_string()
    };
    fs::create_dir_all(&worlds).map_err(|e| format!("creating {worlds}: {e}"))?;
    cargo(&[
        "run",
        "--quiet",
        "-p",
        "game",
        "--profile",
        "profiling",
        "--features",
        "debug_remote",
        "--example",
        "bench_world",
        "--",
        &file.display().to_string(),
        &worlds,
    ])
}

/// The scene's name, and the folder asked for.
fn parse(args: &[String]) -> Result<(String, Option<String>)> {
    let (mut scene, mut worlds) = (None, None);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--worlds" => {
                let folder = args.next().ok_or("--worlds needs a folder")?;
                worlds = Some(folder.clone());
            }
            name if scene.is_none() && is_scene_name(name) && !name.starts_with('-') => {
                scene = Some(name.to_owned());
            }
            other => return Err(format!("bench-world: what is `{other}`?\n\n{USAGE}")),
        }
    }
    Ok((scene.unwrap_or_else(|| DEFAULT_SCENE.to_owned()), worlds))
}

/// Puts the world of `scene` in the folder `worlds`, as it was made, over the copy an earlier flight
/// changed.
pub fn fresh_copy(root: &Path, scene: &str, worlds: &Path) -> Result<()> {
    let made = scenes(root).join(world_of(scene));
    if !made.is_dir() {
        return Err(format!(
            "the world of scene {scene} is not made yet: cargo xtask bench-world {scene}"
        ));
    }
    let copy = worlds.join(world_of(scene));
    if copy.exists() {
        fs::remove_dir_all(&copy).map_err(|e| format!("removing {}: {e}", copy.display()))?;
    }
    copy_folder(&made, &copy)
}

fn copy_folder(from: &Path, to: &Path) -> Result<()> {
    let failed = |e: std::io::Error| format!("copying {}: {e}", from.display());
    fs::create_dir_all(to).map_err(failed)?;
    for entry in fs::read_dir(from).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        let target = to.join(entry.file_name());
        if entry.file_type().map_err(failed)?.is_dir() {
            copy_folder(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target).map_err(failed)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scene_is_named_or_the_default_one() {
        let read = |args: &[&str]| parse(&args.iter().map(|&a| a.to_owned()).collect::<Vec<_>>());
        assert_eq!(read(&[]), Ok(("machines".to_owned(), None)));
        assert_eq!(
            read(&["caves-2", "--worlds", "w"]),
            Ok(("caves-2".to_owned(), Some("w".to_owned())))
        );
        for bad in [
            &["../x"][..],
            &["a", "b"],
            &["--worlds"],
            &["--other"],
            &["A"],
            &[""],
        ] {
            assert!(read(bad).is_err(), "{bad:?}");
        }
    }

    /// What a flight left in its copy is gone at the next one, and the world made is never touched.
    #[test]
    fn each_flight_begins_from_the_world_as_it_was_made() {
        let root = std::env::temp_dir().join(format!("xtask-bench-world-{}", std::process::id()));
        let worlds = root.join("worlds");
        assert!(fresh_copy(&root, "a", &worlds).is_err(), "not made");
        let made = scenes(&root).join("bench-a");
        fs::create_dir_all(made.join("inside")).unwrap();
        fs::write(made.join("inside/file"), "made").unwrap();
        for _ in 0..2 {
            fresh_copy(&root, "a", &worlds).unwrap();
            let copy = worlds.join("bench-a");
            assert_eq!(
                fs::read_to_string(copy.join("inside/file")).unwrap(),
                "made"
            );
            assert!(!copy.join("left").exists());
            fs::write(copy.join("inside/file"), "played").unwrap();
            fs::write(copy.join("left"), "").unwrap();
        }
        assert_eq!(
            fs::read_to_string(made.join("inside/file")).unwrap(),
            "made"
        );
        fs::remove_dir_all(&root).unwrap();
    }
}

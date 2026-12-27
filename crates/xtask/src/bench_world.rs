//! `cargo xtask bench-world [SCENE] [--worlds DIR]`: makes the world of a scene of `perf/scenes/`
//! (machines that never stop, falling water, shapes, lamps, items), or of `all`, that `cargo xtask fly-bench --world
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
/// The build `fly-bench` plays.
const BUILD: [&str; 6] = [
    "-p",
    "game",
    "--profile",
    "profiling",
    "--features",
    "debug_remote",
];
/// What stands for every scene.
const ALL: &str = "all";
/// The scenes `fly-bench --suite` plays, each with thousands of one thing at work, then the one with
/// some of each.
pub const SUITE: [&str; 6] = ["signals", "lamps", "pistons", "water", "items", "machines"];
/// The generated land, for flights.
const LAND: &str = "land";

pub const USAGE: &str = "cargo xtask bench-world [SCENE] [--worlds DIR]
  Makes the world of perf/scenes/SCENE.ron (default machines: signals, pistons, falling
  water, dark halls with blinking lamps, houses, on flat ground north of the spawn), again if it
  was made before; `fly-bench --world SCENE` flies over a copy of it. Scenes signals, lamps,
  pistons, water and items have thousands of one of them each. Scene `land` is the
  generated land as it is the day it is made, for flights over terrain that streams in: later
  changes of the generator's settings do not reach it. SCENE `all`: every one of them (`land`
  only if it is not there yet), what
  `fly-bench --suite` needs. It builds the game too (target/profiling/game): a game older than
  a world may not open it.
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
    // The game with the maker, from the same code: an older game refuses a world of a newer schema.
    println!("bench-world: building the game and what makes its worlds");
    let mut build = vec!["build"];
    build.extend(BUILD);
    build.extend(["--bins", "--example", "bench_world"]);
    cargo(&build)?;
    if scene == ALL {
        // The land is the one of the day it was made: flights are compared over the same.
        let kept = worlds.is_none() && scenes(&workspace_root()).join(world_of(LAND)).is_dir();
        if kept {
            println!("bench-world: `{LAND}` stays as it is; name it alone to make it again");
        }
        return SUITE
            .into_iter()
            .chain((!kept).then_some(LAND))
            .try_for_each(|scene| make(scene, worlds.as_deref()));
    }
    make(&scene, worlds.as_deref())
}

/// Makes the world of `scene`, in the folder `worlds` if one was asked for.
fn make(scene: &str, worlds: Option<&str>) -> Result<()> {
    let root = workspace_root();
    let file = root.join("perf/scenes").join(format!("{scene}.ron"));
    if !file.is_file() {
        return Err(format!("no scene {}", file.display()));
    }
    let worlds = if let Some(folder) = worlds {
        let cwd = std::env::current_dir().map_err(|e| format!("current folder: {e}"))?;
        absolute(folder, &cwd)
    } else {
        // Only what this command made is there.
        let old = scenes(&root).join(world_of(scene));
        if old.exists() {
            fs::remove_dir_all(&old).map_err(|e| format!("removing {}: {e}", old.display()))?;
        }
        scenes(&root).display().to_string()
    };
    fs::create_dir_all(&worlds).map_err(|e| format!("creating {worlds}: {e}"))?;
    let file = file.display().to_string();
    let mut run = vec!["run", "--quiet"];
    run.extend(BUILD);
    run.extend(["--example", "bench_world", "--", &file, &worlds]);
    cargo(&run)
}

/// What a flight over `scene` changes of the settings, the fields of `server.ron` then `client.ron`'s,
/// for all of it to be at work and seen: by default the items beyond 128 blocks are not told of, and 512
/// of them move in a tick.
pub fn settings_of(scene: &str) -> Option<(&'static str, &'static str)> {
    (scene == "items").then_some((
        "lying_told_radius: 12, lying_moved_per_tick: 4096",
        "lying: (distance: 384, most: 8192)",
    ))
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

/// Refused unless the worlds of all `needed` scenes are made.
pub fn all_made(root: &Path, needed: &[&str]) -> Result<()> {
    let missing: Vec<&str> = (needed.iter().copied())
        .filter(|scene| !scenes(root).join(world_of(scene)).is_dir())
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    Err(format!(
        "the worlds of these scenes are not made yet: {}; cargo xtask bench-world all makes every one",
        missing.join(", ")
    ))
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

    /// A scene that is added is made with the others, and played by the suite.
    #[test]
    fn every_scene_of_the_repository_is_known() {
        let mut files: Vec<String> = fs::read_dir(workspace_root().join("perf/scenes"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .map(|path| path.file_stem().unwrap().to_string_lossy().into_owned())
            .collect();
        files.sort_unstable();
        let mut known: Vec<&str> = SUITE.into_iter().chain([LAND]).collect();
        known.sort_unstable();
        assert_eq!(files, known);
        assert!(known.iter().all(|scene| is_scene_name(scene)));
    }

    /// What a flight left in its copy is gone at the next one, and the world made is never touched.
    #[test]
    fn each_flight_begins_from_the_world_as_it_was_made() {
        let root = std::env::temp_dir().join(format!("xtask-bench-world-{}", std::process::id()));
        let worlds = root.join("worlds");
        assert!(fresh_copy(&root, "a", &worlds).is_err(), "not made");
        let made = scenes(&root).join("bench-a");
        fs::create_dir_all(made.join("inside")).unwrap();
        assert_eq!(all_made(&root, &["a"]), Ok(()));
        let missing = all_made(&root, &["b", "a", "c"]).unwrap_err();
        assert!(missing.contains(": b, c;"), "{missing}");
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

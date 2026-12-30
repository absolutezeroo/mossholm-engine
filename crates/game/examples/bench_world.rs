//! `cargo run -p game --profile profiling --features debug_remote --example bench_world --
//! <scene.ron> <worlds dir>` (what `cargo xtask bench-world` runs: built as the game a flight
//! measures, so that nothing it is built on compiles again): makes world `bench-<scene>` in that folder and lays the scene
//! in it (`game_server::scene`), with cheats allowed, so that `cargo xtask fly-bench --world <scene>`
//! may fly there. Refuses a folder that already has the world: one a game ran in is no longer the
//! scene.

use std::path::PathBuf;

use anyhow::{Context, ensure};
use game_server::{env, scene};

/// The scenes' land: any would do, a scene covers the spawn's.
const SEED: &str = "42";

#[expect(clippy::print_stdout, reason = "the report is this tool's output")]
fn main() -> anyhow::Result<()> {
    let mut args = std::env::args_os().skip(1).map(PathBuf::from);
    let (Some(file), Some(worlds), None) = (args.next(), args.next(), args.next()) else {
        anyhow::bail!("usage: bench_world <scene.ron> <worlds dir>");
    };
    let text =
        std::fs::read_to_string(&file).with_context(|| format!("reading {}", file.display()))?;
    let scene: scene::Scene =
        ron::from_str(&text).with_context(|| format!("reading {}", file.display()))?;
    let name = file
        .file_stem()
        .and_then(|stem| stem.to_str())
        .context("a scene file has a name")?;
    let world = format!("bench-{name}");
    let folder = worlds.join(&world);
    ensure!(
        !folder.exists(),
        "{} already exists: remove it first",
        folder.display()
    );
    let worlds = worlds.display().to_string();
    // Nothing else of the environment: the same world whoever makes it.
    let lookup = |name: &str| match name {
        env::WORLDS_DIR => Some(worlds.clone()),
        env::WORLD => Some(world.clone()),
        env::SEED => Some(SEED.to_owned()),
        _ => None,
    };
    let mut config = game_server::load_integrated(&lookup)?.config;
    config.allow_cheats.value = true;
    let packs = game_server::packs_to_load(&config)?;
    let (content, worldgen) = game_server::load_content(&config.content_dir.value, &packs)?;
    let opened = game_server::open_world(&config.world_to_open(), &content, &worldgen)?;
    let mut store =
        game_server::open_world_database(&config.world_store_settings(), opened, &content)?;
    let laid = scene::lay_scene(&mut store.world, &scene)?;
    store.closer.close().context("closing the world")?;
    println!(
        "{}: {} blocks and {} stacks of items in {} chunks around {:?}",
        folder.display(),
        laid.blocks,
        laid.stacks,
        laid.chunks,
        laid.origin
    );
    Ok(())
}

//! `cargo run -p game_server --release --example prefill_world -- --seed 321`: writes world
//! `bench-321` (where `cargo xtask fly-bench --seed 321` opens it: `worlds/` in the working
//! directory, the repository root) with the generated cylinder around its spawn chunk saved
//! in its database, every chunk a checkpoint (step S4b-5e of
//! `reports/Chunk existence index.md`). The saved-world runs of acceptance C fly over it: the
//! fill reads every chunk back instead of generating it. A chunk the world already saved is
//! never overwritten, so it can run again on the same world.
//!
//! Options: `--seed N` (required), `--radius N` chunks (default: the single player's largest
//! view distance plus the server's retained margin, 32 + 2), `--half-height N` chunks
//! (default: the configured `streaming_half_height` plus that margin, 4 + 2), `--threads N`
//! generation threads (default: half the cores, to leave the machine usable). The rest of the configuration comes from the
//! environment like the `game` binary's (`load_integrated`).

use anyhow::{Context, bail};
use game_server::{
    MAX_PREFILL_HALF_HEIGHT, MAX_PREFILL_RADIUS, MAX_STREAMING_RADIUS, STREAMING_HYSTERESIS, env,
};

struct Options {
    seed: u64,
    /// `None`: from the configuration (see the module docs).
    radius: Option<i32>,
    half_height: Option<i32>,
    threads: usize,
}

fn options() -> anyhow::Result<Options> {
    let mut seed = None;
    let mut options = Options {
        seed: 0,
        radius: None,
        half_height: None,
        threads: std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).max(1)),
    };
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        let value = args
            .next()
            .with_context(|| format!("{flag} needs a value"))?;
        let number = || -> anyhow::Result<i64> {
            value
                .parse()
                .with_context(|| format!("{flag}: `{value}` is not a number"))
        };
        match flag.as_str() {
            "--seed" => seed = Some(value.parse().context("--seed: not a u64")?),
            "--radius" => {
                let max = i64::from(MAX_PREFILL_RADIUS);
                options.radius = Some(i32::try_from(number()?.clamp(1, max))?);
            }
            "--half-height" => {
                let max = i64::from(MAX_PREFILL_HALF_HEIGHT);
                options.half_height = Some(i32::try_from(number()?.clamp(0, max))?);
            }
            "--threads" => options.threads = usize::try_from(number()?.clamp(1, 256))?,
            other => bail!(
                "unknown option `{other}` (--seed N, --radius N, --half-height N, --threads N)"
            ),
        }
    }
    options.seed = seed.context("--seed N is required: the world is `bench-N`")?;
    Ok(options)
}

#[expect(
    clippy::print_stdout,
    reason = "a command-line tool run by hand: its report is its output (no log subscriber)"
)]
fn main() -> anyhow::Result<()> {
    let options = options()?;
    let (world_name, seed) = (format!("bench-{}", options.seed), options.seed.to_string());
    // The world `fly-bench --seed N` opens: the same variables, the rest of the environment as
    // the `game` binary reads it.
    let lookup = |name: &str| match name {
        env::WORLD => Some(world_name.clone()),
        env::SEED => Some(seed.clone()),
        other => game_server::process_env(other),
    };
    let mut config = game_server::load_integrated(&lookup)?.config;
    // `fly-bench` flies through this world: it must allow cheats. A world made
    // before the setting already does.
    config.allow_cheats.value = true;
    // The cylinder the integrated server keeps around a player standing at the spawn point:
    // its largest view distance and the configured half-height, plus the retained margin.
    let radius = options
        .radius
        .unwrap_or(MAX_STREAMING_RADIUS + STREAMING_HYSTERESIS);
    let half_height = options
        .half_height
        .unwrap_or(config.streaming_half_height.value + STREAMING_HYSTERESIS);
    let packs = game_server::packs_to_load(&config)?;
    let (content, worldgen) = game_server::load_content(&config.content_dir.value, &packs)?;
    let opened = game_server::open_world(&config.world_to_open(), &content, &worldgen)?;
    let mut store =
        game_server::open_world_database(&config.world_store_settings(), opened, &content)?;
    // Never writes a seam into a world nobody agreed to give one.
    game_server::new_land::accept_new_land(&mut store.world, None)?;
    let world = &store.world;
    let generator = world
        .generator()
        .context("world generator")?
        .with_column_cache(config.worldgen_column_cache.value);
    // Absolute: `fly-bench` runs the game from the repository root, so a world written from
    // another folder is not the one it opens.
    let folder = std::path::absolute(&world.dir).unwrap_or_else(|_| world.dir.clone());
    println!(
        "prefilling world {world_name} ({}): radius {radius}, half-height {half_height}, {} \
         threads",
        folder.display(),
        options.threads
    );
    let done = game_server::prefill_world(
        &mut store.world,
        generator,
        radius,
        half_height,
        options.threads,
    )?;
    store.closer.close().context("closing the world")?;
    println!(
        "around chunk {:?}: {} chunks, {} written, {} already saved, {:.1} s",
        done.centre,
        done.chunks,
        done.written,
        done.kept,
        done.elapsed.as_secs_f64()
    );
    Ok(())
}

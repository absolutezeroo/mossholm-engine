//! Workspace automation (`cargo xtask` pattern, alias in `.cargo/config.toml`).
//!
//! Commands:
//! - `cargo xtask ci`: runs the CI checks locally.
//! - `cargo xtask all`: what follows a change: lint, every generated file written again, checks, tests and the
//!   content report, all summed up at the end ([`all`]).
//! - `cargo xtask check`: fast loop (`cargo check --workspace --all-targets`).
//! - `cargo xtask deps-check`: checks the layering rules between crates: each crate's direct
//!   workspace dependencies against its allowlist ([`ALLOWED_DEPS`]), and crates forbidden
//!   anywhere in a crate's normal dependency tree ([`FORBIDDEN_DEPS`]).
//! - `cargo xtask dist [--check | --dry-run] [--private]`: the game as an archive for this system,
//!   with the licences of everything in it; or only what it would hold ([`dist`]).
//! - `cargo xtask env-check`: environment variables read only by the configuration layers
//!   (INV-22, [`env_check`]).
//! - `cargo xtask engine-names`: engine code names only the engine pack's built-ins, never the
//!   game's content (INV-16, ADR 0039, [`engine_names`]).
//! - `cargo xtask sync-skills [--check]`: copies `.agents/skills` to `.claude/skills`
//!   (or checks that they are identical).
//! - `cargo xtask protocol-check [base]`: if a wire format golden snapshot
//!   changed or was deleted since `base` (default [`protocol_check::MAIN_BRANCH`]), or was added
//!   along with a change to a wire source ([`protocol_check::WIRE_SOURCES`]), requires a
//!   `PROTOCOL_VERSION` bump and a changelog entry; a golden added alone (new coverage)
//!   requires the changelog entry only. `--pins` compares every format's goldens with the ones
//!   its version was given to, and needs no base; `--pin` writes them for a new version
//!   ([`protocol_check::pins`]).
//! - `cargo xtask config-template [--check]`: writes (or checks) `config/server.ron.example`
//!   and `config/client.ron.example`, the default server configuration and client settings
//!   printed by `game_server --print-config-template` and `game_client
//!   --print-config-template` ([`config_template::CONFIG_EXAMPLES`]).
//! - `cargo xtask codemap [--check]`: writes `docs/CODEMAP.md` and `target/codemap/index.html`,
//!   the modules of every crate and what uses what, read from the sources (or checks that the
//!   committed Markdown is up to date) ([`codemap`]).
//! - `cargo xtask pack-reference [--check]`: writes `docs/pack-reference/`, what each file of a
//!   pack may hold, read from the types of `game_content` (or checks that the committed pages are up
//!   to date) ([`pack_reference`]).
//! - `cargo xtask script-api [--check]`: writes `wit/mossholm.wit` and `docs/script-api/`, what
//!   a mod's script sees and may ask, from `game_content::script_api` (or checks them)
//!   ([`script_api`]).
//! - `cargo xtask modding-surface`: `docs/MODDING_SURFACE.md` says what packs and scripts can do with every
//!   kind of file and every module of the script API ([`modding_surface`]).
//! - `cargo xtask script-guest`: builds `crates/game_script/guest/mossholm.wasm`, the script
//!   runtime's guest, with wasi-sdk ([`script_guest`]).
//! - `cargo xtask fly-bench <game executable> [options]`: a fixed flight through streamed
//!   terrain over the game's debug channel, then frame time percentiles, distance, chunks and
//!   rendering diagnostics; `--compare a.jsonl b.jsonl` puts runs side by side
//!   ([`fly_bench`]).
//! - `cargo xtask menu-check <game executable> [options]`: the title screen loop on the real
//!   game over its debug channel (Solo, play, leave, Solo again, Quit), screenshots, then no
//!   `ERROR` line and the world unlocked ([`menu_check`]).
//! - `cargo xtask content-report [--content DIR] [--game ID] [--out FILE] [--against FILE]`: the
//!   content report of a game and the packs made for it (ids, preimage bytes, longest keys, texture layers, per block type) and
//!   what changed since an earlier report, through `game_content`'s `content_report` example
//!   ([`content_report`]).
//! - `cargo xtask families [--pack DIR] [--check]`: writes (or checks) the block and appearance
//!   files of the pack's families, through `game_content`'s `families` example ([`families`]).
//! - `cargo xtask grow [--check]`: grows (or checks) the packs' program libraries from
//!   `tools/grower/*.ron`, through `game_content`'s `grow_programs` example ([`grow`]).
//! - `cargo xtask perf budgets --check | gate | calibrate | accept`: the performance budgets as
//!   data (`perf/budgets.json`), the regression gate and its history
//!   (`reports/Performance regression tooling.md`) ([`perf`]).
//! - `cargo xtask profile [capture] [--query NAME|SQL]`: a capture of the profiler (ADR 0077), its
//!   summary or answers in SQL ([`profile`]).
//! - `cargo xtask qa issues | replay <run folder>`: the playtest runs that did not pass, grouped by what
//!   went wrong, and one of them played again (`docs/specs/playtesting.md`) ([`qa`]);
//!   `qa content [pack]`: what the files of a pack promise, played, and what nobody checked.
//! - `cargo xtask quality diff [--base REVISION] [--head REVISION]`: what a change does to the shape of the code
//!   (long functions, ways round between domains, what to test), to read: it fails for nothing it finds
//!   (`docs/specs/quality-report.md`) ([`quality`]).
//! - `cargo xtask bench-world [scene] [--worlds DIR]`: the world of a scene of `perf/scenes/`, that
//!   `fly-bench --world` flies over, through `game`'s `bench_world` example ([`bench_world`]).
//! - `cargo xtask creature-lab <kind>[=count] ... [--days N]`: creatures lived in on a flat field, without the
//!   game (ADR 0097), through `game_server`'s `creature_lab` example ([`creature_lab`]).
//! - `cargo xtask world-check <world> [--content DIR]`: what a world needs before it opens
//!   with the content's packs, without opening it (ADR 0037), through `game_server`'s `world_check` example
//!   ([`world_check`]).
//! - `cargo xtask mod-new <id>`: a new mod in the content folder ([`mod_new`]).
//! - `cargo xtask mod-test <id>`: a mod loaded as the server does and its scenarios played,
//!   through `game_server`'s `mod_test` example ([`mod_test`]).
//! - `cargo xtask loot <block> [options]`: how what a block gives when it goes is drawn, entry by entry,
//!   through `game_server`'s `loot` example ([`loot`]).
//! - `cargo xtask world-report [options]`: the whole world drawn and measured for some seeds, with
//!   another settings file beside the content's, through `game_worldgen`'s `worldmap` example
//!   ([`world_report`]).
//!
//! Deliberately dependency-free.

#![warn(clippy::too_many_arguments)]
#![expect(
    clippy::print_stdout,
    reason = "a command-line tool: stdout is its output, there is no `tracing` subscriber"
)]

mod all;
mod bench_world;
mod ci;
mod codemap;
mod config_template;
mod content_report;
mod creature_lab;
mod deps_check;
mod dist;
mod engine_names;
mod env_check;
mod families;
mod fly_bench;
mod grow;
#[cfg(test)]
mod home_paths;
mod json;
mod load_test;
mod long_tests;
mod loot;
mod menu_check;
mod mod_new;
mod mod_test;
mod modding_surface;
mod mossmeta;
mod pack_reference;
mod perf;
mod profile;
mod protocol_check;
mod qa;
mod quality;
mod script_api;
mod script_guest;
mod sync_skills;
mod target_gc;
mod world_check;
mod world_report;

use ci::ci;
use config_template::config_template;
use deps_check::deps_check;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use sync_skills::sync_skills;

type Result<T> = std::result::Result<T, String>;

/// Features that only tests and load tests may turn on: `(crate, feature, why)`. No workspace
/// member may enable one through a normal or build dependency, through one of its own
/// features, nor may the crate list it in its `default` features (dev-dependencies may).
const TEST_ONLY_FEATURES: &[(&str, &str, &str)] = &[(
    "game_server",
    "load_test",
    "raises the player ceiling past what was measured (ADR 0030)",
)];

/// Crates forbidden in the (normal) dependency tree of a given crate.
const FORBIDDEN_DEPS: &[(&str, &[&str])] = &[
    // The headless server must never pull in rendering or windowing, nor the client. Only the
    // `game` binary combines client and server (ADR 0018); being binary-only, it cannot be a
    // dependency of anything.
    (
        "game_server",
        &[
            "wgpu",
            "bevy_render",
            "bevy_winit",
            "winit",
            "bevy_pbr",
            "game_client",
            "game",
        ],
    ),
    // The server depends on game_net: its lightyear features must not pull in rendering.
    (
        "game_net",
        &["wgpu", "bevy_render", "bevy_winit", "winit", "bevy_pbr"],
    ),
    // The client never talks to the database directly, never generates terrain (INV-21) and
    // never embeds the server (ADR 0018: only `game` assembles both).
    (
        "game_client",
        &[
            "game_persistence",
            "sqlx",
            "game_worldgen",
            "game_server",
            "game",
            // Mod code runs on the server only (INV-17).
            "mlua",
            "wasmtime",
            "wasmi",
        ],
    ),
    // Bots are headless clients: no rendering, no database, no server (ADR 0030).
    (
        "game_bots",
        &[
            "wgpu",
            "bevy_render",
            "bevy_winit",
            "winit",
            "bevy_pbr",
            "game_persistence",
            "sqlx",
            "game_worldgen",
            "game_server",
            "game_client",
            "game",
        ],
    ),
    // Pure crates stay Bevy-free (fast builds, fuzzable).
    ("game_protocol", &["bevy", "bevy_ecs", "bevy_app"]),
    ("game_voxel", &["bevy", "bevy_ecs", "bevy_app"]),
    ("game_persistence", &["bevy", "bevy_ecs", "bevy_app"]),
    ("game_content", &["bevy", "bevy_ecs", "bevy_app"]),
    // World generation is a pure function: no engine, no network, no rendering.
    (
        "game_worldgen",
        &[
            "bevy",
            "bevy_ecs",
            "bevy_app",
            "lightyear",
            "bevy_replicon",
            "wgpu",
            "bevy_render",
        ],
    ),
    // The simulation knows neither networking nor rendering.
    (
        "game_sim",
        &[
            "lightyear",
            "bevy_replicon",
            "wgpu",
            "bevy_render",
            "game_net",
            // Prediction would run mod code on the client too (INV-17).
            "mlua",
            "wasmtime",
            "wasmi",
        ],
    ),
];

/// Workspace crates each workspace crate may name as a direct normal or build dependency: the
/// "May depend on" column of the root `AGENTS.md` table (dependencies only go towards its
/// left). A member without a row here is an error, so a new crate is placed in the layering
/// before anything depends on it. External crates are not listed: [`FORBIDDEN_DEPS`] covers
/// them.
///
/// A dev-dependency may also name any crate reachable through these rows (a test may use what
/// its dependencies are built on), the crate itself (its own test-only features) and the
/// documented [`DEV_DEP_EXCEPTIONS`].
const ALLOWED_DEPS: &[(&str, &[&str])] = &[
    ("game_voxel", &[]),
    ("game_protocol", &["game_voxel"]),
    ("game_content", &["game_voxel"]),
    ("game_script", &["game_content"]),
    ("game_worldgen", &["game_voxel", "game_content"]),
    ("game_sim", &["game_voxel", "game_protocol", "game_content"]),
    ("game_net", &["game_protocol", "game_sim"]),
    ("game_persistence", &["game_protocol", "game_voxel"]),
    // Everything but the client (and the binaries).
    (
        "game_server",
        &[
            "game_voxel",
            "game_protocol",
            "game_content",
            "game_worldgen",
            "game_sim",
            "game_net",
            "game_persistence",
            "game_profiler",
            "game_profiler_bevy",
            "game_work",
            "game_script",
        ],
    ),
    // Everything but persistence, world generation (INV-21) and the server (ADR 0018).
    (
        "game_client",
        &[
            "game_voxel",
            "game_protocol",
            "game_content",
            "game_sim",
            "game_net",
            "game_profiler",
            "game_profiler_bevy",
            "game_work",
        ],
    ),
    // The only crate that depends on both the client and the server (ADR 0018), and on the
    // crates they are built on. Binary only: no row lists it.
    (
        "game",
        &[
            "game_voxel",
            "game_protocol",
            "game_content",
            "game_worldgen",
            "game_sim",
            "game_net",
            "game_persistence",
            "game_server",
            "game_client",
            "game_profiler",
            "game_profiler_bevy",
            "game_work",
        ],
    ),
    // Load-test bots (ADR 0030): a headless client's layer without rendering, content files
    // or the server. Binary and library; no row lists it.
    (
        "game_bots",
        &[
            "game_voxel",
            "game_protocol",
            "game_content",
            "game_sim",
            "game_net",
        ],
    ),
    // Where the time goes (ADR 0077), std only: any crate that runs work may use it, but the pure
    // and the deterministic ones, which never read a clock.
    ("game_profiler", &[]),
    // Its hold on Bevy's systems, headless.
    ("game_profiler_bevy", &["game_profiler"]),
    // The places the work behind the frame shares (ADR 0089), std only: it reads a clock too.
    ("game_work", &[]),
    // Std only.
    ("xtask", &[]),
];

/// Dev-dependencies allowed beyond the rule of [`ALLOWED_DEPS`]: `(crate, dependency, why)`.
const DEV_DEP_EXCEPTIONS: &[(&str, &str, &str)] = &[
    (
        "game_client",
        "game_server",
        "the real server in the same process, for the end-to-end tests (ADR 0018)",
    ),
    (
        "game_bots",
        "game_server",
        "the real server in the same process, for the bots' end-to-end tests (ADR 0030)",
    ),
];

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("all") => all::run(args.get(1..).unwrap_or_default()),
        Some("ci") => ci(),
        Some("check") => cargo(&["check", "--workspace", "--all-targets"]),
        Some("deps-check") => deps_check(),
        Some("dist") => dist::run(args.get(1..).unwrap_or_default()),
        Some("env-check") => env_check::run(),
        Some("engine-names") => engine_names::run(),
        Some("sync-skills") => sync_skills(args.iter().any(|a| a == "--check")),
        Some("protocol-check") => protocol_check::run(args.get(1..).unwrap_or_default()),
        Some("config-template") => config_template(args.iter().any(|a| a == "--check")),
        Some("pack-reference") => pack_reference::run(args.iter().any(|a| a == "--check")),
        Some("codemap") => codemap::run(args.iter().any(|a| a == "--check")),
        Some("script-api") => script_api::run(args.iter().any(|a| a == "--check")),
        Some("modding-surface") => modding_surface::run(),
        Some("script-guest") => script_guest::script_guest(),
        Some("fly-bench") => fly_bench::run(args.get(1..).unwrap_or_default()),
        Some("bench-world") => bench_world::run(args.get(1..).unwrap_or_default()),
        Some("load-test") => load_test::run(args.get(1..).unwrap_or_default()),
        Some("long-tests") => long_tests::run(args.get(1..).unwrap_or_default()),
        Some("menu-check") => menu_check::run(args.get(1..).unwrap_or_default()),
        Some("target-gc") => target_gc::run(args.get(1..).unwrap_or_default()),
        Some("content-report") => content_report::run(args.get(1..).unwrap_or_default()),
        Some("families") => families::run(args.get(1..).unwrap_or_default()),
        Some("grow") => grow::run(args.get(1..).unwrap_or_default()),
        Some("creature-lab") => creature_lab::run(args.get(1..).unwrap_or_default()),
        Some("world-check") => world_check::run(args.get(1..).unwrap_or_default()),
        Some("loot") => loot::run(args.get(1..).unwrap_or_default()),
        Some("world-report") => world_report::run(args.get(1..).unwrap_or_default()),
        Some("mod-new") => mod_new::run(args.get(1..).unwrap_or_default()),
        Some("mod-test") => mod_test::run(args.get(1..).unwrap_or_default()),
        Some("mossmeta") => mossmeta::run(args.get(1..).unwrap_or_default()),
        Some("perf") => perf::run(args.get(1..).unwrap_or_default()),
        Some("profile") => profile::run(args.get(1..).unwrap_or_default()),
        Some("qa") => qa::run(args.get(1..).unwrap_or_default()),
        Some("quality") => quality::run(args.get(1..).unwrap_or_default()),
        Some("help" | "--help" | "-h") | None => {
            print_help();
            Ok(())
        }
        Some(other) => Err(format!(
            "unknown command `{other}` (see `cargo xtask help`)"
        )),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("xtask: error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn print_help() {
    println!(
        "cargo xtask <command>\n\n  all                    what follows a change: lint, generated files, checks, tests (see below)\n  ci                     all CI checks\n  check                  cargo check --workspace --all-targets\n  deps-check             layering rules between crates\n  dist [options]         the game as an archive for this system, or what it would hold (see below)\n  env-check              environment read only by the configuration layers (INV-22)\n  engine-names           engine code names only the engine pack's built-ins (INV-16)\n  sync-skills [--check]  .agents/skills -> .claude/skills\n  protocol-check [base]  require a PROTOCOL_VERSION bump if the protocol changed\n                 [--pins | --pin]  each format's golden bytes against its version, without a base (or pin them)\n  config-template [--check]  write (or check) config/server.ron.example and config/client.ron.example\n  codemap [--check]      write (or check) docs/CODEMAP.md, and the graph target/codemap/index.html\n  pack-reference [--check]  write (or check) docs/pack-reference/: what each file of a pack may hold\n  script-api [--check]   write (or check) wit/ and docs/script-api/ from the script API's description\n  modding-surface        what packs and scripts can do with each subject is told (docs/MODDING_SURFACE.md)\n  script-guest           build the script runtime's guest again (needs wasi-sdk)\n  fly-bench <game exe> [options]  fixed flight, frame time percentiles (see below)\n  bench-world [scene]    the world fly-bench --world flies over (see below)\n  menu-check <game exe> [options]  the title screen loop on the real game (see below)\n  load-test [options]    one load test run: the load_test server and the bots, pinned, a verdict (ADR 0030)\n  long-tests [groups]    the tests the ordinary run leaves out (see below)\n  target-gc [options]    remove build artifacts no build touched for days (see below)\n  content-report [options]  the content report of a pack, and what changed since an earlier one (see below)\n  families [--check]     write (or check) the block files of the pack's families (see below)\n  grow [--check]         grow (or check) the packs' program libraries (see below)\n  world-check <world>    what a world needs before it opens with the pack (see below)\n  mod-new <id>           a new mod: a block, its script and a test (see below)\n  mod-test <id>          a mod loaded and its scenarios played, without the game (see below)\n  creature-lab <kind>    creatures lived in without the game: what they do of their days (see below)\n  loot <block> [options] how what a block gives is drawn, entry by entry (see below)\n  world-report [options]  the whole world drawn and measured, settings side by side (see below)\n  mossmeta <files>       .mossmeta files from a Minecraft pack's .mcmeta ones (see below)\n  perf <subcommand>      performance budgets and gate (see below)\n  profile [capture] [options]  a capture of the profiler: its summary, or questions (see below)\n  qa <subcommand>        the playtest runs that did not pass, one played again, a pack checked (see below)\n  quality diff [options] what a change does to the shape of the code, to read (see below)\n\n{}\n\n{}\n\n{}\n\n{}\n\n{}\n\n{}\n\n{}\n\n{}\n\n{}\n\n{}\n\n{}\n\n{}\n\n{}\n\n{}\n\n{}\n\n{}\n\n{}\n\n{}\n\n{}\n\n{}\n\n{}",
        all::USAGE,
        fly_bench::USAGE,
        bench_world::USAGE,
        menu_check::USAGE,
        target_gc::USAGE,
        content_report::USAGE,
        families::USAGE,
        grow::USAGE,
        world_check::USAGE,
        creature_lab::USAGE,
        world_report::USAGE,
        mod_new::USAGE,
        mod_test::USAGE,
        loot::USAGE,
        mossmeta::USAGE,
        perf::USAGE,
        profile::USAGE,
        qa::USAGE,
        quality::USAGE,
        long_tests::USAGE,
        dist::USAGE
    );
}

fn workspace_root() -> PathBuf {
    // crates/xtask -> workspace root
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest
        .ancestors()
        .nth(2)
        .map_or_else(|| manifest.to_path_buf(), Path::to_path_buf)
}

fn cargo(args: &[&str]) -> Result<()> {
    run("cargo", args)
}

/// `cargo` with its own target folder, `target/<name>`: a build with test-only features (the
/// `load_test` server) never replaces the binaries of `target/debug`.
fn cargo_in_target(name: &str, args: &[&str]) -> Result<()> {
    println!("$ CARGO_TARGET_DIR=target/{name} cargo {}", args.join(" "));
    let root = workspace_root();
    let status = Command::new("cargo")
        .args(args)
        .env("CARGO_TARGET_DIR", root.join("target").join(name))
        .current_dir(&root)
        .status()
        .map_err(|e| format!("failed to run `cargo`: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("`cargo {}` failed ({status})", args.join(" ")))
    }
}

fn run(program: &str, args: &[&str]) -> Result<()> {
    println!("$ {program} {}", args.join(" "));
    let status = Command::new(program)
        .args(args)
        .current_dir(workspace_root())
        .status()
        .map_err(|e| format!("failed to run `{program}`: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("`{program} {}` failed ({status})", args.join(" ")))
    }
}

fn output(program: &str, args: &[&str]) -> Result<String> {
    let out = Command::new(program)
        .args(args)
        .current_dir(workspace_root())
        .output()
        .map_err(|e| format!("failed to run `{program}`: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "`{program} {}` failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

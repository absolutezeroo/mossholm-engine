//! Workspace automation (`cargo xtask` pattern, alias in `.cargo/config.toml`).
//!
//! Commands:
//! - `cargo xtask ci`: runs the CI checks locally.
//! - `cargo xtask check`: fast loop (`cargo check --workspace --all-targets`).
//! - `cargo xtask deps-check`: checks the layering rules between crates: each crate's direct
//!   workspace dependencies against its allowlist ([`ALLOWED_DEPS`]), and crates forbidden
//!   anywhere in a crate's normal dependency tree ([`FORBIDDEN_DEPS`]).
//! - `cargo xtask env-check`: environment variables read only by the configuration layers
//!   (INV-22, [`env_check`]).
//! - `cargo xtask engine-names`: engine code names only the engine pack's built-ins, never the
//!   game's content (INV-16, ADR 0039, [`engine_names`]).
//! - `cargo xtask sync-skills [--check]`: copies `.agents/skills` to `.claude/skills`
//!   (or checks that they are identical).
//! - `cargo xtask protocol-check [base]`: if a wire format golden snapshot
//!   ([`WIRE_SNAPSHOTS`]) changed or was deleted since `base` (default [`MAIN_BRANCH`]), or was
//!   added along with a change to a wire source ([`WIRE_SOURCES`]), requires a
//!   `PROTOCOL_VERSION` bump and a changelog entry; a golden added alone (new coverage)
//!   requires the changelog entry only.
//! - `cargo xtask config-template [--check]`: writes (or checks) `config/server.ron.example`
//!   and `config/client.ron.example`, the default server configuration and client settings
//!   printed by `game_server --print-config-template` and `game_client
//!   --print-config-template` ([`CONFIG_EXAMPLES`]).
//! - `cargo xtask codemap [--check]`: writes `docs/CODEMAP.md` and `target/codemap/index.html`,
//!   the modules of every crate and what uses what, read from the sources (or checks that the
//!   committed Markdown is up to date) ([`codemap`]).
//! - `cargo xtask fly-bench <game executable> [options]`: a fixed flight through streamed
//!   terrain over the game's debug channel, then frame time percentiles, distance, chunks and
//!   rendering diagnostics; `--compare a.jsonl b.jsonl` puts runs side by side
//!   ([`fly_bench`]).
//! - `cargo xtask menu-check <game executable> [options]`: the title screen loop on the real
//!   game over its debug channel (Solo, play, leave, Solo again, Quit), screenshots, then no
//!   `ERROR` line and the world unlocked ([`menu_check`]).
//! - `cargo xtask content-report [--content DIR] [--out FILE] [--against FILE]`: the content
//!   report of a pack (ids, preimage bytes, longest keys, texture layers, per block type) and
//!   what changed since an earlier report, through `game_content`'s `content_report` example
//!   ([`content_report`]).
//! - `cargo xtask families [--pack DIR] [--check]`: writes (or checks) the block and appearance
//!   files of the pack's families, through `game_content`'s `families` example ([`families`]).
//! - `cargo xtask grow [--check]`: grows (or checks) the packs' program libraries from
//!   `tools/grower/*.ron`, through `game_content`'s `grow_programs` example ([`grow`]).
//! - `cargo xtask perf budgets --check | gate | calibrate | accept`: the performance budgets as
//!   data (`perf/budgets.json`), the regression gate and its history
//!   (`reports/Performance regression tooling.md`) ([`perf`]).
//! - `cargo xtask world-check <world> [--content DIR]`: what a world needs before it opens
//!   with the content's packs, without opening it (ADR 0037), through `game_server`'s `world_check` example
//!   ([`world_check`]).
//! - `cargo xtask world-report [options]`: the whole world drawn and measured for some seeds, with
//!   another settings file beside the content's, through `game_worldgen`'s `worldmap` example
//!   ([`world_report`]).
//!
//! Deliberately dependency-free.
#![expect(
    clippy::print_stdout,
    reason = "a command-line tool: stdout is its output, there is no `tracing` subscriber"
)]

mod codemap;
mod content_report;
mod engine_names;
mod env_check;
mod families;
mod fly_bench;
mod grow;
mod json;
mod load_test;
mod long_tests;
mod menu_check;
mod mossmeta;
mod perf;
mod target_gc;
mod world_check;
mod world_report;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use crate::json::Json;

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
        Some("ci") => ci(),
        Some("check") => cargo(&["check", "--workspace", "--all-targets"]),
        Some("deps-check") => deps_check(),
        Some("env-check") => env_check::run(),
        Some("engine-names") => engine_names::run(),
        Some("sync-skills") => sync_skills(args.iter().any(|a| a == "--check")),
        Some("protocol-check") => protocol_check(args.get(1).map_or(MAIN_BRANCH, String::as_str)),
        Some("config-template") => config_template(args.iter().any(|a| a == "--check")),
        Some("codemap") => codemap::run(args.iter().any(|a| a == "--check")),
        Some("fly-bench") => fly_bench::run(args.get(1..).unwrap_or_default()),
        Some("load-test") => load_test::run(args.get(1..).unwrap_or_default()),
        Some("long-tests") => long_tests::run(args.get(1..).unwrap_or_default()),
        Some("menu-check") => menu_check::run(args.get(1..).unwrap_or_default()),
        Some("target-gc") => target_gc::run(args.get(1..).unwrap_or_default()),
        Some("content-report") => content_report::run(args.get(1..).unwrap_or_default()),
        Some("families") => families::run(args.get(1..).unwrap_or_default()),
        Some("grow") => grow::run(args.get(1..).unwrap_or_default()),
        Some("world-check") => world_check::run(args.get(1..).unwrap_or_default()),
        Some("world-report") => world_report::run(args.get(1..).unwrap_or_default()),
        Some("mossmeta") => mossmeta::run(args.get(1..).unwrap_or_default()),
        Some("perf") => perf::run(args.get(1..).unwrap_or_default()),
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
        "cargo xtask <command>\n\n  ci                     all CI checks\n  check                  cargo check --workspace --all-targets\n  deps-check             layering rules between crates\n  env-check              environment read only by the configuration layers (INV-22)\n  engine-names           engine code names only the engine pack's built-ins (INV-16)\n  sync-skills [--check]  .agents/skills -> .claude/skills\n  protocol-check [base]  require a PROTOCOL_VERSION bump if the protocol changed\n  config-template [--check]  write (or check) config/server.ron.example and config/client.ron.example\n  codemap [--check]      write (or check) docs/CODEMAP.md, and the graph target/codemap/index.html\n  fly-bench <game exe> [options]  fixed flight, frame time percentiles (see below)\n  menu-check <game exe> [options]  the title screen loop on the real game (see below)\n  load-test [options]    one load test run: the load_test server and the bots, pinned, a verdict (ADR 0030)\n  long-tests [groups]    the tests the ordinary run leaves out (see below)\n  target-gc [options]    remove build artifacts no build touched for days (see below)\n  content-report [options]  the content report of a pack, and what changed since an earlier one (see below)\n  families [--check]     write (or check) the block files of the pack's families (see below)\n  grow [--check]         grow (or check) the packs' program libraries (see below)\n  world-check <world>    what a world needs before it opens with the pack (see below)\n  world-report [options]  the whole world drawn and measured, settings side by side (see below)\n  mossmeta <files>       .mossmeta files from a Minecraft pack's .mcmeta ones (see below)\n  perf <subcommand>      performance budgets and gate (see below)\n\n{}\n\n{}\n\n{}\n\n{}\n\n{}\n\n{}\n\n{}\n\n{}\n\n{}\n\n{}\n\n{}",
        fly_bench::USAGE,
        menu_check::USAGE,
        target_gc::USAGE,
        content_report::USAGE,
        families::USAGE,
        grow::USAGE,
        world_check::USAGE,
        world_report::USAGE,
        mossmeta::USAGE,
        perf::USAGE,
        long_tests::USAGE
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

fn has_cargo_subcommand(name: &str) -> bool {
    Command::new("cargo")
        .args([name, "--version"])
        .output()
        .is_ok_and(|o| o.status.success())
}

fn ci() -> Result<()> {
    cargo(&["fmt", "--all", "--check"])?;
    cargo(&[
        "clippy",
        "--workspace",
        "--all-targets",
        "--locked",
        "--",
        "-D",
        "warnings",
    ])?;
    if has_cargo_subcommand("nextest") {
        cargo(&[
            "nextest",
            "run",
            "--workspace",
            "--locked",
            "--no-tests=pass",
        ])?;
    } else {
        eprintln!(
            "xtask: cargo-nextest not found, falling back to `cargo test` (cargo install cargo-nextest --locked)"
        );
        cargo(&["test", "--workspace", "--locked"])?;
    }
    // Dev-only features are not built by the workspace runs above (features are opt-in):
    // the agent debug channel (ADR 0027).
    cargo(&[
        "clippy",
        "-p",
        "game_client",
        "-p",
        "game",
        "--features",
        "game_client/debug_remote,game/debug_remote",
        "--all-targets",
        "--locked",
        "--",
        "-D",
        "warnings",
    ])?;
    if has_cargo_subcommand("nextest") {
        cargo(&[
            "nextest",
            "run",
            "-p",
            "game_client",
            "--features",
            "debug_remote",
            "--locked",
            "debug::",
        ])?;
    } else {
        cargo(&[
            "test",
            "-p",
            "game_client",
            "--features",
            "debug_remote",
            "--locked",
            "debug::",
        ])?;
    }
    // The load test build (ADR 0030, step LT-3): its player ceiling and the configuration
    // rules that depend on it, in its own target folder (never the `target/debug` server).
    cargo_in_target(
        "load-test",
        &[
            "clippy",
            "-p",
            "game_server",
            "--features",
            "load_test",
            "--all-targets",
            "--locked",
            "--",
            "-D",
            "warnings",
        ],
    )?;
    let load_test_config = [
        "-p",
        "game_server",
        "--features",
        "load_test",
        "--locked",
        "config::",
    ];
    if has_cargo_subcommand("nextest") {
        cargo_in_target(
            "load-test",
            &[&["nextest", "run"][..], &load_test_config[..]].concat(),
        )?;
    } else {
        cargo_in_target(
            "load-test",
            &[&["test"][..], &load_test_config[..]].concat(),
        )?;
    }
    // nextest does not run doctests.
    cargo(&["test", "--doc", "--workspace", "--locked"])?;
    // Not run without its tool: the end says so, and fails.
    let deny = has_cargo_subcommand("deny");
    if deny {
        cargo(&["deny", "check"])?;
    }
    deps_check()?;
    env_check::run()?;
    engine_names::run()?;
    sync_skills(true)?;
    config_template(true)?;
    codemap::run(true)?;
    // The performance budgets are valid and name existing benches.
    perf::check_budgets()?;
    // The pack's generated block files are exactly its families' expansion (audit D05).
    families::run(&["--check".to_owned()])?;
    // The packs' program libraries are exactly what their growth settings grow (forests G1).
    grow::run(&["--check".to_owned()])?;
    if !deny {
        return Err(
            "local CI incomplete: every other step passed, but the licences and the known \
             vulnerabilities were not checked (cargo install cargo-deny --locked)"
                .to_owned(),
        );
    }
    println!("xtask: local CI OK");
    Ok(())
}

/// Committed default configuration files (ADR 0020), each generated by its binary itself
/// (`--print-config-template`), so xtask stays dependency-free: `(package, example file)`.
/// The client is built without features, so its `debug.gpu_timings` default is the one of a
/// player build.
const CONFIG_EXAMPLES: &[(&str, &str)] = &[
    ("game_server", "config/server.ron.example"),
    ("game_client", "config/client.ron.example"),
];

fn config_template(check: bool) -> Result<()> {
    for (package, example) in CONFIG_EXAMPLES {
        let template = output(
            "cargo",
            &[
                "run",
                "--quiet",
                "--locked",
                "--package",
                package,
                "--",
                "--print-config-template",
            ],
        )?;
        let path = workspace_root().join(example);
        if check {
            let committed =
                fs::read_to_string(&path).map_err(|e| format!("reading {example}: {e}"))?;
            // A checkout may have turned LF into CRLF.
            if committed.replace("\r\n", "\n") != template {
                return Err(format!(
                    "{example} is out of date: run `cargo xtask config-template` and commit it"
                ));
            }
            println!("xtask: {example} is up to date");
        } else {
            if let Some(dir) = path.parent() {
                fs::create_dir_all(dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
            }
            fs::write(&path, template).map_err(|e| format!("writing {example}: {e}"))?;
            println!("xtask: wrote {example}");
        }
    }
    Ok(())
}

fn deps_check() -> Result<()> {
    // `--no-deps`: the workspace members only, with the dependencies they declare.
    let metadata = output("cargo", &["metadata", "--format-version", "1", "--no-deps"])?;
    let metadata = Json::parse(&metadata).map_err(|e| format!("cargo metadata: {e}"))?;
    let (members, dependencies) = workspace_dependencies(&metadata)?;
    let mut violations =
        layering_violations(&members, &dependencies, ALLOWED_DEPS, DEV_DEP_EXCEPTIONS);
    violations.extend(test_only_feature_violations(&metadata, TEST_ONLY_FEATURES)?);
    for (krate, forbidden) in FORBIDDEN_DEPS {
        let tree = output(
            "cargo",
            &[
                "tree",
                "--package",
                krate,
                "--edges",
                "normal",
                "--prefix",
                "none",
                "--format",
                "{p}",
            ],
        )?;
        let names: BTreeSet<&str> = tree
            .lines()
            .filter_map(|line| line.split_whitespace().next())
            .collect();
        for bad in *forbidden {
            if names.contains(bad) {
                violations.push(format!("{krate} (transitively) depends on {bad}"));
            }
        }
    }
    if violations.is_empty() {
        println!("xtask: dependency rules OK");
        Ok(())
    } else {
        Err(format!(
            "dependency rules violated (see the workspace map of AGENTS.md and \
             ARCHITECTURE.md):\n  {}",
            violations.join("\n  ")
        ))
    }
}

/// How a dependency is declared: `[dependencies]`, `[build-dependencies]` or
/// `[dev-dependencies]` (target-specific tables included).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DepKind {
    Normal,
    Build,
    Dev,
}

impl DepKind {
    const fn label(self) -> &'static str {
        match self {
            Self::Normal => "dependency",
            Self::Build => "build-dependency",
            Self::Dev => "dev-dependency",
        }
    }
}

/// A dependency a workspace member declares on another member.
#[derive(Debug, Clone, PartialEq, Eq)]
struct WorkspaceDep {
    from: String,
    to: String,
    kind: DepKind,
}

/// The workspace members and their dependencies on each other, in `cargo metadata --no-deps`
/// order (its `packages` are exactly the members). A dependency's `name` is the package's,
/// even when the dependency is renamed; dependencies on other crates are left out.
fn workspace_dependencies(metadata: &Json) -> Result<(Vec<String>, Vec<WorkspaceDep>)> {
    let packages = metadata
        .get("packages")
        .and_then(Json::as_array)
        .ok_or("cargo metadata: no `packages` array")?;
    let mut members = Vec::with_capacity(packages.len());
    for package in packages {
        let name = package
            .get("name")
            .and_then(Json::as_str)
            .ok_or("cargo metadata: a package has no name")?;
        members.push(name.to_owned());
    }
    let mut dependencies = Vec::new();
    for (package, from) in packages.iter().zip(&members) {
        let declared = package
            .get("dependencies")
            .and_then(Json::as_array)
            .ok_or_else(|| format!("cargo metadata: {from} has no `dependencies` array"))?;
        for dependency in declared {
            let to = dependency
                .get("name")
                .and_then(Json::as_str)
                .ok_or_else(|| format!("cargo metadata: a dependency of {from} has no name"))?;
            if !members.iter().any(|member| member == to) {
                continue;
            }
            // `null` for a normal dependency.
            let kind = match dependency.get("kind") {
                None | Some(Json::Null) => DepKind::Normal,
                Some(kind) => match kind.as_str() {
                    Some("build") => DepKind::Build,
                    Some("dev") => DepKind::Dev,
                    _ => {
                        return Err(format!(
                            "cargo metadata: unknown dependency kind {kind:?} ({from} -> {to})"
                        ));
                    }
                },
            };
            dependencies.push(WorkspaceDep {
                from: from.clone(),
                to: to.to_owned(),
                kind,
            });
        }
    }
    Ok((members, dependencies))
}

/// Every way a workspace member turns on one of `features` outside tests, in `cargo metadata
/// --no-deps` output: a normal or build dependency on the crate listing the feature, a
/// member's feature naming `crate/feature` (or `crate?/feature`), the crate's own `default`.
fn test_only_feature_violations(
    metadata: &Json,
    features: &[(&str, &str, &str)],
) -> Result<Vec<String>> {
    let packages = metadata
        .get("packages")
        .and_then(Json::as_array)
        .ok_or("cargo metadata: no `packages` array")?;
    let mut violations = Vec::new();
    for package in packages {
        let from = package
            .get("name")
            .and_then(Json::as_str)
            .ok_or("cargo metadata: a package has no name")?;
        let own_features = package
            .get("features")
            .and_then(Json::as_object)
            .unwrap_or(&[]);
        for &(krate, feature, why) in features {
            let named = [format!("{krate}/{feature}"), format!("{krate}?/{feature}")];
            for (own, enables) in own_features {
                let enables = enables.as_array().unwrap_or(&[]);
                let turns_on = enables.iter().filter_map(Json::as_str).any(|item| {
                    named.iter().any(|name| name == item)
                        || (from == krate && own == "default" && item == feature)
                });
                if turns_on {
                    violations.push(format!(
                        "{from}'s feature `{own}` turns on {krate}/{feature}, which {why}"
                    ));
                }
            }
            let declared = package
                .get("dependencies")
                .and_then(Json::as_array)
                .unwrap_or(&[]);
            for dependency in declared {
                if dependency.get("name").and_then(Json::as_str) != Some(krate) {
                    continue;
                }
                if dependency.get("kind").and_then(Json::as_str) == Some("dev") {
                    continue;
                }
                let enabled = dependency
                    .get("features")
                    .and_then(Json::as_array)
                    .unwrap_or(&[])
                    .iter()
                    .any(|item| item.as_str() == Some(feature));
                if enabled {
                    violations.push(format!(
                        "{from} depends on {krate} with `{feature}`, which {why}"
                    ));
                }
            }
        }
    }
    Ok(violations)
}

/// A layering table: `(crate, workspace crates it may depend on)`.
type Allowlist = [(&'static str, &'static [&'static str])];

/// The row of `krate` in an allowlist, empty if it has none.
fn allowed_for(krate: &str, allowed: &Allowlist) -> &'static [&'static str] {
    match allowed.iter().find(|&&(name, _)| name == krate) {
        Some(&(_, deps)) => deps,
        None => &[],
    }
}

/// Every crate reachable from `krate` through the allowlist, `krate` excluded unless a cycle
/// leads back to it.
fn reachable(krate: &str, allowed: &Allowlist) -> BTreeSet<&'static str> {
    let mut seen = BTreeSet::new();
    let mut stack = allowed_for(krate, allowed).to_vec();
    while let Some(next) = stack.pop() {
        if seen.insert(next) {
            stack.extend_from_slice(allowed_for(next, allowed));
        }
    }
    seen
}

/// The layering rule ([`ALLOWED_DEPS`]): every member has a row, its normal and build
/// dependencies on other members are in that row, and its dev-dependencies are reachable
/// through the rows, are the crate itself, or are listed in `dev_exceptions`.
fn layering_violations(
    members: &[String],
    dependencies: &[WorkspaceDep],
    allowed: &Allowlist,
    dev_exceptions: &[(&str, &str, &str)],
) -> Vec<String> {
    let mut violations = Vec::new();
    for member in members {
        if !allowed.iter().any(|&(name, _)| name == member.as_str()) {
            violations.push(format!(
                "{member} has no row in ALLOWED_DEPS (crates/xtask/src/main.rs): place it in \
                 the workspace map of AGENTS.md first"
            ));
        }
    }
    for WorkspaceDep { from, to, kind } in dependencies {
        let (from, to) = (from.as_str(), to.as_str());
        let ok = match kind {
            DepKind::Normal | DepKind::Build => allowed_for(from, allowed).contains(&to),
            DepKind::Dev => {
                from == to
                    || reachable(from, allowed).contains(to)
                    || dev_exceptions
                        .iter()
                        .any(|&(krate, dependency, _)| krate == from && dependency == to)
            }
        };
        if !ok {
            violations.push(format!(
                "{from} has a {} on {to}, which the layering does not allow (ALLOWED_DEPS, \
                 DEV_DEP_EXCEPTIONS)",
                kind.label()
            ));
        }
    }
    violations
}

fn sync_skills(check_only: bool) -> Result<()> {
    let root = workspace_root();
    let src = root.join(".agents").join("skills");
    let dst = root.join(".claude").join("skills");
    if !src.is_dir() {
        return Err(format!("{} not found", src.display()));
    }
    if check_only {
        let diffs = compare_dirs(&src, &dst)?;
        if diffs.is_empty() {
            println!("xtask: .claude/skills is identical to .agents/skills");
            return Ok(());
        }
        return Err(format!(
            ".claude/skills differs from .agents/skills (run `cargo xtask sync-skills`):\n  {}",
            diffs.join("\n  ")
        ));
    }
    if dst.exists() {
        fs::remove_dir_all(&dst).map_err(|e| format!("removing {}: {e}", dst.display()))?;
    }
    copy_dir(&src, &dst)?;
    println!("xtask: skills copied to {}", dst.display());
    Ok(())
}

fn list_files(base: &Path) -> Result<BTreeSet<PathBuf>> {
    let mut files = BTreeSet::new();
    if !base.exists() {
        return Ok(files);
    }
    let mut stack = vec![base.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = fs::read_dir(&dir).map_err(|e| format!("reading {}: {e}", dir.display()))?;
        for entry in entries {
            let path = entry.map_err(|e| e.to_string())?.path();
            if path.is_dir() {
                stack.push(path);
            } else if let Ok(rel) = path.strip_prefix(base) {
                files.insert(rel.to_path_buf());
            }
        }
    }
    Ok(files)
}

fn compare_dirs(a: &Path, b: &Path) -> Result<Vec<String>> {
    let files_a = list_files(a)?;
    let files_b = list_files(b)?;
    let mut diffs = Vec::new();
    for rel in files_a.union(&files_b) {
        let (pa, pb) = (a.join(rel), b.join(rel));
        match (fs::read(&pa), fs::read(&pb)) {
            (Ok(x), Ok(y)) if x == y => {}
            (Ok(_), Ok(_)) => diffs.push(format!("content differs: {}", rel.display())),
            (Ok(_), Err(_)) => {
                diffs.push(format!("missing from .claude/skills: {}", rel.display()));
            }
            (Err(_), _) => diffs.push(format!("missing from .agents/skills: {}", rel.display())),
        }
    }
    Ok(diffs)
}

fn copy_dir(src: &Path, dst: &Path) -> Result<()> {
    for rel in list_files(src)? {
        let target = dst.join(&rel);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("creating {}: {e}", parent.display()))?;
        }
        // fs::copy keeps permissions (the scripts' executable bit) on Unix.
        fs::copy(src.join(&rel), &target)
            .map_err(|e| format!("copying to {}: {e}", target.display()))?;
    }
    Ok(())
}

/// The remote main branch: what `protocol-check` compares with when no base is given.
const MAIN_BRANCH: &str = "origin/mossholm/foundation";

/// Folders (and files) of "golden" bytes: `game_protocol`'s messages, and `game_net`'s
/// replicated components, input and lightyear registration order. A changed or deleted golden
/// means a wire format change.
const WIRE_SNAPSHOTS: &[&str] = &[
    "crates/game_protocol/tests/snapshots",
    // The LAN token exchange's pinned bytes (protocol v10), in a file of their own.
    "crates/game_protocol/tests/lan_golden.rs",
    "crates/game_protocol/tests/command_golden.rs",
    // The look on the wire (ADR 0043 amendment of 2026-12-21).
    "crates/game_protocol/tests/appearance_golden.rs",
    "crates/game_net/tests/snapshots",
    // The registry snapshot's payload is the content hash's preimage (protocol v9).
    "crates/game_content/src/snapshot/snapshots",
];

/// Sources that define the wire format. Warning only when they change without a snapshot:
/// an internal refactor does not necessarily change the format.
const WIRE_SOURCES: &[&str] = &[
    "crates/game_protocol/src",
    "crates/game_net/src/protocol.rs",
    // Replicated components (`SimPos`, `SimVel`, `MoveState`) and their `SubBlockPos` field.
    "crates/game_sim/src/physics/movement.rs",
    "crates/game_sim/src/physics/player.rs",
    "crates/game_voxel/src/spatial/fixed.rs",
    // The registry snapshot's preimage and its caps (`MAX_SNAPSHOT_*`, `MAX_BLOCK_NAME_LEN`,
    // `BlockFlags::KNOWN`).
    "crates/game_content/src/content_hash.rs",
    "crates/game_content/src/snapshot.rs",
    "crates/game_voxel/src/registry.rs",
];

/// Splits `git diff --name-status` output into (added, changed) paths. A changed, deleted or
/// renamed golden proves a format change; an added one is a new format only if a wire source
/// changed too (otherwise it is new coverage of the current format).
fn split_name_status(name_status: &str) -> (Vec<&str>, Vec<&str>) {
    let mut added = Vec::new();
    let mut changed = Vec::new();
    for line in name_status.lines() {
        let mut fields = line.split('\t');
        let status = fields.next().unwrap_or_default();
        // Renames and copies list the old then the new path: report the new one.
        let Some(path) = fields.next_back() else {
            continue;
        };
        if status.starts_with('A') {
            added.push(path);
        } else {
            changed.push(path);
        }
    }
    (added, changed)
}

fn git_diff(args: &[&str], range: &str, paths: &[&str]) -> Result<String> {
    let mut all = vec!["diff"];
    all.extend_from_slice(args);
    all.push(range);
    all.push("--");
    all.extend_from_slice(paths);
    output("git", &all)
}

fn protocol_check(base: &str) -> Result<()> {
    let range = format!("{base}...HEAD");
    let snapshots = git_diff(&["--name-status"], &range, WIRE_SNAPSHOTS)?;
    let (added, wire_changed) = split_name_status(&snapshots);
    let sources = git_diff(&["--name-only"], &range, WIRE_SOURCES)?;
    let sources = sources.trim();
    // A new golden next to a changed wire source is a new format (new message, component...).
    // A new golden alone only covers the current format: the changelog must still say so.
    let format_changed = !wire_changed.is_empty() || (!added.is_empty() && !sources.is_empty());
    if !format_changed && added.is_empty() {
        if !sources.is_empty() {
            eprintln!(
                "xtask: warning, wire format sources changed without any change to the golden \
                 snapshots ({}):\n{sources}\nIf the wire format changes, add/update the golden \
                 test then increment PROTOCOL_VERSION.",
                WIRE_SNAPSHOTS.join(", ")
            );
        }
        println!("xtask: wire format unchanged since {base}");
        return Ok(());
    }
    let src_diff = git_diff(&[], &range, &["crates/game_protocol/src"])?;
    let bumped = src_diff
        .lines()
        .any(|l| l.starts_with('+') && l.contains("pub const PROTOCOL_VERSION"));
    let changelog = git_diff(
        &["--name-only"],
        &range,
        &["crates/game_protocol/PROTOCOL_CHANGELOG.md"],
    )?;
    let mut missing = Vec::new();
    if format_changed && !bumped {
        missing.push("increment PROTOCOL_VERSION");
    }
    if changelog.trim().is_empty() {
        missing.push("add an entry to crates/game_protocol/PROTOCOL_CHANGELOG.md");
    }
    let goldens: Vec<&str> = wire_changed.iter().chain(&added).copied().collect();
    if !missing.is_empty() {
        return Err(format!(
            "the wire format goldens changed since {base}; you must: {}.\nGoldens:\n{}\nWire \
             sources:\n{sources}",
            missing.join(" and "),
            goldens.join("\n")
        ));
    }
    if format_changed {
        println!("xtask: protocol change correctly versioned");
    } else {
        println!(
            "xtask: new golden(s) only, documented in the changelog, no wire source changed: \
             coverage of the current format (no PROTOCOL_VERSION bump required):\n{}",
            goldens.join("\n")
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn added_snapshots_are_split_from_changed_ones() {
        let out = "A\tcrates/game_net/tests/snapshots/new.snap\n\
                   M\tcrates/game_protocol/tests/snapshots/a.snap\n\
                   D\tcrates/game_protocol/tests/snapshots/b.snap\n\
                   R087\tcrates/x/old.snap\tcrates/x/new.snap\n";
        let (added, changed) = split_name_status(out);
        assert_eq!(added, ["crates/game_net/tests/snapshots/new.snap"]);
        assert_eq!(
            changed,
            [
                "crates/game_protocol/tests/snapshots/a.snap",
                "crates/game_protocol/tests/snapshots/b.snap",
                "crates/x/new.snap",
            ]
        );
        assert_eq!(split_name_status(""), (vec![], vec![]));
    }

    /// A small layering: `c` on `b` on `a`.
    const LAYERS: &Allowlist = &[("a", &[]), ("b", &["a"]), ("c", &["b"])];

    fn dep(from: &str, to: &str, kind: DepKind) -> WorkspaceDep {
        WorkspaceDep {
            from: from.to_owned(),
            to: to.to_owned(),
            kind,
        }
    }

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|&name| name.to_owned()).collect()
    }

    #[test]
    fn reachable_follows_the_rows() {
        let from_c: Vec<&str> = reachable("c", LAYERS).into_iter().collect();
        assert_eq!(from_c, ["a", "b"]);
        assert!(reachable("a", LAYERS).is_empty());
        assert!(reachable("unknown", LAYERS).is_empty());
    }

    #[test]
    fn allowed_dependencies_pass() {
        let deps = [
            dep("b", "a", DepKind::Normal),
            dep("c", "b", DepKind::Build),
            // Reachable through `b`.
            dep("c", "a", DepKind::Dev),
            // Itself, for its own test-only features.
            dep("b", "b", DepKind::Dev),
            // A documented exception.
            dep("a", "c", DepKind::Dev),
        ];
        let violations = layering_violations(
            &names(&["a", "b", "c"]),
            &deps,
            LAYERS,
            &[("a", "c", "a test")],
        );
        assert_eq!(violations, Vec::<String>::new());
    }

    #[test]
    fn a_dependency_outside_the_rules_is_a_violation() {
        let deps = [
            // Reachable, but a normal dependency must be in the row itself.
            dep("c", "a", DepKind::Normal),
            // Upwards.
            dep("a", "b", DepKind::Normal),
            dep("b", "c", DepKind::Build),
            // Upwards, no exception.
            dep("a", "c", DepKind::Dev),
        ];
        let violations = layering_violations(&names(&["a", "b", "c"]), &deps, LAYERS, &[]);
        assert_eq!(violations.len(), 4, "{violations:?}");
        assert!(violations[0].starts_with("c has a dependency on a"));
        assert!(violations[1].starts_with("a has a dependency on b"));
        assert!(violations[2].starts_with("b has a build-dependency on c"));
        assert!(violations[3].starts_with("a has a dev-dependency on c"));
    }

    #[test]
    fn a_member_without_a_row_is_a_violation() {
        let violations = layering_violations(&names(&["a", "d"]), &[], LAYERS, &[]);
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(violations[0].starts_with("d has no row"));
    }

    #[test]
    fn the_workspace_table_keeps_the_agents_md_rules() {
        for &(krate, deps) in ALLOWED_DEPS {
            for &dependency in deps {
                assert!(
                    ALLOWED_DEPS.iter().any(|&(name, _)| name == dependency),
                    "{krate} lists {dependency}, which has no row"
                );
            }
            // Dependencies go one way: no crate reaches itself.
            assert!(
                !reachable(krate, ALLOWED_DEPS).contains(krate),
                "a cycle through {krate}"
            );
            // The binaries are never dependencies.
            assert!(
                !deps.contains(&"game") && !deps.contains(&"xtask"),
                "{krate}"
            );
        }
        // INV-21 and ADR 0018: the client reaches neither persistence, world generation nor
        // the server, and the server does not reach the client.
        let client = reachable("game_client", ALLOWED_DEPS);
        for forbidden in ["game_persistence", "game_worldgen", "game_server"] {
            assert!(
                !client.contains(forbidden),
                "game_client reaches {forbidden}"
            );
        }
        assert!(!reachable("game_server", ALLOWED_DEPS).contains("game_client"));
    }

    #[test]
    fn reads_workspace_dependencies_from_cargo_metadata() {
        let metadata = Json::parse(
            r#"{"packages": [
                {"name": "a", "dependencies": [
                    {"name": "serde", "kind": null},
                    {"name": "b", "kind": null, "rename": "bee"},
                    {"name": "b", "kind": "dev"},
                    {"name": "a", "kind": "dev"}
                ]},
                {"name": "b", "dependencies": [
                    {"name": "a", "kind": "build", "target": "cfg(unix)"}
                ]}
            ]}"#,
        )
        .unwrap();
        let (members, deps) = workspace_dependencies(&metadata).unwrap();
        assert_eq!(members, ["a", "b"]);
        assert_eq!(
            deps,
            [
                dep("a", "b", DepKind::Normal),
                dep("a", "b", DepKind::Dev),
                dep("a", "a", DepKind::Dev),
                dep("b", "a", DepKind::Build),
            ]
        );
        let unknown_kind = Json::parse(
            r#"{"packages": [{"name": "a", "dependencies": [{"name": "a", "kind": "weird"}]}]}"#,
        )
        .unwrap();
        assert!(workspace_dependencies(&unknown_kind).is_err());
        assert!(workspace_dependencies(&Json::parse("{}").unwrap()).is_err());
    }

    #[test]
    fn a_test_only_feature_may_be_turned_on_by_tests_only() {
        const ONLY: &[(&str, &str, &str)] = &[("s", "lt", "is for tests")];
        let check =
            |text: &str| test_only_feature_violations(&Json::parse(text).unwrap(), ONLY).unwrap();
        // Declared, and used by a dev-dependency: fine.
        assert!(
            check(
                r#"{"packages": [
                    {"name": "s", "features": {"lt": []}, "dependencies": []},
                    {"name": "bots", "features": {}, "dependencies": [
                        {"name": "s", "kind": "dev", "features": ["lt"]}
                    ]}
                ]}"#
            )
            .is_empty()
        );
        // A normal dependency, a build dependency, a member's feature (plain or weak), the
        // crate's own default: each one is refused.
        let found = check(
            r#"{"packages": [
                {"name": "s", "features": {"default": ["lt"], "lt": []}, "dependencies": []},
                {"name": "game", "features": {"x": ["s/lt"], "y": ["s?/lt"]}, "dependencies": [
                    {"name": "s", "kind": null, "features": ["lt"]},
                    {"name": "s", "kind": "build", "features": ["lt"]}
                ]}
            ]}"#,
        );
        assert_eq!(found.len(), 5, "{found:?}");
    }
}

//! Workspace automation (`cargo xtask` pattern, alias in `.cargo/config.toml`).
//!
//! Commands:
//! - `cargo xtask ci`: runs the CI checks locally.
//! - `cargo xtask check`: fast loop (`cargo check --workspace --all-targets`).
//! - `cargo xtask deps-check`: checks the layering rules between crates.
//! - `cargo xtask env-check`: environment variables read only by the configuration layers
//!   (INV-22, [`env_check`]).
//! - `cargo xtask sync-skills [--check]`: copies `.agents/skills` to `.claude/skills`
//!   (or checks that they are identical).
//! - `cargo xtask protocol-check [base]`: if a wire format golden snapshot
//!   ([`WIRE_SNAPSHOTS`]) changed or was deleted since `base` (default `origin/main`), or was
//!   added along with a change to a wire source ([`WIRE_SOURCES`]), requires a
//!   `PROTOCOL_VERSION` bump and a changelog entry; a golden added alone (new coverage)
//!   requires the changelog entry only.
//! - `cargo xtask config-template [--check]`: writes (or checks) `config/server.ron.example`
//!   and `config/client.ron.example`, the default server configuration and client settings
//!   printed by `game_server --print-config-template` and `game_client
//!   --print-config-template` ([`CONFIG_EXAMPLES`]).
//! - `cargo xtask fly-bench <game executable> [options]`: a fixed flight through streamed
//!   terrain over the game's debug channel, then frame time percentiles, distance, chunks and
//!   rendering diagnostics; `--compare a.jsonl b.jsonl` puts runs side by side
//!   ([`fly_bench`]).
//!
//! Deliberately dependency-free.
#![expect(
    clippy::print_stdout,
    reason = "a command-line tool: stdout is its output, there is no `tracing` subscriber"
)]

mod env_check;
mod fly_bench;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

type Result<T> = std::result::Result<T, String>;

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

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("ci") => ci(),
        Some("check") => cargo(&["check", "--workspace", "--all-targets"]),
        Some("deps-check") => deps_check(),
        Some("env-check") => env_check::run(),
        Some("sync-skills") => sync_skills(args.iter().any(|a| a == "--check")),
        Some("protocol-check") => protocol_check(args.get(1).map_or("origin/main", String::as_str)),
        Some("config-template") => config_template(args.iter().any(|a| a == "--check")),
        Some("fly-bench") => fly_bench::run(args.get(1..).unwrap_or_default()),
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
        "cargo xtask <command>\n\n  ci                     all CI checks\n  check                  cargo check --workspace --all-targets\n  deps-check             layering rules between crates\n  env-check              environment read only by the configuration layers (INV-22)\n  sync-skills [--check]  .agents/skills -> .claude/skills\n  protocol-check [base]  require a PROTOCOL_VERSION bump if the protocol changed\n  config-template [--check]  write (or check) config/server.ron.example and config/client.ron.example\n  fly-bench <game exe> [options]  fixed flight, frame time percentiles (see below)\n\n{}",
        fly_bench::USAGE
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
    // nextest does not run doctests.
    cargo(&["test", "--doc", "--workspace", "--locked"])?;
    if has_cargo_subcommand("deny") {
        cargo(&["deny", "check"])?;
    } else {
        eprintln!("xtask: cargo-deny not found, step skipped (cargo install cargo-deny --locked)");
    }
    deps_check()?;
    env_check::run()?;
    sync_skills(true)?;
    config_template(true)?;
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
    let mut violations = Vec::new();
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
            "dependency rules violated (see ARCHITECTURE.md):\n  {}",
            violations.join("\n  ")
        ))
    }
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

/// Folders of "golden" snapshots of the encoded bytes: `game_protocol`'s messages, and
/// `game_net`'s replicated components, input and lightyear registration order.
/// A changed or deleted snapshot means a wire format change.
const WIRE_SNAPSHOTS: &[&str] = &[
    "crates/game_protocol/tests/snapshots",
    "crates/game_net/tests/snapshots",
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
}

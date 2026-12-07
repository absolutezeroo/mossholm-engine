//! Workspace automation (`cargo xtask` pattern, alias in `.cargo/config.toml`).
//!
//! Commands:
//! - `cargo xtask ci`: runs the CI checks locally.
//! - `cargo xtask check`: fast loop (`cargo check --workspace --all-targets`).
//! - `cargo xtask deps-check`: checks the layering rules between crates.
//! - `cargo xtask sync-skills [--check]`: copies `.agents/skills` to `.claude/skills`
//!   (or checks that they are identical).
//! - `cargo xtask protocol-check [base]`: if the wire format golden snapshots
//!   (`crates/game_protocol/tests/snapshots`) changed since `base` (default `origin/main`),
//!   requires a `PROTOCOL_VERSION` bump and a changelog entry.
//!
//! Deliberately dependency-free.
#![allow(clippy::print_stdout, clippy::print_stderr)]

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

type Result<T> = std::result::Result<T, String>;

/// Crates forbidden in the (normal) dependency tree of a given crate.
const FORBIDDEN_DEPS: &[(&str, &[&str])] = &[
    // The headless server must never pull in rendering or windowing.
    (
        "game_server",
        &["wgpu", "bevy_render", "bevy_winit", "winit", "bevy_pbr"],
    ),
    // The server depends on game_net: its lightyear features must not pull in rendering.
    (
        "game_net",
        &["wgpu", "bevy_render", "bevy_winit", "winit", "bevy_pbr"],
    ),
    // The client never talks to the database directly.
    ("game_client", &["game_persistence", "sqlx"]),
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
        Some("sync-skills") => sync_skills(args.iter().any(|a| a == "--check")),
        Some("protocol-check") => protocol_check(args.get(1).map_or("origin/main", String::as_str)),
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
        "cargo xtask <command>\n\n  ci                     all CI checks\n  check                  cargo check --workspace --all-targets\n  deps-check             layering rules between crates\n  sync-skills [--check]  .agents/skills -> .claude/skills\n  protocol-check [base]  require a PROTOCOL_VERSION bump if the protocol changed"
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
    // nextest does not run doctests.
    cargo(&["test", "--doc", "--workspace", "--locked"])?;
    if has_cargo_subcommand("deny") {
        cargo(&["deny", "check"])?;
    } else {
        eprintln!("xtask: cargo-deny not found, step skipped (cargo install cargo-deny --locked)");
    }
    deps_check()?;
    sync_skills(true)?;
    println!("xtask: local CI OK");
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

/// Folder of "golden" snapshots of the encoded bytes (one per message variant).
/// A change here means a wire format change.
const WIRE_SNAPSHOTS: &str = "crates/game_protocol/tests/snapshots";

fn protocol_check(base: &str) -> Result<()> {
    let range = format!("{base}...HEAD");
    let wire_changed = output(
        "git",
        &["diff", "--name-only", &range, "--", WIRE_SNAPSHOTS],
    )?;
    let changed = output(
        "git",
        &[
            "diff",
            "--name-only",
            &range,
            "--",
            "crates/game_protocol/src",
        ],
    )?;
    if wire_changed.trim().is_empty() {
        if !changed.trim().is_empty() {
            // Warning only: an internal refactor does not necessarily change the format.
            eprintln!(
                "xtask: warning, crates/game_protocol/src changed without any change to the wire format \
                 snapshots ({WIRE_SNAPSHOTS}). If the wire format changes, add/update the golden test \
                 then increment PROTOCOL_VERSION."
            );
        }
        println!("xtask: wire format unchanged since {base}");
        return Ok(());
    }
    let changed = format!("{}{}", wire_changed, changed);
    let src_diff = output("git", &["diff", &range, "--", "crates/game_protocol/src"])?;
    let bumped = src_diff
        .lines()
        .any(|l| l.starts_with('+') && l.contains("pub const PROTOCOL_VERSION"));
    let changelog = output(
        "git",
        &[
            "diff",
            "--name-only",
            &range,
            "--",
            "crates/game_protocol/PROTOCOL_CHANGELOG.md",
        ],
    )?;
    let mut missing = Vec::new();
    if !bumped {
        missing.push("increment PROTOCOL_VERSION");
    }
    if changelog.trim().is_empty() {
        missing.push("add an entry to crates/game_protocol/PROTOCOL_CHANGELOG.md");
    }
    if missing.is_empty() {
        println!("xtask: protocol change correctly versioned");
        Ok(())
    } else {
        Err(format!(
            "the wire format changed since {base}; you must: {}.\nChanged files:\n{}",
            missing.join(" and "),
            changed.trim()
        ))
    }
}

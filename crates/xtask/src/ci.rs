//! `cargo xtask ci`: every check of the CI, run here in its order; a step whose tool is missing
//! is said at the end, and fails.

use std::process::Command;

use crate::config_template::config_template;
use crate::deps_check::deps_check;
use crate::sync_skills::sync_skills;
use crate::{
    Result, cargo, cargo_in_target, codemap, dist, engine_names, env_check, families, grow,
    modding_surface, pack_reference, perf, protocol_check, script_api,
};

pub(super) fn ci() -> Result<()> {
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
    // the agent debug channel (ADR 0027), and the development client's network play (`dev`), which
    // nothing else compiled (audit 2, QUALITE-06).
    cargo(&[
        "clippy",
        "-p",
        "game_client",
        "-p",
        "game",
        "--features",
        "game_client/debug_remote,game/debug_remote,game_client/dev,game/dev",
        "--all-targets",
        "--locked",
        "--",
        "-D",
        "warnings",
    ])?;
    // Every test of the client: those of the channel are not all in `debug`.
    if has_cargo_subcommand("nextest") {
        cargo(&[
            "nextest",
            "run",
            "-p",
            "game_client",
            "--features",
            "debug_remote",
            "--locked",
        ])?;
    } else {
        cargo(&[
            "test",
            "-p",
            "game_client",
            "--features",
            "debug_remote",
            "--locked",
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
    // What a pack may hold is told as the types that read it say.
    pack_reference::run(true)?;
    // What a script may ask is told as the one description of the script API says.
    script_api::run(true)?;
    // What packs and scripts can do with each subject is told, and none is left out.
    modding_surface::run()?;
    // The performance budgets are valid and name existing benches.
    perf::check_budgets()?;
    // The pack's generated block files are exactly its families' expansion.
    families::run(&["--check".to_owned()])?;
    // The packs' program libraries are exactly what their growth settings grow (forests G1).
    grow::run(&["--check".to_owned()])?;
    // The wire format against the main branch, and each format's bytes against its version.
    let base = protocol_check::MAIN_BRANCH;
    let compared = protocol_check::has_base(base);
    protocol_check::pins::run(false)?;
    if compared {
        protocol_check::protocol_check(base)?;
    }
    // Nothing in a delivered game without a licence that allows it (audit 2, QUALITE-02).
    dist::run(&["--check".to_owned()])?;
    println!(
        "xtask: not run here: `cargo xtask long-tests` (after a change of a decoder, of the saves or \
         of lightyear), and its groups `gpu` (the drawing) and `lan`"
    );
    if !compared {
        return Err(format!(
            "local CI incomplete: the wire format was not compared with {base}, which git does \
             not know (git fetch origin)"
        ));
    }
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

pub(super) fn has_cargo_subcommand(name: &str) -> bool {
    Command::new("cargo")
        .args([name, "--version"])
        .output()
        .is_ok_and(|o| o.status.success())
}

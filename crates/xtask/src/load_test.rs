//! `cargo xtask load-test` (ADR 0030, step LT-7): one load test run, end to end, std only.
//!
//! 1. Builds `game_server` with the `load_test` feature and `game_bots`, `profiling` profile,
//!    in `target/load-test` (never replacing `target/debug`).
//! 2. Makes a fresh run folder `target/load-test/runs/<unix ms>-<label>/` with the run's
//!    `server.ron` (the bots' `max_players`, a database queue with room for them, a metrics
//!    file, a new world of the given seed): every run starts from the same state.
//! 3. Starts the server there, waits for its first metrics interval (the spawn area ready),
//!    pins it to the first half of the logical cores, starts the bots pinned to the other
//!    half (PowerShell's `ProcessorAffinity` on Windows, `taskset` elsewhere; `--no-pin` to
//!    skip, then reported).
//! 4. Waits for the bots to finish, stops the server (killed: every metrics row is already
//!    flushed), reads both files and applies the pass rule (`analysis.rs`): `summary.txt` in
//!    the run folder and on the console. A failed check makes the command fail.
//!
//! The world is throwaway (a fresh one per run), so killing the server loses nothing that
//! matters; never point a load test at a world anyone plays.

mod analysis;

#[cfg(test)]
mod tests;

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::fly_bench::Game;

type Result<T> = std::result::Result<T, String>;

/// The `load_test` build's ceiling (`LOAD_TEST_MAX_PLAYERS` in `game_server`).
const MAX_BOTS: u32 = 1_024;
const SERVER_READY_TIMEOUT: Duration = Duration::from_secs(180);

/// The command line.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Options {
    bots: u32,
    threads: u32,
    seconds: u32,
    warmup_seconds: u32,
    seed: u64,
    world_seed: u64,
    port: u16,
    label: String,
    bots_config: Option<PathBuf>,
    build: bool,
    pin: bool,
    dry_run: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            bots: 16,
            threads: 4,
            seconds: 120,
            warmup_seconds: 20,
            seed: 1,
            world_seed: 7,
            port: 5100,
            label: "run".to_owned(),
            bots_config: None,
            build: true,
            pin: true,
            dry_run: false,
        }
    }
}

fn parse_args(args: &[String]) -> Result<Options> {
    let mut options = Options::default();
    let mut args = args.iter();
    while let Some(flag) = args.next() {
        let mut value = || {
            args.next()
                .ok_or_else(|| format!("{flag} needs a value"))
                .cloned()
        };
        let number = |value: String| -> Result<u64> {
            value.parse().map_err(|e| format!("{flag} {value}: {e}"))
        };
        match flag.as_str() {
            "--bots" => options.bots = to_u32(number(value()?)?, flag)?,
            "--threads" => options.threads = to_u32(number(value()?)?, flag)?,
            "--seconds" => options.seconds = to_u32(number(value()?)?, flag)?,
            "--warmup" => options.warmup_seconds = to_u32(number(value()?)?, flag)?,
            "--seed" => options.seed = number(value()?)?,
            "--world-seed" => options.world_seed = number(value()?)?,
            "--port" => {
                options.port =
                    u16::try_from(number(value()?)?).map_err(|e| format!("{flag}: {e}"))?;
            }
            "--label" => options.label = value()?,
            "--bots-config" => options.bots_config = Some(PathBuf::from(value()?)),
            "--no-build" => options.build = false,
            "--no-pin" => options.pin = false,
            "--dry-run" => options.dry_run = true,
            other => return Err(format!("unknown argument {other}")),
        }
    }
    if !(1..=MAX_BOTS).contains(&options.bots) {
        return Err(format!("--bots: 1 to {MAX_BOTS}"));
    }
    if options.warmup_seconds >= options.seconds {
        return Err("--warmup must be shorter than --seconds".to_owned());
    }
    if options.label.is_empty()
        || !options
            .label
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return Err("--label: letters, digits and '-' only".to_owned());
    }
    Ok(options)
}

fn to_u32(value: u64, flag: &str) -> Result<u32> {
    u32::try_from(value).map_err(|e| format!("{flag}: {e}"))
}

/// The run's `server.ron`: loopback only, the bots plus a margin as `max_players`, the
/// database queue with room for each (`db_queue_capacity >= generation_max_tasks +
/// max_players`), a metrics row a second, a new world.
fn server_ron(options: &Options) -> String {
    let max_players = (options.bots + 8).min(MAX_BOTS);
    let queue = (1_024 + max_players).next_power_of_two();
    format!(
        "// Written by `cargo xtask load-test`: a throwaway world for one run.\n\
         (\n    version: 1,\n    bind_addr: \"127.0.0.1:{port}\",\n    max_players: {max_players},\n    \
         worlds_dir: \"worlds\",\n    world_name: \"load\",\n    seed: {seed},\n    \
         db_queue_capacity: {queue},\n    metrics_file: \"server-metrics.jsonl\",\n    \
         metrics_interval_ms: 1000,\n)\n",
        port = options.port,
        seed = options.world_seed,
    )
}

/// The bots' command line.
fn bots_args(options: &Options) -> Vec<String> {
    let mut args = vec![
        "--server".to_owned(),
        format!("127.0.0.1:{}", options.port),
        "--bots".to_owned(),
        options.bots.to_string(),
        "--threads".to_owned(),
        options.threads.to_string(),
        "--seconds".to_owned(),
        options.seconds.to_string(),
        "--seed".to_owned(),
        options.seed.to_string(),
        "--stats-file".to_owned(),
        "bots-stats.jsonl".to_owned(),
    ];
    if let Some(config) = &options.bots_config {
        args.push("--config".to_owned());
        args.push(config.display().to_string());
    }
    args
}

/// The affinity masks of the server and the bots: the first and the second half of `cpus`
/// logical cores (at least one core each).
fn affinity_masks(cpus: usize) -> (u64, u64) {
    let cpus = cpus.clamp(2, 64);
    let half = cpus / 2;
    let low = (1_u64 << half) - 1;
    let all = if cpus == 64 {
        u64::MAX
    } else {
        (1_u64 << cpus) - 1
    };
    (low, all & !low)
}

/// Pins process `pid` to `mask`; false (and a line on the console) if the tool failed.
fn pin(pid: u32, mask: u64) -> bool {
    let status = if cfg!(windows) {
        Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                &format!("(Get-Process -Id {pid}).ProcessorAffinity = {mask}"),
            ])
            .status()
    } else {
        Command::new("taskset")
            .args(["-p", &format!("{mask:x}"), &pid.to_string()])
            .status()
    };
    let pinned = matches!(status, Ok(status) if status.success());
    if !pinned {
        eprintln!("xtask: could not pin process {pid} (affinity {mask:#x}); results unpinned");
    }
    pinned
}

pub fn run(args: &[String]) -> Result<()> {
    let options = parse_args(args)?;
    let root = crate::workspace_root();
    let target = root.join("target").join("load-test");
    let exe = |name: &str| {
        target.join("profiling").join(if cfg!(windows) {
            format!("{name}.exe")
        } else {
            name.to_owned()
        })
    };
    let started_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let folder = target
        .join("runs")
        .join(format!("{started_ms}-{}", options.label));
    let build = [
        "build",
        "--profile",
        "profiling",
        "-p",
        "game_server",
        "-p",
        "game_bots",
        "--features",
        "game_server/load_test",
        "--locked",
    ];
    if options.dry_run {
        println!(
            "$ CARGO_TARGET_DIR=target/load-test cargo {}",
            build.join(" ")
        );
        println!("run folder: {}", folder.display());
        println!("server.ron:\n{}", server_ron(&options));
        println!(
            "$ {} {}",
            exe("game_bots").display(),
            bots_args(&options).join(" ")
        );
        println!(
            "affinity (server, bots): {:x?}",
            affinity_masks(logical_cpus())
        );
        return Ok(());
    }
    if options.build {
        crate::cargo_in_target("load-test", &build)?;
    }
    fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    fs::write(folder.join("server.ron"), server_ron(&options))
        .map_err(|e| format!("writing server.ron: {e}"))?;
    let (server_mask, bots_mask) = affinity_masks(logical_cpus());

    let mut server = Game::spawn(&exe("game_server"), &folder, folder.join("server.log"), &[])?;
    let metrics = folder.join("server-metrics.jsonl");
    wait_for_interval(&mut server, &metrics)?;
    let server_pinned = options.pin && pin(server.child.id(), server_mask);
    let log = log_file(&folder, "bots.log")?;
    let err = log
        .try_clone()
        .map_err(|e| format!("opening bots.log: {e}"))?;
    let child = Command::new(exe("game_bots"))
        .args(bots_args(&options))
        .current_dir(&folder)
        .stdin(std::process::Stdio::null())
        .stdout(log)
        .stderr(err)
        .spawn()
        .map_err(|e| format!("starting the bots: {e}"))?;
    let mut bots = Game::from_child(child, folder.join("bots.log"));
    let bots_pinned = options.pin && pin(bots.child.id(), bots_mask);
    let deadline = Instant::now() + Duration::from_secs(u64::from(options.seconds) + 180);
    loop {
        server.check_alive()?;
        match bots.child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => sleep(Duration::from_millis(500)),
            Ok(None) => return Err("the bots did not finish in time".to_owned()),
            Err(e) => return Err(format!("cannot watch the bots: {e}")),
        }
    }
    // A last metrics row after the bots left, then the throwaway server goes.
    sleep(Duration::from_secs(2));
    drop(server);

    let read = |name: &str| {
        fs::read_to_string(folder.join(name)).map_err(|e| format!("reading {name}: {e}"))
    };
    let plateau = analysis::server_plateau(
        &read("server-metrics.jsonl")?,
        u64::from(options.bots),
        usize::try_from(options.warmup_seconds).unwrap_or(usize::MAX),
    )?;
    let end = analysis::bots_end(&read("bots-stats.jsonl")?)?;
    let failed = analysis::failures(u64::from(options.bots), &plateau, &end, 5);
    let summary = summary(
        &options,
        &plateau,
        &end,
        &failed,
        server_pinned && bots_pinned,
    );
    fs::write(folder.join("summary.txt"), &summary).map_err(|e| format!("summary: {e}"))?;
    println!("{summary}");
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "load test failed ({} checks); see {}",
            failed.len(),
            folder.display()
        ))
    }
}

fn log_file(folder: &Path, name: &str) -> Result<fs::File> {
    fs::File::create(folder.join(name)).map_err(|e| format!("creating {name}: {e}"))
}

fn logical_cpus() -> usize {
    std::thread::available_parallelism().map_or(2, usize::from)
}

/// Waits until the server's metrics file has an interval row: the world is open, the spawn
/// area ready, the tick running.
fn wait_for_interval(server: &mut Game, metrics: &Path) -> Result<()> {
    let deadline = Instant::now() + SERVER_READY_TIMEOUT;
    loop {
        server.check_alive()?;
        let text = fs::read_to_string(metrics).unwrap_or_default();
        if text.contains("\"kind\":\"interval\"") {
            return Ok(());
        }
        if Instant::now() > deadline {
            return Err(format!(
                "the server never ticked; last log lines:\n{}",
                server.log_tail()
            ));
        }
        sleep(Duration::from_millis(500));
    }
}

/// The run's summary: its settings, the plateau's numbers, the verdict.
fn summary(
    options: &Options,
    plateau: &analysis::ServerPlateau,
    end: &analysis::BotsEnd,
    failed: &[String],
    pinned: bool,
) -> String {
    let ms = |us: u64| format!("{:.2} ms", us as f64 / 1000.0);
    let mut text = String::new();
    let _ = writeln!(
        text,
        "load test `{}`: {} bots, {} threads, {} s (warm-up {} s), seed {}, world seed {}, {}",
        options.label,
        options.bots,
        options.threads,
        options.seconds,
        options.warmup_seconds,
        options.seed,
        options.world_seed,
        if pinned { "pinned" } else { "NOT pinned" }
    );
    let _ = writeln!(
        text,
        "plateau: {} rows (seconds) with every bot connected",
        plateau.rows
    );
    for (name, distribution) in [
        ("tick total", &plateau.total),
        ("lateness", &plateau.lateness),
        ("replication", &plateau.replication),
        ("update", &plateau.update),
        ("send", &plateau.send),
    ] {
        let _ = writeln!(
            text,
            "  {name:<12} p50 {:>9}  p99 {:>9}  p99.9 {:>9}  max {:>9}  ({} ticks)",
            ms(distribution.quantile(0.5)),
            ms(distribution.quantile(0.99)),
            ms(distribution.quantile(0.999)),
            ms(distribution.max()),
            distribution.samples()
        );
    }
    let _ = writeln!(
        text,
        "  chunk bytes per link and second: p50 up to {}, p99 up to {}",
        plateau.link_bytes_p50_max, plateau.link_bytes_p99_max
    );
    let _ = writeln!(
        text,
        "  database queue: up to {} pending, {} refused; slow ticks {}; memory up to {} MiB private, {} MiB working set",
        plateau.db_pending_max,
        plateau.db_full_sends,
        plateau.slow_ticks,
        plateau.private_bytes_max >> 20,
        plateau.working_set_max >> 20
    );
    let _ = writeln!(
        text,
        "bots: {} joined, {} refused, {} failed, join p99 {} ms, edits {} accepted / {} refused, {}",
        end.joined,
        end.refused,
        end.failed,
        end.join_p99_ms,
        end.edits_accepted,
        end.edits_rejected,
        if end.saturated {
            "SATURATED"
        } else {
            "kept up"
        }
    );
    if failed.is_empty() {
        let _ = writeln!(text, "verdict: PASS");
    } else {
        let _ = writeln!(text, "verdict: FAIL");
        for failure in failed {
            let _ = writeln!(text, "  - {failure}");
        }
    }
    text
}

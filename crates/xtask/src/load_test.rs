//! `cargo xtask load-test` (ADR 0030, step LT-7): one load test run, end to end, std only.
//!
//! 1. Builds `game_server` with the `load_test` feature and `game_bots`, `profiling` profile,
//!    in `target/load-test` (never replacing `target/debug`).
//! 2. Makes a fresh run folder `target/load-test/runs/<unix ms>-<label>/` with the run's
//!    `server.ron` (the bots' `max_players`, a database queue with room for them, a metrics
//!    file, a new world of the given seed): every run starts from the same state.
//!    With `--scatter N`, the server first saves the bots' players N blocks apart in that new
//!    world: nobody shares a chunk, the worst case of generation and streaming.
//! 3. Asks the bots what they will play (`scenario.rs`), then starts the server there, waits for its first metrics interval (the spawn area ready),
//!    pins it to the first half of the physical cores, starts the bots pinned to the other
//!    half (PowerShell's `ProcessorAffinity` on Windows, `taskset` elsewhere; `--no-pin` to
//!    skip, then reported).
//! 4. Waits for the bots to finish, stops the server (killed: every metrics row is already
//!    flushed), reads both files and applies the pass rule (`analysis.rs`): `summary.txt` in
//!    the run folder and on the console. A failed check makes the command fail, and so do a
//!    budget of `perf/budgets.json` that is passed (the tick, the simulation per player, the
//!    memory per chunk) and a counter the scenario requires that did not rise (`requires.rs`).
//! 5. With `--record`, appends the run's numbers to this machine's performance history
//!    (`perf/history/<machine>.jsonl`, a `load` line keyed by its plan: bots, threads,
//!    seconds, warm-up, seeds, the scenario's key, pinning), after comparing its tick, send,
//!    memory and bytes per player with the median of the plan's last runs whose bots kept up (a
//!    saturated run is recorded but never a baseline): a rise of more than a quarter fails.
//!
//! The world is throwaway (a fresh one per run), so killing the server loses nothing that
//! matters; never point a load test at a world anyone plays.

mod analysis;
mod grants;
mod requires;
mod scenario;

#[cfg(test)]
mod tests;

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use self::grants::Grants;
use self::scenario::Scenario;
use crate::fly_bench::Game;
use crate::perf::{Budgets, Judged};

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
    /// Append the run's numbers to this machine's performance history.
    record: bool,
    /// Blocks between two bots when they join, instead of all at the spawn point.
    scatter: Option<u32>,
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
            record: false,
            scatter: None,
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
            // Absolute: the bots start in the run folder, not where the command is typed.
            "--bots-config" => {
                let path = value()?;
                let path = std::path::absolute(&path).map_err(|e| format!("{flag} {path}: {e}"))?;
                options.bots_config = Some(path);
            }
            "--scatter" => options.scatter = Some(to_u32(number(value()?)?, flag)?),
            "--no-build" => options.build = false,
            "--no-pin" => options.pin = false,
            "--dry-run" => options.dry_run = true,
            "--record" => options.record = true,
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
/// max_players`), a metrics row a second, a new world, and no mining time (the bots hold no
/// world to time a block with, and a refused break would not load the server as a broken one
/// does).
///
/// `scenario` says the rest: the bots that need rights that only a world with cheats gives (`grants.rs`), the mode the
/// world starts in, the packs it has beside the game, and numbers of its own.
fn server_ron(options: &Options, scenario: Option<&Scenario>) -> String {
    let max_players = (options.bots + 8).min(MAX_BOTS);
    let queue = (1_024 + max_players).next_power_of_two();
    format!(
        "// Written by `cargo xtask load-test`: a throwaway world for one run.\n\
         (\n    version: 1,\n    bind_addr: \"127.0.0.1:{port}\",\n    max_players: {max_players},\n    \
         worlds_dir: \"worlds\",\n    world_name: \"load\",\n    seed: {seed},\n    \
         db_queue_capacity: {queue},\n    metrics_file: \"server-metrics.jsonl\",\n    \
         metrics_interval_ms: 1000,\n    mining_tolerance_ticks: 6000,\n{asked})\n",
        asked = scenario.map(asked_of_the_server).unwrap_or_default(),
        port = options.port,
        seed = options.world_seed,
    )
}

/// The lines of `server.ron` that `scenario` asks for.
fn asked_of_the_server(scenario: &Scenario) -> String {
    let mut lines = String::new();
    if scenario.needs_rights {
        lines += "    allow_cheats: true,\n";
    }
    if !scenario.mode.is_empty() {
        lines += &format!("    mode: \"{}\",\n", scenario.mode);
    }
    if !scenario.packs.is_empty() {
        lines += &format!("    packs: {:?},\n", scenario.packs);
    }
    for (name, number) in &scenario.settings {
        lines += &format!("    {name}: {number},\n");
    }
    lines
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

/// The affinity masks of the server and the bots: the first and the second half of the machine's
/// physical `cores`, each core given as the logical ones it holds. The two never share a core:
/// each would be measured slowed by the other. The first 64 logical cores only.
fn affinity_masks(cores: &[Vec<u32>]) -> (u64, u64) {
    let mask = |cores: &[Vec<u32>]| {
        cores
            .iter()
            .flatten()
            .filter_map(|&cpu| 1_u64.checked_shl(cpu))
            .fold(0, |mask, bit| mask | bit)
    };
    let cores: Vec<Vec<u32>> = match cores {
        // One core, or none known: its halves, or two that may not exist (`pin` then says so).
        [] => vec![vec![0], vec![1]],
        [only] => match only.as_slice() {
            [first, others @ ..] if !others.is_empty() => vec![vec![*first], others.to_vec()],
            _ => vec![vec![0], vec![1]],
        },
        cores => cores.to_vec(),
    };
    let (server, bots) = cores.split_at(cores.len() / 2);
    (mask(server), mask(bots))
}

/// The physical cores among `cpus` logical ones. `siblings` gives what Linux writes of one (the
/// logical cores of its physical one, "0,8" or "0-1"); where it gives nothing (Windows, which
/// numbers them side by side), two by two.
fn physical_cores(cpus: u32, siblings: impl Fn(u32) -> Option<String>) -> Vec<Vec<u32>> {
    let mut cores: Vec<Vec<u32>> = Vec::new();
    for cpu in 0..cpus {
        if cores.iter().flatten().any(|&known| known == cpu) {
            continue;
        }
        let listed = siblings(cpu).and_then(|list| cpu_list(&list));
        let core = listed.unwrap_or_else(|| {
            let first = cpu - cpu % 2;
            (first..(first + 2).min(cpus)).collect()
        });
        cores.push(core);
    }
    cores
}

/// A list of logical cores as Linux writes it: numbers and ranges, separated by commas.
fn cpu_list(text: &str) -> Option<Vec<u32>> {
    let mut cpus = Vec::new();
    for part in text.trim().split(',') {
        let (first, last) = part.split_once('-').unwrap_or((part, part));
        cpus.extend(first.parse::<u32>().ok()?..=last.parse::<u32>().ok()?);
    }
    Some(cpus)
}

/// This machine's physical cores ([`physical_cores`]).
fn machine_cores() -> Vec<Vec<u32>> {
    let cpus = u32::try_from(logical_cpus()).unwrap_or(u32::MAX).min(64);
    physical_cores(cpus, |cpu| {
        fs::read_to_string(format!(
            "/sys/devices/system/cpu/cpu{cpu}/topology/thread_siblings_list"
        ))
        .ok()
    })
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
            // `-a`: its threads too. Without it only the first one moves, and the server has
            // started all of its own by now.
            .args(["-a", "-p", &format!("{mask:x}"), &pid.to_string()])
            // Two lines per thread otherwise; what goes wrong is on the error output.
            .stdout(Stdio::null())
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
    // Before the build and the server's start, not minutes later in `bots.log`.
    if let Some(config) = &options.bots_config
        && !config.is_file()
    {
        return Err(format!("--bots-config: no file {}", config.display()));
    }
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
        println!("server.ron:\n{}", server_ron(&options, None));
        println!(
            "$ {} {}",
            exe("game_bots").display(),
            bots_args(&options).join(" ")
        );
        println!(
            "affinity (server, bots): {:x?}",
            affinity_masks(&machine_cores())
        );
        return Ok(());
    }
    if options.build {
        crate::cargo_in_target("load-test", &build)?;
    }
    fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let scenario = Scenario::read(&exe("game_bots"), &folder, &bots_args(&options))?;
    println!("scenario {scenario}");
    fs::write(
        folder.join("server.ron"),
        server_ron(&options, Some(&scenario)),
    )
    .map_err(|e| format!("writing server.ron: {e}"))?;
    let (server_mask, bots_mask) = affinity_masks(&machine_cores());

    let scatter: Vec<String> = options
        .scatter
        .iter()
        .map(|blocks| {
            format!(
                "--scatter-players={},{blocks},{}",
                options.bots, scenario.first_id
            )
        })
        .collect();
    let mut server = Game::spawn(
        &exe("game_server"),
        &scatter,
        &folder,
        folder.join("server.log"),
        // The server starts in the run folder, where there are no packs.
        &[(
            "VOXEL_CONTENT_DIR",
            root.join("content").display().to_string(),
        )],
        if scenario.needs_rights {
            Stdio::piped()
        } else {
            Stdio::null()
        },
    )?;
    let mut grants = server.child.stdin.take().map(Grants::new);
    let metrics = folder.join("server-metrics.jsonl");
    let first_rows = wait_for_interval(&mut server, &metrics)?;
    requires::check_names(&scenario.requires, &first_rows)?;
    let server_pinned = options.pin && pin(server.child.id(), server_mask);
    let log = log_file(&folder, "bots.log")?;
    let err = log
        .try_clone()
        .map_err(|e| format!("opening bots.log: {e}"))?;
    let child = Command::new(exe("game_bots"))
        .args(bots_args(&options))
        .current_dir(&folder)
        .stdin(Stdio::null())
        .stdout(log)
        .stderr(err)
        .spawn()
        .map_err(|e| format!("starting the bots: {e}"))?;
    let mut bots = Game::from_child(child, folder.join("bots.log"));
    let bots_pinned = options.pin && pin(bots.child.id(), bots_mask);
    let deadline = Instant::now() + Duration::from_secs(u64::from(options.seconds) + 180);
    let stats = folder.join("bots-stats.jsonl");
    loop {
        server.check_alive()?;
        if let Some(grants) = &mut grants {
            grants.hand_out(&fs::read_to_string(&stats).unwrap_or_default())?;
        }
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
    let (server_rows, bots_rows) = (read("server-metrics.jsonl")?, read("bots-stats.jsonl")?);
    let bots = u64::from(options.bots);
    let warmup = usize::try_from(options.warmup_seconds).unwrap_or(usize::MAX);
    let plateau = analysis::server_plateau(&server_rows, bots, warmup)?;
    let end = analysis::bots_end(&bots_rows)?;
    let least_rows = analysis::least_rows(options.seconds, options.warmup_seconds);
    let mut failed = analysis::failures(bots, &plateau, &end, least_rows);
    let budgets = Budgets::load(&root.join(crate::perf::BUDGETS_FILE))?;
    let judged = budgets.judge_metrics("load-test", &plateau.judged());
    failed.extend(judged.iter().filter(|j| j.failed).map(|j| j.line.clone()));
    failed.extend(requires::missed(
        &scenario.requires,
        &server_rows,
        &bots_rows,
        bots,
        warmup,
    )?);
    let history = if options.record {
        let compared = compare(&root, &options, &scenario, &plateau, &end)?;
        // A run whose bots fell behind says nothing of the server.
        if !end.saturated {
            failed.extend(drifts(&compared));
        }
        comparison(&plan(&options, &scenario), &compared)
    } else {
        String::new()
    };
    let mut summary = summary(
        &options,
        &scenario,
        &plateau,
        &end,
        &judged,
        &failed,
        server_pinned && bots_pinned,
    );
    summary.push_str(&history);
    fs::write(folder.join("summary.txt"), &summary).map_err(|e| format!("summary: {e}"))?;
    println!("{summary}");
    if options.record {
        record(
            &root,
            &options,
            &scenario,
            &plateau,
            &end,
            failed.is_empty(),
        )?;
    }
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

/// The packages a load test measures: a change in one makes a recorded run dirty.
const MEASURED: &[&str] = &[
    "game_server",
    "game_sim",
    "game_net",
    "game_protocol",
    "game_voxel",
    "game_content",
    "game_worldgen",
    "game_persistence",
    "game_bots",
];

/// What makes two load tests comparable: everything but the label and the port.
fn plan(options: &Options, scenario: &Scenario) -> String {
    let mut plan = format!(
        "{}b-{}t-{}s-w{}-seed{}-world{}-scenario{}",
        options.bots,
        options.threads,
        options.seconds,
        options.warmup_seconds,
        options.seed,
        options.world_seed,
        scenario.key
    );
    if let Some(blocks) = options.scatter {
        let _ = write!(plan, "-scatter{blocks}");
    }
    if !options.pin {
        plan.push_str("-unpinned");
    }
    plan
}

/// The run's numbers by name, as the history keeps them.
fn metrics(plateau: &analysis::ServerPlateau, end: &analysis::BotsEnd) -> Vec<(String, f64)> {
    let mut metrics = Vec::new();
    for (name, distribution) in [
        ("tick", &plateau.total),
        ("lateness", &plateau.lateness),
        ("replication", &plateau.replication),
        ("update", &plateau.update),
        ("send", &plateau.send),
    ] {
        for (suffix, value) in [
            ("p50_us", distribution.quantile(0.5)),
            ("p99_us", distribution.quantile(0.99)),
            ("p999_us", distribution.quantile(0.999)),
            ("max_us", distribution.max()),
        ] {
            metrics.push((format!("{name}_{suffix}"), value as f64));
        }
    }
    for (name, value) in [
        ("link_bytes_p99", plateau.link_bytes_p99_max),
        (
            "view_missing_p50",
            plateau.view_missing_p50.unwrap_or_default(),
        ),
        (
            "view_missing_p99",
            plateau.view_missing_p99.unwrap_or_default(),
        ),
        ("slow_ticks", plateau.slow_ticks),
        ("db_pending_max", plateau.db_pending_max),
        (
            "packet_bytes_p50",
            plateau.packet_bytes_p50.unwrap_or_default(),
        ),
        (
            "packet_bytes_p99",
            plateau.packet_bytes_p99.unwrap_or_default(),
        ),
        ("chunks_loaded_max", plateau.chunks_loaded_max),
        ("private_mib", plateau.private_bytes_max >> 20),
        ("working_set_mib", plateau.working_set_max >> 20),
        ("join_p99_ms", end.join_p99_ms),
        ("edits_accepted", end.edits_accepted),
        ("edits_rejected", end.edits_rejected),
    ] {
        metrics.push((name.to_owned(), value as f64));
    }
    metrics
}

/// The metrics a recorded run is compared on with the earlier runs of its plan, each with the change
/// that is one: under it, a large share of a small number is only noise.
const COMPARED: &[(&str, f64)] = &[
    ("tick_p50_us", 500.0),
    ("tick_p99_us", 1_000.0),
    ("send_p99_us", 500.0),
    ("view_missing_p99", 100.0),
    ("working_set_mib", 64.0),
    ("packet_bytes_p50", 1_024.0),
    ("packet_bytes_p99", 4_096.0),
];

/// Earlier runs a plan needs before a run can be said to drift from them.
const MIN_RUNS_TO_DRIFT: usize = 3;

/// A metric of the run beside the earlier runs of its plan.
#[derive(Debug, Clone, PartialEq)]
struct Compared {
    name: &'static str,
    value: f64,
    /// The change that is one ([`COMPARED`]).
    least: f64,
    past: Vec<f64>,
}

/// How the run stands beside the last runs of the same plan whose bots kept up.
fn compare(
    root: &Path,
    options: &Options,
    scenario: &Scenario,
    plateau: &analysis::ServerPlateau,
    end: &analysis::BotsEnd,
) -> Result<Vec<Compared>> {
    use crate::perf::history::{History, machine_path};

    let history = History::load(&machine_path(root))?;
    let plan = plan(options, scenario);
    let metrics = metrics(plateau, end);
    Ok(COMPARED
        .iter()
        .filter_map(|&(name, least)| {
            Some(Compared {
                name,
                value: metrics.iter().find(|(n, _)| n == name)?.1,
                least,
                past: history.load_baseline(&plan, name),
            })
        })
        .collect())
}

/// What rose by more than a quarter over the plan's earlier runs, and by more than they vary: the
/// rule of `perf gate`. A cost that is meant passes again once it is the usual one of the last runs.
fn drifts(compared: &[Compared]) -> Vec<String> {
    use crate::perf::gate::{FAIL_TOLERANCES, median, spread_band};

    let limit = FAIL_TOLERANCES * crate::perf::DEFAULT_TOLERANCE;
    compared
        .iter()
        .filter(|metric| metric.past.len() >= MIN_RUNS_TO_DRIFT)
        .filter_map(|metric| {
            let usual = median(&metric.past)?;
            let rise = metric.value - usual;
            let drifted = rise > metric.least
                && rise > limit * usual
                && rise > spread_band(&metric.past) * usual;
            drifted.then(|| {
                format!(
                    "{} {:.0}, against {usual:.0} in the last {} runs of this plan",
                    metric.name,
                    metric.value,
                    metric.past.len()
                )
            })
        })
        .collect()
}

/// Appends the run to this machine's history.
fn record(
    root: &Path,
    options: &Options,
    scenario: &Scenario,
    plateau: &analysis::ServerPlateau,
    end: &analysis::BotsEnd,
    pass: bool,
) -> Result<()> {
    use crate::perf::history::{Entry, History, machine_path, now_utc};

    let path = machine_path(root);
    if end.saturated {
        println!("load test: the bots fell behind; recorded, but never used as a baseline");
    }
    let measured: Vec<String> = MEASURED.iter().map(|&p| p.to_owned()).collect();
    let entry = Entry::Load {
        date: now_utc(),
        commit: crate::perf::gate::git_commit(root),
        dirty: crate::perf::gate::measured_code_is_dirty(root, &measured),
        plan: plan(options, scenario),
        label: options.label.clone(),
        saturated: end.saturated,
        pass,
        metrics: metrics(plateau, end),
    };
    History::append(&path, &entry)?;
    println!("load test: recorded in {}", path.display());
    Ok(())
}

/// How each compared metric stands against the median of the plan's earlier runs.
fn comparison(plan: &str, compared: &[Compared]) -> String {
    let mut text = format!("history of plan `{plan}`:");
    for Compared {
        name, value, past, ..
    } in compared
    {
        match crate::perf::gate::median(past) {
            Some(median) if median > 0.0 => {
                let change = (value / median - 1.0) * 100.0;
                text.push_str(&format!(
                    "\n  {name:<16} {value:>10.0}  median of {} runs {median:>10.0}  {change:+.1} %",
                    past.len()
                ));
            }
            _ => text.push_str(&format!(
                "\n  {name:<16} {value:>10.0}  (first run of this plan)"
            )),
        }
    }
    text.push('\n');
    text
}

fn log_file(folder: &Path, name: &str) -> Result<fs::File> {
    fs::File::create(folder.join(name)).map_err(|e| format!("creating {name}: {e}"))
}

fn logical_cpus() -> usize {
    std::thread::available_parallelism().map_or(2, usize::from)
}

/// Waits until the server's metrics file has an interval row: the world is open, the spawn
/// area ready, the tick running.
///
/// Its rows so far, the one being written left out.
fn wait_for_interval(server: &mut Game, metrics: &Path) -> Result<String> {
    let deadline = Instant::now() + SERVER_READY_TIMEOUT;
    loop {
        server.check_alive()?;
        let text = fs::read_to_string(metrics).unwrap_or_default();
        if let Some((rows, _)) = text.rsplit_once('\n')
            && rows.contains("\"kind\":\"interval\"")
        {
            return Ok(rows.to_owned());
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
    scenario: &Scenario,
    plateau: &analysis::ServerPlateau,
    end: &analysis::BotsEnd,
    judged: &[Judged],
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
    let _ = writeln!(text, "scenario {scenario}");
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
    let bytes = |bytes: Option<u64>| {
        bytes.map_or("not measured".to_owned(), |bytes| {
            format!("{:.1} KiB", bytes as f64 / 1_024.0)
        })
    };
    let _ = writeln!(
        text,
        "  all packets per link and second (middle row): p50 {}, p99 {} of the players",
        bytes(plateau.packet_bytes_p50),
        bytes(plateau.packet_bytes_p99)
    );
    let share = |missing: Option<u64>| {
        missing.map_or("not measured".to_owned(), |missing| format!("{missing} ‰"))
    };
    let _ = writeln!(
        text,
        "  view not delivered (nearest first, middle row): p50 {}, p99 {} of the players",
        share(plateau.view_missing_p50),
        share(plateau.view_missing_p99)
    );
    let _ = writeln!(
        text,
        "  database queue: up to {} pending, {} refused; slow ticks {}",
        plateau.db_pending_max, plateau.db_full_sends, plateau.slow_ticks
    );
    let _ = writeln!(
        text,
        "  memory: up to {} MiB in RAM, {} MiB private, for {} chunks loaded; per chunk beyond the \
         start: {}",
        plateau.working_set_max >> 20,
        plateau.private_bytes_max >> 20,
        plateau.chunks_loaded_max,
        plateau.memory_per_chunk.map_or(
            format!(
                "not judged under {} chunks",
                analysis::MIN_CHUNKS_FOR_MEMORY
            ),
            |bytes| format!("{:.1} KiB", bytes as f64 / 1_024.0)
        )
    );
    for judged in judged {
        let _ = writeln!(text, "  {}", judged.line);
    }
    let _ = writeln!(
        text,
        "bots: {} joined, {} in game at the end, {} refused, {} failed, join p99 {} ms, edits {} accepted / {} refused, {}",
        end.joined,
        end.in_game,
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

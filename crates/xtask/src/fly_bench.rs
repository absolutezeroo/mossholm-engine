//! `cargo xtask fly-bench`: a reproducible flight through freshly streamed terrain, measured
//! through the game's debug channel (ADR 0027), to compare two builds like with like
//! (`reports/Rendering performance.md`, step P0).
//!
//! The run: start the given game executable (built with `--features debug_remote`) on a
//! worlds folder of its own (`target/fly-bench/worlds`, never the player's), wait for
//! `debug remote listening` in its log, open the world `bench-<seed>` through the title's
//! menus (`game/menu`: Solo, then Play, or New world with that name and seed and cheats
//! allowed, the host's flight being a cheat; the game no longer
//! joins a world by itself), wait for a connected player whose mesh queue is empty,
//! start telemetry, face a fixed heading (`game/look`), enable flight (double tap of Space),
//! rise for a fixed time, fly forward with Shift+W for a fixed time (`game/key` with
//! `duration_ms`: the same real time, so the same ticks, whatever the frame rate), stop
//! telemetry, kill the game, then print the flight's frame time distribution, distance,
//! chunks and rendering diagnostics (and, at 32 chunks, judge them against `perf/budgets.json`).
//! The flight's telemetry lines are kept in
//! `target/fly-bench/`, each with what the machine's other programs took then ([`others`]);
//! `--compare` prints several such files side by side.
//!
//! Std only: the channel is plain HTTP/1.1 on 127.0.0.1 ([`rpc`]), the JSON is read by
//! [`crate::json`], the analysis ([`analysis`]) is a pure function of the JSONL lines.

mod analysis;
mod game;
mod options;
mod others;
mod place;
mod profile;
mod ready;
pub(crate) mod rpc;

use std::fs;
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use self::rpc::Client;
use crate::bench_world::SUITE;
use crate::json::Json;
use crate::perf::Budgets;
use crate::{Result, workspace_root};
use options::parse_args;
use ready::{bench_world, bench_worlds, enable_flight, open_world, status, wait_ready};

pub(crate) use game::Game;

pub const USAGE: &str = "cargo xtask fly-bench <game executable> [options]
  Flies on a fixed heading through streamed terrain and prints frame time percentiles,
  distance, chunks and rendering diagnostics. The executable must be built with
  `--features debug_remote` (release or `--profile profiling` for frame pacing; dev builds
  only find hot spots). Keep its window focused and the machine idle: an unfocused Bevy
  window updates at 60 Hz at most. The game runs with a `client.ron` of the bench's own
  (`target/fly-bench/client.ron`): no VSync, no frame rate limit. The report says when the
  frames still kept to a fixed rate: their times are then not the game's work.
  At --view-distance 32, judges the `fly-bench` budgets of perf/budgets.json and fails when
  one is passed.
  --seconds N        forward flight time, 1 to 60 (default 60)
  --rise-ms N        time spent rising before the flight, 0 to 60000 (default: 120 blocks up, over
                     the trees and the hills; 8000 with --still, 4000 with --descend-ms)
  --descend-ms N     then time spent going down (left Ctrl), 0 to 60000 (default 0): with
                     --noclip, an underground flight through rock and caves
  --noclip           noclip while flying (`game/fly`; needs the world's cheats, which the
                     bench's world allows): terrain never stops the flight
  --fly-speed N      requested fly speed level, -4 to 6 (`game/fly`; default: 2, 44 blocks per
                     second; the game's 0 with --still)
  --view-distance N  the client's requested view distance in chunks, 2 to 32
                     (VOXEL_VIEW_DISTANCE; default: its client.ron's). The game runs with a
                     `server.ron` of defaults of its own (`target/fly-bench/server.ron`), so the
                     integrated server grants up to 32 whatever the repository's file says
  --client SECTIONS  sections added to the bench's client.ron (all but `video` and `remote`,
                     which it sets), to compare two settings with one build, for example
                     --client \"meshing: (mesh_threads: 4)\"
  --video FIELDS     fields added to its `video` section (all but `vsync` and `frame_cap`), for
                     example --video \"skip_covered: false\"
  --yaw DEG          heading, 0 = north (-Z), 90 = west (default 0)
  --pitch DEG        camera pitch, -80 to 60 (default -20)
  --interval-ms N    telemetry interval, 10 to 60000 (default 100)
  --label NAME       name of the kept telemetry file (default `run`)
  --seed N           world seed: the run opens world `bench-N`, made through the menus
                     the first time with cheats allowed (default 42); later runs fly over
                     what earlier ones saved
  --world SCENE      fly over a scene of perf/scenes/ instead, in a copy of the world
                     `cargo xtask bench-world SCENE` made: always the same machines at work
  --suite            stay over each scene that has machines at work, one game after the other
                     (signals, lamps, pistons, water, items by the thousand, then some of each;
                     30 s each by default), and print them side by side, with what the server did
                     each second and what waited: `cargo xtask bench-world all` makes the worlds
  --server FIELDS    fields of the bench's server.ron, every other at its default, for example
                     --server \"fluid_updates_per_tick: 2048\"
  --still            stay in the air instead of flying forward: what stands there is measured,
                     not what streams in; view distance 12 unless told otherwise, a whole scene.
                     A scene is watched from perf/place.json, the same for all, unless --rise-ms,
                     --descend-ms, --yaw or --pitch is given
  --fresh            delete world `bench-N` first: the flight streams freshly generated
                     terrain
  --offscreen        no window: the game draws into a 1280x720 image (ADR 0054); compare such
                     flights among themselves only
  --profile          record each system's time over the flight (`game/profile`; the game built
                     with `--features debug_remote,bevy/trace`): prints the top systems and
                     keeps the table in target/fly-bench/profile-<label>-<ms>.json
  --capture          record the flight with the profiler (`game/capture`): prints its summary (where
                     each frame, each mesh and each thread spent its time) and keeps its timeline;
                     read it again with `cargo xtask profile`
  --port N           the game's debug channel port (default 15742)
  --ready-timeout-s N  wait for the game to be ready, at most (default 300)
cargo xtask fly-bench --compare <a.jsonl> [<b.jsonl> ...]
  Prints the summaries of kept flights (or any telemetry files) side by side.
cargo xtask fly-bench --compare-profile <a.json> <b.json>
  Two kept profiles side by side, the largest change of ms per frame first.";

/// The game's `RemoteSettings` defaults (`crates/game_client/src/debug/remote.rs`): the
/// token file and log line are a contract with the game, relative to its working directory.
pub(crate) const TOKEN_FILE: &str = "target/debug-remote/token";

pub(crate) const DEFAULT_PORT: u16 = 15742;

/// How long the game may take to write a capture.
const CAPTURE_WRITTEN_WITHIN: Duration = Duration::from_secs(60);
/// How often the flight looks at what the machine's other programs do.
const OTHERS_EVERY: Duration = Duration::from_secs(1);

/// The view distance the flight's budgets are set at (`...-vd32`).
const JUDGED_VIEW_DISTANCE: u8 = 32;

#[derive(Debug, Clone, PartialEq)]
struct Options {
    exe: PathBuf,
    seconds: u32,
    rise_ms: u32,
    descend_ms: u32,
    noclip: bool,
    fly_speed: Option<i8>,
    view_distance: Option<u8>,
    server: Option<String>,
    client: Option<String>,
    video: Option<String>,
    yaw: f64,
    pitch: f64,
    interval_ms: u32,
    label: String,
    seed: Option<u64>,
    world: Option<String>,
    still: bool,
    /// Stays at the scenes' place.
    placed: bool,
    fresh: bool,
    profile: bool,
    capture: bool,
    offscreen: bool,
    port: u16,
    ready_timeout: Duration,
}

#[derive(Debug, Clone, PartialEq)]
enum Mode {
    Fly(Options),
    /// One flight over each scene of [`SUITE`].
    Suite(Options),
    Compare(Vec<PathBuf>),
    CompareProfile(PathBuf, PathBuf),
}

pub fn run(args: &[String]) -> Result<()> {
    match parse_args(args)? {
        Mode::Fly(options) => fly(&options)?.1,
        Mode::Suite(options) => suite(&options),
        Mode::Compare(files) => compare(files.into_iter().map(|file| {
            let label = file.file_stem().map_or_else(
                || file.display().to_string(),
                |s| s.to_string_lossy().into_owned(),
            );
            (label, file)
        })),
        Mode::CompareProfile(a, b) => {
            let read = |path: &PathBuf| -> Result<Json> {
                let text = fs::read_to_string(path)
                    .map_err(|e| format!("reading {}: {e}", path.display()))?;
                Json::parse(&text).map_err(|e| format!("{}: {e}", path.display()))
            };
            print!("{}", profile::compare(&read(&a)?, &read(&b)?));
            Ok(())
        }
    }
}

fn unix_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis())
}

/// Stays over each scene of [`SUITE`] in turn, each in a game of its own, then prints them side by side.
/// One that fails stops none of the others.
fn suite(options: &Options) -> Result<()> {
    crate::bench_world::all_made(&workspace_root(), &SUITE)?;
    let (mut flights, mut failed) = (Vec::new(), Vec::new());
    for (turn, scene) in (1..).zip(SUITE) {
        println!("fly-bench: scene {scene}, {turn} of {}", SUITE.len());
        let one = Options {
            world: Some(scene.to_owned()),
            label: format!("{}-{scene}", options.label),
            ..options.clone()
        };
        match fly(&one) {
            Ok((flight, judged)) => {
                flights.push((scene.to_owned(), flight));
                failed.extend(judged.err().map(|error| format!("{scene}: {error}")));
            }
            Err(error) => {
                println!("fly-bench: scene {scene}: {error}");
                failed.push(format!("{scene}: {error}"));
            }
        }
        println!();
    }
    if !flights.is_empty() {
        compare(flights)?;
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed.join("\n"))
    }
}

/// `options` with the settings its scene needs, but for those the command line gives.
fn with_its_settings(options: &Options) -> Options {
    let mut options = options.clone();
    let of = options.world.as_deref();
    if let Some((server, client)) = of.and_then(crate::bench_world::settings_of) {
        println!(
            "fly-bench: server.ron ({server}), client.ron ({client}), unless --server or --client"
        );
        options.server.get_or_insert_with(|| server.to_owned());
        options.client.get_or_insert_with(|| client.to_owned());
    }
    options
}

/// One flight: the file of its telemetry, and what the budgets say of it.
fn fly(options: &Options) -> Result<(PathBuf, Result<()>)> {
    let options = &with_its_settings(options);
    let root = workspace_root();
    let out_dir = root.join("target").join("fly-bench");
    if let Some(scene) = &options.world {
        crate::bench_world::fresh_copy(&root, scene, &bench_worlds(&root))?;
    } else if options.fresh {
        let (_, world) = bench_world(options);
        let folder = bench_worlds(&root).join(world);
        if folder.exists() {
            fs::remove_dir_all(&folder)
                .map_err(|e| format!("deleting {}: {e}", folder.display()))?;
        }
    }
    fs::create_dir_all(&out_dir).map_err(|e| format!("creating {}: {e}", out_dir.display()))?;
    let place = options.placed.then(|| place::of(&root)).transpose()?;
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, options.port));
    if TcpStream::connect_timeout(&address, Duration::from_millis(500)).is_ok() {
        return Err(format!(
            "something already listens on {address}: close the running game first"
        ));
    }
    let stamp = unix_millis();
    let log = out_dir.join(format!("game-{}-{stamp}.log", options.label));
    println!(
        "fly-bench: starting {} (log: {})",
        options.exe.display(),
        log.display()
    );
    let mut game = Game::start(options, &root, log)?;
    game.wait_listening(options.ready_timeout)?;
    // Written by the game before its listening line; never printed.
    let token = fs::read_to_string(root.join(TOKEN_FILE))
        .map_err(|e| format!("reading the token file {TOKEN_FILE}: {e}"))?
        .trim()
        .to_owned();
    let mut client = Client::new(options.port, token, Duration::from_secs(10));
    open_world(&mut client, &mut game, &root, options)?;
    println!("fly-bench: waiting for a connected player and an empty mesh queue");
    let ready = wait_ready(&mut client, &mut game, options.ready_timeout)?;
    println!(
        "fly-bench: ready at {:?}, {} chunks meshed",
        ready.position.unwrap_or_default(),
        ready.chunks_meshed
    );

    let started = client.call(
        "game/telemetry",
        &format!(
            r#"{{"action":"start","interval_ms":{}}}"#,
            options.interval_ms
        ),
    )?;
    let telemetry_start = Instant::now();
    let telemetry = started
        .get("path")
        .and_then(Json::as_str)
        .map(PathBuf::from)
        .ok_or("game/telemetry did not return a path")?;
    let look = place.map_or_else(
        || format!(r#"{{"yaw":{},"pitch":{}}}"#, options.yaw, options.pitch),
        |place| place.look(),
    );
    client.call("game/look", &look)?;
    enable_flight(&mut client)?;
    if options.noclip || options.fly_speed.is_some() {
        let speed = options
            .fly_speed
            .map_or_else(String::new, |level| format!(r#","speed":{level}"#));
        let answer = client.call(
            "game/fly",
            &format!(r#"{{"noclip":{}{speed}}}"#, options.noclip),
        )?;
        let flag = |key: &str| answer.get(key).and_then(Json::as_bool);
        let level = answer.get("speed").and_then(Json::as_f64);
        println!(
            "fly-bench: noclip {:?}, fly speed level {:?}",
            flag("noclip"),
            level
        );
    }
    if let Some(place) = &place {
        place::go(&mut client, place, options.noclip)?;
        // What is seen from there has to be there too.
        wait_ready(&mut client, &mut game, options.ready_timeout)?;
    }
    for (key, ms) in [
        ("Space", options.rise_ms),
        ("ControlLeft", options.descend_ms),
    ] {
        if ms > 0 && place.is_none() {
            client.call(
                "game/key",
                &format!(r#"{{"key":"{key}","duration_ms":{ms}}}"#),
            )?;
            sleep(Duration::from_millis(u64::from(ms) + 300));
        }
    }
    // Once more: a hand on the mouse since may have turned the player, or its wheel set the speed,
    // and then the height it rose to is another too.
    client.call("game/look", &look)?;
    let before = status(&mut client)?;
    let asked = options.fly_speed.map(f64::from);
    if let (Some(asked), Some(level)) = (asked, before.fly_speed)
        && asked != level
    {
        return Err(format!(
            "the flying speed level went from {asked} to {level} before the flight: the mouse wheel \
             sets it, leave the mouse alone while the game's window is open and start again"
        ));
    }
    let hold_ms = options.seconds * 1000;
    let window_start = telemetry_start.elapsed().as_secs_f64() * 1000.0;
    if options.profile {
        client.call("game/profile", r#"{"action":"start"}"#)?;
    }
    if options.capture {
        client.call("game/capture", r#"{"action":"start"}"#)?;
    }
    if !options.still {
        client.call(
            "game/key",
            &format!(r#"{{"keys":["ShiftLeft","KeyW"],"duration_ms":{hold_ms}}}"#),
        )?;
    }
    println!(
        "fly-bench: {} {} s at yaw {} from {:?}",
        if options.still { "staying" } else { "flying" },
        options.seconds,
        options.yaw,
        before.position.unwrap_or_default()
    );
    let mut others = others::Watch::new(game.id());
    let landed = Instant::now() + Duration::from_millis(u64::from(hold_ms) + 500);
    loop {
        let left = landed.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        sleep(left.min(OTHERS_EVERY));
        others.look(telemetry_start.elapsed().as_secs_f64() * 1000.0);
    }
    let window_end = window_start + f64::from(hold_ms);
    let after = status(&mut client)?;
    let profiled = if options.profile {
        Some(client.call(
            "game/profile",
            &format!(r#"{{"action":"stop","top":{}}}"#, profile::KEPT),
        )?)
    } else {
        None
    };
    let captured = if options.capture {
        Some(stop_capture(&mut client)?)
    } else {
        None
    };
    client.call("game/telemetry", r#"{"action":"stop"}"#)?;
    // The writer thread flushes each line; let it drain before the process goes.
    sleep(Duration::from_millis(500));
    if !after.flying {
        println!("fly-bench: warning, the player was not flying at the end");
    }
    drop(game);

    let text = fs::read_to_string(&telemetry)
        .map_err(|e| format!("reading {}: {e}", telemetry.display()))?;
    let lines: Vec<&str> = text.lines().collect();
    let kept = analysis::window(&lines, window_start, window_end)?
        .into_iter()
        .map(|line| {
            Ok(others::told(
                line,
                analysis::parse_line(line)?.t_ms,
                &others.spans,
            ))
        })
        .collect::<Result<Vec<String>>>()?;
    let flight = out_dir.join(format!("fly-{}-{stamp}.jsonl", options.label));
    fs::write(&flight, kept.join("\n") + "\n")
        .map_err(|e| format!("writing {}: {e}", flight.display()))?;
    let summary = analysis::summarize(&analysis::parse_lines(&kept.join("\n"))?)?;
    println!();
    let held_to = summary.frames.and_then(|frames| frames.held_to);
    let measured = summary.judged();
    let steered = summary.steered(asked);
    let loud = summary.others.filter(|others| others.loud_seconds > 0.0);
    let stopped = summary.longest_stop.filter(|&seconds| seconds > 1.0);
    print!("{}", analysis::report(&[(options.label.clone(), summary)]));
    if let Some(rate) = held_to {
        println!(
            "fly-bench: the frames kept to {rate} per second: a screen or a limit held them (an \
             unfocused window, the driver's own VSync), so their times are not the game's work"
        );
    }
    if let Some(seconds) = stopped.filter(|_| !options.still) {
        println!(
            "fly-bench: warning, the player stood {seconds:.0} s in one place: something was in the \
             way (a higher --rise-ms), or a chunk not there yet; do not compare this flight"
        );
    }
    if let Some(loud) = loud {
        println!(
            "fly-bench: warning, other programs kept up to {:.1} cores busy, over {} for \
             {:.0} s of the flight ({}): frames are slower for it, do not compare this flight",
            loud.max,
            others::LOUD,
            loud.loud_seconds.ceil(),
            others::loudest(&others.spans).join(", ")
        );
    }
    if steered {
        println!(
            "fly-bench: warning, the flying speed or the heading changed during the flight: the mouse \
             steers the player while the window is open; do not compare this flight"
        );
    }
    println!();
    println!("telemetry (whole run): {}", telemetry.display());
    println!("flight only (for --compare): {}", flight.display());
    if let Some(profiled) = profiled {
        let path = out_dir.join(format!("profile-{}-{stamp}.json", options.label));
        fs::write(&path, profiled.to_json() + "\n")
            .map_err(|e| format!("writing {}: {e}", path.display()))?;
        println!();
        print!("{}", profile::report(&profiled));
        println!("profile (for --compare-profile): {}", path.display());
    }
    if let Some(captured) = captured {
        println!();
        print!("{}", crate::profile::summary_of(&captured)?);
        println!(
            "capture (for `cargo xtask profile`): {}",
            captured.display()
        );
    }
    let judged = if options.view_distance == Some(JUDGED_VIEW_DISTANCE) {
        judge(&root, &measured)
    } else {
        Ok(())
    };
    Ok((flight, judged))
}

/// Ends the capture and waits for its files; the path of its timeline.
fn stop_capture(client: &mut Client) -> Result<PathBuf> {
    let mut answer = client.call("game/capture", r#"{"action":"stop"}"#)?;
    let since = Instant::now();
    loop {
        if let Some(error) = answer.get("error").and_then(Json::as_str) {
            return Err(format!("game/capture: writing it failed: {error}"));
        }
        if answer.get("written").and_then(Json::as_bool) == Some(true) {
            return answer
                .path(&["files", "trace"])
                .and_then(Json::as_str)
                .map(PathBuf::from)
                .ok_or_else(|| "game/capture did not return a path".to_owned());
        }
        if since.elapsed() > CAPTURE_WRITTEN_WITHIN {
            return Err("game/capture: still being written after a minute".to_owned());
        }
        sleep(Duration::from_millis(100));
        answer = client.call("game/capture", r#"{"action":"status"}"#)?;
    }
}

/// Holds a flight to the budgets of `perf/budgets.json`, all of them set at one view distance.
fn judge(root: &Path, measured: &[(&str, Option<f64>)]) -> Result<()> {
    let budgets = Budgets::load(&root.join(crate::perf::BUDGETS_FILE))?;
    let judged = budgets.judge_metrics("fly-bench", measured);
    println!();
    for judged in &judged {
        println!("{}", judged.line);
    }
    match judged.iter().filter(|judged| judged.failed).count() {
        0 => Ok(()),
        over => Err(format!("fly-bench: {over} budget(s) passed")),
    }
}

/// Prints flights side by side: each one's name and its file.
fn compare(flights: impl IntoIterator<Item = (String, PathBuf)>) -> Result<()> {
    let mut runs = Vec::new();
    for (label, file) in flights {
        let text =
            fs::read_to_string(&file).map_err(|e| format!("reading {}: {e}", file.display()))?;
        let summary = analysis::summarize(&analysis::parse_lines(&text)?)
            .map_err(|e| format!("{}: {e}", file.display()))?;
        runs.push((label, summary));
    }
    print!("{}", analysis::report(&runs));
    Ok(())
}

#[cfg(test)]
mod tests;

//! `cargo xtask fly-bench`: a reproducible flight through freshly streamed terrain, measured
//! through the game's debug channel (ADR 0027), to compare two builds like with like
//! (`reports/Rendering performance.md`, step P0).
//!
//! The run: start the given game executable (built with `--features debug_remote`) on a
//! worlds folder of its own (`target/fly-bench/worlds`, never the player's), wait for
//! `debug remote listening` in its log, open the world `bench-<seed>` through the title's
//! menus (`game/menu`: Solo, then Play, or New world with that name and seed and cheats
//! allowed, the host's flight being a cheat; since the menus of step M0 the game no longer
//! joins a world by itself), wait for a connected player whose mesh queue is empty,
//! start telemetry, face a fixed heading (`game/look`), enable flight (double tap of Space),
//! rise for a fixed time, fly forward with Shift+W for a fixed time (`game/key` with
//! `duration_ms`: the same real time, so the same ticks, whatever the frame rate), stop
//! telemetry, kill the game, then print the flight's frame time distribution, distance,
//! chunks and rendering diagnostics. The flight's telemetry lines are kept in
//! `target/fly-bench/`; `--compare` prints several such files side by side.
//!
//! Std only: the channel is plain HTTP/1.1 on 127.0.0.1 ([`rpc`]), the JSON is read by
//! [`crate::json`], the analysis ([`analysis`]) is a pure function of the JSONL lines.

mod analysis;
mod profile;
pub(crate) mod rpc;

use std::fs::{self, File};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use self::rpc::Client;
use crate::json::Json;
use crate::menu_check::MenuView;
use crate::{Result, workspace_root};

pub const USAGE: &str = "cargo xtask fly-bench <game executable> [options]
  Flies on a fixed heading through streamed terrain and prints frame time percentiles,
  distance, chunks and rendering diagnostics. The executable must be built with
  `--features debug_remote` (release or `--profile profiling` for frame pacing; dev builds
  only find hot spots). Keep its window focused and the machine idle: an unfocused Bevy
  window updates at 60 Hz at most.
  --seconds N        forward flight time, 1 to 60 (default 60)
  --rise-ms N        time spent rising before the flight, 0 to 60000 (default 4000)
  --descend-ms N     then time spent going down (left Ctrl), 0 to 60000 (default 0): with
                     --noclip, an underground flight through rock and caves
  --noclip           noclip while flying (`game/fly`; needs the world's cheats, which the
                     bench's world allows): terrain never stops the flight
  --fly-speed N      requested fly speed level, -4 to 6 (`game/fly`; default: the game's 0)
  --view-distance N  the client's requested view distance in chunks, 2 to 32
                     (VOXEL_VIEW_DISTANCE; default: its client.ron's). The game runs with a
                     `server.ron` of defaults of its own (`target/fly-bench/server.ron`), so the
                     integrated server grants up to 32 whatever the repository's file says
  --yaw DEG          heading, 0 = north (-Z), 90 = west (default 0)
  --pitch DEG        camera pitch, -80 to 60 (default -20)
  --interval-ms N    telemetry interval, 10 to 60000 (default 100)
  --label NAME       name of the kept telemetry file (default `run`)
  --seed N           world seed: the run opens world `bench-N`, made through the menus
                     the first time with cheats allowed (default 42); later runs fly over
                     what earlier ones saved
  --fresh            delete world `bench-N` first: the flight streams freshly generated
                     terrain
  --profile          record each system's time over the flight (`game/profile`; the game built
                     with `--features debug_remote,bevy/trace`): prints the top systems and
                     keeps the table in target/fly-bench/profile-<label>-<ms>.json
  --port N           the game's debug channel port (default 15742)
  --ready-timeout-s N  wait for the game to be ready, at most (default 300)
cargo xtask fly-bench --compare <a.jsonl> [<b.jsonl> ...]
  Prints the summaries of kept flights (or any telemetry files) side by side.
cargo xtask fly-bench --compare-profile <a.json> <b.json>
  Two kept profiles side by side, the largest change of ms per frame first.";

/// The game's `RemoteSettings` defaults (`crates/game_client/src/debug/remote.rs`): the
/// token file and log line are a contract with the game, relative to its working directory.
pub(crate) const TOKEN_FILE: &str = "target/debug-remote/token";
pub(crate) const LISTENING: &str = "debug remote listening on";
const CANNOT_LISTEN: &str = "debug remote: cannot listen";
pub(crate) const DEFAULT_PORT: u16 = 15742;
/// `game/key`'s longest `duration_ms` (`RemoteSettings::max_key_duration_ms`).
const MAX_HOLD_MS: u32 = 60_000;
/// The fly double tap: two presses closer than the game's 300 ms window
/// (`FlyControls::double_tap_window`), and a pause longer than it between attempts.
const TAP_GAP: Duration = Duration::from_millis(100);
/// How long the game stays ready before the flight.
const SETTLED: Duration = Duration::from_secs(2);
const TAP_RETRY_PAUSE: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, PartialEq)]
struct Options {
    exe: PathBuf,
    seconds: u32,
    rise_ms: u32,
    descend_ms: u32,
    noclip: bool,
    fly_speed: Option<i8>,
    view_distance: Option<u8>,
    yaw: f64,
    pitch: f64,
    interval_ms: u32,
    label: String,
    seed: Option<u64>,
    fresh: bool,
    profile: bool,
    port: u16,
    ready_timeout: Duration,
}

#[derive(Debug, Clone, PartialEq)]
enum Mode {
    Fly(Options),
    Compare(Vec<PathBuf>),
    CompareProfile(PathBuf, PathBuf),
}

pub fn run(args: &[String]) -> Result<()> {
    match parse_args(args)? {
        Mode::Fly(options) => fly(&options),
        Mode::Compare(files) => compare(&files),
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

fn parse_number<T: std::str::FromStr>(flag: &str, value: &str) -> Result<T> {
    value
        .parse()
        .map_err(|_| format!("{flag}: `{value}` is not a valid number"))
}

fn in_range<T: PartialOrd + Copy + std::fmt::Display>(
    flag: &str,
    value: T,
    min: T,
    max: T,
) -> Result<T> {
    if (min..=max).contains(&value) {
        Ok(value)
    } else {
        Err(format!("{flag} must be within {min} to {max}, got {value}"))
    }
}

fn parse_args(args: &[String]) -> Result<Mode> {
    if args.first().map(String::as_str) == Some("--compare-profile") {
        return match args.get(1..) {
            Some([a, b]) => Ok(Mode::CompareProfile(PathBuf::from(a), PathBuf::from(b))),
            _ => Err(format!("--compare-profile needs two files\n\n{USAGE}")),
        };
    }
    if args.first().map(String::as_str) == Some("--compare") {
        let files: Vec<PathBuf> = args.iter().skip(1).map(PathBuf::from).collect();
        if files.is_empty() {
            return Err(format!("--compare needs at least one file\n\n{USAGE}"));
        }
        return Ok(Mode::Compare(files));
    }
    let mut exe = None;
    let mut options = Options {
        exe: PathBuf::new(),
        seconds: 60,
        rise_ms: 4_000,
        descend_ms: 0,
        noclip: false,
        fly_speed: None,
        view_distance: None,
        yaw: 0.0,
        pitch: -20.0,
        interval_ms: 100,
        label: "run".to_owned(),
        seed: None,
        fresh: false,
        profile: false,
        port: DEFAULT_PORT,
        ready_timeout: Duration::from_secs(300),
    };
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if !arg.starts_with("--") {
            if exe.replace(PathBuf::from(arg)).is_some() {
                return Err(format!("one game executable only\n\n{USAGE}"));
            }
            continue;
        }
        if arg == "--fresh" {
            options.fresh = true;
            continue;
        }
        if arg == "--noclip" {
            options.noclip = true;
            continue;
        }
        if arg == "--profile" {
            options.profile = true;
            continue;
        }
        let value = args
            .next()
            .ok_or_else(|| format!("{arg} needs a value\n\n{USAGE}"))?;
        let flag = arg.as_str();
        match flag {
            "--seconds" => options.seconds = in_range(flag, parse_number(flag, value)?, 1, 60)?,
            "--rise-ms" => {
                options.rise_ms = in_range(flag, parse_number(flag, value)?, 0, MAX_HOLD_MS)?;
            }
            "--descend-ms" => {
                options.descend_ms = in_range(flag, parse_number(flag, value)?, 0, MAX_HOLD_MS)?;
            }
            "--view-distance" => {
                options.view_distance = Some(in_range(flag, parse_number(flag, value)?, 2, 32)?);
            }
            "--fly-speed" => {
                options.fly_speed = Some(in_range(flag, parse_number(flag, value)?, -4, 6)?);
            }
            "--yaw" => options.yaw = in_range(flag, parse_number(flag, value)?, -360.0, 360.0)?,
            "--pitch" => options.pitch = in_range(flag, parse_number(flag, value)?, -80.0, 60.0)?,
            "--interval-ms" => {
                options.interval_ms = in_range(flag, parse_number(flag, value)?, 10, 60_000)?;
            }
            "--label" => {
                let valid = !value.is_empty()
                    && value.len() <= 32
                    && value
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
                if !valid {
                    return Err("--label: 1 to 32 ASCII letters, digits, `-` or `_`".to_owned());
                }
                options.label = value.clone();
            }
            "--seed" => options.seed = Some(parse_number(flag, value)?),
            "--port" => options.port = in_range(flag, parse_number(flag, value)?, 1, u16::MAX)?,
            "--ready-timeout-s" => {
                let seconds = in_range(flag, parse_number(flag, value)?, 1, 3_600)?;
                options.ready_timeout = Duration::from_secs(seconds);
            }
            _ => return Err(format!("unknown option {arg}\n\n{USAGE}")),
        }
    }
    options.exe = exe.ok_or_else(|| format!("which game executable?\n\n{USAGE}"))?;
    Ok(Mode::Fly(options))
}

fn unix_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis())
}

/// The game process, killed when dropped (also on every error path).
pub(crate) struct Game {
    pub(crate) child: Child,
    log: PathBuf,
}

impl Game {
    /// Starts the game on the bench's own worlds folder.
    fn start(options: &Options, root: &Path, log: PathBuf) -> Result<Self> {
        // Every server setting at its default, whatever the repository's `server.ron` says.
        let server = root.join("target").join("fly-bench").join("server.ron");
        fs::write(&server, "()\n").map_err(|e| format!("writing {}: {e}", server.display()))?;
        let mut env = vec![
            ("VOXEL_WORLDS_DIR", bench_worlds(root).display().to_string()),
            ("VOXEL_SERVER_CONFIG", server.display().to_string()),
        ];
        if let Some(chunks) = options.view_distance {
            env.push(("VOXEL_VIEW_DISTANCE", chunks.to_string()));
        }
        Self::spawn(&options.exe, &[], root, log, &env, Stdio::null())
    }

    /// Starts `exe` with `args` in `root` with `env` added, its output in `log`.
    pub(crate) fn spawn(
        exe: &Path,
        args: &[String],
        root: &Path,
        log: PathBuf,
        env: &[(&str, String)],
        stdin: Stdio,
    ) -> Result<Self> {
        let out = File::create(&log).map_err(|e| format!("creating {}: {e}", log.display()))?;
        let err = out
            .try_clone()
            .map_err(|e| format!("opening {}: {e}", log.display()))?;
        let mut command = Command::new(exe);
        command
            .args(args)
            .current_dir(root)
            .stdin(stdin)
            .stdout(out)
            .stderr(err)
            .envs(env.iter().map(|(name, value)| (*name, value)));
        let child = command
            .spawn()
            .map_err(|e| format!("starting {}: {e}", exe.display()))?;
        Ok(Self { child, log })
    }

    /// A process already started by the caller (with its own arguments), its output in `log`;
    /// killed when dropped, like the others.
    pub(crate) fn from_child(child: Child, log: PathBuf) -> Self {
        Self { child, log }
    }

    /// The whole log so far.
    pub(crate) fn log_text(&self) -> String {
        fs::read_to_string(&self.log).unwrap_or_default()
    }

    /// The last lines of the log, for an error message.
    pub(crate) fn log_tail(&self) -> String {
        let text = fs::read_to_string(&self.log).unwrap_or_default();
        let lines: Vec<&str> = text.lines().collect();
        lines[lines.len().saturating_sub(15)..].join("\n")
    }

    /// Fails if the game has exited.
    pub(crate) fn check_alive(&mut self) -> Result<()> {
        match self.child.try_wait() {
            Ok(None) => Ok(()),
            Ok(Some(status)) => Err(format!(
                "the game exited ({status}); last log lines:\n{}",
                self.log_tail()
            )),
            Err(e) => Err(format!("cannot watch the game process: {e}")),
        }
    }

    /// Waits for the debug channel's listening line.
    pub(crate) fn wait_listening(&mut self, timeout: Duration) -> Result<()> {
        let deadline = Instant::now() + timeout;
        loop {
            self.check_alive()?;
            let log = fs::read_to_string(&self.log).unwrap_or_default();
            if log.contains(LISTENING) {
                return Ok(());
            }
            if log.contains(CANNOT_LISTEN) {
                return Err(format!(
                    "the game could not open its debug channel (another game running?):\n{}",
                    self.log_tail()
                ));
            }
            if Instant::now() > deadline {
                return Err(format!(
                    "no `{LISTENING}` line after {timeout:?}: is the game built with \
                     `--features debug_remote`? Last log lines:\n{}",
                    self.log_tail()
                ));
            }
            sleep(Duration::from_millis(200));
        }
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        // Already exited is fine; there is nothing more to do on failure.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// What the run needs from `game/status`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Status {
    connected: bool,
    position: Option<[f64; 3]>,
    flying: bool,
    can_fly: bool,
    chunks_meshed: f64,
    mesh_queue: f64,
}

impl Status {
    fn of(json: &Json) -> Self {
        let number = |keys: &[&str]| json.path(keys).and_then(Json::as_f64);
        let flag = |keys: &[&str]| json.path(keys).and_then(Json::as_bool).unwrap_or(false);
        let position = json
            .path(&["player", "position"])
            .and_then(Json::as_array)
            .and_then(|p| match p {
                [x, y, z] => Some([x.as_f64()?, y.as_f64()?, z.as_f64()?]),
                _ => None,
            });
        Self {
            connected: json.get("connection").and_then(Json::as_str) == Some("connected"),
            position,
            flying: flag(&["player", "flying"]),
            can_fly: flag(&["player", "can_fly"]),
            chunks_meshed: number(&["chunks", "meshed"]).unwrap_or(0.0),
            mesh_queue: ["pending", "in_flight", "finished"]
                .into_iter()
                .map(|field| number(&["mesh_queue", field]).unwrap_or(0.0))
                .sum(),
        }
    }

    /// Connected, a player that may fly, terrain around it meshed and nothing left to mesh.
    fn ready(&self) -> bool {
        self.connected
            && self.position.is_some()
            && self.can_fly
            && self.chunks_meshed > 0.0
            && self.mesh_queue == 0.0
    }
}

fn status(client: &mut Client) -> Result<Status> {
    Ok(Status::of(&client.call("game/status", "null")?))
}

fn wait_ready(client: &mut Client, game: &mut Game, timeout: Duration) -> Result<Status> {
    let deadline = Instant::now() + timeout;
    let mut last_report = Instant::now();
    // The queue is also empty for an instant between the first chunks of a world and the
    // next: a flight begun there was compared with one over loaded ground.
    let mut ready_since = None;
    loop {
        game.check_alive()?;
        // The channel may refuse while the game starts (busy mailbox): retry until the end.
        match status(client) {
            Ok(status) if status.ready() => {
                if ready_since.get_or_insert_with(Instant::now).elapsed() >= SETTLED {
                    return Ok(status);
                }
            }
            Ok(status) if last_report.elapsed() > Duration::from_secs(5) => {
                println!(
                    "  waiting: connected {}, can fly {}, chunks meshed {}, mesh queue {}",
                    status.connected, status.can_fly, status.chunks_meshed, status.mesh_queue
                );
                last_report = Instant::now();
                ready_since = None;
            }
            Ok(_) => ready_since = None,
            Err(error) if Instant::now() > deadline => return Err(error),
            Err(_) => {}
        }
        if Instant::now() > deadline {
            return Err(format!(
                "the game was not ready after {timeout:?} (connected player allowed to fly, \
                 empty mesh queue)"
            ));
        }
        sleep(Duration::from_millis(250));
    }
}

/// Double taps Space until the player flies (a few attempts).
fn enable_flight(client: &mut Client) -> Result<()> {
    for _ in 0..3 {
        if status(client)?.flying {
            return Ok(());
        }
        client.call("game/key", r#"{"key":"Space"}"#)?;
        sleep(TAP_GAP);
        client.call("game/key", r#"{"key":"Space"}"#)?;
        sleep(TAP_RETRY_PAUSE);
    }
    if status(client)?.flying {
        Ok(())
    } else {
        Err("the player does not fly after three double taps of Space".to_owned())
    }
}

/// The bench's worlds folder, never the player's.
fn bench_worlds(root: &Path) -> PathBuf {
    root.join("target").join("fly-bench").join("worlds")
}

/// The seed of a run (`--seed`, else 42) and its world's folder name.
fn bench_world(options: &Options) -> (u64, String) {
    let seed = options.seed.unwrap_or(DEFAULT_BENCH_SEED);
    (seed, format!("bench-{seed}"))
}

/// The seed of a run without `--seed`.
const DEFAULT_BENCH_SEED: u64 = 42;

/// Opens the run's world through the title's menus: Solo, then its Play button, or New world
/// (named after its folder, with its seed and cheats allowed: the host flies only where
/// cheats are allowed) then Play.
fn open_world(
    client: &mut Client,
    game: &mut Game,
    options: &Options,
    timeout: Duration,
) -> Result<()> {
    let (seed, world) = bench_world(options);
    let mut step = |client: &mut Client, what: &str, done: &dyn Fn(&MenuView) -> bool| {
        let deadline = Instant::now() + timeout;
        let mut last = MenuView::default();
        while Instant::now() < deadline {
            game.check_alive()?;
            // The channel may refuse while the game is busy (a full mailbox): retry.
            if let Ok(view) = client
                .call("game/menu", "null")
                .map(|json| MenuView::of(&json))
            {
                if done(&view) {
                    return Ok(view);
                }
                last = view;
            }
            sleep(Duration::from_millis(250));
        }
        Err(format!(
            "{what}: not reached after {timeout:?}; last view {last:?}"
        ))
    };
    let press = |client: &mut Client, button: &str| {
        client
            .call("game/menu", &format!(r#"{{"activate":"{button}"}}"#))
            .map(drop)
    };
    let on = |screen: &'static str| {
        move |view: &MenuView| view.state == "title" && view.screen.as_deref() == Some(screen)
    };
    step(client, "the title", &|view| {
        on("main")(view) && view.has_button("solo")
    })?;
    press(client, "solo")?;
    let play = format!("play:{world}");
    let list = step(client, "the world list", &|view| {
        on("solo")(view) && view.has_button("new-world")
    })?;
    if !list.has_button(&play) {
        println!("fly-bench: creating world {world} (seed {seed}, cheats allowed)");
        press(client, "new-world")?;
        step(client, "the new world form", &on("create_world"))?;
        client.call(
            "game/menu",
            &format!(r#"{{"fill":{{"field":"world-name","text":"{world}"}}}}"#),
        )?;
        client.call(
            "game/menu",
            &format!(r#"{{"fill":{{"field":"seed","text":"{seed}"}}}}"#),
        )?;
        press(client, "allow-cheats")?;
        press(client, "create")?;
        step(client, "the created world in the list", &|view| {
            on("solo")(view) && view.has_button(&play)
        })?;
    }
    press(client, &play)
}

fn fly(options: &Options) -> Result<()> {
    let root = workspace_root();
    let out_dir = root.join("target").join("fly-bench");
    if options.fresh {
        let (_, world) = bench_world(options);
        let folder = bench_worlds(&root).join(world);
        if folder.exists() {
            fs::remove_dir_all(&folder)
                .map_err(|e| format!("deleting {}: {e}", folder.display()))?;
        }
    }
    fs::create_dir_all(&out_dir).map_err(|e| format!("creating {}: {e}", out_dir.display()))?;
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
    open_world(&mut client, &mut game, options, options.ready_timeout)?;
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
    client.call(
        "game/look",
        &format!(r#"{{"yaw":{},"pitch":{}}}"#, options.yaw, options.pitch),
    )?;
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
    for (key, ms) in [
        ("Space", options.rise_ms),
        ("ControlLeft", options.descend_ms),
    ] {
        if ms > 0 {
            client.call(
                "game/key",
                &format!(r#"{{"key":"{key}","duration_ms":{ms}}}"#),
            )?;
            sleep(Duration::from_millis(u64::from(ms) + 300));
        }
    }
    let before = status(&mut client)?;
    let hold_ms = options.seconds * 1000;
    let window_start = telemetry_start.elapsed().as_secs_f64() * 1000.0;
    if options.profile {
        client.call("game/profile", r#"{"action":"start"}"#)?;
    }
    client.call(
        "game/key",
        &format!(r#"{{"keys":["ShiftLeft","KeyW"],"duration_ms":{hold_ms}}}"#),
    )?;
    println!(
        "fly-bench: flying {} s at yaw {} from {:?}",
        options.seconds,
        options.yaw,
        before.position.unwrap_or_default()
    );
    sleep(Duration::from_millis(u64::from(hold_ms) + 500));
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
    let kept = analysis::window(&lines, window_start, window_end)?;
    let flight = out_dir.join(format!("fly-{}-{stamp}.jsonl", options.label));
    fs::write(&flight, kept.join("\n") + "\n")
        .map_err(|e| format!("writing {}: {e}", flight.display()))?;
    let summary = analysis::summarize(&analysis::parse_lines(&kept.join("\n"))?)?;
    println!();
    print!("{}", analysis::report(&[(options.label.clone(), summary)]));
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
    Ok(())
}

fn compare(files: &[PathBuf]) -> Result<()> {
    let mut runs = Vec::new();
    for file in files {
        let text =
            fs::read_to_string(file).map_err(|e| format!("reading {}: {e}", file.display()))?;
        let summary = analysis::summarize(&analysis::parse_lines(&text)?)
            .map_err(|e| format!("{}: {e}", file.display()))?;
        let label = file.file_stem().map_or_else(
            || file.display().to_string(),
            |s| s.to_string_lossy().into_owned(),
        );
        runs.push((label, summary));
    }
    print!("{}", analysis::report(&runs));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn options_have_defaults_and_bounds() {
        let Mode::Fly(options) = parse_args(&args(&["target/release/game.exe"])).unwrap() else {
            panic!("a flight");
        };
        assert_eq!(options.exe, PathBuf::from("target/release/game.exe"));
        assert_eq!(
            (options.seconds, options.rise_ms, options.port),
            (60, 4_000, 15742)
        );
        let Mode::Fly(options) = parse_args(&args(&[
            "--seconds",
            "30",
            "game.exe",
            "--yaw",
            "-90",
            "--label",
            "after-p1",
            "--seed",
            "7",
        ]))
        .unwrap() else {
            panic!("a flight");
        };
        assert_eq!(options.seconds, 30);
        assert_eq!(options.yaw, -90.0);
        assert_eq!(options.label, "after-p1");
        assert_eq!(options.seed, Some(7));
        assert!(!options.fresh);
        assert_eq!(bench_world(&options), (7, "bench-7".to_owned()));
        let Mode::Fly(options) = parse_args(&args(&["game.exe", "--fresh"])).unwrap() else {
            panic!("a flight");
        };
        assert!(options.fresh);
        assert_eq!(bench_world(&options), (42, "bench-42".to_owned()));
        let Mode::Fly(options) = parse_args(&args(&[
            "game.exe",
            "--noclip",
            "--fly-speed",
            "6",
            "--descend-ms",
            "3000",
        ]))
        .unwrap() else {
            panic!("a flight");
        };
        assert!(options.noclip);
        assert_eq!((options.fly_speed, options.descend_ms), (Some(6), 3_000));
        let Mode::Fly(options) = parse_args(&args(&["game.exe", "--view-distance", "32"])).unwrap()
        else {
            panic!("a flight");
        };
        assert_eq!(options.view_distance, Some(32));
        assert!(parse_args(&args(&["game.exe", "--view-distance", "33"])).is_err());
        assert!(parse_args(&args(&["game.exe", "--fly-speed", "7"])).is_err());
        for bad in [
            &["game.exe", "--seconds", "61"][..],
            &["game.exe", "--seconds", "0"],
            &["game.exe", "--seconds"],
            &["game.exe", "--pitch", "90"],
            &["game.exe", "--label", "a b"],
            &["game.exe", "--interval-ms", "5"],
            &["game.exe", "--wat", "1"],
            &["a.exe", "b.exe"],
            &[],
            &["--compare"],
        ] {
            assert!(parse_args(&args(bad)).is_err(), "{bad:?}");
        }
        assert_eq!(
            parse_args(&args(&["--compare", "a.jsonl", "b.jsonl"])).unwrap(),
            Mode::Compare(vec![PathBuf::from("a.jsonl"), PathBuf::from("b.jsonl")])
        );
    }

    #[test]
    fn profiling_options_are_read() {
        let Ok(Mode::Fly(options)) = parse_args(&args(&["game.exe", "--profile"])) else {
            panic!("a flight");
        };
        assert!(options.profile);
        assert_eq!(
            parse_args(&args(&["--compare-profile", "a.json", "b.json"])),
            Ok(Mode::CompareProfile("a.json".into(), "b.json".into()))
        );
        assert!(parse_args(&args(&["--compare-profile", "a.json"])).is_err());
    }

    #[test]
    fn status_reads_readiness_from_game_status() {
        let json = Json::parse(
            r#"{"connection":"connected","player":{"position":[1.5,80.0,-2.0],"flying":false,"can_fly":true},
                "chunks":{"loaded":900,"meshed":400},"mesh_queue":{"pending":0,"in_flight":0,"finished":0}}"#,
        )
        .unwrap();
        let status = Status::of(&json);
        assert!(status.ready());
        assert_eq!(status.position, Some([1.5, 80.0, -2.0]));
        assert!(!status.flying);

        let busy = Json::parse(
            r#"{"connection":"connected","player":{"position":[0,0,0],"can_fly":true},
                "chunks":{"meshed":400},"mesh_queue":{"pending":3,"in_flight":1,"finished":0}}"#,
        )
        .unwrap();
        assert_eq!(Status::of(&busy).mesh_queue, 4.0);
        assert!(!Status::of(&busy).ready());
        let connecting = Json::parse(r#"{"connection":"connecting","player":null}"#).unwrap();
        assert!(!Status::of(&connecting).ready());
    }
}

//! From the title to a player in flight: the run's world opened through the menus, the terrain
//! around it meshed, and the flight turned on.

use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};

use super::Options;
use super::game::Game;
use crate::Result;
use crate::fly_bench::rpc::Client;
use crate::json::Json;
use crate::menu_check::MenuView;

/// The fly double tap: two presses closer than the game's 300 ms window
/// (`FlyControls::double_tap_window`), and a pause longer than it between attempts.
const TAP_GAP: Duration = Duration::from_millis(100);
/// How long the game stays ready before the flight.
const SETTLED: Duration = Duration::from_secs(2);
/// How long no chunk more is meshed before a queue that never empties is taken for blocks that
/// change on their own: machines have their chunks meshed again for ever.
const NO_MORE_CHUNKS: Duration = Duration::from_secs(5);
const TAP_RETRY_PAUSE: Duration = Duration::from_millis(500);

/// The seed of a run without `--seed`.
const DEFAULT_BENCH_SEED: u64 = 42;

/// The bench's worlds folder, never the player's.
pub(super) fn bench_worlds(root: &Path) -> PathBuf {
    root.join("target").join("fly-bench").join("worlds")
}

/// The seed of a run (`--seed`, else 42) and its world's folder name, a scene's when it names one.
pub(super) fn bench_world(options: &Options) -> (u64, String) {
    let seed = options.seed.unwrap_or(DEFAULT_BENCH_SEED);
    let world = options.world.as_deref();
    let world = world.map_or_else(|| format!("bench-{seed}"), crate::bench_world::world_of);
    (seed, world)
}

/// Whether the screen shows the world list as it is to be read: the game reads the worlds in a task,
/// and until it answers New world is there with no world above it. A world already `made` is waited
/// for, or it would be taken for a missing one.
pub(super) fn list_is_read(view: &MenuView, play: &str, made: bool) -> bool {
    view.has_button(if made { play } else { "new-world" })
}

/// Opens the run's world through the title's menus: Solo, then its Play button, or New world
/// (named after its folder, with its seed and cheats allowed: the host flies only where
/// cheats are allowed) then Play.
pub(super) fn open_world(
    client: &mut Client,
    game: &mut Game,
    root: &Path,
    options: &Options,
) -> Result<()> {
    let timeout = options.ready_timeout;
    let (seed, world) = bench_world(options);
    let made = bench_worlds(root).join(&world).join("world.ron").is_file();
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
                if view.screen.as_deref() == Some("solo") {
                    // Among many worlds, its row is built once it is in sight. Refused where it is not listed.
                    let _ = client.call("game/menu", &format!(r#"{{"reach":"{world}"}}"#));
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
    step(client, "the world list", &|view| {
        on("solo")(view) && list_is_read(view, &play, made)
    })?;
    if !made {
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

/// What the run needs from `game/status`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Status {
    pub(super) connected: bool,
    pub(super) position: Option<[f64; 3]>,
    pub(super) flying: bool,
    pub(super) can_fly: bool,
    /// The flying speed level the player asks for.
    pub(super) fly_speed: Option<f64>,
    pub(super) chunks_meshed: f64,
    pub(super) mesh_queue: f64,
}

impl Status {
    pub(super) fn of(json: &Json) -> Self {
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
            fly_speed: number(&["player", "fly_speed_requested"]),
            chunks_meshed: number(&["chunks", "meshed"]).unwrap_or(0.0),
            mesh_queue: ["pending", "in_flight", "finished"]
                .into_iter()
                .map(|field| number(&["mesh_queue", field]).unwrap_or(0.0))
                .sum(),
        }
    }

    /// Connected, a player that may fly, and terrain around it.
    pub(super) fn playing(&self) -> bool {
        self.connected && self.position.is_some() && self.can_fly && self.chunks_meshed > 0.0
    }
}

/// Whether the terrain around the player is all there, from one status to the next.
#[derive(Default)]
pub(super) struct Settling {
    /// Since when the queue is empty: it is for an instant too between the first chunks of a world
    /// and the next, and a flight begun there was compared with one over loaded ground.
    empty_since: Option<Instant>,
    /// The chunks meshed, and since when there are as many.
    meshed: Option<(f64, Instant)>,
}

impl Settling {
    pub(super) fn settled(&mut self, status: &Status, now: Instant) -> bool {
        if !status.playing() {
            *self = Self::default();
            return false;
        }
        let since = match self.meshed {
            Some((meshed, since)) if meshed == status.chunks_meshed => since,
            _ => now,
        };
        self.meshed = Some((status.chunks_meshed, since));
        self.empty_since = (status.mesh_queue == 0.0).then(|| self.empty_since.unwrap_or(now));
        let lasted = |since: Instant, least| now.duration_since(since) >= least;
        self.empty_since.is_some_and(|since| lasted(since, SETTLED))
            || lasted(since, NO_MORE_CHUNKS)
    }
}

pub(super) fn status(client: &mut Client) -> Result<Status> {
    Ok(Status::of(&client.call("game/status", "null")?))
}

pub(super) fn wait_ready(
    client: &mut Client,
    game: &mut Game,
    timeout: Duration,
) -> Result<Status> {
    let deadline = Instant::now() + timeout;
    let mut last_report = Instant::now();
    let mut settling = Settling::default();
    loop {
        game.check_alive()?;
        // The channel may refuse while the game starts (busy mailbox): retry until the end.
        match status(client) {
            Ok(status) => {
                if settling.settled(&status, Instant::now()) {
                    return Ok(status);
                }
                if last_report.elapsed() > Duration::from_secs(5) {
                    println!(
                        "  waiting: connected {}, can fly {}, chunks meshed {}, mesh queue {}",
                        status.connected, status.can_fly, status.chunks_meshed, status.mesh_queue
                    );
                    last_report = Instant::now();
                }
            }
            Err(error) if Instant::now() > deadline => return Err(error),
            Err(_) => {}
        }
        if Instant::now() > deadline {
            return Err(format!(
                "the game was not ready after {timeout:?} (connected player allowed to fly, \
                 empty mesh queue or no chunk more)"
            ));
        }
        sleep(Duration::from_millis(250));
    }
}

/// Double taps Space until the player flies (a few attempts).
pub(super) fn enable_flight(client: &mut Client) -> Result<()> {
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

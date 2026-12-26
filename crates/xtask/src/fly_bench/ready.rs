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

/// Opens the run's world through the title's menus: Solo, then its Play button, or New world
/// (named after its folder, with its seed and cheats allowed: the host flies only where
/// cheats are allowed) then Play.
pub(super) fn open_world(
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
        if options.world.is_some() {
            return Err(format!("the game does not list {world} among its worlds"));
        }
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
            chunks_meshed: number(&["chunks", "meshed"]).unwrap_or(0.0),
            mesh_queue: ["pending", "in_flight", "finished"]
                .into_iter()
                .map(|field| number(&["mesh_queue", field]).unwrap_or(0.0))
                .sum(),
        }
    }

    /// Connected, a player that may fly, terrain around it meshed and nothing left to mesh.
    pub(super) fn ready(&self) -> bool {
        self.connected
            && self.position.is_some()
            && self.can_fly
            && self.chunks_meshed > 0.0
            && self.mesh_queue == 0.0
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

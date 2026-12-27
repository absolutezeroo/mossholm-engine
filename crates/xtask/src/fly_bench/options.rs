//! The command line of `fly-bench` read into its options: each flag, its range and its default.

use std::path::PathBuf;
use std::time::Duration;

use super::{DEFAULT_PORT, Mode, Options, USAGE};
use crate::Result;
use crate::bench_world::SUITE;

/// `game/key`'s longest `duration_ms` (`RemoteSettings::max_key_duration_ms`).
const MAX_HOLD_MS: u32 = 60_000;

/// How high a flight forward rises first, in blocks: over the trees and the hills, which stop it.
const RISE_BLOCKS: f64 = 120.0;
/// How fast the player rises at the fly speed level 0, in blocks per second; every two levels
/// double it (`game_sim`'s `FLY_VERTICAL_ACCEL` and `FLY_SPEED_FACTORS`).
const RISE_SPEED: f64 = 7.5;
/// The fly speed level of a flight forward: 44 blocks per second.
const FLY_SPEED: i8 = 2;
/// How long a flight lasts, and the stay over each scene of a suite, in seconds.
const SECONDS: u32 = 60;
const SUITE_SECONDS: u32 = 30;
/// The rise of a run that goes down again.
const LOW_RISE_MS: u32 = 4_000;
/// The rise of a run that stays where it is, 60 blocks, and how many chunks far it sees: the whole of a
/// scene, which begins two chunks before the player and is eight deep.
const STILL_RISE_MS: u32 = 8_000;
const STILL_VIEW_DISTANCE: u8 = 12;

/// How long to rise at a fly speed `level` to be [`RISE_BLOCKS`] up.
fn rise_ms(level: i8) -> u32 {
    let speed = RISE_SPEED * 2_f64.powf(f64::from(level) / 2.0);
    // At most a minute.
    (1_000.0 * RISE_BLOCKS / speed).min(f64::from(MAX_HOLD_MS)) as u32
}

pub(super) fn parse_args(args: &[String]) -> Result<Mode> {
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
    let (mut rise, mut seconds, mut suite) = (None, None, false);
    // Whether the command line says itself where the player goes and looks.
    let mut own_place = false;
    let mut options = Options {
        exe: PathBuf::new(),
        seconds: SECONDS,
        rise_ms: LOW_RISE_MS,
        descend_ms: 0,
        noclip: false,
        fly_speed: None,
        view_distance: None,
        server: None,
        client: None,
        video: None,
        yaw: 0.0,
        pitch: -20.0,
        interval_ms: 100,
        label: "run".to_owned(),
        seed: None,
        world: None,
        still: false,
        placed: false,
        fresh: false,
        profile: false,
        capture: false,
        offscreen: false,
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
        if arg == "--still" {
            options.still = true;
            continue;
        }
        if arg == "--suite" {
            suite = true;
            continue;
        }
        if arg == "--offscreen" {
            options.offscreen = true;
            continue;
        }
        if arg == "--noclip" {
            options.noclip = true;
            continue;
        }
        if arg == "--capture" {
            options.capture = true;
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
        own_place |= ["--rise-ms", "--descend-ms", "--yaw", "--pitch"].contains(&flag);
        match flag {
            "--seconds" => seconds = Some(in_range(flag, parse_number(flag, value)?, 1, 60)?),
            "--rise-ms" => {
                rise = Some(in_range(flag, parse_number(flag, value)?, 0, MAX_HOLD_MS)?);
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
            "--server" => options.server = Some(value.clone()),
            "--client" => options.client = Some(value.clone()),
            "--video" => options.video = Some(value.clone()),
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
            "--world" => {
                if !crate::bench_world::is_scene_name(value) {
                    return Err(format!("--world: `{value}` names no scene"));
                }
                options.world = Some(value.clone());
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
    if options.world.is_some() && (options.seed.is_some() || options.fresh) {
        return Err("--world is a world already made: no --seed nor --fresh".to_owned());
    }
    if suite && (options.world.is_some() || options.seed.is_some() || options.fresh) {
        return Err("--suite plays its own scenes: no --world, --seed nor --fresh".to_owned());
    }
    options.still |= suite;
    let watched = suite
        || options
            .world
            .as_deref()
            .is_some_and(|it| SUITE.contains(&it));
    options.placed = options.still && watched && !own_place;
    options.seconds = seconds.unwrap_or(if suite { SUITE_SECONDS } else { SECONDS });
    if options.still {
        options.view_distance.get_or_insert(STILL_VIEW_DISTANCE);
        if options.descend_ms == 0 {
            options.rise_ms = STILL_RISE_MS;
        }
    } else {
        let level = *options.fly_speed.get_or_insert(FLY_SPEED);
        if options.descend_ms == 0 {
            options.rise_ms = rise_ms(level);
        }
    }
    options.rise_ms = rise.unwrap_or(options.rise_ms);
    options.exe = exe.ok_or_else(|| format!("which game executable?\n\n{USAGE}"))?;
    Ok(if suite {
        Mode::Suite(options)
    } else {
        Mode::Fly(options)
    })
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

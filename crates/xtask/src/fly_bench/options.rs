//! The command line of `fly-bench` read into its options: each flag, its range and its default.

use std::path::PathBuf;
use std::time::Duration;

use super::{DEFAULT_PORT, Mode, Options, USAGE};
use crate::Result;

/// `game/key`'s longest `duration_ms` (`RemoteSettings::max_key_duration_ms`).
const MAX_HOLD_MS: u32 = 60_000;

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
    let mut options = Options {
        exe: PathBuf::new(),
        seconds: 60,
        rise_ms: 4_000,
        descend_ms: 0,
        noclip: false,
        fly_speed: None,
        view_distance: None,
        client: None,
        video: None,
        yaw: 0.0,
        pitch: -20.0,
        interval_ms: 100,
        label: "run".to_owned(),
        seed: None,
        world: None,
        still: false,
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
    options.exe = exe.ok_or_else(|| format!("which game executable?\n\n{USAGE}"))?;
    Ok(Mode::Fly(options))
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

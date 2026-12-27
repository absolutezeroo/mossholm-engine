//! Where the scenes are watched from: one place for all of them, `perf/place.json`, that every run that
//! stays over one flies to (`--still`, `--suite`), so that they are all seen alike, and the same from a
//! run to the next.
//!
//! The channel moves nobody by itself: the player flies there with its own keys, a press at a time,
//! each as long as the way left asks for, through everything (`game/fly`'s noclip).

use std::fs;
use std::path::Path;
use std::thread::sleep;
use std::time::Duration;

use super::ready::status;
use super::rpc::Client;
use crate::Result;
use crate::json::Json;

/// How near is there, in blocks along and up.
const NEAR: f64 = 0.4;
/// Presses before giving up.
const MOST_PRESSES: usize = 60;
/// The shortest and longest press, in milliseconds.
const PRESS_MS: (f64, f64) = (40.0, 8_000.0);
/// How long a player goes on once the key is up.
const STOPS: Duration = Duration::from_millis(500);
/// The pitches `game/look` takes.
const PITCHES: (f64, f64) = (-80.0, 60.0);

/// A place, and where one looks from it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Place {
    /// Of the feet, in blocks.
    pub position: [f64; 3],
    /// In degrees, as `game/look` takes them.
    pub yaw: f64,
    pub pitch: f64,
}

impl Place {
    fn of(json: &Json) -> Option<Self> {
        let number = |key| json.get(key).and_then(Json::as_f64);
        let [x, y, z] = json.get("position").and_then(Json::as_array)? else {
            return None;
        };
        let place = Self {
            position: [x.as_f64()?, y.as_f64()?, z.as_f64()?],
            yaw: number("yaw")?,
            pitch: number("pitch")?,
        };
        let [x, y, z] = place.position;
        let (lowest, highest) = PITCHES;
        let finite = [x, y, z, place.yaw].into_iter().all(f64::is_finite);
        (finite && (lowest..=highest).contains(&place.pitch)).then_some(place)
    }

    /// The parameters of `game/look`.
    pub fn look(&self) -> String {
        format!(r#"{{"yaw":{},"pitch":{}}}"#, self.yaw, self.pitch)
    }
}

/// The place of the repository at `root`.
pub(super) fn of(root: &Path) -> Result<Place> {
    let file = root.join("perf").join("place.json");
    let text = fs::read_to_string(&file).map_err(|e| format!("reading {}: {e}", file.display()))?;
    let json = Json::parse(&text).map_err(|e| format!("{}: {e}", file.display()))?;
    Place::of(&json).ok_or_else(|| {
        format!(
            "{}: a position [x, y, z], a yaw, and a pitch from {} to {}",
            file.display(),
            PITCHES.0,
            PITCHES.1
        )
    })
}

/// A press that brings a player nearer to a place.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Press {
    Up(f64),
    Down(f64),
    /// This far, once turned to this yaw.
    Ahead {
        yaw: f64,
        way: f64,
    },
}

/// The next press of a player at `here`; `None`: there. Up first, over what hides the way.
fn next(here: [f64; 3], place: &Place) -> Option<Press> {
    let [x, y, z]: [f64; 3] = std::array::from_fn(|axis| place.position[axis] - here[axis]);
    let along = x.hypot(z);
    if y > NEAR {
        Some(Press::Up(y))
    } else if along > NEAR {
        // Yaw 0 looks north (-z), and grows to the west (-x).
        let yaw = (-x).atan2(-z).to_degrees();
        Some(Press::Ahead { yaw, way: along })
    } else if y < -NEAR {
        Some(Press::Down(-y))
    } else {
        None
    }
}

/// The flying speed level for a way of `blocks`: slowly at the end, where a tick counts.
fn level(blocks: f64) -> i8 {
    match blocks {
        far if far > 48.0 => 4,
        some if some > 6.0 => 0,
        _ => -4,
    }
}

/// How many times faster than at level 0 one flies at `level`: every two double it.
fn factor(level: i8) -> f64 {
    2_f64.powf(f64::from(level) / 2.0)
}

/// Flies the player to `place`, then looks where it says. Leaves the player flying through nothing
/// more, unless `noclip`, at the speed level it had.
pub(super) fn go(client: &mut Client, place: &Place, noclip: bool) -> Result<()> {
    let before = status(client)?.fly_speed.unwrap_or(0.0);
    // Blocks per second at level 0, along and up, corrected after each press.
    let mut speeds = [11.0, 7.5];
    let mut there = false;
    for _ in 0..MOST_PRESSES {
        let here = position(client)?;
        let Some(press) = next(here, place) else {
            there = true;
            break;
        };
        let (key, way, axis) = match press {
            Press::Up(way) => ("Space", way, 1),
            Press::Down(way) => ("ControlLeft", way, 1),
            Press::Ahead { yaw, way } => {
                client.call("game/look", &format!(r#"{{"yaw":{yaw}}}"#))?;
                ("KeyW", way, 0)
            }
        };
        let level = level(way);
        client.call("game/fly", &format!(r#"{{"noclip":true,"speed":{level}}}"#))?;
        let (shortest, longest) = PRESS_MS;
        let ms = (1_000.0 * way / (speeds[axis] * factor(level))).clamp(shortest, longest);
        client.call(
            "game/key",
            &format!(r#"{{"key":"{key}","duration_ms":{}}}"#, ms as u32),
        )?;
        sleep(Duration::from_secs_f64(ms / 1_000.0) + STOPS);
        let now = position(client)?;
        let moved = if axis == 1 {
            (now[1] - here[1]).abs()
        } else {
            (now[0] - here[0]).hypot(now[2] - here[2])
        };
        // A short press says little of the speed: a tick more or less is half of it.
        if ms > 300.0 && moved > 1.0 {
            speeds[axis] = (moved * 1_000.0 / ms / factor(level)).clamp(1.0, 60.0);
        }
    }
    client.call(
        "game/fly",
        &format!(r#"{{"noclip":{noclip},"speed":{before}}}"#),
    )?;
    client.call("game/look", &place.look())?;
    if there {
        Ok(())
    } else {
        Err(format!(
            "the player did not get to the scenes' place {:?}: leave the mouse and the keys alone \
             meanwhile",
            place.position
        ))
    }
}

fn position(client: &mut Client) -> Result<[f64; 3]> {
    (status(client)?.position).ok_or_else(|| "the player is gone".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLACE: Place = Place {
        position: [-32.0, 24.0, -80.5],
        yaw: 12.5,
        pitch: -25.0,
    };

    /// The repository has one; what is not whole is no place.
    #[test]
    fn a_place_is_read_whole() {
        assert!(of(&crate::workspace_root()).is_ok());
        let read = |text: &str| Place::of(&Json::parse(text).unwrap());
        let whole = r#"{"position": [-32, 24, -80.5], "yaw": 12.5, "pitch": -25}"#;
        assert_eq!(read(whole), Some(PLACE));
        for wrong in [
            "[]",
            r#"{"position": [1, 2], "yaw": 0, "pitch": 0}"#,
            r#"{"position": [1, 2, 3], "yaw": 0, "pitch": 90}"#,
            r#"{"position": [1, 2, 3], "yaw": 0}"#,
        ] {
            assert_eq!(read(wrong), None, "{wrong}");
        }
    }

    /// Up, then along with the right heading, then down, then no more.
    #[test]
    fn a_player_goes_up_along_then_down() {
        let [x, y, z] = PLACE.position;
        assert_eq!(next([0.0, 4.0, 0.0], &PLACE), Some(Press::Up(20.0)));
        for (from, heading) in [
            ([x, 60.0, z + 10.0], 0.0),
            ([x + 10.0, 60.0, z], 90.0),
            ([x - 10.0, 60.0, z], -90.0),
            ([x, 60.0, z - 10.0], 180.0),
        ] {
            let Some(Press::Ahead { yaw, way }) = next(from, &PLACE) else {
                panic!("along, from {from:?}");
            };
            assert!((yaw.abs() - f64::abs(heading)).abs() < 1e-9, "{yaw}");
            assert!(heading == 180.0 || (yaw - heading).abs() < 1e-9, "{yaw}");
            assert!((way - 10.0).abs() < 1e-9);
        }
        assert_eq!(next([x, y + 5.0, z], &PLACE), Some(Press::Down(5.0)));
        assert_eq!(next([x + 0.2, y - 0.3, z], &PLACE), None);
        assert!(level(100.0) > level(10.0) && level(10.0) > level(1.0));
        assert_eq!((factor(0), factor(2), factor(-4)), (1.0, 2.0, 0.25));
    }
}

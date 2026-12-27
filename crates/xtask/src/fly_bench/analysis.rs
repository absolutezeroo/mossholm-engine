//! Pure analysis of `game/telemetry` JSONL lines (format: `crates/game_client/src/debug/
//! remote/telemetry.rs`): frame time percentiles over every frame, distance flown, chunks
//! streamed, and the rendering diagnostics, printed as a table with one column per run.

use super::others::LOUD;
use crate::Result;
use crate::json::Json;

/// A frame longer than this is a visible hitch (two frames at 60 Hz).
pub const HITCH_MS: f64 = 33.0;

/// The rates something holds a game to: screens' and usual limits, frames per second.
const RATES: [u16; 10] = [30, 60, 75, 90, 100, 120, 144, 165, 180, 240];

/// What is shown of a diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown {
    /// Its mean over the samples, and its max.
    Mean,
    /// Its last value, and its max.
    Last,
    /// A total that only grows: how much it grew.
    Growth,
    /// The same, for each second.
    Rate,
}

/// Diagnostics reported when present.
const DIAGNOSTICS: &[(&str, Shown)] = &[
    ("client/mesh/upload_ms", Shown::Mean),
    ("client/mesh/queue", Shown::Mean),
    ("client/mesh/waiting", Shown::Mean),
    ("client/mesh/ready", Shown::Mean),
    ("client/mesh/in_flight", Shown::Mean),
    ("client/mesh/finished", Shown::Mean),
    ("client/mesh/busy", Shown::Mean),
    ("client/mesh/shown", Shown::Growth),
    ("client/mesh/thrown_away", Shown::Growth),
    ("client/mesh/relit", Shown::Growth),
    ("client/chunks/visible", Shown::Mean),
    ("client/mesh/vertices", Shown::Last),
    ("client/mesh/triangles", Shown::Last),
    ("client/mesh/light_vertices", Shown::Last),
    ("client/mesh/indices", Shown::Last),
    ("client/mesh/wide_indices", Shown::Last),
    // Bevy's `MeshAllocatorDiagnosticPlugin`: the GPU slabs holding every mesh's vertices and
    // indices (the terrain's video memory, `perf/budgets.json` `terrain-mesh-memory-vd32`).
    ("mesh_allocator_slabs_size", Shown::Last),
    ("mesh_allocator_slabs", Shown::Last),
    // The integrated server (`game_client::server_metrics`): its slowest tick between two frames, those
    // over its `slow_tick_ms`, then what the world does by itself.
    ("server/tick/ms", Shown::Mean),
    ("server/tick/slow", Shown::Growth),
    ("server/work/fluid_steps", Shown::Rate),
    ("server/work/fluid_waiting", Shown::Mean),
    ("server/work/signals_written", Shown::Rate),
    ("server/work/signals_waiting", Shown::Mean),
    ("server/work/responses_made", Shown::Rate),
    ("server/work/responses_waiting", Shown::Mean),
    ("server/work/scheduled_made", Shown::Rate),
    ("server/work/scheduled_waiting", Shown::Mean),
    ("server/work/pushes_moved", Shown::Rate),
    ("server/work/pushes_waiting", Shown::Mean),
    ("server/work/lying", Shown::Mean),
    ("server/work/lying_moving", Shown::Mean),
    ("server/work/creatures", Shown::Mean),
    ("server/work/creatures_moving", Shown::Mean),
];
/// What the world does by itself: said only of a flight where some of it happened.
const WORK: &str = "server/work/";
/// Plus every GPU pass time (`render/<pass>/elapsed_gpu`, Bevy's `RenderDiagnosticsPlugin`).
const GPU_SUFFIX: &str = "/elapsed_gpu";

/// One telemetry line, reduced to what the analysis uses.
#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    /// Milliseconds since telemetry started, at the end of the line's interval.
    pub t_ms: f64,
    /// Every frame time of the interval, in ms.
    pub frame_times: Vec<f64>,
    /// Player position in blocks, if there was a player.
    pub position: Option<[f64; 3]>,
    /// The flying speed level the player asks for, and where they look, in degrees.
    pub fly_speed: Option<f64>,
    pub heading: Option<f64>,
    /// Cores the machine's other programs kept busy then ([`super::others`]).
    pub others: Option<f64>,
    pub chunks_loaded: Option<f64>,
    pub chunks_meshed: Option<f64>,
    /// The reported diagnostics present in the line.
    pub diagnostics: Vec<(String, f64)>,
}

fn reported(key: &str) -> bool {
    (key.starts_with("render/") && key.ends_with(GPU_SUFFIX))
        || DIAGNOSTICS.iter().any(|(name, _)| *name == key)
}

/// Reads one JSONL line.
pub fn parse_line(line: &str) -> Result<Sample> {
    let json = Json::parse(line)?;
    let t_ms = json
        .get("t_ms")
        .and_then(Json::as_f64)
        .ok_or("a telemetry line without `t_ms`")?;
    let frame_times = json
        .get("frame_times_ms")
        .and_then(Json::as_array)
        .ok_or("a telemetry line without `frame_times_ms` (a game built before fly-bench?)")?
        .iter()
        .map(|t| t.as_f64().ok_or("a non-numeric frame time"))
        .collect::<std::result::Result<Vec<f64>, _>>()?;
    let position = json
        .path(&["status", "player", "position"])
        .and_then(Json::as_array)
        .and_then(|p| match p {
            [x, y, z] => Some([x.as_f64()?, y.as_f64()?, z.as_f64()?]),
            _ => None,
        });
    let number = |keys: &[&str]| json.path(keys).and_then(Json::as_f64);
    let chunks = |field| {
        json.path(&["status", "chunks", field])
            .and_then(Json::as_f64)
    };
    let diagnostics = json
        .get("diagnostics")
        .and_then(Json::as_object)
        .unwrap_or_default()
        .iter()
        .filter(|(key, _)| reported(key))
        .filter_map(|(key, value)| Some((key.clone(), value.as_f64()?)))
        .collect();
    Ok(Sample {
        t_ms,
        frame_times,
        position,
        fly_speed: number(&["status", "player", "fly_speed_requested"]),
        heading: number(&["status", "facing", "yaw_deg"]),
        others: number(&["others", "cores"]),
        chunks_loaded: chunks("loaded"),
        chunks_meshed: chunks("meshed"),
        diagnostics,
    })
}

/// Reads every non-blank line.
pub fn parse_lines(text: &str) -> Result<Vec<Sample>> {
    text.lines()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty())
        .map(|(i, line)| parse_line(line).map_err(|e| format!("line {}: {e}", i + 1)))
        .collect()
}

/// The lines whose interval ends within `(start_ms, end_ms]`: the frames of that window
/// (to one telemetry interval).
pub fn window<'a>(lines: &[&'a str], start_ms: f64, end_ms: f64) -> Result<Vec<&'a str>> {
    let mut kept = Vec::new();
    for line in lines.iter().filter(|line| !line.trim().is_empty()) {
        let t_ms = parse_line(line)?.t_ms;
        if t_ms > start_ms && t_ms <= end_ms {
            kept.push(*line);
        }
    }
    Ok(kept)
}

/// Frame time distribution, in ms.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameStats {
    pub frames: usize,
    pub mean: f64,
    pub p50: f64,
    pub p95: f64,
    pub p99: f64,
    pub worst: f64,
    /// Frames longer than [`HITCH_MS`].
    pub hitches: usize,
    /// The rate of [`RATES`] the frames keep to. They then waited for a screen or a limit, and
    /// their times do not say what the game's own work takes.
    pub held_to: Option<u16>,
}

/// The rate `times` keep to: their mean within 1 % of its period, their median within 2 %, and half
/// of them near it. A game that nothing holds has a mean that a few long frames pull over its median.
fn held_to(times: &[f64], mean: f64, median: f64) -> Option<u16> {
    RATES.into_iter().find(|&rate| {
        let period = 1_000.0 / f64::from(rate);
        let near = |time: f64, share: f64| (time / period - 1.0).abs() <= share;
        near(mean, 0.01)
            && near(median, 0.02)
            && 2 * times.iter().filter(|&&t| near(t, 0.15)).count() >= times.len()
    })
}

/// Nearest-rank percentile of sorted, non-empty `values`.
fn percentile(sorted: &[f64], p: f64) -> f64 {
    let rank = (p / 100.0 * sorted.len() as f64).ceil() as usize;
    sorted
        .get(rank.clamp(1, sorted.len()) - 1)
        .copied()
        .unwrap_or(f64::NAN)
}

impl FrameStats {
    pub fn of(times: &[f64]) -> Option<Self> {
        if times.is_empty() {
            return None;
        }
        let mut sorted = times.to_vec();
        sorted.sort_by(f64::total_cmp);
        let mean = times.iter().sum::<f64>() / times.len() as f64;
        let p50 = percentile(&sorted, 50.0);
        Some(Self {
            frames: times.len(),
            mean,
            p50,
            p95: percentile(&sorted, 95.0),
            p99: percentile(&sorted, 99.0),
            worst: sorted.last().copied().unwrap_or(f64::NAN),
            hitches: times.iter().filter(|&&t| t > HITCH_MS).count(),
            held_to: held_to(times, mean, p50),
        })
    }
}

/// One diagnostic over the samples.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DiagnosticStats {
    pub mean: f64,
    pub first: f64,
    pub last: f64,
    pub max: f64,
}

/// What the machine's other programs took, in cores.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Others {
    pub mean: f64,
    pub max: f64,
    /// For how many seconds they weighed on the frames.
    pub loud_seconds: f64,
}

/// A run, summarized.
#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    pub samples: usize,
    /// From the first to the last sample.
    pub seconds: f64,
    pub frames: Option<FrameStats>,
    /// Horizontal distance between the first and last player positions, in blocks.
    pub distance: Option<f64>,
    /// The longest time without going anywhere, in seconds.
    pub longest_stop: Option<f64>,
    /// Height change over the run, in blocks.
    pub climb: Option<f64>,
    /// Least and most over the run: one value each, unless a hand was on the mouse.
    pub fly_speed: Option<(f64, f64)>,
    pub heading: Option<(f64, f64)>,
    pub others: Option<Others>,
    /// First and last values.
    pub chunks_loaded: Option<(f64, f64)>,
    pub chunks_meshed: Option<(f64, f64)>,
    /// By key, sorted.
    pub diagnostics: Vec<(String, DiagnosticStats)>,
}

fn first_last<T: Copy>(samples: &[Sample], field: impl Fn(&Sample) -> Option<T>) -> Option<(T, T)> {
    let first = samples.iter().find_map(&field)?;
    let last = samples.iter().rev().find_map(&field)?;
    Some((first, last))
}

fn least_most(samples: &[Sample], field: impl Fn(&Sample) -> Option<f64>) -> Option<(f64, f64)> {
    samples
        .iter()
        .filter_map(field)
        .map(|value| (value, value))
        .reduce(|(least, most), (value, _)| (least.min(value), most.max(value)))
}

/// The longest time, in seconds, the player stayed within half a block of a place, seen from above:
/// what stands in the way of a flight shows there.
fn longest_stop(samples: &[Sample]) -> Option<f64> {
    let mut places = samples.iter().filter_map(|s| Some((s.t_ms, s.position?)));
    let (mut since, mut at) = places.next()?;
    let mut longest = 0.0_f64;
    for (t_ms, place) in places {
        if (place[0] - at[0]).hypot(place[2] - at[2]) > 0.5 {
            (since, at) = (t_ms, place);
        } else {
            longest = longest.max(t_ms - since);
        }
    }
    Some(longest / 1000.0)
}

fn others(samples: &[Sample], seconds: f64) -> Option<Others> {
    let cores: Vec<f64> = samples.iter().filter_map(|s| s.others).collect();
    let max = cores.iter().copied().reduce(f64::max)?;
    let count = cores.len() as f64;
    let loud = cores.iter().filter(|&&cores| cores > LOUD).count() as f64;
    Some(Others {
        mean: cores.iter().sum::<f64>() / count,
        max,
        loud_seconds: seconds * loud / count,
    })
}

pub fn summarize(samples: &[Sample]) -> Result<Summary> {
    let (Some(first), Some(last)) = (samples.first(), samples.last()) else {
        return Err("no telemetry line in the window (was the flight too short?)".to_owned());
    };
    let times: Vec<f64> = samples
        .iter()
        .flat_map(|s| s.frame_times.iter().copied())
        .collect();
    let positions = first_last(samples, |s| s.position);
    let mut keys: Vec<&str> = samples
        .iter()
        .flat_map(|s| s.diagnostics.iter().map(|(k, _)| k.as_str()))
        .collect();
    keys.sort_unstable();
    keys.dedup();
    let diagnostics = keys
        .into_iter()
        .filter_map(|key| {
            let values: Vec<f64> = samples
                .iter()
                .filter_map(|s| {
                    s.diagnostics
                        .iter()
                        .find(|(k, _)| k == key)
                        .map(|(_, v)| *v)
                })
                .collect();
            let (first, last) = (*values.first()?, *values.last()?);
            Some((
                key.to_owned(),
                DiagnosticStats {
                    mean: values.iter().sum::<f64>() / values.len() as f64,
                    first,
                    last,
                    max: values.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                },
            ))
        })
        .collect();
    let seconds = (last.t_ms - first.t_ms) / 1000.0;
    Ok(Summary {
        samples: samples.len(),
        seconds,
        frames: FrameStats::of(&times),
        distance: positions.map(|(a, b)| ((b[0] - a[0]).powi(2) + (b[2] - a[2]).powi(2)).sqrt()),
        longest_stop: longest_stop(samples),
        climb: positions.map(|(a, b)| b[1] - a[1]),
        fly_speed: least_most(samples, |s| s.fly_speed),
        heading: least_most(samples, |s| s.heading),
        others: others(samples, seconds),
        chunks_loaded: first_last(samples, |s| s.chunks_loaded),
        chunks_meshed: first_last(samples, |s| s.chunks_meshed),
        diagnostics,
    })
}

impl Summary {
    /// Whether the player was steered by anything but the bench: another speed level than the one
    /// `asked`, when it asked for one, or one of the two that changed on the way.
    pub fn steered(&self, asked: Option<f64>) -> bool {
        let changed = |range: Option<(f64, f64)>| range.is_some_and(|(least, most)| least != most);
        let other =
            asked.is_some_and(|asked| self.fly_speed.is_some_and(|(least, _)| least != asked));
        other || changed(self.fly_speed) || changed(self.heading)
    }

    /// The numbers `perf/budgets.json` holds a flight at 32 chunks to, by their names there: `None`
    /// for frames held to a rate, and for a build that does not give the diagnostic.
    pub fn judged(&self) -> [(&'static str, Option<f64>); 2] {
        let frames = self.frames.filter(|frames| frames.held_to.is_none());
        let slabs = self
            .diagnostics
            .iter()
            .find(|(key, _)| key == "mesh_allocator_slabs_size");
        [
            ("frame_p99_ms", frames.map(|frames| frames.p99)),
            ("mesh_slab_bytes", slabs.map(|(_, bytes)| bytes.max)),
        ]
    }
}

/// A table: one row per metric, one column per run.
pub fn report(runs: &[(String, Summary)]) -> String {
    let mut rows: Vec<(String, Vec<String>)> = Vec::new();
    let mut row = |name: &str, cell: &dyn Fn(&Summary) -> String| {
        rows.push((name.to_owned(), runs.iter().map(|(_, s)| cell(s)).collect()));
    };
    let ms = |value: f64| format!("{value:.2} ms");
    let frames = |s: &Summary, f: &dyn Fn(&FrameStats) -> String| {
        s.frames.as_ref().map_or_else(|| "-".to_owned(), f)
    };
    row("samples", &|s| {
        format!("{} over {:.1} s", s.samples, s.seconds)
    });
    row("frames", &|s| frames(s, &|f| f.frames.to_string()));
    row("frame time mean", &|s| frames(s, &|f| ms(f.mean)));
    row("frame time p50", &|s| frames(s, &|f| ms(f.p50)));
    row("frame time p95", &|s| frames(s, &|f| ms(f.p95)));
    row("frame time p99", &|s| frames(s, &|f| ms(f.p99)));
    row("worst frame", &|s| frames(s, &|f| ms(f.worst)));
    row(&format!("frames over {HITCH_MS} ms"), &|s| {
        frames(s, &|f| {
            format!(
                "{} ({:.2} %)",
                f.hitches,
                100.0 * f.hitches as f64 / f.frames as f64
            )
        })
    });
    row("held to a rate", &|s| {
        frames(s, &|f| {
            f.held_to
                .map_or_else(|| "no".to_owned(), |rate| format!("{rate} per second"))
        })
    });
    row("distance (horizontal)", &|s| {
        s.distance.map_or_else(
            || "-".to_owned(),
            |d| format!("{d:.1} blocks ({:.1} /s)", d / s.seconds.max(f64::EPSILON)),
        )
    });
    row("longest stop", &|s| {
        s.longest_stop
            .map_or_else(|| "-".to_owned(), |seconds| format!("{seconds:.1} s"))
    });
    row("climb", &|s| {
        s.climb
            .map_or_else(|| "-".to_owned(), |c| format!("{c:.1} blocks"))
    });
    let range = |pair: Option<(f64, f64)>| {
        pair.map_or_else(
            || "-".to_owned(),
            |(least, most)| {
                if least == most {
                    format!("{least}")
                } else {
                    format!("{least} to {most}")
                }
            },
        )
    };
    row("fly speed level", &|s| range(s.fly_speed));
    row("heading (degrees)", &|s| range(s.heading));
    row("other programs (cores) mean / max", &|s| {
        s.others.map_or_else(
            || "-".to_owned(),
            |others| format!("{:.2} / {:.2}", others.mean, others.max),
        )
    });
    row(&format!("others over {LOUD} cores"), &|s| {
        s.others.map_or_else(
            || "-".to_owned(),
            |others| format!("{:.1} s", others.loud_seconds),
        )
    });
    let span = |pair: Option<(f64, f64)>| {
        pair.map_or_else(|| "-".to_owned(), |(a, b)| format!("{a:.0} -> {b:.0}"))
    };
    row("chunks loaded", &|s| span(s.chunks_loaded));
    row("chunks meshed", &|s| span(s.chunks_meshed));

    let mut keys: Vec<&str> = runs
        .iter()
        .flat_map(|(_, s)| s.diagnostics.iter().map(|(k, _)| k.as_str()))
        .collect();
    keys.sort_unstable();
    keys.dedup();
    let happened = |key: &str| {
        let of = |s: &Summary| s.diagnostics.iter().any(|(k, d)| k == key && d.max > 0.0);
        !key.starts_with(WORK) || runs.iter().any(|(_, s)| of(s))
    };
    for key in keys.into_iter().filter(|key| happened(key)) {
        let shown = DIAGNOSTICS
            .iter()
            .find(|(name, _)| *name == key)
            .map_or(Shown::Mean, |(_, shown)| *shown);
        let label = match shown {
            Shown::Mean => format!("{key} mean / max"),
            Shown::Last => format!("{key} last / max"),
            Shown::Growth => format!("{key} in all"),
            Shown::Rate => format!("{key} per second"),
        };
        row(&label, &|s| {
            s.diagnostics.iter().find(|(k, _)| k == key).map_or_else(
                || "-".to_owned(),
                |(_, d)| match shown {
                    Shown::Mean => format!("{:.2} / {:.2}", d.mean, d.max),
                    Shown::Last => format!("{:.2} / {:.2}", d.last, d.max),
                    Shown::Growth => format!("{:.0}", d.last - d.first),
                    Shown::Rate => {
                        format!("{:.0}", (d.last - d.first) / s.seconds.max(f64::EPSILON))
                    }
                },
            )
        });
    }

    let name_width = rows.iter().map(|(n, _)| n.len()).max().unwrap_or(0);
    let widths: Vec<usize> = (0..runs.len())
        .map(|i| {
            rows.iter()
                .filter_map(|(_, cells)| cells.get(i).map(String::len))
                .chain(runs.get(i).map(|(label, _)| label.len()))
                .max()
                .unwrap_or(0)
        })
        .collect();
    let mut out = format!("{:name_width$}", "");
    for ((label, _), width) in runs.iter().zip(widths.iter().copied()) {
        out.push_str(&format!("  {label:>width$}"));
    }
    out.push('\n');
    for (name, cells) in &rows {
        out.push_str(&format!("{name:name_width$}"));
        for (cell, width) in cells.iter().zip(widths.iter().copied()) {
            out.push_str(&format!("  {cell:>width$}"));
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Four 100 ms samples of a flight east along +X at y = 90, with a hitch in the third.
    const FIXTURE: &str = r#"{"t_ms":100,"frame":10,"frames":5,"frame_time_ms":{"mean":20.0,"min":20.0,"max":20.0},"frame_times_ms":[20.0,20.0,20.0,20.0,20.0],"dropped":0,"diagnostics":{"client/chunks/visible":100.0,"client/mesh/upload_ms":0.5,"client/mesh/vertices":1000.0,"fps":50.0,"render/main_opaque_pass_3d/elapsed_gpu":2.0},"status":{"connection":"connected","player":{"position":[0.0,90.0,0.0],"flying":true},"chunks":{"loaded":500,"meshed":300}}}
{"t_ms":200,"frame":15,"frames":5,"frame_time_ms":{"mean":20.0,"min":20.0,"max":20.0},"frame_times_ms":[20.0,20.0,20.0,20.0,20.0],"dropped":0,"diagnostics":{"client/chunks/visible":120.0,"client/mesh/upload_ms":1.5,"client/mesh/vertices":2000.0,"render/main_opaque_pass_3d/elapsed_gpu":4.0},"status":{"connection":"connected","player":{"position":[2.0,90.0,0.0],"flying":true},"chunks":{"loaded":520,"meshed":310}}}

{"t_ms":300,"frame":18,"frames":3,"frame_time_ms":{"mean":33.3,"min":10.0,"max":70.0},"frame_times_ms":[10.0,70.0,20.0],"dropped":0,"diagnostics":{"client/chunks/visible":110.0,"client/mesh/vertices":3000.0},"status":{"connection":"connected","player":{"position":[3.0,91.0,-4.0],"flying":true},"chunks":{"loaded":540,"meshed":330}}}
{"t_ms":400,"frame":23,"frames":5,"frame_time_ms":{"mean":20.0,"min":20.0,"max":20.0},"frame_times_ms":[20.0,20.0,20.0,20.0,40.0],"dropped":0,"diagnostics":{},"status":{"connection":"connected","player":null,"chunks":{"loaded":560,"meshed":350}}}"#;

    fn lines() -> Vec<&'static str> {
        FIXTURE.lines().collect()
    }

    #[test]
    fn a_flight_stopped_by_something_says_how_long() {
        let at = |t_ms: f64, z: f64| Sample {
            t_ms,
            position: Some([0.0, 60.0, z]),
            ..parse_line(lines()[0]).unwrap()
        };
        let flying: Vec<Sample> = (0..50)
            .map(|i| at(f64::from(i) * 100.0, f64::from(i) * -4.0))
            .collect();
        assert_eq!(longest_stop(&flying), Some(0.0));
        let mut stopped = flying;
        stopped.extend((50..=80).map(|i| at(f64::from(i) * 100.0, -200.0)));
        stopped.push(at(8_100.0, -204.0));
        assert_eq!(longest_stop(&stopped), Some(3.0));
        assert_eq!(longest_stop(&[]), None);
    }

    /// The mouse wheel sets the flying speed: a flight at a quarter of the speed looked like a gain.
    #[test]
    fn a_flight_somebody_steers_is_told_apart() {
        let line = |level: i8, yaw: f64| {
            parse_line(&format!(
                r#"{{"t_ms":100,"frame_times_ms":[8.0],"status":{{"player":{{"position":[0,60,0],"fly_speed_requested":{level}}},"facing":{{"yaw_deg":{yaw}}}}}}}"#
            ))
            .unwrap()
        };
        let steered = |samples: &[Sample], asked| summarize(samples).unwrap().steered(asked);
        let left_alone = [line(2, 0.0), line(2, 0.0)];
        assert!(!steered(&left_alone, Some(2.0)));
        assert!(!steered(&left_alone, None));
        assert!(
            steered(&[line(-2, 0.0), line(-2, 0.0)], Some(2.0)),
            "before it began"
        );
        assert!(steered(
            &[line(2, 0.0), line(1, 0.0), line(2, 0.0)],
            Some(2.0)
        ));
        assert!(steered(&[line(2, 0.0), line(2, 12.5)], Some(2.0)), "turned");
        // A build that does not tell: nothing is held against it.
        assert!(!steered(&parse_lines(FIXTURE).unwrap(), Some(2.0)));

        let summary = summarize(&[line(2, 0.0), line(-1, 0.0)]).unwrap();
        assert_eq!(summary.fly_speed, Some((-1.0, 2.0)));
        let table = report(&[("run".to_owned(), summary)]);
        assert!(table.contains("-1 to 2"), "{table}");
    }

    #[test]
    fn what_other_programs_took_is_told_with_the_flight() {
        let line = |t_ms: u32, cores: f64| {
            parse_line(&format!(
                r#"{{"t_ms":{t_ms},"frame_times_ms":[8.0],"others":{{"cores":{cores}}}}}"#
            ))
            .unwrap()
        };
        let flight = [
            line(0, 0.5),
            line(1_000, 0.5),
            line(2_000, 6.0),
            line(4_000, 2.0),
        ];
        let summary = summarize(&flight).unwrap();
        // One line of four, over 4 s; exactly the limit is not over it.
        let expected = Others {
            mean: 2.25,
            max: 6.0,
            loud_seconds: 1.0,
        };
        assert_eq!(summary.others, Some(expected));
        let table = report(&[("run".to_owned(), summary)]);
        assert!(table.contains("2.25 / 6.00"), "{table}");
        // A flight recorded before, or a machine that does not tell.
        assert_eq!(
            summarize(&parse_lines(FIXTURE).unwrap()).unwrap().others,
            None
        );
    }

    #[test]
    fn a_line_keeps_frames_position_chunks_and_reported_diagnostics() {
        let sample = parse_line(lines()[0]).unwrap();
        assert_eq!(sample.t_ms, 100.0);
        assert_eq!(sample.frame_times, [20.0; 5]);
        assert_eq!(sample.position, Some([0.0, 90.0, 0.0]));
        assert_eq!(
            (sample.chunks_loaded, sample.chunks_meshed),
            (Some(500.0), Some(300.0))
        );
        // `fps` is not reported; GPU pass times are.
        let keys: Vec<&str> = sample.diagnostics.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(
            keys,
            [
                "client/chunks/visible",
                "client/mesh/upload_ms",
                "client/mesh/vertices",
                "render/main_opaque_pass_3d/elapsed_gpu"
            ]
        );
        assert_eq!(parse_line(lines()[4]).unwrap().position, None);
        assert!(parse_line(r#"{"t_ms":1,"frames":1}"#).is_err());
        assert!(parse_line("not json").is_err());
    }

    #[test]
    fn the_window_keeps_the_intervals_ending_inside_it() {
        let kept = window(&lines(), 100.0, 300.0).unwrap();
        assert_eq!(kept.len(), 2);
        assert!(kept[0].starts_with(r#"{"t_ms":200"#));
        assert!(kept[1].starts_with(r#"{"t_ms":300"#));
        assert!(window(&lines(), 1000.0, 2000.0).unwrap().is_empty());
    }

    #[test]
    fn the_summary_covers_every_frame_of_the_samples() {
        let samples = parse_lines(FIXTURE).unwrap();
        assert_eq!(samples.len(), 4, "the blank line is skipped");
        let summary = summarize(&samples).unwrap();
        assert_eq!(summary.samples, 4);
        assert!((summary.seconds - 0.3).abs() < 1e-9);

        let frames = summary.frames.unwrap();
        // 18 frames: 15 of 20 ms, 10, 70 and 40.
        assert_eq!(frames.frames, 18);
        assert!((frames.mean - (15.0 * 20.0 + 10.0 + 70.0 + 40.0) / 18.0).abs() < 1e-9);
        assert_eq!(frames.p50, 20.0);
        // Nearest rank: p95 of 18 is the 18th value (ceil(17.1)), p99 too.
        assert_eq!(frames.p95, 70.0);
        assert_eq!(frames.p99, 70.0);
        assert_eq!(frames.worst, 70.0);
        assert_eq!(frames.hitches, 2, "70 and 40 ms are over {HITCH_MS} ms");

        // From the first to the last known position (the last line has no player).
        assert!((summary.distance.unwrap() - 5.0).abs() < 1e-9);
        assert_eq!(summary.climb, Some(1.0));
        assert_eq!(summary.chunks_loaded, Some((500.0, 560.0)));
        assert_eq!(summary.chunks_meshed, Some((300.0, 350.0)));

        let stats = |key: &str| {
            summary
                .diagnostics
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, d)| *d)
                .unwrap()
        };
        let visible = stats("client/chunks/visible");
        assert_eq!(
            (visible.mean, visible.last, visible.max),
            (110.0, 110.0, 120.0)
        );
        assert_eq!(stats("client/mesh/vertices").last, 3000.0);
        assert_eq!(stats("render/main_opaque_pass_3d/elapsed_gpu").mean, 3.0);

        assert!(summarize(&[]).is_err());
    }

    #[test]
    fn a_running_total_is_shown_by_how_much_it_grew() {
        let line = |t_ms: u32, shown: u32| {
            format!(
                r#"{{"t_ms":{t_ms},"frame_times_ms":[5.0],"diagnostics":{{"client/mesh/shown":{shown}.0}}}}"#
            )
        };
        let text = [line(1, 4_000), line(2, 4_300), line(3, 5_250)].join("\n");
        let summary = summarize(&parse_lines(&text).unwrap()).unwrap();
        let table = report(&[("run".to_owned(), summary)]);
        let row = table
            .lines()
            .find(|l| l.contains("client/mesh/shown in all"));
        assert!(row.unwrap().ends_with(" 1250"), "{table}");
    }

    /// What a scene does each second and what waits there; a flight over land has none of it.
    #[test]
    fn the_worlds_own_work_is_told_where_there_is_some() {
        let line = |t_ms: u32, steps: u32, waiting: u32| {
            format!(
                r#"{{"t_ms":{t_ms},"frame_times_ms":[5.0],"diagnostics":{{"server/tick/ms":4.0,"server/work/fluid_steps":{steps},"server/work/fluid_waiting":{waiting},"server/work/pushes_moved":0}}}}"#
            )
        };
        let summary =
            |lines: [String; 2]| summarize(&parse_lines(&lines.join("\n")).unwrap()).unwrap();
        let water = summary([line(1_000, 500, 10), line(3_000, 16_500, 30)]);
        let land = summary([line(1_000, 0, 0), line(3_000, 0, 0)]);
        let table = report(&[
            ("water".to_owned(), water),
            ("land".to_owned(), land.clone()),
        ]);
        let row = |name: &str| {
            let line = table.lines().find(|line| line.starts_with(name));
            line.map(|line| {
                line[name.len()..]
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            })
        };
        assert_eq!(
            row("server/work/fluid_steps per second").as_deref(),
            Some("8000 0"),
            "{table}"
        );
        assert_eq!(
            row("server/work/fluid_waiting mean / max").as_deref(),
            Some("20.00 / 30.00 0.00 / 0.00")
        );
        assert!(!table.contains("pushes_moved"), "{table}");
        let table = report(&[("land".to_owned(), land)]);
        assert!(!table.contains("server/work/"), "{table}");
        assert!(table.contains("server/tick/ms mean / max"), "{table}");
    }

    #[test]
    fn percentiles_use_the_nearest_rank() {
        let times: Vec<f64> = (1..=100).map(f64::from).collect();
        let stats = FrameStats::of(&times).unwrap();
        assert_eq!(
            (stats.p50, stats.p95, stats.p99, stats.worst),
            (50.0, 95.0, 99.0, 100.0)
        );
        assert_eq!(FrameStats::of(&[7.0]).unwrap().p99, 7.0);
        assert_eq!(FrameStats::of(&[]), None);
    }

    /// Failed before (audit 2, PERFORMANCE-09): three flights at 16.73 ms were read as the game's
    /// own pace, and it was the 60 frames per second their loop was set to.
    #[test]
    fn frames_that_wait_for_a_rate_are_told_apart() {
        let held = |times: &[f64]| FrameStats::of(times).unwrap().held_to;
        assert_eq!(held(&[16.7, 16.1, 17.4, 16.6, 22.6, 11.0]), Some(60));
        assert_eq!(held(&[6.9, 7.0, 6.9, 6.95]), Some(144));
        assert_eq!(held(&[12.1, 14.0, 11.5, 13.2]), None);
        // The mean of a rate, but frames that go their own way.
        assert_eq!(held(&[8.0, 25.4, 9.0, 24.3]), None);
    }

    /// As a flight of 2026-12-26: 11.1 ms a frame by chance, from 9 to 16.
    #[test]
    fn a_mean_that_falls_on_a_rate_holds_nothing() {
        let free = [9.0, 9.5, 10.0, 10.2, 10.3, 10.4, 11.0, 12.0, 13.0, 15.7];
        let stats = FrameStats::of(&free).unwrap();
        assert!((stats.mean - 1_000.0 / 90.0).abs() < 0.1);
        assert_eq!(stats.held_to, None);
        let held = [11.1, 11.2, 11.0, 11.1, 11.1, 14.0, 8.2, 11.1];
        assert_eq!(FrameStats::of(&held).unwrap().held_to, Some(90));
    }

    #[test]
    fn a_flight_gives_what_its_budgets_are_about() {
        let mut summary = summarize(&parse_lines(FIXTURE).unwrap()).unwrap();
        let slabs = DiagnosticStats {
            mean: 1.0,
            first: 1.0,
            last: 2.0,
            max: 3.0,
        };
        summary.diagnostics = vec![("mesh_allocator_slabs_size".to_owned(), slabs)];
        assert_eq!(
            summary.judged(),
            [("frame_p99_ms", Some(70.0)), ("mesh_slab_bytes", Some(3.0))]
        );
        summary.frames = FrameStats::of(&[16.7; 9]);
        summary.diagnostics.clear();
        assert_eq!(
            summary.judged(),
            [("frame_p99_ms", None), ("mesh_slab_bytes", None)]
        );
    }

    #[test]
    fn the_report_has_one_column_per_run() {
        let summary = summarize(&parse_lines(FIXTURE).unwrap()).unwrap();
        let mut other = summary.clone();
        other.frames = None;
        let table = report(&[("before".to_owned(), summary), ("after".to_owned(), other)]);
        let lines: Vec<&str> = table.lines().collect();
        assert!(lines[0].trim_start().starts_with("before") && lines[0].ends_with("after"));
        let p99 = lines
            .iter()
            .find(|l| l.starts_with("frame time p99"))
            .unwrap();
        assert!(p99.contains("70.00 ms") && p99.ends_with('-'), "{p99}");
        assert!(table.contains("frames over 33 ms"));
        assert!(table.contains("2 (11.11 %)"));
        assert!(table.contains("client/mesh/vertices last / max"));
        assert!(table.contains("render/main_opaque_pass_3d/elapsed_gpu mean / max"));
        assert!(table.contains("500 -> 560"));
        // Every row is as wide as the header: the columns line up.
        let width = lines[0].len();
        assert!(lines.iter().all(|l| l.len() == width), "{table}");
    }
}

//! What the machine's other programs take of the processor during a flight: a compiler started half
//! way made the frames of a build look twice as uneven as those of the build before it.
//!
//! Read once a second from Linux's `/proc`. What the others take is what the whole machine did less
//! what the game did, so a program that lived a tenth of a second counts too; their names come from
//! the processes still there at each look. Elsewhere there is no `/proc`: nothing is told.

use std::collections::HashMap;
use std::fs;
use std::time::Instant;

/// The unit of the times in `/proc`, per second (`USER_HZ`: 100 whatever the kernel's own rate).
const TICKS_PER_SECOND: f64 = 100.0;

/// From how many cores the others weigh on the frames. A desktop, its programs at rest and what the
/// kernel writes to the disk for the game took 0.6 to 0.9 (2026-12-27); a compiler takes them all.
pub(super) const LOUD: f64 = 2.0;

/// How many programs are named.
const NAMED: usize = 3;

/// What the others took between two looks.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Span {
    /// Its end, in milliseconds since telemetry started.
    pub(super) end_ms: f64,
    /// Cores kept busy, on average.
    pub(super) cores: f64,
    /// The same by program, those with one name together.
    pub(super) by: HashMap<String, f64>,
}

/// A process at one instant.
#[derive(Debug, Clone, PartialEq)]
struct Process {
    name: String,
    /// When it started, in ticks since the machine did: with its number, what makes it itself. The
    /// name does not: the kernel's own workers change theirs with what they do.
    started: u64,
    /// The time all its threads ran, in ticks.
    ran: u64,
}

/// One line of `/proc/<pid>/stat`.
fn process_of(stat: &str) -> Option<Process> {
    // The name is in brackets and may hold any character, brackets and spaces included.
    let (before, after) = stat.rsplit_once(')')?;
    let (_, name) = before.split_once('(')?;
    // Counted from the field after the name: the times it ran are the 12th and the 13th.
    let mut fields = after.split_whitespace().skip(11);
    let mut next = |skipped: usize| fields.nth(skipped)?.parse::<u64>().ok();
    let (user, system, started) = (next(0)?, next(0)?, next(6)?);
    // `kworker/u64:12-events`: all of them are one program here.
    let name = name.split('/').next().unwrap_or(name);
    Some(Process {
        name: name.to_owned(),
        started,
        ran: user + system,
    })
}

/// The first line of `/proc/stat`: the time every core of the machine worked, in ticks.
fn busy_of(stat: &str) -> Option<u64> {
    let line = stat.lines().next()?.strip_prefix("cpu ")?;
    let times: Vec<u64> = line
        .split_whitespace()
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    // User, nice, system, then idle and waiting for a disk (not work), interrupts, and what a host
    // took. The guests that follow are in the first two already.
    let [user, nice, system, _idle, _waiting, irq, softirq, steal, ..] = times[..] else {
        return None;
    };
    Some(user + nice + system + irq + softirq + steal)
}

/// The machine at one instant.
struct Look {
    at: Instant,
    busy: u64,
    /// By process number.
    processes: HashMap<u32, Process>,
}

impl Look {
    fn now() -> Option<Self> {
        let busy = busy_of(&fs::read_to_string("/proc/stat").ok()?)?;
        let processes = fs::read_dir("/proc")
            .ok()?
            .filter_map(|entry| {
                let entry = entry.ok()?;
                let id = entry.file_name().to_str()?.parse().ok()?;
                // One that ended since the folder was read is left out.
                let stat = fs::read_to_string(entry.path().join("stat")).ok()?;
                Some((id, process_of(&stat)?))
            })
            .collect();
        Some(Self {
            at: Instant::now(),
            busy,
            processes,
        })
    }

    /// What ran since `before`, but the process `game`.
    fn since(&self, before: &Self, game: u32, end_ms: f64) -> Span {
        let seconds = self.at.duration_since(before.at).as_secs_f64();
        let cores = |ticks: u64| ticks as f64 / TICKS_PER_SECOND / seconds.max(f64::EPSILON);
        let mut by: HashMap<String, u64> = HashMap::new();
        let mut games = 0;
        for (id, process) in &self.processes {
            // A number given again to another process: all its time is new.
            let had = before
                .processes
                .get(id)
                .filter(|before| before.started == process.started)
                .map_or(0, |before| before.ran);
            let ran = process.ran.saturating_sub(had);
            if *id == game {
                games = ran;
            } else if ran > 0 {
                *by.entry(process.name.clone()).or_default() += ran;
            }
        }
        let all = self.busy.saturating_sub(before.busy);
        Span {
            end_ms,
            cores: cores(all.saturating_sub(games)),
            by: by
                .into_iter()
                .map(|(name, ran)| (name, cores(ran)))
                .collect(),
        }
    }
}

/// Looks at the machine again and again during a flight of the process `game`.
pub(super) struct Watch {
    game: u32,
    last: Option<Look>,
    pub(super) spans: Vec<Span>,
}

impl Watch {
    pub(super) fn new(game: u32) -> Self {
        Self {
            game,
            last: Look::now(),
            spans: Vec::new(),
        }
    }

    /// What ran since the last look, which ends `end_ms` after telemetry started.
    pub(super) fn look(&mut self, end_ms: f64) {
        let now = Look::now();
        if let (Some(now), Some(last)) = (&now, &self.last) {
            self.spans.push(now.since(last, self.game, end_ms));
        }
        self.last = now;
    }
}

/// `line`, a JSON object of telemetry that ends `t_ms` after telemetry started, with what the others
/// took then: the file of a flight tells it to `--compare` later.
pub(super) fn told(line: &str, t_ms: f64, spans: &[Span]) -> String {
    let span = spans
        .iter()
        .find(|span| span.end_ms >= t_ms)
        .or_else(|| spans.last());
    match (span, line.trim_end().strip_suffix('}')) {
        (Some(span), Some(open)) => format!(r#"{open},"others":{{"cores":{:.2}}}}}"#, span.cores),
        _ => line.to_owned(),
    }
}

/// The programs that took the most while the others weighed on the frames, the first the most.
pub(super) fn loudest(spans: &[Span]) -> Vec<String> {
    let mut by: HashMap<&str, f64> = HashMap::new();
    for span in spans.iter().filter(|span| span.cores > LOUD) {
        for (name, cores) in &span.by {
            *by.entry(name).or_default() += cores;
        }
    }
    let mut by: Vec<(&str, f64)> = by.into_iter().collect();
    // By name where they took as much: a map gives its entries in any order.
    by.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(b.0)));
    by.into_iter()
        .take(NAMED)
        .map(|(name, _)| name.to_owned())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::Json;
    use std::time::Duration;

    #[test]
    fn the_times_of_a_process_are_read_whatever_its_name() {
        let line = |name: &str| {
            format!(
                "4242 ({name}) S 1 4242 4242 0 -1 4194304 10 20 30 40 700 55 7 9 20 0 3 0 8800 1"
            )
        };
        let process = |name: &str| Process {
            name: name.to_owned(),
            started: 8_800,
            ran: 755,
        };
        assert_eq!(process_of(&line("rustc")), Some(process("rustc")));
        assert_eq!(process_of(&line("a) R (b")), Some(process("a) R (b")));
        assert_eq!(
            process_of(&line("kworker/u64:12-events")),
            Some(process("kworker"))
        );
        assert_eq!(process_of("4242 (rustc) S 1"), None);
        assert_eq!(process_of(""), None);
    }

    #[test]
    fn waiting_is_not_work_and_guests_count_once() {
        let stat = "cpu  100 10 50 9000 800 5 3 2 40 4\ncpu0 1 1 1 1 1 1 1 1 1 1\n";
        assert_eq!(busy_of(stat), Some(170));
        assert_eq!(busy_of("cpu  1 2 3"), None);
        assert_eq!(busy_of("intr 5"), None);
    }

    #[test]
    fn the_others_are_the_machine_less_the_game() {
        let at = Instant::now();
        let look = |after: u64, busy: u64, processes: &[(u32, &str, u64, u64)]| Look {
            at: at + Duration::from_secs(after),
            busy,
            processes: processes
                .iter()
                .map(|&(id, name, started, ran)| {
                    let name = name.to_owned();
                    (id, Process { name, started, ran })
                })
                .collect(),
        };
        // Two seconds: the game 6 s of work, two compilers 3 s, and 1 s of a program gone since. The
        // number 3 now belongs to another process; the compiler of number 2 was a shell before.
        let before = [(1, "game", 5, 500), (2, "sh", 6, 90), (3, "rustc", 7, 40)];
        let after = [
            (1, "game", 5, 1_100),
            (2, "rustc", 6, 290),
            (3, "rustc", 900, 100),
        ];
        let (before, after) = (look(0, 1_000, &before), look(2, 2_000, &after));
        let span = after.since(&before, 1, 2_000.0);
        assert_eq!(span.cores, 2.0);
        assert_eq!(span.by, HashMap::from([("rustc".to_owned(), 1.5)]));
    }

    #[test]
    fn each_line_is_told_what_ran_then() {
        let span = |end_ms: f64, cores: f64, name: &str| Span {
            end_ms,
            cores,
            by: HashMap::from([(name.to_owned(), cores), ("shell".to_owned(), 0.1)]),
        };
        let spans = [span(1_000.0, 0.25, "desktop"), span(2_000.0, 6.5, "rustc")];
        let cores = |t_ms: f64| {
            Json::parse(&told(r#"{"t_ms":1,"status":{}}"#, t_ms, &spans))
                .unwrap()
                .path(&["others", "cores"])
                .and_then(Json::as_f64)
        };
        assert_eq!(cores(900.0), Some(0.25));
        assert_eq!(cores(1_000.0), Some(0.25));
        assert_eq!(cores(1_100.0), Some(6.5));
        // The last lines may end after the last look.
        assert_eq!(cores(2_100.0), Some(6.5));
        assert_eq!(told(r#"{"t_ms":1}"#, 1.0, &[]), r#"{"t_ms":1}"#);

        assert_eq!(
            loudest(&spans),
            ["rustc", "shell"],
            "the quiet second names none"
        );
    }
}

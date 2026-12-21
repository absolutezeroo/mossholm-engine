//! A machine's performance history, `perf/history/<machine id>.jsonl`: one JSON object per
//! line, appended, committed (`.gitattributes` merges the file by union, so two branches'
//! appends never conflict). A `run` line holds a gate run's medians and verdicts; an `accept`
//! line records a cost accepted on purpose, from which later runs are compared; a `load` line
//! holds a load test's numbers (`cargo xtask load-test --record`), compared only with the load
//! tests of the same plan.

use std::fs;
use std::io::Write;
use std::path::Path;

use crate::Result;
use crate::json::Json;

/// Version of the line format.
pub const SCHEMA: f64 = 1.0;

/// Runs a baseline is the median of.
pub const BASELINE_RUNS: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// No baseline yet.
    New,
    Pass,
    Warn,
    /// Flagged, then within bounds when measured again.
    Noisy,
    Fail,
}

impl Verdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Pass => "pass",
            Self::Warn => "warn",
            Self::Noisy => "noisy",
            Self::Fail => "fail",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "new" => Self::New,
            "pass" => Self::Pass,
            "warn" => Self::Warn,
            "noisy" => Self::Noisy,
            "fail" => Self::Fail,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Case {
    pub id: String,
    pub median_us: f64,
    pub verdict: Verdict,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    Run {
        date: String,
        commit: String,
        /// The measured packages had uncommitted changes.
        dirty: bool,
        rustc: String,
        power: Option<String>,
        cases: Vec<Case>,
    },
    Accept {
        date: String,
        commit: String,
        id: String,
        reason: String,
    },
    /// A load test (ADR 0030): its plan (what makes two runs comparable), its numbers by
    /// name, whether the bots kept up (a saturated run measured the bots' machine) and the
    /// verdict.
    Load {
        date: String,
        commit: String,
        dirty: bool,
        plan: String,
        label: String,
        saturated: bool,
        pass: bool,
        metrics: Vec<(String, f64)>,
    },
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct History {
    pub entries: Vec<Entry>,
}

impl History {
    /// The history at `path`; an absent file is an empty history.
    pub fn load(path: &Path) -> Result<Self> {
        match fs::read_to_string(path) {
            Ok(text) => Self::parse(&text).map_err(|e| format!("{}: {e}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("cannot read {}: {e}", path.display())),
        }
    }

    pub fn parse(text: &str) -> Result<Self> {
        let entries = text
            .lines()
            .enumerate()
            .filter(|(_, line)| !line.trim().is_empty())
            .map(|(index, line)| {
                Entry::parse(&Json::parse(line)?).map_err(|e| format!("line {}: {e}", index + 1))
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Self { entries })
    }

    /// Appends `entry` to the file at `path` (created with its folder if absent).
    pub fn append(path: &Path, entry: &Entry) -> Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        }
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map_err(|e| format!("cannot open {}: {e}", path.display()))?;
        writeln!(file, "{}", entry.to_json().to_json())
            .map_err(|e| format!("cannot write {}: {e}", path.display()))
    }

    /// The medians `id` is compared with, oldest first: the last [`BASELINE_RUNS`] runs since
    /// its last acceptance where it did not fail.
    pub fn baseline(&self, id: &str) -> Vec<f64> {
        let since = self
            .entries
            .iter()
            .rposition(|e| matches!(e, Entry::Accept { id: accepted, .. } if accepted == id))
            .map_or(0, |i| i + 1);
        let mut values: Vec<f64> = self
            .entries
            .get(since..)
            .unwrap_or_default()
            .iter()
            .rev()
            .filter_map(|entry| match entry {
                Entry::Run { cases, .. } => cases
                    .iter()
                    .find(|c| c.id == id && c.verdict != Verdict::Fail)
                    .map(|c| c.median_us),
                Entry::Accept { .. } | Entry::Load { .. } => None,
            })
            .take(BASELINE_RUNS)
            .collect();
        values.reverse();
        values
    }

    /// Metric `name` of the last [`BASELINE_RUNS`] load tests of `plan` whose bots kept up,
    /// oldest first.
    pub fn load_baseline(&self, plan: &str, name: &str) -> Vec<f64> {
        let mut values: Vec<f64> = self
            .entries
            .iter()
            .rev()
            .filter_map(|entry| match entry {
                Entry::Load {
                    plan: p,
                    saturated: false,
                    metrics,
                    ..
                } if p == plan => metrics.iter().find(|(n, _)| n == name).map(|(_, v)| *v),
                _ => None,
            })
            .take(BASELINE_RUNS)
            .collect();
        values.reverse();
        values
    }
}

/// This machine's history file under the workspace `root`.
pub fn machine_path(root: &Path) -> std::path::PathBuf {
    root.join("perf")
        .join("history")
        .join(format!("{}.jsonl", super::machine::Machine::detect().id()))
}

impl Entry {
    pub fn to_json(&self) -> Json {
        let text = |s: &str| Json::String(s.to_owned());
        match self {
            Self::Run {
                date,
                commit,
                dirty,
                rustc,
                power,
                cases,
            } => Json::Object(vec![
                ("schema".into(), Json::Number(SCHEMA)),
                ("kind".into(), text("run")),
                ("date".into(), text(date)),
                ("commit".into(), text(commit)),
                ("dirty".into(), Json::Bool(*dirty)),
                ("rustc".into(), text(rustc)),
                ("power".into(), power.as_deref().map_or(Json::Null, text)),
                (
                    "cases".into(),
                    Json::Object(
                        cases
                            .iter()
                            .map(|case| {
                                (
                                    case.id.clone(),
                                    Json::Object(vec![
                                        ("median_us".into(), Json::Number(case.median_us)),
                                        ("verdict".into(), text(case.verdict.as_str())),
                                    ]),
                                )
                            })
                            .collect(),
                    ),
                ),
            ]),
            Self::Accept {
                date,
                commit,
                id,
                reason,
            } => Json::Object(vec![
                ("schema".into(), Json::Number(SCHEMA)),
                ("kind".into(), text("accept")),
                ("date".into(), text(date)),
                ("commit".into(), text(commit)),
                ("id".into(), text(id)),
                ("reason".into(), text(reason)),
            ]),
            Self::Load {
                date,
                commit,
                dirty,
                plan,
                label,
                saturated,
                pass,
                metrics,
            } => Json::Object(vec![
                ("schema".into(), Json::Number(SCHEMA)),
                ("kind".into(), text("load")),
                ("date".into(), text(date)),
                ("commit".into(), text(commit)),
                ("dirty".into(), Json::Bool(*dirty)),
                ("plan".into(), text(plan)),
                ("label".into(), text(label)),
                ("saturated".into(), Json::Bool(*saturated)),
                ("pass".into(), Json::Bool(*pass)),
                (
                    "metrics".into(),
                    Json::Object(
                        metrics
                            .iter()
                            .map(|(name, value)| (name.clone(), Json::Number(*value)))
                            .collect(),
                    ),
                ),
            ]),
        }
    }

    fn parse(json: &Json) -> Result<Self> {
        let text = |key: &str| -> Result<String> {
            json.get(key)
                .and_then(Json::as_str)
                .map(str::to_owned)
                .ok_or(format!("missing `{key}`"))
        };
        match json.get("kind").and_then(Json::as_str) {
            Some("run") => {
                let cases = json
                    .get("cases")
                    .and_then(Json::as_object)
                    .ok_or("missing `cases`")?
                    .iter()
                    .map(|(id, case)| {
                        Ok(Case {
                            id: id.clone(),
                            median_us: case
                                .get("median_us")
                                .and_then(Json::as_f64)
                                .ok_or(format!("case `{id}`: missing `median_us`"))?,
                            verdict: case
                                .get("verdict")
                                .and_then(Json::as_str)
                                .and_then(Verdict::parse)
                                .ok_or(format!("case `{id}`: bad `verdict`"))?,
                        })
                    })
                    .collect::<Result<Vec<_>>>()?;
                Ok(Self::Run {
                    date: text("date")?,
                    commit: text("commit")?,
                    dirty: json.get("dirty").and_then(Json::as_bool).unwrap_or(false),
                    rustc: text("rustc")?,
                    power: json.get("power").and_then(Json::as_str).map(str::to_owned),
                    cases,
                })
            }
            Some("accept") => Ok(Self::Accept {
                date: text("date")?,
                commit: text("commit")?,
                id: text("id")?,
                reason: text("reason")?,
            }),
            Some("load") => {
                let flag = |key: &str| -> Result<bool> {
                    json.get(key)
                        .and_then(Json::as_bool)
                        .ok_or(format!("missing `{key}`"))
                };
                let metrics = json
                    .get("metrics")
                    .and_then(Json::as_object)
                    .ok_or("missing `metrics`")?
                    .iter()
                    .map(|(name, value)| {
                        value
                            .as_f64()
                            .map(|v| (name.clone(), v))
                            .ok_or(format!("metric `{name}` is not a number"))
                    })
                    .collect::<Result<Vec<_>>>()?;
                Ok(Self::Load {
                    date: text("date")?,
                    commit: text("commit")?,
                    dirty: json.get("dirty").and_then(Json::as_bool).unwrap_or(false),
                    plan: text("plan")?,
                    label: text("label")?,
                    saturated: flag("saturated")?,
                    pass: flag("pass")?,
                    metrics,
                })
            }
            _ => Err("`kind` must be `run`, `accept` or `load`".into()),
        }
    }
}

/// Now in UTC as `YYYY-MM-DDTHH:MM:SSZ`, from the system clock (std only: no time crate).
pub fn now_utc() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    format_utc(secs)
}

/// `secs` since 1970 as an ISO 8601 UTC date (Howard Hinnant's civil-from-days).
pub fn format_utc(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(cases: &[(&str, f64, Verdict)]) -> Entry {
        Entry::Run {
            date: "2026-12-21T00:00:00Z".into(),
            commit: "abc".into(),
            dirty: false,
            rustc: "rustc 1.100.0".into(),
            power: Some("Balanced".into()),
            cases: cases
                .iter()
                .map(|&(id, median_us, verdict)| Case {
                    id: id.into(),
                    median_us,
                    verdict,
                })
                .collect(),
        }
    }

    #[test]
    fn entries_round_trip_through_their_lines() {
        let history = History {
            entries: vec![
                run(&[("a", 1.5, Verdict::Pass), ("b", 2.0, Verdict::Noisy)]),
                Entry::Accept {
                    date: "2026-12-21T00:00:00Z".into(),
                    commit: "abc".into(),
                    id: "a".into(),
                    reason: "trees cost \"more\"".into(),
                },
            ],
        };
        let text: String = history
            .entries
            .iter()
            .map(|e| e.to_json().to_json() + "\n")
            .collect();
        assert_eq!(History::parse(&text), Ok(history));
    }

    /// The baseline is the last runs since the case's acceptance, failures left out.
    #[test]
    fn the_baseline_starts_at_the_last_acceptance_and_skips_failures() {
        let mut entries: Vec<Entry> = (0..15)
            .map(|i| run(&[("a", f64::from(i), Verdict::Pass)]))
            .collect();
        let history = History {
            entries: entries.clone(),
        };
        assert_eq!(
            history.baseline("a"),
            (5..15).map(f64::from).collect::<Vec<_>>()
        );
        assert!(history.baseline("b").is_empty());
        entries.push(Entry::Accept {
            date: String::new(),
            commit: String::new(),
            id: "a".into(),
            reason: "on purpose".into(),
        });
        entries.push(run(&[("a", 100.0, Verdict::Pass)]));
        entries.push(run(&[("a", 900.0, Verdict::Fail)]));
        entries.push(run(&[("a", 101.0, Verdict::Warn)]));
        let history = History { entries };
        assert_eq!(history.baseline("a"), [100.0, 101.0]);
    }

    #[test]
    fn a_malformed_line_is_named() {
        let error = History::parse("\n{\"kind\":\"run\"}\n").expect_err("no cases");
        assert!(error.starts_with("line 2:"), "{error}");
    }

    #[test]
    fn dates_are_utc_civil_dates() {
        assert_eq!(format_utc(0), "1970-01-01T00:00:00Z");
        // 2026-12-21 03:04:05 UTC.
        assert_eq!(format_utc(1_797_822_245), "2026-12-21T03:04:05Z");
        // A leap day.
        assert_eq!(format_utc(951_782_400), "2000-02-29T00:00:00Z");
    }

    fn load(plan: &str, saturated: bool, tick_p99: f64) -> Entry {
        Entry::Load {
            date: "2026-12-21T00:00:00Z".into(),
            commit: "abc".into(),
            dirty: false,
            plan: plan.into(),
            label: "crowd".into(),
            saturated,
            pass: tick_p99 <= 16_000.0,
            metrics: vec![
                ("tick_p99_us".into(), tick_p99),
                ("private_mib".into(), 257.0),
            ],
        }
    }

    /// A load test's line round-trips, and its baseline holds only the runs of its plan whose
    /// bots kept up; the gate's baselines never read it.
    #[test]
    fn load_tests_are_compared_only_with_their_plan_and_kept_up_runs() {
        let history = History {
            entries: vec![
                load("100b", false, 10_000.0),
                load("100b", true, 30_000.0),
                load("200b", false, 20_000.0),
                run(&[("tick_p99_us", 1.0, Verdict::Pass)]),
                load("100b", false, 12_000.0),
            ],
        };
        let text: String = history
            .entries
            .iter()
            .map(|entry| entry.to_json().to_json() + "\n")
            .collect();
        assert_eq!(History::parse(&text).unwrap(), history);
        assert_eq!(
            history.load_baseline("100b", "tick_p99_us"),
            vec![10_000.0, 12_000.0]
        );
        assert!(history.load_baseline("100b", "send_p99_us").is_empty());
        assert_eq!(history.baseline("tick_p99_us"), vec![1.0]);
    }
}

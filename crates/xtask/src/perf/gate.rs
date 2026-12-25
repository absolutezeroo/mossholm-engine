//! `cargo xtask perf gate`: the curated benches of `perf/budgets.json` (suite `gate`), each
//! median judged against its absolute budget and against this machine's recent runs, a
//! failure measured once more before it counts, then one line appended to the history.
//! `perf calibrate` runs the set several times to give the history its first runs and
//! measure each case's spread; `perf accept` records a cost accepted on purpose.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::budgets::{Budget, Budgets, Source};
use super::divan;
use super::history::{self, Case, Entry, History, Verdict};
use super::machine::{self, Machine};
use crate::{Result, workspace_root};

/// A slowdown this many tolerances over the baseline fails (2.5 × the default 10 %: 25 %).
pub const FAIL_TOLERANCES: f64 = 2.5;

/// Past run-to-run changes needed before the history's own spread widens the band.
const MIN_CHANGES_FOR_SPREAD: usize = 4;

/// Gate runs `perf calibrate` makes by default.
pub const CALIBRATION_RUNS: usize = 10;

/// What one case's median says, and why.
#[derive(Debug, Clone, PartialEq)]
pub struct Judgement {
    pub verdict: Verdict,
    /// Median of the baseline runs, if any.
    pub baseline: Option<f64>,
    /// Relative change from the baseline (`0.1` = 10 % slower).
    pub change: Option<f64>,
    pub reasons: Vec<String>,
}

/// Judges `value` (µs) for `budget` against `past` (the baseline runs, oldest first).
pub fn judge(value: f64, budget: &Budget, past: &[f64]) -> Judgement {
    let mut verdict = Verdict::Pass;
    let mut reasons = Vec::new();
    let mut raise = |to: Verdict, reason: String, verdict: &mut Verdict| {
        if rank(to) > rank(*verdict) {
            *verdict = to;
        }
        reasons.push(reason);
    };
    let limit = budget.debt.unwrap_or(budget.budget);
    if value > limit {
        let what = if budget.debt.is_some() {
            "debt"
        } else {
            "budget"
        };
        raise(
            Verdict::Fail,
            format!("over its {what} ({value:.1} > {limit})"),
            &mut verdict,
        );
    } else if value > budget.budget {
        raise(
            Verdict::Warn,
            format!(
                "over budget, within its debt ({value:.1} > {})",
                budget.budget
            ),
            &mut verdict,
        );
    } else if value > budget.warn_fraction * budget.budget {
        raise(
            Verdict::Warn,
            format!("near its budget ({value:.1} of {})", budget.budget),
            &mut verdict,
        );
    }
    let baseline = median(past);
    let change = baseline.filter(|b| *b > 0.0).map(|b| value / b - 1.0);
    match change {
        None => {
            if verdict == Verdict::Pass {
                verdict = Verdict::New;
            }
        }
        Some(change) => {
            let band = spread_band(past);
            let beyond_noise = change > band;
            if change > FAIL_TOLERANCES * budget.tolerance && beyond_noise {
                raise(
                    Verdict::Fail,
                    format!("{:+.1} % against the last runs", change * 100.0),
                    &mut verdict,
                );
            } else if change > budget.tolerance && beyond_noise {
                raise(
                    Verdict::Warn,
                    format!("{:+.1} % against the last runs", change * 100.0),
                    &mut verdict,
                );
            }
        }
    }
    Judgement {
        verdict,
        baseline,
        change,
        reasons,
    }
}

fn rank(verdict: Verdict) -> u8 {
    match verdict {
        Verdict::New | Verdict::Pass => 0,
        Verdict::Noisy => 1,
        Verdict::Warn => 2,
        Verdict::Fail => 3,
    }
}

/// The median of `values`, `None` when empty.
pub fn median(values: &[f64]) -> Option<f64> {
    quantile(values, 0.5)
}

/// Linear-interpolated quantile `q` (0 to 1) of `values`.
fn quantile(values: &[f64], q: f64) -> Option<f64> {
    let mut sorted: Vec<f64> = values.iter().copied().filter(|v| v.is_finite()).collect();
    if sorted.is_empty() {
        return None;
    }
    sorted.sort_by(f64::total_cmp);
    let position = q * (sorted.len() - 1) as f64;
    let low = position.floor() as usize;
    let high = position.ceil() as usize;
    let (a, b) = (*sorted.get(low)?, *sorted.get(high)?);
    Some(a + (b - a) * (position - low as f64))
}

/// How much the history moves by itself: Q3 + 3 × IQR of the relative changes between
/// consecutive past runs (rustc-perf's outlier rule), 0 with too few runs to tell.
pub fn spread_band(past: &[f64]) -> f64 {
    let changes: Vec<f64> = past
        .windows(2)
        .filter_map(|pair| match pair {
            [a, b] if *a > 0.0 => Some((b / a - 1.0).abs()),
            _ => None,
        })
        .collect();
    if changes.len() < MIN_CHANGES_FOR_SPREAD {
        return 0.0;
    }
    match (quantile(&changes, 0.25), quantile(&changes, 0.75)) {
        (Some(q1), Some(q3)) => q3 + 3.0 * (q3 - q1),
        _ => 0.0,
    }
}

/// The divan row a budget reads: its function, then its argument as divan prints it.
fn row_path(budget: &Budget) -> Option<String> {
    match &budget.source {
        Source::Divan { function, arg, .. } => Some(match arg {
            Some(arg) => format!("{function}/{arg}"),
            None => function.clone(),
        }),
        Source::Metric { .. } => None,
    }
}

/// Options of `gate` and `calibrate`.
#[derive(Debug, Default)]
pub struct Options {
    /// Measure even while a compiler runs.
    pub force: bool,
    /// Record even if the measured packages have uncommitted changes (marked dirty).
    pub record: bool,
    /// Only the budgets whose id contains this.
    pub only: Option<String>,
}

pub fn parse_options(args: &[String]) -> Result<(Options, Vec<String>)> {
    let mut options = Options::default();
    let mut rest = Vec::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--force" => options.force = true,
            "--record" => options.record = true,
            "--only" => options.only = Some(args.next().ok_or("--only needs a text")?.clone()),
            _ => rest.push(arg.clone()),
        }
    }
    Ok((options, rest))
}

/// Everything a run needs: the budgets measured, the machine, its history file.
struct Setup {
    root: PathBuf,
    budgets: Vec<Budget>,
    machine: Machine,
    history_path: PathBuf,
}

fn setup(options: &Options) -> Result<Setup> {
    let root = workspace_root();
    if !options.force {
        let busy = machine::busy_compilers();
        if !busy.is_empty() {
            return Err(format!(
                "a compile is running ({}): timings would include it; wait, or pass --force",
                busy.join(", ")
            ));
        }
    }
    let all = Budgets::load(&root.join(super::BUDGETS_FILE))?;
    let budgets: Vec<Budget> = all
        .gate()
        .filter(|b| {
            options
                .only
                .as_deref()
                .is_none_or(|only| b.id.contains(only))
        })
        .cloned()
        .collect();
    if budgets.is_empty() {
        return Err("no gate budget to measure".into());
    }
    let machine = Machine::detect();
    let history_path = root
        .join("perf")
        .join("history")
        .join(format!("{}.jsonl", machine.id()));
    Ok(Setup {
        root,
        budgets,
        machine,
        history_path,
    })
}

pub fn gate(options: &Options) -> Result<()> {
    let setup = setup(options)?;
    println!("perf gate on {}", setup.machine.describe());
    build_benches(&setup)?;
    let history = History::load(&setup.history_path)?;
    let mut values = measure(&setup, &setup.budgets)?;
    let mut judged: BTreeMap<String, Judgement> = setup
        .budgets
        .iter()
        .map(|b| {
            (
                b.id.clone(),
                judge(values[&b.id], b, &history.baseline(&b.id)),
            )
        })
        .collect();
    // A failure is measured once more, never twice: still failing it fails, else it was noise.
    let failing: Vec<Budget> = setup
        .budgets
        .iter()
        .filter(|b| judged[&b.id].verdict == Verdict::Fail)
        .cloned()
        .collect();
    if !failing.is_empty() {
        println!("perf: measuring {} failing case(s) again", failing.len());
        let again = measure(&setup, &failing)?;
        for budget in &failing {
            let second = judge(again[&budget.id], budget, &history.baseline(&budget.id));
            values.insert(budget.id.clone(), again[&budget.id]);
            let verdict = if second.verdict == Verdict::Fail {
                Verdict::Fail
            } else {
                Verdict::Noisy
            };
            judged.insert(budget.id.clone(), Judgement { verdict, ..second });
        }
    }
    print_table(&setup.budgets, &values, &judged);
    record(&setup, options, &values, &judged)?;
    let failed: Vec<&str> = judged
        .iter()
        .filter(|(_, j)| j.verdict == Verdict::Fail)
        .map(|(id, _)| id.as_str())
        .collect();
    if failed.is_empty() {
        println!("perf gate: PASS");
        Ok(())
    } else {
        Err(format!(
            "perf gate: FAIL ({}); a cost meant to stay: `cargo xtask perf accept <id> --reason \"...\"`",
            failed.join(", ")
        ))
    }
}

pub fn calibrate(options: &Options, runs: usize) -> Result<()> {
    let setup = setup(options)?;
    println!(
        "perf calibrate: {runs} runs on {}",
        setup.machine.describe()
    );
    build_benches(&setup)?;
    let mut series: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for run in 1..=runs {
        println!("perf calibrate: run {run} of {runs}");
        let history = History::load(&setup.history_path)?;
        let values = measure(&setup, &setup.budgets)?;
        let judged: BTreeMap<String, Judgement> = setup
            .budgets
            .iter()
            .map(|b| {
                (
                    b.id.clone(),
                    judge(values[&b.id], b, &history.baseline(&b.id)),
                )
            })
            .collect();
        for (id, value) in &values {
            series.entry(id.clone()).or_default().push(*value);
        }
        record(
            &setup,
            &Options {
                record: true,
                ..Options::default()
            },
            &values,
            &judged,
        )?;
    }
    println!(
        "\n{:<28} {:>12} {:>10} {:>12}",
        "case", "median µs", "spread", "suggested"
    );
    for (id, values) in &series {
        let median = median(values).unwrap_or(0.0);
        let iqr = quantile(values, 0.75).unwrap_or(0.0) - quantile(values, 0.25).unwrap_or(0.0);
        let spread = if median > 0.0 { iqr / median } else { 0.0 };
        // Three spreads, at least 5 %: what a real change looks like on this machine.
        let suggested = (3.0 * spread).max(0.05);
        println!(
            "{id:<28} {median:>12.1} {:>9.1}% {:>11.0}%",
            spread * 100.0,
            suggested * 100.0
        );
    }
    println!(
        "\nperf calibrate: each case's tolerance in perf/budgets.json should be at least its suggestion."
    );
    Ok(())
}

pub fn accept(id: &str, reason: &str) -> Result<()> {
    let root = workspace_root();
    let budgets = Budgets::load(&root.join(super::BUDGETS_FILE))?;
    if !budgets.entries.iter().any(|b| b.id == id) {
        return Err(format!("no budget `{id}` in {}", super::BUDGETS_FILE));
    }
    if reason.trim().is_empty() {
        return Err("an acceptance needs its reason (--reason \"...\")".into());
    }
    let machine = Machine::detect();
    let path = root
        .join("perf")
        .join("history")
        .join(format!("{}.jsonl", machine.id()));
    History::append(
        &path,
        &Entry::Accept {
            date: history::now_utc(),
            commit: git_commit(&root),
            id: id.to_owned(),
            reason: reason.to_owned(),
        },
    )?;
    println!(
        "perf: `{id}` accepted on {}: later runs compare from here",
        path.display()
    );
    Ok(())
}

/// The bench binaries of every measured package, built once before timing.
fn build_benches(setup: &Setup) -> Result<()> {
    let mut args = vec!["bench".to_owned(), "--no-run".to_owned()];
    for package in packages(&setup.budgets) {
        args.push("-p".to_owned());
        args.push(package);
    }
    let status = Command::new("cargo")
        .args(&args)
        .current_dir(&setup.root)
        .status()
        .map_err(|e| format!("cannot run cargo: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("`cargo {}` failed ({status})", args.join(" ")))
    }
}

fn packages(budgets: &[Budget]) -> Vec<String> {
    let mut packages: Vec<String> = budgets
        .iter()
        .filter_map(|b| match &b.source {
            Source::Divan { package, .. } => Some(package.clone()),
            Source::Metric { .. } => None,
        })
        .collect();
    packages.sort();
    packages.dedup();
    packages
}

/// Runs each bench binary once with the functions `budgets` need, at high priority, and
/// returns each budget's median (µs).
fn measure(setup: &Setup, budgets: &[Budget]) -> Result<BTreeMap<String, f64>> {
    let mut groups: BTreeMap<(String, String), Vec<&Budget>> = BTreeMap::new();
    for budget in budgets {
        if let Source::Divan { package, bench, .. } = &budget.source {
            groups
                .entry((package.clone(), bench.clone()))
                .or_default()
                .push(budget);
        }
    }
    let mut values = BTreeMap::new();
    for ((package, bench), members) in groups {
        let mut functions: Vec<String> = members
            .iter()
            .filter_map(|b| match &b.source {
                Source::Divan { function, .. } => Some(function.clone()),
                Source::Metric { .. } => None,
            })
            .collect();
        functions.sort();
        functions.dedup();
        let output = run_bench(&setup.root, &package, &bench, &functions)?;
        let rows = divan::parse(&output);
        for budget in members {
            let path = row_path(budget).unwrap_or_default();
            let row = rows.iter().find(|r| r.path == path).ok_or_else(|| {
                format!(
                    "`{}`: no row `{path}` in `cargo bench -p {package} --bench {bench}` (rows: {})",
                    budget.id,
                    rows.iter().map(|r| r.path.as_str()).collect::<Vec<_>>().join(", ")
                )
            })?;
            values.insert(budget.id.clone(), row.median_us);
        }
    }
    Ok(values)
}

/// `cargo bench -p <package> --bench <bench> -- <functions>`'s standard output, run at high
/// priority on Windows (`start /high`: no admin right needed; the bench inherits it).
fn run_bench(root: &Path, package: &str, bench: &str, functions: &[String]) -> Result<String> {
    let mut cargo: Vec<String> = [
        "cargo", "bench", "-q", "-p", package, "--bench", bench, "--",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    cargo.extend(functions.iter().cloned());
    println!("$ {}", cargo.join(" "));
    let mut command = if cfg!(windows) {
        let mut command = Command::new("cmd");
        command.args(["/C", "start", "", "/B", "/HIGH", "/WAIT"]);
        command.args(&cargo);
        command
    } else {
        let mut command = Command::new("cargo");
        command.args(cargo.get(1..).unwrap_or_default());
        command
    };
    let out = command
        .current_dir(root)
        .output()
        .map_err(|e| format!("cannot run cargo bench: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "`{}` failed: {}",
            cargo.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn print_table(
    budgets: &[Budget],
    values: &BTreeMap<String, f64>,
    judged: &BTreeMap<String, Judgement>,
) {
    println!(
        "\n{:<28} {:>11} {:>11} {:>8} {:>9}  {:<6} why",
        "case", "median µs", "baseline", "change", "budget", "verdict"
    );
    for budget in budgets {
        let (Some(value), Some(judgement)) = (values.get(&budget.id), judged.get(&budget.id))
        else {
            continue;
        };
        println!(
            "{:<28} {:>11.1} {:>11} {:>8} {:>9}  {:<6} {}",
            budget.id,
            value,
            judgement
                .baseline
                .map_or_else(|| "-".to_owned(), |b| format!("{b:.1}")),
            judgement
                .change
                .map_or_else(|| "-".to_owned(), |c| format!("{:+.1}%", c * 100.0)),
            budget.budget,
            judgement.verdict.as_str(),
            judgement.reasons.join("; ")
        );
    }
}

/// Appends the run to the history when the measured packages are committed (or `--record`).
fn record(
    setup: &Setup,
    options: &Options,
    values: &BTreeMap<String, f64>,
    judged: &BTreeMap<String, Judgement>,
) -> Result<()> {
    let dirty = measured_code_is_dirty(&setup.root, &packages(&setup.budgets));
    if dirty && !options.record {
        println!(
            "perf: not recorded (the measured packages have uncommitted changes; --record forces it)"
        );
        return Ok(());
    }
    let cases = setup
        .budgets
        .iter()
        .filter_map(|b| {
            Some(Case {
                id: b.id.clone(),
                median_us: *values.get(&b.id)?,
                verdict: judged.get(&b.id)?.verdict,
            })
        })
        .collect();
    let entry = Entry::Run {
        date: history::now_utc(),
        commit: git_commit(&setup.root),
        dirty,
        rustc: command_line("rustc", &["-V"]).unwrap_or_else(|| "unknown rustc".into()),
        power: machine::power_plan(),
        cases,
    };
    History::append(&setup.history_path, &entry)?;
    println!("perf: recorded in {}", setup.history_path.display());
    Ok(())
}

pub fn git_commit(root: &Path) -> String {
    Command::new("git")
        .args(["rev-parse", "--short=12", "HEAD"])
        .current_dir(root)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map_or_else(
            || "unknown".to_owned(),
            |o| String::from_utf8_lossy(&o.stdout).trim().to_owned(),
        )
}

/// Whether the measured packages' sources or the lock file differ from the commit.
pub fn measured_code_is_dirty(root: &Path, packages: &[String]) -> bool {
    let mut args = vec![
        "status".to_owned(),
        "--porcelain".to_owned(),
        "--".to_owned(),
        "Cargo.lock".to_owned(),
    ];
    args.extend(packages.iter().map(|p| format!("crates/{p}")));
    Command::new("git")
        .args(&args)
        .current_dir(root)
        .output()
        .map_or(true, |o| !o.status.success() || !o.stdout.is_empty())
}

fn command_line(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program).args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::perf::budgets::Suite;

    fn budget(budget: f64, debt: Option<f64>) -> Budget {
        Budget {
            id: "case".into(),
            unit: "us".into(),
            budget,
            warn_fraction: 0.8,
            tolerance: 0.10,
            debt,
            debt_since: debt.map(|_| "2026-12-21".to_owned()),
            source: Source::Divan {
                package: "p".into(),
                bench: "b".into(),
                function: "f".into(),
                arg: Some("A".into()),
            },
            suite: Suite::Gate,
            owner: "o".into(),
            why: "w".into(),
        }
    }

    /// A quiet history: ten runs within ±1 %.
    const QUIET: [f64; 10] = [
        100.0, 101.0, 99.5, 100.5, 100.0, 99.0, 100.8, 100.2, 99.7, 100.0,
    ];

    #[test]
    fn verdicts_follow_the_baseline_and_the_tolerance() {
        let b = budget(1000.0, None);
        assert_eq!(judge(100.0, &b, &[]).verdict, Verdict::New);
        assert_eq!(judge(102.0, &b, &QUIET).verdict, Verdict::Pass);
        // +12 % on a quiet history: warns.
        assert_eq!(judge(112.0, &b, &QUIET).verdict, Verdict::Warn);
        // +30 %: fails (over 2.5 tolerances).
        let slower = judge(130.0, &b, &QUIET);
        assert_eq!(slower.verdict, Verdict::Fail);
        assert!(
            slower.reasons[0].contains("+30.0 %"),
            "{:?}",
            slower.reasons
        );
        // Faster is never a regression.
        assert_eq!(judge(50.0, &b, &QUIET).verdict, Verdict::Pass);
    }

    /// A noisy history widens the band: what it does by itself is no regression.
    #[test]
    fn the_history_spread_widens_the_band() {
        let b = budget(1000.0, None);
        let noisy = [100.0, 140.0, 95.0, 135.0, 100.0, 130.0, 90.0, 140.0];
        assert!(spread_band(&noisy) > 0.3);
        assert_eq!(judge(130.0, &b, &noisy).verdict, Verdict::Pass);
        // Too few runs to tell: the tolerance alone.
        assert_eq!(spread_band(&[100.0, 140.0, 95.0]), 0.0);
        assert_eq!(
            judge(130.0, &b, &[100.0, 140.0, 95.0]).verdict,
            Verdict::Fail
        );
    }

    /// The band is Q3 + 3 × IQR of the run-to-run changes: here the changes are 0, 10, 20 and
    /// 30 %, so Q1 7.5 %, Q3 22.5 % and the band 67.5 %.
    #[test]
    fn the_band_is_the_outlier_fence_of_past_changes() {
        let past = [100.0, 100.0, 110.0, 132.0, 171.6];
        assert!(
            (spread_band(&past) - 0.675).abs() < 1e-9,
            "{}",
            spread_band(&past)
        );
    }

    #[test]
    fn budgets_and_debts_bound_the_value() {
        let b = budget(100.0, None);
        assert_eq!(
            judge(85.0, &b, &[]).verdict,
            Verdict::Warn,
            "past 80 % of the budget"
        );
        assert_eq!(judge(101.0, &b, &[]).verdict, Verdict::Fail, "over budget");
        let in_debt = budget(100.0, Some(200.0));
        assert_eq!(
            judge(150.0, &in_debt, &[]).verdict,
            Verdict::Warn,
            "within the debt"
        );
        let over = judge(201.0, &in_debt, &[]);
        assert_eq!(over.verdict, Verdict::Fail);
        assert!(over.reasons[0].contains("debt"), "{:?}", over.reasons);
    }

    #[test]
    fn quantiles_interpolate() {
        assert_eq!(median(&[]), None);
        assert_eq!(median(&[3.0, 1.0, 2.0]), Some(2.0));
        assert_eq!(median(&[1.0, 2.0, 3.0, 4.0]), Some(2.5));
        assert_eq!(quantile(&[0.0, 10.0], 0.25), Some(2.5));
    }

    #[test]
    fn options_are_read() {
        let args: Vec<String> = ["--force", "--only", "mesh", "--record", "7"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let (options, rest) = parse_options(&args).expect("valid");
        assert!(options.force && options.record);
        assert_eq!(options.only.as_deref(), Some("mesh"));
        assert_eq!(rest, ["7"]);
        assert!(parse_options(&["--only".to_owned()]).is_err());
    }

    #[test]
    fn a_budget_reads_its_row() {
        assert_eq!(row_path(&budget(1.0, None)).as_deref(), Some("f/A"));
    }
}

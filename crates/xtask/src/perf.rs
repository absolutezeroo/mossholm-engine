//! `cargo xtask perf`: performance budgets as data and the regression gate
//! (`reports/Performance regression tooling.md`). The budgets live in `perf/budgets.json`, one
//! entry per measured quantity with its source, its absolute budget, the debt already accepted
//! over it and why the number is what it is; `perf budgets --check` validates the file (in
//! `cargo xtask ci`). `perf gate` measures the `gate` suite and judges it against the budgets
//! and this machine's history (`perf/history/<machine>.jsonl`), `perf calibrate` gives the
//! history its first runs, `perf accept` records a cost accepted on purpose, `perf report`
//! draws every machine's history (`target/perf/index.html` and `LATEST.md`).

mod budgets;
mod divan;
pub(crate) mod gate;
pub(crate) mod history;
pub(crate) mod machine;
mod report;

use crate::{Result, workspace_root};

pub use budgets::{Budgets, DEFAULT_TOLERANCE, Judged};

pub const USAGE: &str = "perf budgets --check | gate [--only TEXT] [--force] [--record] | calibrate [RUNS] [--only TEXT] [--force] | accept <id> --reason TEXT | report
  budgets --check  validates perf/budgets.json: ids unique, numbers in range, every debt dated, every
                   divan source an existing bench function, every tool metric a known one; lists
                   the debts. `fly-bench` and `load-test` judge theirs at the end of a run
  gate             runs the `gate` budgets' divan benches (high priority, after checking no compiler
                   runs), judges each median against its budget (and accepted debt) and against the
                   machine's last runs (+10 % warns, +25 % fails, beyond the history's own spread),
                   measures a failure once more, prints the table and records the run in
                   perf/history/<machine>.jsonl when the measured crates are committed (--record
                   forces it); fails when a case fails
  calibrate        RUNS (default 10) recorded gate runs, then each case's spread and the tolerance
                   it suggests: run it once on a new machine, idle
  accept           records that <id>'s current cost is meant: later runs compare from there
  report           target/perf/index.html (one offline page: each quantity of each machine's
                   history against its budget and debt, each load test plan's tick, send and
                   memory, the quantities nearest their budget, the largest changes) and
                   target/perf/LATEST.md (the same tables)";

/// The budgets file, relative to the workspace root.
pub const BUDGETS_FILE: &str = "perf/budgets.json";

pub fn run(args: &[String]) -> Result<()> {
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["budgets", "--check"] => check_budgets(),
        ["gate", ..] => {
            let (options, rest) = gate::parse_options(args.get(1..).unwrap_or_default())?;
            if rest.is_empty() {
                gate::gate(&options)
            } else {
                Err(format!("perf gate: unknown arguments `{}`", rest.join(" ")))
            }
        }
        ["calibrate", ..] => {
            let (options, rest) = gate::parse_options(args.get(1..).unwrap_or_default())?;
            let runs = match rest.as_slice() {
                [] => gate::CALIBRATION_RUNS,
                [runs] => runs
                    .parse()
                    .ok()
                    .filter(|n| (2..=50).contains(n))
                    .ok_or("perf calibrate: RUNS is a whole number from 2 to 50")?,
                _ => {
                    return Err(format!(
                        "perf calibrate: unknown arguments `{}`",
                        rest.join(" ")
                    ));
                }
            };
            gate::calibrate(&options, runs)
        }
        ["accept", id, "--reason", reason] => gate::accept(id, reason),
        ["report"] => report::write(&workspace_root()),
        _ => Err(format!(
            "perf: unknown arguments `{}`\n{USAGE}",
            args.join(" ")
        )),
    }
}

/// Loads `perf/budgets.json` and checks every entry against the workspace, listing every
/// problem at once.
pub fn check_budgets() -> Result<()> {
    let root = workspace_root();
    let budgets = Budgets::load(&root.join(BUDGETS_FILE))?;
    let problems = budgets.check_sources(&root);
    if problems.is_empty() {
        println!("perf: {} budgets checked", budgets.entries.len());
        for budget in &budgets.entries {
            if let (Some(debt), Some(since)) = (budget.debt, &budget.debt_since) {
                let (id, unit) = (&budget.id, &budget.unit);
                println!(
                    "  debt since {since}: {id}, {debt} {unit} for {}",
                    budget.budget
                );
            }
        }
        Ok(())
    } else {
        Err(format!(
            "{BUDGETS_FILE}: {} problem(s):\n  {}",
            problems.len(),
            problems.join("\n  ")
        ))
    }
}

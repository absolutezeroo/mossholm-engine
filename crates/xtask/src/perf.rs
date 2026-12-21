//! `cargo xtask perf`: performance budgets as data and the regression gate
//! (`reports/Performance regression tooling.md`). The budgets live in `perf/budgets.json`, one
//! entry per measured quantity with its source, its absolute budget, the debt already accepted
//! over it and why the number is what it is; `perf budgets --check` validates the file (in
//! `cargo xtask ci`).

mod budgets;

use crate::{Result, workspace_root};

pub use budgets::Budgets;

pub const USAGE: &str = "perf budgets --check\n  validates perf/budgets.json: ids unique, numbers in range, every divan source an existing\n  bench function, every tool metric a known one";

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
        Ok(())
    } else {
        Err(format!(
            "{BUDGETS_FILE}: {} problem(s):\n  {}",
            problems.len(),
            problems.join("\n  ")
        ))
    }
}

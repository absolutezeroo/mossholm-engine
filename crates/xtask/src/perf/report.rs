//! `cargo xtask perf report`: the trend page of every machine's history (stage 6 of
//! `reports/Performance regression tooling.md`). Writes `target/perf/index.html`, one
//! self-contained offline page (inline SVG, no script), and `target/perf/LATEST.md`: per
//! machine, each gate quantity's medians over its runs against its budget and debt, each load
//! test plan's tick, send and memory, then two tables: the quantities nearest or past their
//! budget, and the largest changes from their baseline. Std only, like the code map.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use super::budgets::{Budget, Budgets};
use super::gate::median;
use super::history::{BASELINE_RUNS, Entry, History, Verdict};
use crate::Result;

/// One point of a series: where it comes from and its value.
#[derive(Debug, Clone, PartialEq)]
pub struct Point {
    pub date: String,
    pub commit: String,
    pub value: f64,
    /// Failed, or a load test whose bots fell behind: drawn hollow, never a baseline.
    pub flagged: bool,
}

/// A quantity over the runs of one machine, with the lines it is judged by.
#[derive(Debug, Clone, PartialEq)]
pub struct Series {
    pub id: String,
    pub unit: String,
    pub budget: Option<f64>,
    pub debt: Option<f64>,
    pub points: Vec<Point>,
}

impl Series {
    /// The last value against its budget (1.0: at the budget).
    fn budget_ratio(&self) -> Option<f64> {
        let last = self.points.last()?.value;
        self.budget.filter(|b| *b > 0.0).map(|b| last / b)
    }

    /// The last value's change from the median of the unflagged runs before it.
    fn change(&self) -> Option<f64> {
        let (last, before) = self.points.split_last()?;
        let past: Vec<f64> = before
            .iter()
            .rev()
            .filter(|p| !p.flagged)
            .take(BASELINE_RUNS)
            .map(|p| p.value)
            .collect();
        median(&past)
            .filter(|m| *m > 0.0)
            .map(|m| last.value / m - 1.0)
    }
}

/// The load test numbers drawn per plan. The first one has a budget, `tick_p99_ms`'s.
const LOAD_METRICS: &[(&str, &str)] = &[
    (TICK_P99, "µs"),
    ("tick_p50_us", "µs"),
    ("send_p99_us", "µs"),
    ("working_set_mib", "MiB"),
    ("packet_bytes_p99", "bytes"),
];
const TICK_P99: &str = "tick_p99_us";

/// Every series of one machine's history: the gate's quantities in the budgets' order, then
/// each load test plan's metrics.
pub fn series(budgets: &Budgets, history: &History) -> Vec<Series> {
    let mut all: Vec<Series> = budgets
        .entries
        .iter()
        .map(|budget| gate_series(budget, history))
        .filter(|s| !s.points.is_empty())
        .collect();
    let mut plans: Vec<&str> = Vec::new();
    for entry in &history.entries {
        if let Entry::Load { plan, .. } = entry
            && !plans.contains(&plan.as_str())
        {
            plans.push(plan);
        }
    }
    let tick = budgets.metric("load-test", "tick_p99_ms");
    for plan in plans {
        for &(name, unit) in LOAD_METRICS {
            let budget = tick
                .filter(|_| name == TICK_P99)
                .map(|tick| tick.budget * 1_000.0);
            let points: Vec<Point> = history
                .entries
                .iter()
                .filter_map(|entry| match entry {
                    Entry::Load {
                        date,
                        commit,
                        plan: p,
                        saturated,
                        metrics,
                        ..
                    } if p == plan => {
                        metrics
                            .iter()
                            .find(|(n, _)| n == name)
                            .map(|(_, value)| Point {
                                date: date.clone(),
                                commit: commit.clone(),
                                value: *value,
                                flagged: *saturated,
                            })
                    }
                    _ => None,
                })
                .collect();
            if !points.is_empty() {
                all.push(Series {
                    id: format!("load {plan} {name}"),
                    unit: unit.to_owned(),
                    budget,
                    debt: None,
                    points,
                });
            }
        }
    }
    all
}

fn gate_series(budget: &Budget, history: &History) -> Series {
    let points = history
        .entries
        .iter()
        .filter_map(|entry| match entry {
            Entry::Run {
                date,
                commit,
                cases,
                ..
            } => cases.iter().find(|c| c.id == budget.id).map(|case| Point {
                date: date.clone(),
                commit: commit.clone(),
                value: case.median_us,
                flagged: case.verdict == Verdict::Fail,
            }),
            Entry::Accept { .. } | Entry::Load { .. } => None,
        })
        .collect();
    Series {
        id: budget.id.clone(),
        unit: budget.unit.clone(),
        budget: Some(budget.budget),
        debt: budget.debt,
        points,
    }
}

const WIDTH: f64 = 560.0;
const HEIGHT: f64 = 140.0;
const MARGIN: f64 = 8.0;

/// One series as an inline SVG: the values joined in run order (hollow points flagged), the
/// budget as a red dashed line and the debt as an orange one.
pub fn chart(series: &Series) -> String {
    let top = series
        .points
        .iter()
        .map(|p| p.value)
        .chain(series.budget)
        .chain(series.debt)
        .fold(0.0_f64, f64::max)
        * 1.1;
    let top = if top > 0.0 { top } else { 1.0 };
    let count = series.points.len();
    let x = |i: usize| {
        if count < 2 {
            WIDTH / 2.0
        } else {
            MARGIN + (WIDTH - 2.0 * MARGIN) * i as f64 / (count - 1) as f64
        }
    };
    let y = |value: f64| HEIGHT - MARGIN - (HEIGHT - 2.0 * MARGIN) * value / top;
    let mut svg = format!(
        r#"<svg viewBox="0 0 {WIDTH} {HEIGHT}" width="{WIDTH}" height="{HEIGHT}" role="img">"#
    );
    for (value, colour) in [(series.budget, "#c62828"), (series.debt, "#ef6c00")] {
        if let Some(value) = value {
            let _ = write!(
                svg,
                r#"<line x1="0" x2="{WIDTH}" y1="{y:.1}" y2="{y:.1}" stroke="{colour}" stroke-dasharray="4 3"/>"#,
                y = y(value)
            );
        }
    }
    let line: Vec<String> = series
        .points
        .iter()
        .enumerate()
        .map(|(i, p)| format!("{:.1},{:.1}", x(i), y(p.value)))
        .collect();
    let _ = write!(
        svg,
        r##"<polyline fill="none" stroke="#1565c0" stroke-width="1.5" points="{}"/>"##,
        line.join(" ")
    );
    for (i, point) in series.points.iter().enumerate() {
        let fill = if point.flagged { "white" } else { "#1565c0" };
        let _ = write!(
            svg,
            r##"<circle cx="{:.1}" cy="{:.1}" r="3" fill="{fill}" stroke="#1565c0"><title>{} {} {}</title></circle>"##,
            x(i),
            y(point.value),
            escape(&point.date),
            escape(&point.commit),
            number(point.value)
        );
    }
    svg.push_str("</svg>");
    svg
}

/// A value as the page prints it: whole above 100, else three significant digits.
fn number(value: f64) -> String {
    if value.abs() >= 100.0 {
        format!("{value:.0}")
    } else {
        format!("{value:.3}")
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The rows of the two tables: nearest or past budget first, then largest change.
fn rankings(series: &[Series]) -> (Vec<(&Series, f64)>, Vec<(&Series, f64)>) {
    let mut budget: Vec<(&Series, f64)> = series
        .iter()
        .filter_map(|s| s.budget_ratio().map(|r| (s, r)))
        .collect();
    budget.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut change: Vec<(&Series, f64)> = series
        .iter()
        .filter_map(|s| s.change().map(|c| (s, c)))
        .collect();
    change.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
    (budget, change)
}

/// The page for `machines` (each a name and its series).
pub fn html(machines: &[(String, Vec<Series>)], generated: &str) -> String {
    let mut page = String::from(
        "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>Mossholm performance</title><style>body{font-family:sans-serif;margin:2em;max-width:1200px}table{border-collapse:collapse;margin:1em 0}td,th{border:1px solid #ccc;padding:2px 8px;text-align:right}td:first-child,th:first-child{text-align:left}.over{color:#c62828;font-weight:bold}.grid{display:flex;flex-wrap:wrap;gap:1em}.grid figure{margin:0}figcaption{font-size:90%}</style></head><body><h1>Mossholm performance</h1>",
    );
    let _ = write!(
        page,
        "<p>Generated {} by <code>cargo xtask perf report</code> from <code>perf/history/</code> and <code>perf/budgets.json</code>. Blue: the values in run order (hollow: failed, or a load test whose bots fell behind); red dashes: the budget; orange dashes: an accepted debt.</p>",
        escape(generated)
    );
    for (machine, series) in machines {
        let _ = write!(page, "<h2>Machine {}</h2>", escape(machine));
        let (budget, change) = rankings(series);
        page.push_str("<h3>Nearest their budget</h3><table><tr><th>quantity</th><th>last</th><th>budget</th><th>last / budget</th></tr>");
        for (s, ratio) in budget {
            let _ = write!(
                page,
                "<tr><td>{}</td><td>{} {}</td><td>{}</td><td class=\"{}\">{:.2}</td></tr>",
                escape(&s.id),
                s.points
                    .last()
                    .map_or_else(String::new, |p| number(p.value)),
                escape(&s.unit),
                s.budget.map_or_else(String::new, number),
                if ratio > 1.0 { "over" } else { "" },
                ratio
            );
        }
        page.push_str("</table><h3>Largest changes from their baseline</h3><table><tr><th>quantity</th><th>last</th><th>change</th></tr>");
        for (s, change) in change {
            let _ = write!(
                page,
                "<tr><td>{}</td><td>{} {}</td><td>{:+.1} %</td></tr>",
                escape(&s.id),
                s.points
                    .last()
                    .map_or_else(String::new, |p| number(p.value)),
                escape(&s.unit),
                change * 100.0
            );
        }
        page.push_str("</table><div class=\"grid\">");
        for s in series {
            let _ = write!(
                page,
                "<figure>{}<figcaption>{} ({}, {} runs)</figcaption></figure>",
                chart(s),
                escape(&s.id),
                escape(&s.unit),
                s.points.len()
            );
        }
        page.push_str("</div>");
    }
    page.push_str("</body></html>\n");
    page
}

/// The same tables in Markdown, for a PR or a session.
pub fn latest(machines: &[(String, Vec<Series>)]) -> String {
    let mut text = String::from("# Performance, latest\n");
    for (machine, series) in machines {
        let _ = writeln!(text, "\n## Machine {machine}\n");
        let (budget, change) = rankings(series);
        text.push_str("| Quantity | Last | Budget | Last / budget |\n|---|---|---|---|\n");
        for (s, ratio) in budget {
            let _ = writeln!(
                text,
                "| {} | {} {} | {} | {}{:.2}{} |",
                s.id,
                s.points
                    .last()
                    .map_or_else(String::new, |p| number(p.value)),
                s.unit,
                s.budget.map_or_else(String::new, number),
                if ratio > 1.0 { "**" } else { "" },
                ratio,
                if ratio > 1.0 { "**" } else { "" }
            );
        }
        text.push_str("\n| Quantity | Last | Change from baseline |\n|---|---|---|\n");
        for (s, change) in change {
            let _ = writeln!(
                text,
                "| {} | {} {} | {:+.1} % |",
                s.id,
                s.points
                    .last()
                    .map_or_else(String::new, |p| number(p.value)),
                s.unit,
                change * 100.0
            );
        }
    }
    text
}

/// Reads every machine's history and the budgets under `root`, writes both files.
pub fn write(root: &Path) -> Result<()> {
    let budgets = Budgets::load(&root.join(super::BUDGETS_FILE))?;
    let folder = root.join("perf").join("history");
    let mut files: Vec<_> = fs::read_dir(&folder)
        .map_err(|e| format!("cannot read {}: {e}", folder.display()))?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.extension().is_some_and(|e| e == "jsonl"))
        .collect();
    files.sort();
    let machines = files
        .iter()
        .map(|path| {
            let name = path
                .file_stem()
                .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
            History::load(path).map(|history| (name, series(&budgets, &history)))
        })
        .collect::<Result<Vec<_>>>()?;
    let out = root.join("target").join("perf");
    fs::create_dir_all(&out).map_err(|e| format!("cannot create {}: {e}", out.display()))?;
    let generated = super::history::now_utc();
    for (name, text) in [
        ("index.html", html(&machines, &generated)),
        ("LATEST.md", latest(&machines)),
    ] {
        let path = out.join(name);
        fs::write(&path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        println!("  wrote {}", path.display());
    }
    Ok(())
}

#[cfg(test)]
mod tests;

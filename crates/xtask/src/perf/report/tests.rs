use super::*;
use crate::perf::budgets::{Source, Suite};
use crate::perf::history::Case;

fn budget(id: &str, budget: f64, debt: Option<f64>) -> Budget {
    Budget {
        id: id.into(),
        unit: "µs".into(),
        budget,
        warn_fraction: 0.8,
        tolerance: 0.10,
        debt,
        debt_since: debt.map(|_| "2026-12-21".to_owned()),
        source: Source::Divan {
            package: "p".into(),
            bench: "b".into(),
            function: "f".into(),
            arg: None,
        },
        suite: Suite::Gate,
        owner: "o".into(),
        why: "w".into(),
    }
}

fn run(commit: &str, cases: &[(&str, f64, Verdict)]) -> Entry {
    Entry::Run {
        date: "2026-12-21T00:00:00Z".into(),
        commit: commit.into(),
        dirty: false,
        rustc: "rustc".into(),
        power: None,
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

fn load(plan: &str, saturated: bool, tick_p99: f64) -> Entry {
    Entry::Load {
        date: "2026-12-21T00:00:00Z".into(),
        commit: "c".into(),
        dirty: false,
        plan: plan.into(),
        label: "crowd".into(),
        saturated,
        pass: false,
        metrics: vec![("tick_p99_us".into(), tick_p99)],
    }
}

fn fixture() -> (Budgets, History) {
    let budgets = Budgets {
        entries: vec![
            budget("mesh", 1_000.0, Some(2_600.0)),
            budget("gen", 1_500.0, None),
            budget("never-run", 10.0, None),
            Budget {
                unit: "ms".into(),
                suite: Suite::Full,
                source: Source::Metric {
                    tool: "load-test".into(),
                    name: "tick_p99_ms".into(),
                },
                ..budget("tick", 16.0, None)
            },
        ],
    };
    let history = History {
        entries: vec![
            run(
                "a",
                &[
                    ("mesh", 2_000.0, Verdict::Pass),
                    ("gen", 3_000.0, Verdict::Fail),
                ],
            ),
            run(
                "b",
                &[
                    ("mesh", 2_100.0, Verdict::Pass),
                    ("gen", 600.0, Verdict::Pass),
                ],
            ),
            load("100b", false, 10_000.0),
            load("100b", true, 17_000.0),
        ],
    };
    (budgets, history)
}

/// Each gate quantity is a series in the budgets' order (a quantity never run is left
/// out), failed runs flagged; each load test plan adds its metrics, its saturated runs
/// flagged, the tick held to 16 ms.
#[test]
fn the_history_becomes_one_series_per_quantity() {
    let (budgets, history) = fixture();
    let series = series(&budgets, &history);
    let ids: Vec<&str> = series.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["mesh", "gen", "load 100b tick_p99_us"]);
    assert_eq!(series[0].debt, Some(2_600.0));
    assert_eq!(
        series[1]
            .points
            .iter()
            .map(|p| p.flagged)
            .collect::<Vec<_>>(),
        [true, false]
    );
    assert_eq!(series[2].budget, Some(16_000.0));
    assert_eq!(
        series[2]
            .points
            .iter()
            .map(|p| p.flagged)
            .collect::<Vec<_>>(),
        [false, true]
    );
}

/// The tables rank by last value over budget and by change from the unflagged runs before.
#[test]
fn the_tables_rank_budget_and_change() {
    let (budgets, history) = fixture();
    let series = series(&budgets, &history);
    let (budget, change) = rankings(&series);
    assert_eq!(budget[0].0.id, "mesh", "2100 over a budget of 1000");
    assert!((budget[0].1 - 2.1).abs() < 1e-9);
    // `gen`'s only earlier run failed: no baseline; the load's saturated last run compares
    // with the run before (+70 %), `mesh` +5 %.
    let changes: Vec<(&str, i64)> = change
        .iter()
        .map(|(s, c)| (s.id.as_str(), (c * 100.0).round() as i64))
        .collect();
    assert_eq!(changes, [("load 100b tick_p99_us", 70), ("mesh", 5)]);
    let text = latest(&[("m".into(), series.clone())]);
    assert!(
        text.contains("| mesh | 2100 µs | 1000 | **2.10** |"),
        "{text}"
    );
}

/// The page is self-contained: a chart per series with its budget and debt lines, values
/// escaped, no script and no remote resource.
#[test]
fn the_page_draws_every_series_offline() {
    let (budgets, history) = fixture();
    let machines = vec![("<m>".to_owned(), series(&budgets, &history))];
    let page = html(&machines, "2026-12-21T00:00:00Z");
    assert_eq!(page.matches("<svg").count(), 3);
    assert!(page.contains("stroke=\"#c62828\""), "a budget line");
    assert!(page.contains("stroke=\"#ef6c00\""), "a debt line");
    assert!(page.contains("Machine &lt;m&gt;"));
    assert!(!page.contains("<script"));
    assert!(!page.contains("http"));
}

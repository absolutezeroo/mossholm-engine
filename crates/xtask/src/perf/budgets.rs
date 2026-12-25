//! `perf/budgets.json`: what each measured quantity may cost. JSON rather than RON because
//! xtask stays dependency-free and already reads JSON (`crate::json`); each entry says why
//! in its `why` field.

use std::fs;
use std::path::Path;

use crate::Result;
use crate::json::Json;

/// The metrics the tools of a later stage report, by tool: a `metric` source must name one.
pub const TOOL_METRICS: &[(&str, &[&str])] = &[
    ("fly-bench", &["frame_p99_ms", "mesh_allocator_slabs_size"]),
    ("load-test", &["tick_p99_ms"]),
];

/// Units a budget may be expressed in.
pub const UNITS: &[&str] = &["us", "ms", "count", "bytes"];

/// Regression band of the gate when an entry gives none: +10 %.
pub const DEFAULT_TOLERANCE: f64 = 0.10;

/// Share of the budget past which a value warns when an entry gives none.
pub const DEFAULT_WARN_FRACTION: f64 = 0.8;

#[derive(Debug, Clone, PartialEq)]
pub struct Budgets {
    pub entries: Vec<Budget>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Budget {
    /// Stable name of the quantity (`mesh-greedy-rough`), also its key in the history.
    pub id: String,
    pub unit: String,
    /// The most the quantity may cost (lower is better for every entry).
    pub budget: f64,
    /// Above `warn_fraction × budget` the value warns.
    pub warn_fraction: f64,
    /// Relative change from the machine's recent runs past which the gate warns.
    pub tolerance: f64,
    /// The value already accepted over budget, if any: until it is paid, the gate fails only
    /// past it (and warns past the budget).
    pub debt: Option<f64>,
    pub source: Source,
    pub suite: Suite,
    /// The module whose work it measures.
    pub owner: String,
    pub why: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// A divan bench: `cargo bench -p <package> --bench <bench>`, the row `function` (and
    /// `arg`, as divan prints it) of its table.
    Divan {
        package: String,
        bench: String,
        function: String,
        arg: Option<String>,
    },
    /// A number another tool reports (`fly-bench`, `load-test`).
    Metric { tool: String, name: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Suite {
    /// Run by `perf gate` (minutes, no window).
    Gate,
    /// Run by the full suite at each roadmap step (a window, the load test).
    Full,
}

impl Budgets {
    pub fn load(path: &Path) -> Result<Self> {
        let text =
            fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        Self::parse(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Parses the file, listing every malformed entry at once.
    pub fn parse(text: &str) -> Result<Self> {
        let json = Json::parse(text)?;
        let items = json
            .get("budgets")
            .and_then(Json::as_array)
            .ok_or("expected an object with a `budgets` array")?;
        let mut entries = Vec::new();
        let mut problems = Vec::new();
        for (index, item) in items.iter().enumerate() {
            match Budget::parse(item) {
                Ok(budget) => entries.push(budget),
                Err(e) => problems.push(format!("entry {index}: {e}")),
            }
        }
        let mut ids: Vec<&str> = entries.iter().map(|b| b.id.as_str()).collect();
        ids.sort_unstable();
        for pair in ids.windows(2) {
            if let [a, b] = pair
                && a == b
            {
                problems.push(format!("id `{a}` appears twice"));
            }
        }
        if problems.is_empty() {
            Ok(Self { entries })
        } else {
            Err(problems.join("; "))
        }
    }

    /// Every source checked against the workspace at `root`: a divan source names a
    /// `[[bench]]` of its package and a function of that bench's file; a metric is one its
    /// tool reports.
    pub fn check_sources(&self, root: &Path) -> Vec<String> {
        let mut problems = Vec::new();
        for entry in &self.entries {
            match &entry.source {
                Source::Divan {
                    package,
                    bench,
                    function,
                    ..
                } => {
                    let crate_dir = root.join("crates").join(package);
                    let manifest = fs::read_to_string(crate_dir.join("Cargo.toml"));
                    let declared = manifest.as_deref().is_ok_and(|m| declares_bench(m, bench));
                    if !declared {
                        problems.push(format!(
                            "`{}`: package `{package}` has no bench `{bench}`",
                            entry.id
                        ));
                        continue;
                    }
                    let file = crate_dir.join("benches").join(format!("{bench}.rs"));
                    let defines = fs::read_to_string(&file)
                        .is_ok_and(|source| source.contains(&format!("fn {function}(")));
                    if !defines {
                        problems.push(format!(
                            "`{}`: {} has no function `{function}`",
                            entry.id,
                            file.display()
                        ));
                    }
                }
                Source::Metric { tool, name } => {
                    let known = TOOL_METRICS
                        .iter()
                        .find(|(t, _)| t == tool)
                        .is_some_and(|(_, names)| names.contains(&name.as_str()));
                    if !known {
                        problems.push(format!(
                            "`{}`: `{tool}` reports no metric `{name}`",
                            entry.id
                        ));
                    }
                }
            }
        }
        problems
    }

    /// The entries the gate runs.
    pub fn gate(&self) -> impl Iterator<Item = &Budget> {
        self.entries.iter().filter(|b| b.suite == Suite::Gate)
    }
}

/// Whether `manifest` declares a `[[bench]]` named `bench` (a `name = "<bench>"` line inside
/// a `[[bench]]` table).
fn declares_bench(manifest: &str, bench: &str) -> bool {
    let mut in_bench = false;
    for line in manifest.lines().map(str::trim) {
        if line.starts_with('[') {
            in_bench = line == "[[bench]]";
        } else if in_bench && line.replace(' ', "") == format!("name=\"{bench}\"") {
            return true;
        }
    }
    false
}

impl Budget {
    fn parse(json: &Json) -> Result<Self> {
        let text = |key: &str| -> Result<String> {
            json.get(key)
                .and_then(Json::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .ok_or(format!("`{key}` must be a non-empty string"))
        };
        let number = |key: &str| -> Result<Option<f64>> {
            match json.get(key) {
                None | Some(Json::Null) => Ok(None),
                Some(value) => value
                    .as_f64()
                    .filter(|n| n.is_finite())
                    .map(Some)
                    .ok_or(format!("`{key}` must be a number")),
            }
        };
        let id = text("id")?;
        let in_id = |e: String| format!("`{id}`: {e}");
        let unit = text("unit").map_err(in_id)?;
        if !UNITS.contains(&unit.as_str()) {
            return Err(in_id(format!("unit `{unit}` is not one of {UNITS:?}")));
        }
        let budget = number("budget")
            .map_err(in_id)?
            .filter(|b| *b > 0.0)
            .ok_or_else(|| in_id("`budget` must be a positive number".into()))?;
        let warn_fraction = number("warn_fraction")
            .map_err(in_id)?
            .unwrap_or(DEFAULT_WARN_FRACTION);
        if !(warn_fraction > 0.0 && warn_fraction <= 1.0) {
            return Err(in_id("`warn_fraction` must be in (0, 1]".into()));
        }
        let tolerance = number("tolerance")
            .map_err(in_id)?
            .unwrap_or(DEFAULT_TOLERANCE);
        if !(tolerance > 0.0 && tolerance < 1.0) {
            return Err(in_id("`tolerance` must be in (0, 1)".into()));
        }
        let debt = number("debt").map_err(in_id)?;
        if debt.is_some_and(|d| d <= budget) {
            return Err(in_id(
                "`debt` must be over the budget (or absent once paid)".into(),
            ));
        }
        let suite = match text("suite").map_err(in_id)?.as_str() {
            "gate" => Suite::Gate,
            "full" => Suite::Full,
            other => return Err(in_id(format!("suite `{other}` is not `gate` or `full`"))),
        };
        let source = Source::parse(json.get("source")).map_err(in_id)?;
        if suite == Suite::Gate && !matches!(source, Source::Divan { .. }) {
            return Err(in_id("the gate runs divan benches only".into()));
        }
        if suite == Suite::Gate && unit != "us" {
            return Err(in_id("a gate budget is in `us` (divan medians)".into()));
        }
        Ok(Self {
            unit,
            budget,
            warn_fraction,
            tolerance,
            debt,
            source,
            suite,
            owner: text("owner").map_err(in_id)?,
            why: text("why").map_err(in_id)?,
            id,
        })
    }
}

impl Source {
    fn parse(json: Option<&Json>) -> Result<Self> {
        let json = json.ok_or("`source` is missing")?;
        let field = |object: &Json, key: &str| -> Result<String> {
            object
                .get(key)
                .and_then(Json::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .ok_or(format!("`source` needs a non-empty `{key}`"))
        };
        if let Some(divan) = json.get("divan") {
            Ok(Self::Divan {
                package: field(divan, "package")?,
                bench: field(divan, "bench")?,
                function: field(divan, "function")?,
                arg: divan.get("arg").and_then(Json::as_str).map(str::to_owned),
            })
        } else if let Some(metric) = json.get("metric") {
            Ok(Self::Metric {
                tool: field(metric, "tool")?,
                name: field(metric, "name")?,
            })
        } else {
            Err("`source` must be `{\"divan\": ..}` or `{\"metric\": ..}`".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(fields: &str) -> String {
        format!("{{\"budgets\": [{{{fields}}}]}}")
    }

    const DIVAN: &str = r#""id": "mesh", "unit": "us", "budget": 1000, "suite": "gate",
        "owner": "game_voxel::mesher", "why": "streaming",
        "source": {"divan": {"package": "game_voxel", "bench": "greedy", "function": "greedy", "arg": "Rough"}}"#;

    #[test]
    fn a_divan_entry_parses_with_its_defaults() {
        let budgets = Budgets::parse(&entry(DIVAN)).expect("valid");
        let [budget] = budgets.entries.as_slice() else {
            panic!("one entry");
        };
        assert_eq!(budget.tolerance, DEFAULT_TOLERANCE);
        assert_eq!(budget.warn_fraction, DEFAULT_WARN_FRACTION);
        assert_eq!(budget.debt, None);
        assert_eq!(
            budget.source,
            Source::Divan {
                package: "game_voxel".into(),
                bench: "greedy".into(),
                function: "greedy".into(),
                arg: Some("Rough".into()),
            }
        );
    }

    /// Every malformed entry is named, not only the first.
    #[test]
    fn every_problem_is_listed() {
        let text = format!(
            "{{\"budgets\": [{{{DIVAN}}}, {{{DIVAN}}}, {{\"id\": \"x\", \"unit\": \"hours\"}}, \
             {{{}}}]}}",
            DIVAN
                .replace("\"budget\": 1000", "\"budget\": 1000, \"debt\": 500")
                .replace("\"mesh\"", "\"other\"")
        );
        let error = Budgets::parse(&text).expect_err("invalid");
        assert!(error.contains("unit `hours`"), "{error}");
        assert!(error.contains("`debt` must be over the budget"), "{error}");
        assert!(error.contains("id `mesh` appears twice"), "{error}");
    }

    #[test]
    fn numbers_are_bounded() {
        for (from, to, message) in [
            (
                "\"budget\": 1000",
                "\"budget\": 0",
                "`budget` must be a positive",
            ),
            (
                "\"budget\": 1000",
                "\"budget\": 1000, \"tolerance\": 1.5",
                "`tolerance`",
            ),
            (
                "\"budget\": 1000",
                "\"budget\": 1000, \"warn_fraction\": 0",
                "`warn_fraction`",
            ),
            (
                "\"suite\": \"gate\"",
                "\"suite\": \"nightly\"",
                "suite `nightly`",
            ),
        ] {
            let error = Budgets::parse(&entry(&DIVAN.replace(from, to))).expect_err(message);
            assert!(error.contains(message), "{error}");
        }
    }

    #[test]
    fn the_gate_runs_divan_benches_only() {
        let metric = DIVAN.replace(
            r#"{"divan": {"package": "game_voxel", "bench": "greedy", "function": "greedy", "arg": "Rough"}}"#,
            r#"{"metric": {"tool": "fly-bench", "name": "frame_p99_ms"}}"#,
        );
        let error = Budgets::parse(&entry(&metric)).expect_err("a metric in the gate");
        assert!(error.contains("divan benches only"), "{error}");
        let full = metric.replace("\"suite\": \"gate\"", "\"suite\": \"full\"");
        assert!(Budgets::parse(&entry(&full)).is_ok());
    }

    #[test]
    fn bench_tables_are_found_in_manifests() {
        let manifest = "[package]\nname = \"greedy\"\n\n[[bench]]\nname = \"mesher\"\nharness = false\n\n[[bench]]\nname=\"light\"\n";
        assert!(declares_bench(manifest, "mesher"));
        assert!(declares_bench(manifest, "light"));
        assert!(
            !declares_bench(manifest, "greedy"),
            "the package's name is no bench"
        );
    }

    /// The shipped file is valid and every source exists.
    #[test]
    fn the_shipped_budgets_check() {
        let root = crate::workspace_root();
        let budgets = Budgets::load(&root.join(crate::perf::BUDGETS_FILE)).expect("valid file");
        assert_eq!(budgets.check_sources(&root), Vec::<String>::new());
        assert!(
            budgets
                .entries
                .iter()
                .filter(|b| b.suite == Suite::Gate)
                .count()
                >= 6
        );
    }

    #[test]
    fn a_missing_bench_or_function_is_named() {
        let root = crate::workspace_root();
        let missing = Budgets::parse(&entry(&DIVAN.replace(
            "\"function\": \"greedy\"",
            "\"function\": \"no_such_bench\"",
        )))
        .expect("valid entry");
        let problems = missing.check_sources(&root);
        assert!(
            problems
                .iter()
                .any(|p| p.contains("no function `no_such_bench`")),
            "{problems:?}"
        );
        let metric = Budgets::parse(&entry(
            &DIVAN
                .replace(
                    r#"{"divan": {"package": "game_voxel", "bench": "greedy", "function": "greedy", "arg": "Rough"}}"#,
                    r#"{"metric": {"tool": "fly-bench", "name": "fps"}}"#,
                )
                .replace("\"suite\": \"gate\"", "\"suite\": \"full\""),
        ))
        .expect("valid entry");
        assert_eq!(
            metric.check_sources(&root),
            ["`mesh`: `fly-bench` reports no metric `fps`"]
        );
    }
}

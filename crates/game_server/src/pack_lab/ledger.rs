//! What was checked of a pack and what was not ([`Ledger`]). A check is one promise of one thing, a tool's wear by
//! mining for example: played, it passed or failed; the others are holes, each with its reason. A hole is shown, and
//! never counted as a pass.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use serde_json::{Value, json};

/// Version of the form of [`Ledger::to_json`].
const FORMAT: u32 = 1;

/// How a check ended.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Outcome {
    /// What came is what the files say.
    Passed,
    Failed {
        expected: String,
        found: String,
    },
    /// It could not be set up, and why.
    Blocked(String),
    /// The lab does not know how to play it.
    Missing,
    /// A scenario of the pack is about it, by its name.
    Elsewhere(String),
    /// There is nothing to play, and why.
    Excluded(String),
}

/// One check.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Entry {
    /// The full name of what it is about, `pack:name`.
    pub thing: String,
    /// What is checked of it: a section of its file, and after a dot which part of it.
    pub check: String,
    pub outcome: Outcome,
}

/// How many checks there are, all alike or not.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Count {
    /// All but the excluded ones.
    pub applicable: usize,
    /// Those that were played to their end, passed or failed.
    pub exercised: usize,
    pub passed: usize,
}

/// All the checks of a pack, by what they check, then by what they are about.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Ledger(Vec<Entry>);

impl Outcome {
    /// Its word, in the file and, in capitals, in the text.
    const fn name(&self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed { .. } => "failed",
            Self::Blocked(_) => "blocked",
            Self::Missing => "missing",
            Self::Elsewhere(_) => "elsewhere",
            Self::Excluded(_) => "excluded",
        }
    }

    /// What is told beside its word.
    fn detail(&self) -> Option<String> {
        match self {
            Self::Passed | Self::Missing => None,
            Self::Failed { expected, found } => Some(format!("{found}, expected {expected}")),
            Self::Blocked(why) | Self::Excluded(why) => Some(why.clone()),
            Self::Elsewhere(scenario) => Some(format!("the scenario `{scenario}`")),
        }
    }

    /// Whether whoever reads the ledger has something to do about it, or to know.
    const fn is_told(&self) -> bool {
        !matches!(self, Self::Passed | Self::Excluded(_))
    }
}

impl std::fmt::Display for Count {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self {
            applicable,
            exercised,
            passed,
        } = self;
        if *applicable == 0 {
            return f.write_str("N/A");
        }
        write!(
            f,
            "{exercised}/{applicable} exercised, {passed}/{applicable} passed"
        )
    }
}

impl Ledger {
    pub(super) fn new(mut entries: Vec<Entry>) -> Self {
        entries.sort_by(|a, b| (&a.check, &a.thing).cmp(&(&b.check, &b.thing)));
        Self(entries)
    }

    pub fn entries(&self) -> &[Entry] {
        &self.0
    }

    /// How many there are of `check`, or of all.
    #[must_use]
    pub fn count(&self, check: Option<&str>) -> Count {
        let mut count = Count::default();
        let these = (self.0.iter()).filter(|entry| check.is_none_or(|check| entry.check == check));
        for entry in these {
            let (applies, played) = match entry.outcome {
                Outcome::Passed | Outcome::Failed { .. } => (true, true),
                Outcome::Blocked(_) | Outcome::Missing | Outcome::Elsewhere(_) => (true, false),
                Outcome::Excluded(_) => (false, false),
            };
            count.applicable += usize::from(applies);
            count.exercised += usize::from(played);
            count.passed += usize::from(entry.outcome == Outcome::Passed);
        }
        count
    }

    /// Whether something does not do what its file says. A hole is no failure.
    #[must_use]
    pub fn failed(&self) -> bool {
        (self.0.iter()).any(|entry| matches!(entry.outcome, Outcome::Failed { .. }))
    }

    /// Each check with how many there are of it, then those that did not pass.
    #[must_use]
    pub fn to_text(&self) -> String {
        let checks: BTreeSet<&str> = self.0.iter().map(|entry| entry.check.as_str()).collect();
        let width = checks.iter().map(|check| check.len()).max().unwrap_or(0);
        let mut text = String::new();
        // Writing to a string cannot fail.
        for check in checks {
            let _ = writeln!(text, "{check:width$}  {}", self.count(Some(check)));
            let told =
                (self.0.iter()).filter(|entry| entry.check == check && entry.outcome.is_told());
            for entry in told {
                let word = entry.outcome.name().to_uppercase();
                let _ = write!(text, "  {word:9} {}", entry.thing);
                if let Some(detail) = entry.outcome.detail() {
                    let _ = write!(text, ": {detail}");
                }
                text.push('\n');
            }
        }
        let _ = writeln!(text, "{:width$}  {}", "all", self.count(None));
        text
    }

    /// The same, for a program: every check, the passed and the excluded ones too.
    #[must_use]
    pub fn to_json(&self) -> Value {
        let count = self.count(None);
        let entries: Vec<Value> = (self.0.iter())
            .map(|entry| {
                json!({
                    "thing": entry.thing,
                    "check": entry.check,
                    "outcome": entry.outcome.name(),
                    "detail": entry.outcome.detail(),
                })
            })
            .collect();
        json!({
            "format": FORMAT,
            "applicable": count.applicable,
            "exercised": count.exercised,
            "passed": count.passed,
            "checks": entries,
        })
    }
}

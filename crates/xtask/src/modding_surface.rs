//! `cargo xtask modding-surface`: `docs/MODDING_SURFACE.md` says of every subject of the game what packs and scripts
//! can do with it, and leaves none out.
//!
//! A feature made without a thought for mods compiles and passes its tests. What gives it away is that a new kind of
//! file, or a new module of the script API, has no place in that page: this check refuses it. It also refuses an
//! answer left empty, a script name the API does not have, an example that is not there, and a hole that the roadmap
//! does not carry. Whether an answer is a good one is for a reader (`.claude/agents/reviewer.md`).
//!
//! The tests run it on the real page, so the CI does too.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use crate::{Result, pack_reference, workspace_root};

const PAGE: &str = "docs/MODDING_SURFACE.md";
/// Generated from the one description of the script API (`cargo xtask script-api`).
const SCRIPT_API: &str = "docs/script-api/README.md";
const ROADMAP: &str = "docs/ROADMAP.md";

/// What the page answers of each subject, in its order.
const ANSWERS: [&str; 9] = [
    "Files",
    "Data",
    "Other packs",
    "Scripts",
    "Shown",
    "Kept",
    "Server",
    "Example",
    "Holes",
];

/// How a hole is named, here and in the roadmap: `MS-01`.
const HOLE: &str = "MS-";
/// What `Holes` says when there is none.
const NO_HOLE: &str = "none known";

/// A `### ` section of the page: its name and its `- **Label**: text` lines.
struct Subject<'a> {
    name: &'a str,
    answers: Vec<(&'a str, String)>,
}

impl Subject<'_> {
    fn answer(&self, label: &str) -> &str {
        let found = self.answers.iter().find(|(known, _)| *known == label);
        found.map_or("", |(_, text)| text.as_str())
    }
}

pub fn run() -> Result<()> {
    let problems = problems()?;
    if problems.is_empty() {
        println!("xtask: {PAGE} has a place for every kind of file and every script module");
        return Ok(());
    }
    Err(format!(
        "{PAGE} is not whole:\n  {}\nIts first part says how to answer.",
        problems.join("\n  ")
    ))
}

fn problems() -> Result<Vec<String>> {
    let root = workspace_root();
    let read = |path: &str| {
        fs::read_to_string(root.join(path)).map_err(|error| format!("reading {path}: {error}"))
    };
    let (page, api, roadmap) = (read(PAGE)?, read(SCRIPT_API)?, read(ROADMAP)?);
    let kinds: Vec<&str> = pack_reference::kinds().collect();
    let exists = |path: &str| root.join(path).exists();
    Ok(check(&page, &kinds, &api, &roadmap, exists))
}

/// What is wrong in `page`, all at once.
fn check(
    page: &str,
    kinds: &[&str],
    api: &str,
    roadmap: &str,
    exists: impl Fn(&str) -> bool,
) -> Vec<String> {
    let (modules, names) = script_names(api);
    let subjects = subjects(page);
    let mut problems = Vec::new();
    // Where each kind of file is, and which modules are named at all.
    let mut placed: BTreeMap<&str, &str> = BTreeMap::new();
    let mut heard: BTreeSet<&str> = BTreeSet::new();
    for subject in &subjects {
        let name = subject.name;
        for (label, _) in &subject.answers {
            if !ANSWERS.contains(label) {
                problems.push(format!("{name}: `{label}` is no answer it asks for"));
            }
        }
        for label in ANSWERS {
            if subject.answer(label).is_empty() {
                problems.push(format!("{name}: nothing is said of `{label}`"));
            }
        }
        for kind in quoted(subject.answer("Files")) {
            if !kinds.contains(&kind) {
                problems.push(format!(
                    "{name}: `{kind}` is no page of docs/pack-reference/"
                ));
            } else if let Some(other) = placed.insert(kind, name) {
                problems.push(format!("`{kind}` is both in {other} and in {name}"));
            }
        }
        let holes = subject.answer("Holes");
        for word in quoted(subject.answer("Scripts")) {
            // What scripts cannot do yet, said where they are spoken of.
            if word.starts_with(HOLE) {
                if !quoted(holes).any(|hole| hole == word) {
                    problems.push(format!("{name}: `{word}` is not among its holes"));
                }
                continue;
            }
            let module = word.split_once('.').map_or(word, |(module, _)| module);
            if names.contains(word) || modules.contains(word) {
                heard.insert(module);
            } else {
                problems.push(format!("{name}: scripts have no `{word}`"));
            }
        }
        for path in quoted(subject.answer("Example")) {
            if !exists(path) {
                problems.push(format!("{name}: its example `{path}` is not there"));
            }
        }
        let named: Vec<&str> = quoted(holes)
            .filter(|word| word.starts_with(HOLE))
            .collect();
        if named.is_empty() && !holes.is_empty() && holes != NO_HOLE {
            problems.push(format!(
                "{name}: a hole has a name, `{HOLE}..`; without one, write `{NO_HOLE}`"
            ));
        }
        for hole in named {
            if !roadmap.contains(&format!("| {hole} |")) {
                problems.push(format!("{name}: {ROADMAP} has no line for `{hole}`"));
            }
        }
    }
    for kind in kinds.iter().filter(|kind| !placed.contains_key(*kind)) {
        problems.push(format!("the kind of file `{kind}` is in no subject"));
    }
    for module in modules.iter().filter(|module| !heard.contains(*module)) {
        problems.push(format!("the script module `{module}` is in no subject"));
    }
    problems
}

/// The modules of the script API, and its events, reads and commands as `module.name`.
fn script_names(api: &str) -> (BTreeSet<&str>, BTreeSet<&str>) {
    let modules = (api.lines())
        .filter_map(|line| line.strip_prefix("## `")?.strip_suffix('`'))
        .collect();
    let names = (api.lines())
        .filter_map(|line| Some(line.strip_prefix("- `")?.split_once('(')?.0))
        .filter(|name| name.contains('.'))
        .collect();
    (modules, names)
}

/// The `### ` sections. An answer goes on over the indented lines that follow it.
fn subjects(page: &str) -> Vec<Subject<'_>> {
    let mut found: Vec<Subject<'_>> = Vec::new();
    let mut inside = false;
    for line in page.lines() {
        if let Some(name) = line.strip_prefix("### ") {
            inside = true;
            found.push(Subject {
                name,
                answers: Vec::new(),
            });
            continue;
        }
        inside &= !line.starts_with('#');
        let Some(subject) = found.last_mut().filter(|_| inside) else {
            continue;
        };
        let answer = (line.strip_prefix("- **")).and_then(|line| line.split_once("**:"));
        if let Some((label, text)) = answer {
            subject.answers.push((label, text.trim().to_owned()));
        } else if let Some((_, text)) = subject.answers.last_mut()
            && line.starts_with("  ")
        {
            text.push(' ');
            text.push_str(line.trim());
        }
    }
    found
}

/// What `text` holds between backquotes.
fn quoted(text: &str) -> impl Iterator<Item = &str> {
    text.split('`').skip(1).step_by(2)
}

#[cfg(test)]
mod tests {
    use super::*;

    const API: &str = "\
        # Script API\n\
        ## Rules\n\
        ## `lamps`\n\
        - `lamps.on_lit(handler)`: Lit. The handler gets a `LampsLitEvent`:\n  \
          - `at: Pos`: Where.\n\
        - `lamps.light(at: Pos)`: Lights it.\n";
    const ROAD: &str = "| MS-01 | A lamp cannot be blown out |\n";

    /// A page of one subject, whole, with `new` in place of `old`.
    fn told(old: &str, new: &str) -> Vec<String> {
        let page = "\
            # The page\n\
            ## How\n\
            - **Nothing**: of a subject.\n\
            ### Lamps\n\
            - **Files**: `lamps`, `lamp-looks`\n\
            - **Data**: how bright,\n  \
              and for how long.\n\
            - **Other packs**: `replaces`.\n\
            - **Scripts**: `lamps.on_lit`, `lamps.light`.\n\
            - **Shown**: its look.\n\
            - **Kept**: goes with its block.\n\
            - **Server**: none, it costs nothing.\n\
            - **Example**: `content/lamps`\n\
            - **Holes**: `MS-01`\n";
        assert!(page.contains(old), "{old}");
        check(
            &page.replace(old, new),
            &["lamps", "lamp-looks"],
            API,
            ROAD,
            |path| path == "content/lamps",
        )
    }

    /// What the owner asked for: no feature comes without saying what a mod can do with it.
    #[test]
    fn the_page_has_a_place_for_everything_a_mod_may_touch() {
        assert_eq!(problems().unwrap(), Vec::<String>::new());
    }

    #[test]
    fn a_whole_page_has_nothing_wrong() {
        assert_eq!(told("", ""), Vec::<String>::new());
        assert_eq!(told("`MS-01`", "none known"), Vec::<String>::new());
    }

    #[test]
    fn a_kind_of_file_or_a_module_left_out_is_named() {
        assert_eq!(
            told(", `lamp-looks`", ""),
            ["the kind of file `lamp-looks` is in no subject"]
        );
        assert_eq!(
            told("`lamps.on_lit`, `lamps.light`", "none, it is a picture"),
            ["the script module `lamps` is in no subject"]
        );
    }

    #[test]
    fn a_kind_of_file_has_one_place() {
        assert_eq!(
            told("`lamp-looks`", "`lamp-looks`, `lamps`"),
            ["`lamps` is both in Lamps and in Lamps"]
        );
        assert_eq!(
            told("`lamp-looks`", "`lamp-looks`, `candles`"),
            ["Lamps: `candles` is no page of docs/pack-reference/"]
        );
    }

    #[test]
    fn an_answer_left_empty_or_out_is_named() {
        let expected = ["Lamps: nothing is said of `Kept`"];
        assert_eq!(told(" goes with its block.", ""), expected);
        assert_eq!(told("- **Kept**: goes with its block.\n", ""), expected);
        assert_eq!(
            told("**Shown**", "**Look**"),
            [
                "Lamps: `Look` is no answer it asks for",
                "Lamps: nothing is said of `Shown`"
            ]
        );
    }

    #[test]
    fn what_the_page_names_is_there() {
        assert_eq!(
            told("`lamps.light`", "`lamps.blow_out`"),
            ["Lamps: scripts have no `lamps.blow_out`"]
        );
        assert_eq!(
            told("`content/lamps`", "`content/candles`"),
            ["Lamps: its example `content/candles` is not there"]
        );
        assert_eq!(
            told("`MS-01`", "`MS-02`"),
            ["Lamps: docs/ROADMAP.md has no line for `MS-02`"]
        );
    }

    /// What scripts cannot do is best said beside what they can, and listed all the same.
    #[test]
    fn a_hole_told_beside_the_scripts_is_among_the_holes() {
        let with = |hole: &str| {
            told(
                "`lamps.light`.",
                &format!("`lamps.light`; no fuel ({hole})."),
            )
        };
        assert_eq!(with("`MS-01`"), Vec::<String>::new());
        assert_eq!(with("`MS-02`"), ["Lamps: `MS-02` is not among its holes"]);
    }

    /// Written without a name, it would be forgotten as the others were.
    #[test]
    fn a_hole_without_a_name_is_refused() {
        assert_eq!(
            told("`MS-01`", "it cannot be blown out"),
            ["Lamps: a hole has a name, `MS-..`; without one, write `none known`"]
        );
    }
}

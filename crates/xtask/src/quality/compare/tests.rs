//! Small revisions written for the test, compared.

use super::*;
use crate::codemap::CodeMap;
use crate::quality::revision::Source;
use crate::quality::scan::scan;

/// A revision of the crate `one`: each file by its module (`a::b`, or nothing for a file that the library does not
/// reach) and its path, with the links between modules by their places.
fn revision(files: &[(&str, &str, &str)], edges: &[(usize, usize)]) -> Revision {
    let reached = files.iter().filter(|(module, ..)| !module.is_empty());
    let modules = reached.map(|&(module, file, _)| Module {
        krate: "one".to_owned(),
        target: "one".to_owned(),
        path: module.split("::").map(str::to_owned).collect(),
        file: file.to_owned(),
        summary: String::new(),
        lines: 0,
    });
    let source = |text: &str| Source {
        text: text.to_owned(),
        scan: scan(text),
    };
    Revision {
        map: CodeMap {
            crates: Vec::new(),
            modules: modules.collect(),
            edges: edges.iter().map(|&edge| (edge, 1)).collect(),
        },
        dependencies: BTreeSet::new(),
        files: (files.iter())
            .map(|&(_, file, text)| (file.to_owned(), source(text)))
            .collect(),
    }
}

/// The module `a` alone, holding `text`.
pub fn module(text: &str) -> Revision {
    revision(&[("a", "crates/one/src/a.rs", text)], &[])
}

/// A function of `lines` lines, each of its own; `seed` tells two of the same length apart.
pub fn function(name: &str, seed: &str, lines: usize) -> String {
    let body: String = (2..lines)
        .map(|line| format!("    {seed}({line});\n"))
        .collect();
    format!("fn {name}() {{\n{body}}}\n")
}

/// What is told of each signal that asks for something.
fn told(found: &Comparison) -> Vec<(&str, &str)> {
    (found.signals.iter())
        .filter(|signal| signal.level > Level::Info)
        .map(|signal| (signal.kind, signal.what.as_str()))
        .collect()
}

/// What is only said.
fn said(found: &Comparison) -> Vec<&str> {
    (found.signals.iter())
        .filter(|signal| signal.level == Level::Info)
        .map(|signal| signal.what.as_str())
        .collect()
}

#[test]
fn the_same_code_has_nothing_to_tell() {
    // Long and untouched, in a long file.
    let text = function("f", "x", 1_500);
    let found = compare(&module(&text), &module(&text));
    assert!(found.functions.is_empty());
    assert!(found.signals.is_empty(), "{:?}", found.signals);
}

#[test]
fn a_function_is_told_as_it_gets_long_and_as_it_grows_on() {
    let signals = |before: usize, after: usize| {
        let [before, after] = [before, after].map(|lines| module(&function("f", "x", lines)));
        let found = compare(&before, &after);
        told(&found).len()
    };
    assert_eq!(signals(190, 200), 0);
    assert_eq!(signals(200, 201), 1);
    assert_eq!(signals(201, 230), 0);
    assert_eq!(signals(201, 231), 1);
    assert_eq!(signals(300, 250), 0);

    // A very long one gets there a few lines at a time: a branch more is told, a line more is not.
    let long = function("f", "x", 450);
    let line = long.replacen("{\n", "{\n    y();\n", 1);
    assert!(told(&compare(&module(&long), &module(&line))).is_empty());
    let branch = long.replacen("{\n", "{\n    if y {}\n", 1);
    let found = compare(&module(&long), &module(&branch));
    let what = "`one::a::f` was long and grows: 450 -> 451 lines, branches 0 -> 1";
    assert_eq!(told(&found), [("long function", what)]);

    let found = compare(&module(""), &module(&function("f", "x", 250)));
    assert_eq!(
        told(&found),
        [("long function", "`one::a::f` is new, and 250 lines")]
    );
}

/// Debt that a change touches stays in sight, and is asked nothing for it.
#[test]
fn a_long_function_that_is_touched_is_said() {
    let of = |lines: usize| module(&function("f", "x", lines));
    let what = "`one::a::f` is still long: 250 -> 255 lines, branches 0 -> 0";
    assert_eq!(said(&compare(&of(250), &of(255))), [what]);
    // One that is cut is told elsewhere, and a comment is nothing.
    assert!(said(&compare(&of(290), &of(250))).is_empty());
    let text = function("f", "x", 250);
    let comment = text.replacen("{\n", "{\n    // Why.\n", 1);
    assert!(said(&compare(&module(&text), &module(&comment))).is_empty());
}

#[test]
fn a_long_function_that_is_cut_is_told_as_such() {
    let shorter = |before: usize, after: usize| -> Vec<String> {
        let [before, after] = [before, after].map(|lines| module(&function("f", "x", lines)));
        got_shorter(&compare(&before, &after).functions).collect()
    };
    assert_eq!(
        shorter(294, 201),
        ["`one::a::f`: 294 -> 201 lines, branches 0 -> 0"]
    );
    assert!(shorter(294, 280).is_empty());
    assert!(shorter(200, 20).is_empty());
}

/// It may make a function long; it never adds a branch.
#[test]
fn a_comment_is_no_code() {
    let short = function("f", "x", 190);
    let long = short.replacen(
        "{\n",
        &format!("{{\n{}", "    // if a || b\n".repeat(20)),
        1,
    );
    let found = compare(&module(&short), &module(&long));
    assert_eq!(found.functions.len(), 1);
    assert!(found.functions[0].same_code);
    let what = "`one::a::f` goes past 200 lines: 190 -> 210, its code did not change";
    assert_eq!(said(&found), [what]);
}

#[test]
fn a_rename_hides_no_length() {
    let before = module(&function("old", "x", 250));
    let found = compare(&before, &module(&function("new", "x", 250)));
    assert_eq!(
        found.functions.len(),
        1,
        "one function, not one gone and one new"
    );
    assert_eq!(found.functions[0].known, Known::ByCode);
    let what = "`one::a::new`, which was `one::a::old`, is still long: 250 -> 250 lines, its code did not change";
    assert_eq!(said(&found), [what]);

    // Moved to another file, with a few lines changed.
    let text = function("new", "x", 250).replace("x(7)", "y(7)");
    let after = revision(&[("b", "crates/one/src/b.rs", &text)], &[]);
    let found = compare(&before, &after);
    assert_eq!(found.functions[0].known, Known::Likely);
    assert_eq!(found.signals.len(), 1);
    assert!(!found.signals[0].sure);

    // Nothing in common: one is gone, another is new.
    let found = compare(&before, &module(&function("new", "z", 250)));
    let known: Vec<_> = (found.functions.iter())
        .map(|changed| (changed.before.is_some(), changed.after.is_some()))
        .collect();
    assert_eq!(known, [(false, true), (true, false)]);
}

/// Short ones are alike by chance: only the name tells them.
#[test]
fn a_short_function_moves_with_its_name() {
    let before = module("fn new() { a(); }");
    let elsewhere = |text: &str| revision(&[("b", "crates/one/src/b.rs", text)], &[]);
    let found = compare(&before, &elsewhere("fn new() { a(); }"));
    assert_eq!(found.functions.len(), 1);
    let found = compare(&before, &elsewhere("fn other() { a(); }"));
    assert_eq!(found.functions.len(), 2);
}

/// One for each system, say: which became which is not made up.
#[test]
fn functions_of_one_name_are_unknown_when_their_number_changes() {
    let two = "#[cfg(unix)]\nfn f() { a(); }\n#[cfg(windows)]\nfn f() { b(); }\n";
    let found = compare(&module(two), &module("fn f() { c(); }\n"));
    assert!(found.functions.is_empty());
    assert_eq!(found.unknown.len(), 1, "{:?}", found.unknown);
    // As many: in their order.
    let found = compare(&module(two), &module(&two.replace("b()", "c()")));
    assert_eq!(found.functions.len(), 1);
}

#[test]
fn what_a_scan_cannot_read_is_told_of_the_files_that_changed() {
    let text = "make! { fn a() {} }\n";
    let changed = format!("{text}fn b() {{}}\n");
    assert!(compare(&module(text), &module(text)).unknown.is_empty());
    let found = compare(&module(text), &module(&changed));
    assert_eq!(
        found.unknown,
        ["crates/one/src/a.rs:1: functions inside the macro `make!`: 1"]
    );
}

/// The tests of a shipped file, and a file that the library does not reach, are looked at apart.
#[test]
fn tests_are_no_shipped_code() {
    let long = function("f", "x", 250);
    let inline = format!("#[cfg(test)]\nmod tests {{\n{long}}}\n");
    let after = revision(
        &[
            ("a", "crates/one/src/a.rs", &inline),
            ("", "crates/one/tests/b.rs", &long),
        ],
        &[],
    );
    let found = compare(&module(""), &after);
    let views: Vec<View> = (found.functions.iter())
        .filter_map(|changed| Some(changed.after.as_ref()?.view))
        .collect();
    assert_eq!(views, [View::Tests, View::Tests]);
    assert!(found.signals.is_empty(), "{:?}", found.signals);
}

#[test]
fn a_file_that_gets_long_is_told_with_what_fills_it() {
    let text = |functions: usize| -> String {
        (0..functions)
            .map(|n| function(&format!("f{n}"), &format!("x{n}"), 100 + n))
            .collect()
    };
    let found = compare(&module(&text(11)), &module(&text(12)));
    assert_eq!(
        said(&found),
        ["1155 -> 1266 lines; longest function `f11`, 111"]
    );
    assert_eq!(found.signals[0].kind, "long file");
    // Long already: a few lines more are not told, many are.
    let more = |lines: usize| {
        let more = text(12) + &function("more", "y", lines);
        compare(&module(&text(12)), &module(&more)).signals.len()
    };
    assert_eq!((more(99), more(100)), (0, 1));
}

/// Short functions around one value that holds everything: the value tells it.
#[test]
fn a_struct_that_gets_wide_is_told() {
    let of = |fields: usize| -> Revision {
        let fields: String = (0..fields).map(|n| format!("f{n}: u8,\n")).collect();
        module(&format!("struct All {{\n{fields}}}\n"))
    };
    assert!(compare(&of(3), &of(14)).signals.is_empty());
    let found = compare(&of(14), &of(15));
    assert_eq!(
        told(&found),
        [("wide struct", "`one::a::All` has more fields: 14 -> 15")]
    );
    assert!(compare(&of(20), &of(19)).signals.is_empty());
    assert!(compare(&of(20), &of(24)).signals.is_empty());
    assert_eq!(compare(&of(20), &of(25)).signals.len(), 1);
}

/// What a pack should perhaps say is asked about once, when it comes.
#[test]
fn a_new_number_in_the_rules_of_the_game_is_told() {
    let of = |file: &str, text: &str| revision(&[("a", file, text)], &[]);
    let rules = |text: &str| of("crates/game_server/src/a.rs", text);
    let found = compare(&rules(""), &rules("const FAR: f32 = 8.0;\n"));
    let what = "`one::a::FAR` = 8.0: no pack can say another (docs/MODDING_SURFACE.md)";
    assert_eq!(told(&found), [("number in the code", what)]);

    let none = |before: &Revision, after: &Revision| {
        let found = compare(before, after);
        assert!(found.signals.is_empty(), "{:?}", found.signals);
    };
    // Another value, then the same one elsewhere.
    none(
        &rules("const FAR: f32 = 8.0;"),
        &rules("const FAR: f32 = 9.0;"),
    );
    none(
        &rules("const FAR: f32 = 8.0;"),
        &rules("mod inner { const FAR: f32 = 8.0; }"),
    );
    // A bound, the default of a setting, a test's, and what is no rule of the game.
    none(&rules(""), &rules("const MOST_SEEN: usize = 8;"));
    none(&rules(""), &rules("pub const DEFAULT_SLOTS: u32 = 36;"));
    none(&rules(""), &rules("#[cfg(test)] const FAR: f32 = 8.0;"));
    none(
        &rules(""),
        &of("crates/game_net/src/a.rs", "const FAR: f32 = 8.0;"),
    );
}

#[test]
fn a_rule_written_a_second_time_is_told_once() {
    let rule = function("rule", "x", 12);
    let copied = format!("{rule}{}", function("copy", "x", 12));
    let found = compare(&module(&rule), &module(&copied));
    assert_eq!(told(&found).len(), 1);
    assert_eq!(found.signals[0].kind, "same code twice");
    // It was there twice before.
    let more = format!("{copied}fn other() {{ if a {{}} }}\n");
    assert!(compare(&module(&copied), &module(&more)).signals.is_empty());
}

#[test]
fn a_new_link_is_told_with_the_functions_that_got_branches() {
    let files = |route: &'static str| {
        [
            ("a::router", "crates/one/src/a/router.rs", route),
            ("b", "crates/one/src/b.rs", ""),
        ]
    };
    let before = revision(&files("fn route() { x(); }\nfn still() { if a {} }\n"), &[]);
    let after = files("fn route() { if y { x(); } }\nfn still() { if a {} }\n");
    let found = compare(&before, &revision(&after, &[(0, 1)]));
    let expected = NewLink {
        krate: "one".to_owned(),
        from: "a".to_owned(),
        to: "b".to_owned(),
        from_new: false,
        to_new: false,
        modules: vec!["one::a::router -> one::b".to_owned()],
        grown: vec!["one::a::router::route, branches 0 -> 1".to_owned()],
    };
    assert_eq!(found.links, [expected]);
    // A module that comes with its link was written for it: nobody's rule is asked about.
    let found = compare(&revision(&after[1..], &[]), &revision(&after, &[(0, 1)]));
    assert!(found.links[0].grown.is_empty());
    assert!(found.links[0].from_new && !found.links[0].to_new);
    let known = revision(&after, &[(0, 1)]);
    assert!(compare(&known, &known).links.is_empty());
}

/// Blocks in one another, `depth` of them.
fn blocks(depth: usize) -> String {
    let (open, close) = ("if a {\n".repeat(depth), "}\n".repeat(depth));
    format!("{open}b();\n{close}")
}

fn nested(name: &str, depth: usize) -> String {
    format!("fn {name}() {{\n{}}}\n", blocks(depth))
}

#[test]
fn blocks_deep_in_one_another_are_told_as_they_get_there() {
    let signals = |before: usize, after: usize| {
        let [before, after] = [before, after].map(|depth| module(&nested("f", depth)));
        told(&compare(&before, &after)).len()
    };
    assert_eq!((signals(4, 5), signals(5, 6), signals(6, 7)), (0, 1, 1));
    assert_eq!((signals(7, 6), signals(6, 6)), (0, 0));
    let found = compare(&module(""), &module(&nested("f", 6)));
    let what = "`one::a::f`, blocks in one another: new -> 6";
    assert_eq!(told(&found), [("deep nesting", what)]);
}

fn levels(mut found: Comparison) -> Vec<Level> {
    found.rank();
    found.signals.iter().map(|signal| signal.level).collect()
}

/// A function that gets long and deep at once; each alone asks for a look.
#[test]
fn what_meets_in_one_function_is_important() {
    let long = function("f", "x", 190);
    let both = long.replacen("{\n", &format!("{{\n{}", blocks(6)), 1);
    let found = compare(&module(&long), &module(&both));
    assert_eq!(levels(found), [Level::Important, Level::Important]);
    let apart = function("f", "x", 205) + &nested("g", 6);
    let found = compare(&module(&long), &module(&apart));
    assert_eq!(levels(found), [Level::Review, Level::Review]);
}

/// A module that gathers a long function, a wide value and a deep one is looked at whole.
#[test]
fn a_file_that_gathers_signals_is_important() {
    let fields: String = (0..16).map(|n| format!("f{n}: u8,\n")).collect();
    let all = function("f", "x", 205) + &nested("g", 6) + &format!("struct All {{\n{fields}}}\n");
    let found = compare(&module(""), &module(&all));
    assert_eq!(levels(found), [Level::Important; 3]);
    // Many of one kind are a list: names declared one after the other.
    let numbers: String = (0..5).map(|n| format!("const N{n}: u8 = {n};\n")).collect();
    let of = |text: &str| revision(&[("a", "crates/game_sim/src/a.rs", text)], &[]);
    let found = compare(&of(""), &of(&numbers));
    assert_eq!(levels(found), [Level::Review; 5]);
}

/// A rule that comes in a module with the first link to another domain: whose is it?
#[test]
fn a_function_that_grows_with_a_new_link_is_important() {
    let other = ("b", "crates/one/src/b.rs", "");
    let (short, long) = (function("f", "x", 195), function("f", "x", 204));
    let long = long.replacen("{\n", "{\n    if y {}\n", 1);
    let before = revision(&[("a", "crates/one/src/a.rs", &short), other], &[]);
    let files = [("a", "crates/one/src/a.rs", long.as_str()), other];
    let linked = compare(&before, &revision(&files, &[(0, 1)]));
    assert_eq!(levels(linked), [Level::Important]);
    let alone = compare(&before, &revision(&files, &[]));
    assert_eq!(levels(alone), [Level::Review]);
}

/// What asks the most is read first, whatever was found first.
#[test]
fn the_signals_that_ask_the_most_come_first() {
    let before = function("f", "x", 250);
    let after = function("f", "x", 255) + &nested("g", 6);
    let found = compare(&module(&before), &module(&after));
    assert_eq!(levels(found), [Level::Review, Level::Info]);
}

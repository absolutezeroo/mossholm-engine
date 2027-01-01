//! Rules copied among other lines.

use crate::quality::compare::compare;
use crate::quality::compare::tests::module;

/// A function that calls `own`, then has `calls` lines of a rule, of five words each, then calls `own` again.
fn with_rule(name: &str, own: &str, rule: &str, calls: usize) -> String {
    let rule: String = (0..calls).map(|n| format!("    {rule}({n});\n")).collect();
    format!("fn {name}() {{\n    {own}();\n{rule}    {own}({own});\n}}\n")
}

/// What is told of the runs that came between `before` and `after`.
fn told(before: &str, after: &str) -> Vec<String> {
    (compare(&module(before), &module(after)).signals.into_iter())
        .filter(|signal| signal.kind == "copied run")
        .map(|signal| signal.what)
        .collect()
}

#[test]
fn a_rule_copied_among_other_lines_is_told_with_its_place() {
    let one = with_rule("one", "a", "rule", 10);
    let both = format!("{one}{}", with_rule("two", "b", "rule", 10));
    // The end of the line above, `();`, is of both too.
    let what = "`one::a::two` has lines 16 to 26 of `one::a::one` (crates/one/src/a.rs:1), 53 words in a row";
    assert_eq!(told(&one, &both), [what]);
    // It was there, and is moved.
    assert!(told(&both, &both).is_empty());
    let moved = format!("{}{one}", with_rule("two", "b", "rule", 10));
    assert!(told(&both, &moved).is_empty());
}

#[test]
fn a_few_lines_alike_are_nothing() {
    let one = with_rule("one", "a", "rule", 7);
    let both = format!("{one}{}", with_rule("two", "b", "rule", 7));
    assert!(told(&one, &both).is_empty());
}

/// A rule taken out of a function into one of its own is there once.
#[test]
fn a_rule_that_moves_is_no_copy() {
    let before = with_rule("one", "a", "rule", 20);
    let after = format!(
        "fn one() {{ a(); rules(); }}\n{}",
        with_rule("rules", "b", "rule", 20)
    );
    assert!(told(&before, &after).is_empty());
}

/// Ten functions with one rule are one thing to mend.
#[test]
fn a_rule_of_many_is_told_once() {
    let all = |count: usize| -> String {
        (0..count)
            .map(|n| with_rule(&format!("f{n}"), &format!("own{n}"), "rule", 12))
            .collect()
    };
    let told = told(&all(3), &all(4));
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].ends_with("and so have 2 more functions"),
        "{told:?}"
    );
}

/// Names in a pattern, one after the other, are no rule.
#[test]
fn a_list_is_no_rule() {
    let list = |name: &str| {
        let names: String = (0..30).map(|n| format!("Kind::K{n} | ")).collect();
        format!("fn {name}() {{ match {name} {{ {names}Kind::Last => {name}(1) }} }}\n")
    };
    let both = format!("{}{}", list("one"), list("two"));
    assert!(told(&list("one"), &both).is_empty());
}

/// Two copies that were there and are changed in the same way are no new ones.
#[test]
fn a_change_made_in_both_copies_is_no_copy() {
    let both = |rule: &str| {
        let [one, two] = [("one", "a"), ("two", "b")].map(|(f, own)| with_rule(f, own, rule, 20));
        format!("{one}{two}")
    };
    let after = both("rule").replace("rule(15)", "law(15)");
    assert!(told(&both("rule"), &after).is_empty());
}

#[test]
fn a_function_in_another_and_two_that_are_the_same_are_not_told_here() {
    let inner = with_rule("inner", "b", "rule", 12);
    let outer = format!("fn outer() {{\n{inner}    a();\n}}\n");
    assert!(told("", &outer).is_empty());
    let twice = format!(
        "{}{}",
        with_rule("one", "a", "rule", 12),
        with_rule("two", "a", "rule", 12)
    );
    assert!(told("", &twice).is_empty(), "told as the same code twice");
}

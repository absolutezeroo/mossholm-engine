//! What a `timed` is read as, and what a pack is told of one that could not be.

use game_voxel::Face;

use super::super::{LocalFace, MAX_RESPONSE_TESTS};
use super::*;
use crate::test_support::{GAME_BLOCK_FILES, shipped_with};

/// A block of three stages with this `timed`, on its third line.
fn aging(timed: &str) -> String {
    format!(
        "(color: (1, 1, 1), properties: {{ \"stage\": int(0, 2), \"on\": bool }}, components: [\n  \
         holds_fluid, orientable(family: horizontal),\n  timed({timed}),\n])"
    )
}

/// The shipped packs, with the block `mossholm_survival:one` whose file is `text`.
fn with(text: &str) -> Result<crate::blocks::LoadedPacks, crate::LoadError> {
    let mut files = GAME_BLOCK_FILES.to_vec();
    files.push(("one.ron", text));
    files.sort_unstable();
    shipped_with(&files)
}

/// The `timed` of the packs, `one` among them.
fn read(text: &str) -> Timed {
    with(text)
        .unwrap_or_else(|error| panic!("{error}"))
        .rules
        .timed
}

/// That of `mossholm_survival:one`, whose file is `text`.
fn rule(text: &str) -> TimedRule {
    let mut all = read(text);
    all.types.remove("mossholm_survival:one").unwrap()
}

/// The error of a pack whose `one.ron` is `text`.
fn refused(text: &str) -> String {
    match with(text) {
        Ok(_) => panic!("taken: {text}"),
        Err(error) => error.to_string(),
    }
}

/// What a file leaves out is what does the least: no chance, no need, and it stops at the end.
#[test]
fn a_block_goes_through_its_stages() {
    let text = aging(r#"property: "stage", stages: [s(90), min(20)]"#);
    let one = rule(&text);
    assert_eq!(one.property.as_deref(), Some("stage"));
    assert_eq!(one.lasts_ms, [90_000, 1_200_000]);
    assert_eq!((one.jitter, one.end.clone()), (0, TimedEnd::Stops));
    assert!(one.needs.is_empty() && one.speeds.is_empty() && one.while_unloaded);
    // `facing`, then `on` and `stage`: its sides are turned with it, six states a way.
    let fronts: Vec<Face> = one
        .turns
        .iter()
        .step_by(6)
        .map(|turn| turn.face(LocalFace::Front.face()))
        .collect();
    assert_eq!(fronts, [Face::NegZ, Face::PosX, Face::PosZ, Face::NegX]);

    // One time for every stage: the last too when it ends.
    let every = |end: &str| {
        let text = aging(&format!(
            r#"property: "stage", stages: [h(1)], while_unloaded: false, on_complete: {end}"#
        ));
        rule(&text)
    };
    let stops = every("stops");
    assert_eq!(stops.lasts_ms, [3_600_000; 2]);
    assert!(!stops.while_unloaded);
    assert_eq!(every("restarts").lasts_ms, [3_600_000; 3]);
    let left = every(r#"becomes(block: "mossholm_survival:stone", keeps: false)"#);
    assert_eq!(left.lasts_ms.len(), 3);
    assert_eq!(
        left.end,
        TimedEnd::Becomes {
            block: "mossholm_survival:stone".to_owned(),
            keeps: Some(false),
            gives: false,
        }
    );
    let gives = every(r#"becomes(block: "mossholm_survival:stone", gives: true)"#);
    assert!(matches!(gives.end, TimedEnd::Becomes { gives: true, .. }));
    // The values of a property are its stages whatever they are.
    let two = rule(&aging(r#"property: "on", stages: [ms(1500)]"#));
    assert_eq!(two.lasts_ms, [1_500]);
}

/// A block without stages to show may become another in its time.
#[test]
fn a_block_of_one_stage_becomes_another() {
    let text = r#"(color: (1, 1, 1), components: [
        timed(stages: [min(5)], on_complete: becomes(block: "mossholm_survival:stone"))])"#;
    let one = rule(text);
    assert_eq!((one.property, one.lasts_ms), (None, vec![300_000]));
    let error = refused("(color: (1, 1, 1), components: [timed(stages: [min(5)])])");
    assert!(error.contains("can only become another block"), "{error}");
}

/// Its tests are those of a rule, their tags kept beside it.
#[test]
fn a_block_needs_what_is_around_it() {
    let text = aging(
        r##"property: "stage", stages: [min(1)], jitter: 25,
            needs: [sky_open, beside(blocks: ["#mossholm_survival:wood"], sides: [down])],
            speeds: [(if: near(blocks: ["mossholm_survival:water"], within: 4, down: 1), percent: 200),
                     (if: not(filled()), percent: 50)]"##,
    );
    let all = read(&text);
    let one = &all.types["mossholm_survival:one"];
    assert_eq!(one.jitter, 25);
    assert_eq!(one.needs.len(), 2);
    assert_eq!(one.needs.first(), Some(&ResponseTest::SkyOpen));
    let percents: Vec<u16> = one.speeds.iter().map(|speed| speed.percent).collect();
    assert_eq!(percents, [200, 50]);
    assert_eq!(
        one.speeds[0].test,
        ResponseTest::Near {
            blocks: vec!["mossholm_survival:water".to_owned()],
            when: BTreeMap::new(),
            within: 4,
            up: 0,
            down: 1,
            at_least: None,
        }
    );
    let mut wood = all.tags.blocks("#mossholm_survival:wood");
    assert!(wood.any(|block| block == "mossholm_survival:oak_planks_fence"));
}

/// Every mistake is told at the component's line.
#[test]
fn a_mistake_is_told_where_it_is() {
    let tested = |test: &str| format!(r#"property: "stage", stages: [s(9)], needs: [{test}]"#);
    let near = |rest: &str| {
        tested(&format!(
            r#"near(blocks: ["mossholm_survival:stone"], {rest})"#
        ))
    };
    let speed = |percent: u16| {
        format!(
            r#"property: "stage", stages: [s(9)], speeds: [(if: sky_open, percent: {percent})]"#
        )
    };
    let end =
        |end: &str| format!(r#"property: "stage", stages: [s(9)], on_complete: becomes({end})"#);
    let speeds = ["(if: sky_open, percent: 50)"; MAX_TIMED_SPEEDS + 1].join(",");
    let cases = [
        (
            r#"property: "age", stages: [s(9)]"#.to_owned(),
            "`timed` names `age`, which is no property declared",
        ),
        // Generated by a trait, never its own.
        (
            r#"property: "facing", stages: [s(9)]"#.to_owned(),
            "which is no property declared",
        ),
        (
            r#"property: "stage", stages: []"#.to_owned(),
            "how long 0 stages last: 2 of them end",
        ),
        (
            r#"property: "stage", stages: [s(9), s(9), s(9)]"#.to_owned(),
            "how long 3 stages last: 2 of them end",
        ),
        (
            r#"property: "stage", stages: [s(9), s(9)], on_complete: restarts"#.to_owned(),
            "how long 2 stages last: 3 of them end",
        ),
        (
            r#"property: "stage", stages: [s(9), ms(999)]"#.to_owned(),
            "stage 1 lasts 999 ms",
        ),
        (
            r#"property: "stage", stages: [h(8761)]"#.to_owned(),
            "stage 0 lasts 31539600000 ms",
        ),
        (
            r#"property: "stage", stages: [h(4294967295)]"#.to_owned(),
            "from a second to a year",
        ),
        (
            r#"property: "stage", stages: [s(9)], jitter: 51"#.to_owned(),
            "`jitter: 51` is past 50",
        ),
        (speed(0), "`percent: 0`"),
        (speed(100), "changes nothing (100)"),
        (speed(1_001), "`percent: 1001`"),
        (
            format!(r#"property: "stage", stages: [s(9)], speeds: [{speeds}]"#),
            "9 `speeds`",
        ),
        (tested("occupied"), "`occupied` is a rule's test"),
        (
            tested("not(chance(percent: 50))"),
            "`chance` is a rule's test",
        ),
        (
            tested(&vec!["sky_open"; MAX_RESPONSE_TESTS + 1].join(",")),
            "`timed` makes 17 tests, 1 deep",
        ),
        (near("within: 0"), "`within: 0` is not from 1 to 4"),
        (near("within: 5"), "`within: 5` is not from 1 to 4"),
        (near("within: 1, up: 5"), "`up: 5` is past 4"),
        (near("within: 1, down: 5"), "`down: 5` is past 4"),
        (
            near("within: 1, at_least: 9"),
            "`at_least: 9` is not from 1 to 8",
        ),
        (near("within: 4, up: 4, down: 4"), "looks at 728 cells"),
        (
            tested("near(blocks: [], within: 1)"),
            "`near` names no block",
        ),
        (
            near(r#"within: 1, when: { "stage": 1 }"#),
            "`near`: `mossholm_survival:stone` has no `stage` of these values",
        ),
        (
            tested(r#"near(blocks: ["mossholm_survival:gone"], within: 1)"#),
            "which is no block of the packs",
        ),
        (
            end(r#"block: "mossholm_survival:one""#),
            "the block itself: `on_complete: restarts`",
        ),
        (
            end(r#"block: "mossholm_survival:gone""#),
            "`becomes` names `mossholm_survival:gone`, which is no block of the packs",
        ),
        (end(r#"block: "mossholm_survival:water""#), "a fluid"),
        (
            end(r#"block: "mossholm_survival:oak_door""#),
            "a block of several cells",
        ),
    ];
    for (timed, expected) in cases {
        let error = refused(&aging(&timed));
        assert!(error.contains(expected), "{timed}: {error}");
        assert!(error.contains("one.ron:3:"), "{timed}: {error}");
    }
    // A tag is looked for as everywhere else.
    let tag = tested(r##"beside(blocks: ["#mossholm_survival:gone"])"##);
    let error = refused(&aging(&tag));
    assert!(error.contains("mossholm_survival:gone"), "{error}");
}

/// A cell is owed one change: nothing else of its block waits. What moves it to another stage at
/// once is another matter.
#[test]
fn a_block_waits_for_one_thing() {
    let beside = |other: &str| {
        aging(&format!(
            r#"property: "stage", stages: [s(9)]), {other}, light(level: 5"#
        ))
    };
    let revert = beside(r#"interact(property: "on", action: toggle, revert: (after_ms: 500))"#);
    let error = refused(&revert);
    assert!(
        error.contains("`timed` beside the `revert` of its `interact`"),
        "{error}"
    );
    let rules = |on: &str| {
        beside(&format!(
            r#"responds(rules: [(on: [{on}], when: {{ "on": true }},
                do: [change(property: "stage", action: set(value: "0", from: ["1", "2"]))])])"#
        ))
    };
    let error = refused(&rules("after(ms: 500)"));
    assert!(
        error.contains("`timed` beside an `after` of its `responds`"),
        "{error}"
    );
    rule(&rules("changed"));
    rule(&beside(
        r#"interact(property: "stage", action: set(value: "0", from: ["2"]))"#,
    ));
    // It fills several cells: another block fills one.
    let tall = r#"(color: (1, 1, 1), components: [multi_cell(cells: [(0, 1, 0)]),
        timed(stages: [s(9)], on_complete: becomes(block: "mossholm:air"))])"#;
    assert!(refused(tall).contains("`becomes` on a block of several cells"));
}

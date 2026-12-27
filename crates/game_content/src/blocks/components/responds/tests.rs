use game_voxel::Face;

use super::*;
use crate::test_support::{GAME_BLOCK_FILES, shipped_with};

/// A block of `rules` that has the properties `on` and `stage`, answers a press and holds a fluid.
fn answering(rules: &str) -> String {
    format!(
        "(color: (1, 1, 1), properties: {{ \"on\": bool, \"stage\": int(0, 3) }}, components: [\n  \
         holds_fluid, interact(property: \"on\", action: toggle),\n  responds(rules: [{rules}]),\n])"
    )
}

/// The shipped packs, with the block `mossholm_survival:one` whose file is `text`.
fn with(text: &str) -> Result<crate::blocks::LoadedPacks, crate::LoadError> {
    let mut files = GAME_BLOCK_FILES.to_vec();
    files.push(("one.ron", text));
    files.sort_unstable();
    shipped_with(&files)
}

/// What the packs' blocks answer, `one` among them.
fn read(text: &str) -> Responds {
    with(text)
        .unwrap_or_else(|error| panic!("{error}"))
        .rules
        .responds
}

/// The rules of `mossholm_survival:one`, whose file is `text`.
fn rules(text: &str) -> TypeResponses {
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

/// The states count with the last property fastest: `on=false,stage=0..3`, then `on=true`. Changes
/// of two properties are made together, from the states the rule answers in and from the others.
#[test]
fn a_rule_says_what_each_state_becomes() {
    let text = answering(
        r#"(on: [pressed, told(word: "ns:go", from: [front])], when: { "on": true },
            do: [change(property: "stage", action: cycle()),
                 change(property: "on", action: set(value: "false")),
                 tell(word: "ns:done", sides: [up, down]), tell(word: "ns:all")])"#,
    );
    let read = rules(&text);
    let [rule] = read.rules.as_slice() else {
        panic!("one rule: {read:?}");
    };
    assert_eq!(rule.states, [[false; 4], [true; 4]].concat());
    assert_eq!(
        rule.change,
        ResponseChange::State(vec![1, 2, 3, 0, 1, 2, 3, 0])
    );
    assert_eq!(
        rule.tells,
        [
            ("ns:done".to_owned(), vec![LocalFace::Up, LocalFace::Down]),
            ("ns:all".to_owned(), Vec::new()),
        ]
    );
    assert_eq!(rule.on.first(), Some(&ResponseEvent::Pressed));
    assert_eq!(rule.on.len(), 2);
    assert_eq!(rule.test, None);
    assert_eq!(read.turns, [CellTurn::IDENTITY; 8]);
}

/// What a rule does to players is read whole, amounts in thousandths, and changes no block.
#[test]
fn a_rule_does_things_to_players() {
    let text = answering(
        r#"(on: [after(ms: 1000)], when: { "on": true },
            do: [harm(harm: "ns:thorns", amount: 1.5),
                 give(status: "ns:slow", lasts_s: 2, within: 3), give(status: "ns:warm"),
                 end(status: "ns:cold", within: 16)])"#,
    );
    let read = rules(&text);
    let [rule] = read.rules.as_slice() else {
        panic!("one rule: {read:?}");
    };
    assert_eq!(rule.change, ResponseChange::Stays);
    let bodies = |within, does| ResponseBodies { within, does };
    let give = |status: &str, lasts_ms| BodyDeed::Give {
        status: status.into(),
        lasts_ms,
    };
    assert_eq!(
        rule.bodies,
        [
            bodies(
                0,
                BodyDeed::Harm {
                    harm: "ns:thorns".into(),
                    amount: 1_500,
                }
            ),
            bodies(3, give("ns:slow", Some(2_000))),
            bodies(0, give("ns:warm", None)),
            bodies(
                16,
                BodyDeed::End {
                    status: "ns:cold".into()
                }
            ),
        ]
    );
}

/// What a rule gives is the block's own or a table's, whatever else it does.
#[test]
fn a_rule_gives_items() {
    let text = answering(
        r#"(on: [pressed], when: { "on": true },
            do: [drops(), drops(table: "ns:pods"), change(property: "on", action: set(value: "false"))]),
           (on: [pressed], when: { "on": false }, do: [drops()])"#,
    );
    let all = read(&text);
    let read = all.types.get("mossholm_survival:one").unwrap();
    let drops: Vec<&[Option<String>]> = read.rules.iter().map(|rule| &rule.drops[..]).collect();
    assert_eq!(
        drops,
        [&[None, Some("ns:pods".to_owned())][..], &[None][..]]
    );
    let tables: Vec<_> = all.tables().collect();
    assert_eq!(
        tables,
        [(&"mossholm_survival:one".to_owned(), &"ns:pods".to_owned())]
    );
    let error = refused(&answering(r#"(on: [pressed], do: [drops(table: "Pods")])"#));
    assert!(error.contains("drops"), "{error}");
}

/// A word alone changes nothing, another block takes the place with or without what both have, and
/// the sides are turned with the state.
#[test]
fn a_rule_reads_what_it_leaves_out() {
    let text = r#"(color: (1, 1, 1), components: [
        orientable(family: horizontal),
        responds(rules: [
            (on: [loaded], do: [tell(word: "ns:here")]),
            (on: [changed], do: [turn_into(block: "mossholm_survival:stone")]),
            (on: [beside()], do: [turn_into(block: "mossholm:air", keeps: false)]),
        ]),
    ])"#;
    let read = rules(text);
    let changes: Vec<&ResponseChange> = read.rules.iter().map(|rule| &rule.change).collect();
    let into = |block: &str, keeps| ResponseChange::Into {
        block: block.to_owned(),
        keeps,
    };
    assert_eq!(
        changes,
        [
            &ResponseChange::Stays,
            &into("mossholm_survival:stone", true),
            &into("mossholm:air", false),
        ]
    );
    // North, east, south and west: where each one's front is.
    let fronts: Vec<Face> = read
        .turns
        .iter()
        .map(|turn| turn.face(LocalFace::Front.face()))
        .collect();
    assert_eq!(fronts, [Face::NegZ, Face::PosX, Face::PosZ, Face::NegX]);
}

/// A test names a tag as it is written, and its members are kept once beside the rules; so is what
/// it leaves out.
#[test]
fn a_test_names_blocks_and_tags() {
    let text = answering(
        r##"(on: [beside()], if: all([
                not(beside(blocks: ["#mossholm_survival:wood", "mossholm_survival:water"])),
                any([filled(), occupied, chance(percent: 25)])]),
             do: [change(property: "on", action: toggle)])"##,
    );
    let read = read(&text);
    let one = &read.types["mossholm_survival:one"];
    let Some(ResponseTest::All(tests)) = &one.rules[0].test else {
        panic!("{one:?}");
    };
    let [ResponseTest::Not(beside), ResponseTest::Any(any)] = tests.as_slice() else {
        panic!("{tests:?}");
    };
    let ResponseTest::Beside {
        blocks,
        when,
        sides,
        at_least,
    } = beside.as_ref()
    else {
        panic!("{beside:?}");
    };
    assert_eq!(
        blocks,
        &["#mossholm_survival:wood", "mossholm_survival:water"]
    );
    let mut wood = read.tags.blocks("#mossholm_survival:wood");
    assert!(wood.any(|block| block == "mossholm_survival:oak_planks_fence"));
    let alone = read.tags.blocks("mossholm_survival:water");
    assert!(alone.eq(["mossholm_survival:water"]));
    assert!(when.is_empty() && sides.is_empty() && at_least.is_none());
    assert_eq!(
        any,
        &[
            ResponseTest::Filled { by: Vec::new() },
            ResponseTest::Occupied,
            ResponseTest::Chance { percent: 25 },
        ]
    );
}

/// Every mistake of a rule is told with the number of its rule, at the component's line.
#[test]
fn a_mistake_names_its_rule() {
    const FINE: &str = r#"(on: [loaded], do: [tell(word: "ns:here")])"#;
    for (rule, expected) in [
        (r#"(on: [], do: [tell(word: "ns:a")])"#, "`on` is empty"),
        ("(on: [loaded], do: [])", "`do` is empty"),
        (
            r#"(on: [loaded], do: [harm(harm: "ns:a", amount: 0)])"#,
            "an `amount` harms from 0.001 up",
        ),
        (
            r#"(on: [loaded], do: [harm(harm: "loud", amount: 1)])"#,
            "`loud` is no name of a harm",
        ),
        (
            r#"(on: [loaded], do: [give(status: "ns:a", lasts_s: 0)])"#,
            "`lasts_s` is from",
        ),
        (
            r#"(on: [loaded], do: [end(status: "ns:a", within: 17)])"#,
            "is not from 0 to 16",
        ),
        (
            r#"(on: [loaded, loaded], do: [tell(word: "ns:a")])"#,
            "`on` names an event twice",
        ),
        (
            r#"(on: [loaded], do: [tell(word: "loud")])"#,
            "is no full name",
        ),
        (
            r#"(on: [told(word: "ns:Loud")], do: [tell(word: "ns:a")])"#,
            "is no full name",
        ),
        (
            r#"(on: [beside(sides: [up, up])], do: [tell(word: "ns:a")])"#,
            "`sides` names `up` twice",
        ),
        (
            r#"(on: [loaded], when: { "off": true }, do: [tell(word: "ns:a")])"#,
            "the block has no property `off`",
        ),
        (
            r#"(on: [loaded], when: { "stage": 4 }, do: [tell(word: "ns:a")])"#,
            "`4` is not a value of `stage`",
        ),
        (
            r#"(on: [loaded], do: [change(property: "stage", action: toggle)])"#,
            "to be a `bool`",
        ),
        (
            r#"(on: [loaded], do: [change(property: "off", action: toggle)])"#,
            "which is no property declared",
        ),
        (
            r#"(on: [loaded], do: [change(property: "on", action: toggle),
                change(property: "on", action: toggle)])"#,
            "it changes `on` twice",
        ),
        (
            r#"(on: [loaded], do: [change(property: "on", action: toggle),
                turn_into(block: "mossholm:air")])"#,
            "one thing takes its place",
        ),
        (
            r#"(on: [loaded], do: [turn_into(block: "mossholm_survival:one")])"#,
            "the block itself",
        ),
        (
            r#"(on: [loaded], do: [turn_into(block: "mossholm_survival:gone")])"#,
            "which is no block of the packs",
        ),
        (
            r#"(on: [loaded], do: [turn_into(block: "mossholm_survival:water")])"#,
            "a fluid",
        ),
        (
            r#"(on: [loaded], do: [turn_into(block: "mossholm_survival:oak_door")])"#,
            "a block of several cells",
        ),
        (
            r#"(on: [loaded], if: beside(blocks: []), do: [tell(word: "ns:a")])"#,
            "`beside` names no block",
        ),
        (
            r#"(on: [loaded], if: beside(blocks: ["mossholm_survival:gone"]),
                do: [tell(word: "ns:a")])"#,
            "which is no block of the packs",
        ),
        (
            r#"(on: [loaded], if: beside(blocks: ["mossholm_survival:stone"], when: { "on": true }),
                do: [tell(word: "ns:a")])"#,
            "`mossholm_survival:stone` has no `on` of these values",
        ),
        (
            r#"(on: [loaded], if: beside(blocks: ["mossholm_survival:stone"], sides: [up],
                at_least: 2), do: [tell(word: "ns:a")])"#,
            "`at_least: 2` is not from 1 to 1",
        ),
        (
            r##"(on: [loaded], if: beside(blocks: ["#mossholm_survival:signals"],
                when: { "presed": true }), do: [tell(word: "ns:a")])"##,
            "no block of `#mossholm_survival:signals` has a `presed` of these values",
        ),
        (
            r##"(on: [loaded], if: beside(blocks: ["#mossholm_survival:signals"],
                when: { "pressed": "yes" }), do: [tell(word: "ns:a")])"##,
            "no block of `#mossholm_survival:signals` has a `pressed` of these values",
        ),
        (
            r#"(on: [loaded], when: { "on": true, "stage": [1, 3] },
                do: [change(property: "on", action: set(value: "true"))])"#,
            "it changes nothing in the states it answers in",
        ),
        (
            r#"(on: [loaded], if: filled(by: ["mossholm_survival:stone"]),
                do: [tell(word: "ns:a")])"#,
            "which is no fluid",
        ),
        (
            r#"(on: [loaded], if: chance(percent: 100), do: [tell(word: "ns:a")])"#,
            "`percent: 100` is not from 1 to 99",
        ),
        (
            r#"(on: [loaded], if: any([]), do: [tell(word: "ns:a")])"#,
            "of nothing",
        ),
        (
            r#"(on: [loaded], if: near(blocks: ["mossholm_survival:stone"], within: 5),
                do: [tell(word: "ns:a")])"#,
            "`within: 5` is not from 1 to 4",
        ),
        (
            r#"(on: [loaded], if: near(blocks: ["mossholm_survival:gone"], within: 1),
                do: [tell(word: "ns:a")])"#,
            "which is no block of the packs",
        ),
        (
            r#"(on: [loaded], if: near(blocks: ["mossholm_survival:stone"], within: 1, up: 1,
                at_least: 18), do: [tell(word: "ns:a")])"#,
            "`at_least: 18` is not from 1 to 17",
        ),
    ] {
        let error = refused(&answering(&format!("{FINE}, {rule}")));
        assert!(error.contains(expected), "{rule}: {error}");
        assert!(error.contains("rule 2: "), "{rule}: {error}");
        assert!(error.contains("one.ron:3:"), "{rule}: {error}");
    }
    let error = refused(&answering(""));
    assert!(error.contains("`rules` is empty"), "{error}");
    // A tag is looked for as everywhere else.
    let tag = r##"(on: [loaded], if: beside(blocks: ["#mossholm_survival:gone"]),
        do: [tell(word: "ns:a")])"##;
    let error = refused(&answering(tag));
    assert!(error.contains("mossholm_survival:gone"), "{error}");
}

/// A press has to be taken before it is answered, and only what the file declares, or the way the
/// block faces, is a rule's to change.
#[test]
fn a_rule_asks_of_its_block() {
    let plain = r#"(color: (1, 1, 1), components: [
        responds(rules: [(on: [pressed], do: [tell(word: "ns:a")])])])"#;
    assert!(refused(plain).contains("a block no press changes"));
    for (rule, expected) in [
        (
            r#"(on: [fluid_changed], do: [tell(word: "ns:a")])"#,
            "`fluid_changed` on a block no fluid",
        ),
        (
            r#"(on: [loaded], if: filled(), do: [tell(word: "ns:a")])"#,
            "`filled` on a block no fluid",
        ),
    ] {
        let dry = format!("(color: (1, 1, 1), components: [responds(rules: [{rule}])])");
        let error = refused(&dry);
        assert!(error.contains(expected), "{error}");
    }

    let turning = |property: &str| {
        format!(
            r#"(color: (1, 1, 1), components: [orientable(family: horizontal), half,
                responds(rules: [(on: [loaded],
                    do: [change(property: "{property}", action: cycle())])])])"#
        )
    };
    let read = rules(&turning("facing"));
    // `facing` before `half`: two states each.
    assert_eq!(
        read.rules[0].change,
        ResponseChange::State(vec![2, 3, 4, 5, 6, 7, 0, 1])
    );
    assert!(refused(&turning("half")).contains("no property declared"));

    let whole = |action: &str| {
        format!(
            r#"(color: (1, 1, 1), components: [orientable(family: horizontal),
                multi_cell(cells: [(0, 1, 0)]),
                responds(rules: [(on: [loaded], do: [{action}])])])"#
        )
    };
    let turned = refused(&whole(r#"change(property: "facing", action: cycle())"#));
    assert!(turned.contains("its parts would move"), "{turned}");
    let gone = refused(&whole(r#"turn_into(block: "mossholm:air")"#));
    assert!(gone.contains("several cells"), "{gone}");

    let pushing = r#"(color: (1, 1, 1), properties: { "on": bool }, components: [
        orientable(family: facing), pushes(when: { "on": true }),
        responds(rules: [(on: [loaded],
            do: [change(property: "facing", action: cycle())])])])"#;
    let turned = refused(pushing);
    assert!(turned.contains("what it holds out would stay"), "{turned}");
}

/// The sides of a block of several cells are those of each: more of them may touch.
#[test]
fn a_block_of_several_cells_has_more_sides() {
    let asking = |least: u8| {
        format!(
            r#"(color: (1, 1, 1), components: [multi_cell(cells: [(0, 1, 0)]),
                responds(rules: [(on: [beside()],
                    if: beside(blocks: ["mossholm_survival:stone"], sides: [left, right],
                        at_least: {least}), do: [tell(word: "ns:a")])])])"#
        )
    };
    rules(&asking(4));
    let error = refused(&asking(5));
    assert!(error.contains("is not from 1 to 4"), "{error}");
}

/// INV-30: nothing waits in the state the world is made of, and a cell waits for one thing.
#[test]
fn a_block_at_rest_waits_for_nothing() {
    let after = |when: &str, ms: u32| {
        format!(
            r#"(on: [after(ms: {ms})], when: {{ {when} }},
                do: [change(property: "stage", action: cycle())])"#
        )
    };
    for resting in ["", r#""on": false"#, r#""stage": [0, 2]"#] {
        let error = refused(&answering(&after(resting, 500)));
        assert!(error.contains("a block at rest"), "{resting}: {error}");
    }
    for ms in [0, 99, 86_400_001] {
        let error = refused(&answering(&after(r#""on": true"#, ms)));
        assert!(error.contains("is not from 100 to"), "{error}");
    }
    let two = |one: &str, other: &str| format!("{}, {}", after(one, 500), after(other, 900));
    let error = refused(&answering(&two(r#""on": true"#, r#""stage": [1, 3]"#)));
    assert!(error.contains("rules 1 and 2 wait"), "{error}");
    // However it is turned, it is placed so.
    let turned = r#"(color: (1, 1, 1), components: [orientable(family: horizontal),
        responds(rules: [(on: [after(ms: 500)], when: { "facing": "west" },
            do: [tell(word: "ns:a")])])])"#;
    assert!(refused(turned).contains("a block at rest"));
    // Apart, or for the same time, they are fine.
    rules(&answering(&two(r#""stage": 1"#, r#""stage": [2, 3]"#)));
    let one = after(r#""on": true"#, 500);
    rules(&answering(&format!("{one}, {one}")));

    let reverting = r#"(color: (1, 1, 1), properties: { "on": bool }, components: [
        interact(property: "on", action: toggle, revert: (after_ms: 500)),
        responds(rules: [(on: [after(ms: 500)], when: { "on": true },
            do: [tell(word: "ns:a")])])])"#;
    assert!(refused(reverting).contains("has a `revert`"));
}

/// A hostile pack is stopped before its rules are read any further.
#[test]
fn a_block_has_so_many_rules() {
    let rule = r#"(on: [loaded], do: [tell(word: "ns:a")])"#;
    let many = |count: usize| answering(&vec![rule; count].join(","));
    assert_eq!(rules(&many(MAX_RESPONSES)).rules.len(), MAX_RESPONSES);
    assert!(refused(&many(MAX_RESPONSES + 1)).contains("17 rules"));

    let tells = |count: usize| {
        let told = vec![r#"tell(word: "ns:a")"#; count].join(",");
        answering(&format!("(on: [loaded], do: [{told}])"))
    };
    rules(&tells(MAX_RESPONSE_ACTIONS));
    assert!(refused(&tells(MAX_RESPONSE_ACTIONS + 1)).contains("9 actions"));

    let tested = |test: &str| {
        answering(&format!(
            r#"(on: [loaded], if: {test}, do: [tell(word: "ns:a")])"#
        ))
    };
    let wide = |count: usize| format!("any([{}])", vec!["occupied"; count].join(","));
    rules(&tested(&wide(MAX_RESPONSE_TESTS - 1)));
    assert!(refused(&tested(&wide(MAX_RESPONSE_TESTS))).contains("17 tests, 2 deep"));
    // 80 cells each, and 32 for the sky: six of them are fine.
    let far = |count: usize| {
        let near = r#"near(blocks: ["mossholm_survival:stone"], within: 4)"#;
        format!("all([sky_open, {}])", vec![near; count].join(","))
    };
    rules(&tested(&far(MAX_NEAR_CELLS / 80)));
    let error = refused(&tested(&far(MAX_NEAR_CELLS / 80 + 1)));
    assert!(error.contains("`if` looks at 592 cells"), "{error}");
    rules(&tested("not(not(not(occupied)))"));
    assert!(refused(&tested("not(not(not(not(occupied))))")).contains("5 tests, 5 deep"));
}

/// The cells of a block answer as one: no rule is for one of them.
#[test]
fn a_part_is_no_state_to_answer_in() {
    let error = refused(
        r#"(color: (1, 1, 1), components: [multi_cell(cells: [(0, 1, 0)]), responds(rules: [
            (on: [loaded], when: { "part": 1 }, do: [tell(word: "ns:a")])])])"#,
    );
    assert!(error.contains("answers as one"), "{error}");
}

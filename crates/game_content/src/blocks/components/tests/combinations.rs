//! The combination rules: one row per component, exact, enforced in the root list and in every
//! permutation.

use super::*;

/// The other rules: one component of a kind per list, a trait's property not declared again,
/// two traits for one property, script ids, params, the caps.
#[test]
fn component_rules_are_enforced() {
    let many = (0..=MAX_COMPONENTS)
        .map(|index| format!(r#"script(id: "mossholm:s{index}", params: {{}})"#))
        .collect::<Vec<_>>()
        .join(", ");
    let deep = format!(
        r#"script(id: "mossholm:deep", params: {}1{})"#,
        "[".repeat(MAX_PARAM_DEPTH),
        "]".repeat(MAX_PARAM_DEPTH)
    );
    let found = errors(&[
        block(
            "twice",
            "(color: (1, 1, 1), components: [replaceable, replaceable])",
        ),
        block(
            "declared",
            r#"(color: (1, 1, 1), properties: { "half": bool }, components: [half])"#,
        ),
        block(
            "facing",
            "(color: (1, 1, 1), components: [orientable(family: horizontal), orientable(family: facing)])",
        ),
        block(
            "foreign",
            r#"(color: (1, 1, 1), components: [script(id: "othermod:x", params: {})])"#,
        ),
        block(
            "badid",
            r#"(color: (1, 1, 1), components: [script(id: "no namespace", params: {})])"#,
        ),
        block(
            "float",
            r#"(color: (1, 1, 1), components: [script(id: "mossholm:f", params: { "speed": 1.5 })])"#,
        ),
        block("deep", &format!("(color: (1, 1, 1), components: [{deep}])")),
        block("many", &format!("(color: (1, 1, 1), components: [{many}])")),
    ]);
    assert_has(
        &found,
        "components[1]: `replaceable` is already components[0]",
    );
    assert_has(&found, "`half` is reserved: the `half` trait generates it");
    assert_has(&found, "`orientable` is already components[0]");
    assert_has(
        &found,
        "`othermod` is neither this pack nor one of its dependencies",
    );
    assert_has(
        &found,
        "script id `no namespace` is not a `namespace:name` id",
    );
    assert_has(&found, "never floats");
    assert_has(
        &found,
        &format!("params nest deeper than {MAX_PARAM_DEPTH}"),
    );
    assert_has(&found, &format!("more than {MAX_COMPONENTS} components"));
}

/// A block that hangs on the face clicked points one of four ways, and has no half.
#[test]
fn a_mount_needs_a_horizontal_facing_and_no_half() {
    let found = errors(&[
        block("alone", "(color: (1, 1, 1), components: [mount])"),
        block(
            "six",
            "(color: (1, 1, 1), components: [orientable(family: facing), mount])",
        ),
        block(
            "halved",
            "(color: (1, 1, 1), components: [orientable(family: horizontal), half, mount])",
        ),
    ]);
    assert_has(
        &found,
        "alone.ron:1:33: components[0]: `mount` needs `orient",
    );
    assert_has(&found, "six.ron:1:61: components[1]: `mount` needs `orient");
    assert_has(&found, "`mount` and `half` on one block");
    assert_eq!(found.len(), 3, "{found:#?}");
}

/// A combination rule judges a permutation's components as it judges the root's: a state's
/// components are the root list with its permutations' in place (Bedrock's MCPE-238086 is the
/// same rule judged on one list). `shape` in a permutation of a connected or tapered block
/// would give that state a second shape beside the one its connections derive.
#[test]
fn a_component_in_a_permutation_breaks_a_combination_rule_as_in_the_root() {
    let tapered = "tapered(base: [(2, 0, 2, 14, 16, 14)], middle: [(4, 0, 4, 12, 16, 12)], tip: [(6, 0, 6, 10, 16, 10)])";
    for (subject, roots) in [
        (
            "connected",
            r#"connects(group: "mossholm:g"), connected(post: [(6, 0, 6, 10, 16, 10)], arm: [(7, 6, 0, 9, 9, 6)])"#.to_owned(),
        ),
        (
            "tapered",
            format!(r#"half, connects(group: "mossholm:g"), {tapered}"#),
        ),
    ] {
        let found = errors(&[block(
            "thing",
            &format!(
                r#"(color: (1, 1, 1), opaque: false, properties: {{ "wet": bool }}, components: [{roots}], permutations: [(when: {{ "wet": true }}, components: [shape(collision: full)])])"#
            ),
        )]);
        assert_has(&found, &format!("`{subject}` and `shape` on one block"));
    }
    // Reported where the excluded component is written: line 3, in its permutation.
    let found = errors(&[block(
        "post",
        "(color: (1, 1, 1), opaque: false, properties: { \"wet\": bool },\n components: [connects(group: \"mossholm:g\"), connected(post: [(6, 0, 6, 10, 16, 10)], arm: [(7, 6, 0, 9, 9, 6)])],\n permutations: [(when: { \"wet\": true }, components: [shape(collision: full)])])",
    )]);
    assert_has(
        &found,
        "post.ron:3:54: permutations[0].components[0]: `connected` and `shape` on one block",
    );
}

/// A block that holds stacks says that a use opens it, and nothing but a break takes it away,
/// in any of its states.
#[test]
fn a_container_needs_a_use_and_to_stay_in_place() {
    const HELD: &str =
        r#"interact(action: use), container(screen: "mossholm:s"), push(reaction: stays)"#;
    let with = |name: &str, more: &str| {
        block(
            name,
            &format!("(color: (1, 1, 1), components: [{HELD}, {more}])"),
        )
    };
    let found = errors(&[
        block(
            "bare",
            r#"(color: (1, 1, 1), components: [container(screen: "mossholm:s")])"#,
        ),
        with("replaced", "replaceable"),
        with("flooded", "floodable()"),
        block(
            "shoved",
            &format!(
                r#"(color: (1, 1, 1), properties: {{ "wet": bool }}, components: [{HELD}], permutations: [(when: {{ "wet": true }}, components: [push(reaction: moves)])])"#
            ),
        ),
    ]);
    assert_has(&found, "`container` needs `interact(action: use)`");
    assert_has(&found, "`container` needs `push(reaction: stays)`");
    assert_has(&found, "`container` and `replaceable` on one block");
    assert_has(&found, "`container` and `floodable` on one block");
    assert_has(
        &found,
        "`container` and `push(reaction: moves)` on one block",
    );
}

/// A block that only opens a screen needs a use, one screen, and one that shows nothing of it.
#[test]
fn a_block_opens_one_screen_when_used() {
    let found = errors(&[
        block(
            "bare",
            r#"(color: (1, 1, 1), components: [opens(screen: "mossholm:s")])"#,
        ),
        block(
            "both",
            r#"(color: (1, 1, 1), components: [interact(action: use), opens(screen: "mossholm:s"),
                container(screen: "mossholm:s"), push(reaction: stays)])"#,
        ),
    ]);
    assert_has(&found, "`opens` needs `interact(action: use)`");
    assert_has(&found, "`opens` and `container` on one block");
    // Judged once every pack is loaded: the screen may be another's.
    let lost =
        r#"(color: (1, 1, 1), components: [interact(action: use), opens(screen: "mossholm:s")])"#;
    let loaded = crate::blocks::load_packs(&[crate::blocks::PackSource {
        dir: ENGINE_DIR,
        manifest: ENGINE_MANIFEST,
        block_files: &[("air.ron", AIR), ("lost.ron", lost)],
        tag_files: &[],
        item_files: &[],
        item_change_files: &[],
        projectile_files: &[],
        body_files: &[],
        body_change_files: &[],
        screen_files: &[],
        sky_files: &[],
        gauge_files: &[],
        gauge_change_files: &[],
        mode_files: &[],
        mode_change_files: &[],
        hand_files: &[],
    }]);
    let Err(LoadError::Invalid(found)) = loaded else {
        panic!("expected a refused load");
    };
    let found: Vec<String> = found.iter().map(ToString::to_string).collect();
    assert_has(&found, "no loaded pack has the screen `mossholm:s`");
}

/// A block that keeps data of mods stays whole and in place, in any of its states.
#[test]
fn a_block_that_keeps_data_stays_in_place() {
    let found = errors(&[
        block("bare", r#"(color: (1, 1, 1), components: [keeps_data])"#),
        block(
            "replaced",
            r#"(color: (1, 1, 1), components: [keeps_data, push(reaction: stays), replaceable])"#,
        ),
    ]);
    assert_has(&found, "`keeps_data` needs `push(reaction: stays)`");
    assert_has(&found, "`keeps_data` and `replaceable` on one block");
}

/// One component of every kind, each in [`Component`]'s order: the `match` makes a new
/// kind a compile error here until it has its sample, and so its row in the rules.
fn one_of_each() -> Vec<Component> {
    let samples = vec![
        Component::Orientable {
            family: Family::Horizontal,
        },
        Component::Half,
        Component::Mount,
        Component::HalfCell,
        Component::Replaceable,
        Component::RequiresSupport {
            side: SupportSide::Below,
            area: None,
            on: Vec::new(),
        },
        Component::Connects {
            group: "a:g".to_owned(),
        },
        Component::Shape {
            collision: None,
            selection: None,
        },
        Component::Support {
            faces: BTreeMap::new(),
        },
        Component::Corners,
        Component::Swing {
            property: "open".to_owned(),
        },
        Component::Interact {
            property: String::new(),
            action: InteractAction::Toggle,
            faces: None,
            sneaking: Sneaking::Refused,
            revert: None,
        },
        Component::Joins { groups: Vec::new() },
        Component::Connected {
            post: Vec::new(),
            arm: Vec::new(),
            full_faces: true,
            straight_post: true,
            collides: true,
        },
        Component::Tapered {
            base: Vec::new(),
            middle: Vec::new(),
            tip: Vec::new(),
        },
        Component::Light {
            level: 1,
            color: None,
        },
        Component::SkyCap { level: 1 },
        Component::Dampens {
            level: Some(1),
            red: None,
            green: None,
            blue: None,
        },
        Component::Branching { solid_from: 1 },
        Component::Collapse {
            structure: "a:s".to_owned(),
            cap: 1,
            owns: None,
        },
        Component::Placed,
        Component::Fluid {
            spread: FluidSpread {
                delay_ms: 1,
                drain_delay_ms: 1,
                drop_off: 1,
                slope_search: 0,
                renewable: None,
            },
            motion: FluidMotionSpec {
                half_life_ms: 1,
                sprint_half_life_ms: 1,
                swim: 1.0,
                sprint: 1.0,
                rise: 1.0,
                sink: 1.0,
                current: 0.0,
            },
            contact: FluidContact {
                breathable: false,
                damage: 0,
                gives: None,
                ends: Vec::new(),
                resets_fall: false,
                harm: None,
                every_ms: 500,
            },
            reactions: Vec::new(),
        },
        Component::HoldsFluid,
        Component::Falls {
            area: None,
            delay_ms: 0,
            max_distance: None,
            bad_landing: BadLanding::Breaks,
            in_fluid: InFluid::Sinks,
            becomes: None,
            span: 0,
            chance: None,
        },
        Component::Floodable { by: None },
        Component::Becomes {
            on_break: None,
            on_wash: None,
            on_unsupported: None,
            keeps: None,
        },
        Component::MultiCell {
            cells: vec![[0, 1, 0]],
            anchors: None,
            replaces: None,
            supported_parts: None,
        },
        Component::Pushes {
            when: BTreeMap::new(),
            direction: None,
            reach: None,
            strength: None,
            pulls: false,
            head: None,
            shaft: None,
            delay_ms: 0,
            step_ms: None,
        },
        Component::Push {
            reaction: PushReaction::Moves,
            weight: None,
            sticks: Sticks::None,
        },
        Component::Surface {
            slip: None,
            speed: None,
            jump: None,
            bounce: None,
            sneak_bounce: None,
            bounce_max: None,
            sprint: None,
        },
        Component::Climbable {
            up: None,
            down: None,
            sideways: None,
            sneak_down: None,
            push: None,
            jump: None,
        },
        Component::Drag {
            speed: None,
            fall: None,
            rise: None,
            jump: None,
            sprint: None,
            sneaking: None,
        },
        Component::Carries {
            speed: None,
            direction: None,
            walking: None,
            sneaking: None,
        },
        Component::Lift {
            speed: None,
            direction: None,
            time_ms: None,
            reach: None,
            fades: None,
            floats: None,
            sneaking: None,
        },
        Component::Field {
            mode: FieldMode::Attract,
            reach: 1,
            strength: Speed(2.0),
            falloff: None,
            max_speed: None,
        },
        Component::Responds { rules: Vec::new() },
        Component::Timed {
            property: None,
            stages: Vec::new(),
            jitter: 0,
            needs: Vec::new(),
            speeds: Vec::new(),
            on_complete: TimedEnd::Stops,
            while_unloaded: None,
        },
        Component::Spreads {
            onto: Vec::new(),
            within: 1,
            up: 1,
            down: 1,
            at_least: None,
            after: TimedSpan::S(1),
            jitter: None,
            needs: Vec::new(),
            target_needs: Vec::new(),
            keeps: None,
        },
        Component::Signal {
            gives: Vec::new(),
            carries: None,
            reads: Vec::new(),
            compares: None,
            conducts: None,
        },
        Component::Senses {
            counts: Counted::Players,
            only: Vec::new(),
            cells: [0; 6],
            shows: "a".to_owned(),
            each: 1,
            keeps_ms: 0,
            came_by: Vec::new(),
            faster_than: None,
        },
        Component::Matches {
            structure: "mossholm:a".to_owned(),
            property: "a".to_owned(),
        },
        Component::Network {
            kind: "a:n".to_owned(),
            sides: Vec::new(),
        },
        Component::Hurts {
            harm: "a:b".to_owned(),
            amount: 1,
            every_ms: 500,
            sneaking_safe: false,
        },
        Component::Cushions { percent: 1 },
        Component::DestroysItems {
            harm: "a:b".to_owned(),
        },
        Component::LeadsTo {
            realm: "a:b".to_owned(),
            whose: None,
            after_ms: 0,
        },
        Component::Script {
            id: "a:b".to_owned(),
            params: ScriptParam::Bool(true),
        },
        Component::Container {
            screen: "a:b".to_owned(),
            sides: Vec::new(),
        },
        Component::Opens {
            screen: "a:b".to_owned(),
        },
        Component::KeepsData,
        Component::Works {
            input: "in".to_owned(),
            output: "out".to_owned(),
            fuel: None,
            speed: 100,
            takes_ms: 10_000,
            state: BTreeMap::new(),
            done: None,
            burning: None,
        },
        Component::Gathers {
            into: "in".to_owned(),
            from: vec![LocalFace::Up],
            cells: None,
            only: Vec::new(),
            count: 1,
            every_ms: 400,
        },
        Component::Throws {
            out_of: "out".to_owned(),
            to: vec![LocalFace::Down],
            on_ground: false,
            only: Vec::new(),
            count: 1,
            every_ms: 400,
            times: None,
        },
        Component::Reservoir {
            holds: 1_000,
            accepts: Vec::new(),
            shows: None,
            sides: Vec::new(),
        },
        Component::Draws {
            from: vec![LocalFace::Up],
            sources: false,
            amount: 250,
            every_ms: 400,
        },
        Component::Drains {
            to: vec![LocalFace::Down],
            sources: false,
            amount: 250,
            every_ms: 400,
        },
        Component::Worked {
            rules: vec![WorkedRule {
                by: crate::blocks::LootTool::Item("a:b".to_owned()),
                into: Some("a:c".to_owned()),
                set: BTreeMap::new(),
                faces: Vec::new(),
                when: BTreeMap::new(),
                above: None,
                takes: 0,
                leaves: None,
                gives: None,
            }],
        },
    ];
    let order = |component: &Component| match component {
        Component::Orientable { .. } => 0,
        Component::Half => 1,
        Component::Mount => 2,
        Component::HalfCell => 3,
        Component::Replaceable => 4,
        Component::RequiresSupport { .. } => 5,
        Component::Connects { .. } => 6,
        Component::Shape { .. } => 7,
        Component::Support { .. } => 8,
        Component::Corners => 9,
        Component::Swing { .. } => 10,
        Component::Interact { .. } => 11,
        Component::Joins { .. } => 12,
        Component::Connected { .. } => 13,
        Component::Tapered { .. } => 14,
        Component::Light { .. } => 15,
        Component::SkyCap { .. } => 16,
        Component::Dampens { .. } => 17,
        Component::Branching { .. } => 18,
        Component::Collapse { .. } => 19,
        Component::Placed => 20,
        Component::Fluid { .. } => 21,
        Component::HoldsFluid => 22,
        Component::Falls { .. } => 23,
        Component::Floodable { .. } => 24,
        Component::Becomes { .. } => 25,
        Component::MultiCell { .. } => 26,
        Component::Pushes { .. } => 27,
        Component::Push { .. } => 28,
        Component::Surface { .. } => 29,
        Component::Climbable { .. } => 30,
        Component::Drag { .. } => 31,
        Component::Carries { .. } => 32,
        Component::Lift { .. } => 33,
        Component::Field { .. } => 34,
        Component::Responds { .. } => 35,
        Component::Timed { .. } => 36,
        Component::Spreads { .. } => 37,
        Component::Signal { .. } => 38,
        Component::Senses { .. } => 39,
        Component::Matches { .. } => 40,
        Component::Network { .. } => 41,
        Component::Hurts { .. } => 42,
        Component::Cushions { .. } => 43,
        Component::DestroysItems { .. } => 44,
        Component::LeadsTo { .. } => 45,
        Component::Script { .. } => 46,
        Component::Container { .. } => 47,
        Component::Opens { .. } => 48,
        Component::KeepsData => 49,
        Component::Works { .. } => 50,
        Component::Gathers { .. } => 51,
        Component::Throws { .. } => 52,
        Component::Reservoir { .. } => 53,
        Component::Draws { .. } => 54,
        Component::Drains { .. } => 55,
        Component::Worked { .. } => 56,
    };
    let orders: Vec<usize> = samples.iter().map(order).collect();
    assert_eq!(orders, (0..samples.len()).collect::<Vec<_>>());
    samples
}

/// The combination rules are one row per component, in its order, naming only components
/// (or `orientable` refined by its family), each pair once and never a component itself.
#[test]
fn every_component_has_one_combination_rule() {
    let samples = one_of_each();
    let subjects: Vec<&str> = rules::RULES.iter().map(|rule| rule.subject).collect();
    let names: Vec<&str> = samples.iter().map(Component::name).collect();
    assert_eq!(subjects, names);
    let known = |name: &str| {
        samples.iter().any(|sample| sample.name() == name)
            || [
                Family::Horizontal,
                Family::Facing,
                Family::Axis,
                Family::EightWay,
                Family::SixteenWay,
            ]
            .into_iter()
            .any(|family| rules::refined_name(&Component::Orientable { family }) == Some(name))
            || [
                "interact(action: use)",
                "push(reaction: moves)",
                "push(reaction: pushed)",
                "push(reaction: breaks)",
                "push(reaction: stays)",
            ]
            .contains(&name)
    };
    let mut pairs = std::collections::BTreeSet::new();
    for rule in rules::RULES {
        for need in rule.needs {
            assert!(
                known(need.name),
                "{}: unknown need `{}`",
                rule.subject,
                need.name
            );
            assert!(!need.why.is_empty(), "{}", rule.subject);
        }
        assert_eq!(
            rule.excludes.is_empty(),
            rule.excludes_because.is_empty(),
            "{}: a reason for its exclusions, and only then",
            rule.subject
        );
        for excluded in rule.excludes {
            assert!(
                known(excluded),
                "{}: unknown exclusion `{excluded}`",
                rule.subject
            );
            assert_ne!(rule.subject, *excluded);
            let pair = if rule.subject < *excluded {
                (rule.subject, *excluded)
            } else {
                (*excluded, rule.subject)
            };
            assert!(pairs.insert(pair), "{pair:?} is written twice");
        }
    }
}

/// Judging every list of a block together is exact (`rules.rs`): a component that needs
/// something is per type, and each excluded pair holds a per-type component. And no rule
/// contradicts another: nothing a component needs, directly or through its needs, is excluded
/// beside it or beside another of them.
#[test]
fn the_combination_rules_are_exact_and_never_contradict_each_other() {
    let samples = one_of_each();
    let sample = |name: &str| -> &Component {
        samples
            .iter()
            .find(|sample| rules::answers_to(sample, name))
            .unwrap_or_else(|| panic!("no sample answers to `{name}`"))
    };
    // A refined name is its component's, with what is asked of it in parentheses.
    fn base(name: &str) -> &str {
        name.split_once('(').map_or(name, |(base, _)| base)
    }
    let excluded = |a: &str, b: &str| {
        let (a, b) = (base(a), base(b));
        rules::RULES.iter().any(|rule| {
            (rule.subject == a && rule.excludes.contains(&b))
                || (rule.subject == b && rule.excludes.contains(&a))
        })
    };
    for rule in rules::RULES {
        let subject = sample(rule.subject);
        if !rule.needs.is_empty() {
            assert!(
                subject.per_type(),
                "`{}` needs something: per type",
                rule.subject
            );
        }
        for other in rule.excludes {
            assert!(
                subject.per_type() || sample(other).per_type(),
                "`{}` and `{other}`: neither is per type",
                rule.subject
            );
        }
        // Its needs, closed over their own needs.
        let mut held = vec![rule.subject];
        let mut index = 0;
        while let Some(name) = held.get(index).copied() {
            if let Some(row) = rules::RULES.iter().find(|row| row.subject == base(name)) {
                for need in row.needs {
                    if !held.contains(&need.name) {
                        held.push(need.name);
                    }
                }
            }
            index += 1;
        }
        for (i, a) in held.iter().enumerate() {
            for b in held.iter().skip(i + 1) {
                assert!(
                    !excluded(a, b),
                    "`{}` needs `{a}` and `{b}`, which exclude each other",
                    rule.subject
                );
            }
        }
    }
}

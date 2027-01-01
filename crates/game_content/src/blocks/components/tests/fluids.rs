//! Fluids: their levels, what holds them, their reactions and what they wash away.

use super::*;

/// A pack's fluid (ADR 0047), as written in a block file: `{motion}` and `{renewable}` filled in.
pub(super) fn fluid_file(spread: &str, motion: &str) -> String {
    format!(
        "(color: (1, 1, 1), solid: false, opaque: false, placeable: false,\n components: [fluid(\n spread: ({spread}),\n motion: ({motion}),\n contact: (breathable: false, damage: 0, resets_fall: true))])"
    )
}

pub(super) const SPREAD: &str = "delay_ms: 250, drain_delay_ms: 100, drop_off: 1, slope_search: 4, renewable: Some((sources: 2, needs_support: true))";
pub(super) const MOTION: &str = "half_life_ms: 155, sprint_half_life_ms: 329, swim: 2.0, sprint: 4.0, rise: 3.5, sink: 0.5, current: 1.4";

/// ADR 0047: the `fluid` trait generates `fluid_level` (0 to 7) and `fluid_falling`, every state is
/// `LIQUID` and neither solid nor opaque, the registry reads each state's level and the
/// type's motion, and the server's spread and contact go to the pack set's table, never the
/// registry.
/// Review of K2 (ADR 0051): the registry never takes a surface on a fluid type, as a
/// hostile server's snapshot could send, just as the loader refuses one (`RULES`).
#[test]
fn a_registry_refuses_a_surface_on_a_fluid() {
    let registry = load(&[block("flow", &fluid_file(SPREAD, MOTION))]).unwrap();
    let blocks: Vec<game_voxel::registry::BlockDef> = registry
        .iter()
        .map(|(_, name, flags, color)| game_voxel::registry::BlockDef {
            name: name.to_owned(),
            flags,
            color,
        })
        .collect();
    let types = registry.type_defs();
    assert!(game_voxel::BlockRegistry::with_types(blocks.clone(), types.clone()).is_ok());
    let surfaced = types
        .into_iter()
        .map(|mut def| {
            if def.name == "mossholm:flow" {
                let sliding = game_voxel::surface::Surface {
                    slip: 900,
                    ..game_voxel::surface::Surface::DEFAULT
                };
                def.surface = vec![sliding; def.state_keys().len()];
            }
            def
        })
        .collect();
    assert!(matches!(
        game_voxel::BlockRegistry::with_types(blocks, surfaced),
        Err(game_voxel::registry::RegistryError::Type(
            game_voxel::registry::TypeError::BadFluid(_)
        ))
    ));
}

#[test]
fn a_fluid_generates_its_levels_and_is_liquid() {
    let registry = load(&[block("flow", &fluid_file(SPREAD, MOTION))]).unwrap();
    let flow = registry.type_of("mossholm:flow").unwrap();
    let source = registry
        .id_of("mossholm:flow[fluid_falling=false,fluid_level=0]")
        .unwrap();
    let thin = registry
        .id_of("mossholm:flow[fluid_falling=true,fluid_level=7]")
        .unwrap();
    assert_eq!(
        registry.fluid(source),
        Some(game_voxel::fluid::FluidState {
            level: 0,
            falling: false
        })
    );
    assert_eq!(
        registry.fluid(thin),
        Some(game_voxel::fluid::FluidState {
            level: 7,
            falling: true
        })
    );
    let states: Vec<_> = registry
        .ids()
        .filter(|id| registry.block_type(*id) == Some(flow))
        .collect();
    assert_eq!(states.len(), 16);
    for id in states {
        let flags = registry.flags(id);
        assert!(flags.contains(game_voxel::BlockFlags::LIQUID));
        assert!(!flags.contains(game_voxel::BlockFlags::SOLID));
        assert!(!flags.contains(game_voxel::BlockFlags::OPAQUE));
        assert_eq!(
            registry.fluid_motion(id),
            Some(&game_voxel::fluid::FluidMotion {
                half_life_ms: 155,
                sprint_half_life_ms: 329,
                swim: 2000,
                sprint: 4000,
                rise: 3500,
                sink: 500,
                current: 1400,
            })
        );
    }
    // Air and every other id are no fluid.
    assert_eq!(registry.fluid(game_voxel::BlockId::AIR), None);
    assert!(!registry.is(game_voxel::BlockId::AIR, game_voxel::BlockFlags::LIQUID));
    // The server's part goes to the pack set's table.
    let file = ("flow.ron", fluid_file(SPREAD, MOTION));
    let loaded = crate::test_support::shipped_with(&[(file.0, file.1.as_str())]).unwrap();
    let rule = loaded.rules.fluids.get("mossholm_survival:flow").unwrap();
    assert_eq!(
        rule.spread,
        FluidSpreadRule {
            delay_ms: 250,
            drain_delay_ms: 100,
            drop_off: 1,
            slope_search: 4,
            renewable: Some(FluidRenewal {
                sources: 2,
                needs_support: true
            }),
        }
    );
    assert!(rule.contact.resets_fall);
    assert!(rule.contact.gives.is_none() && rule.contact.ends.is_empty());
    assert_eq!(rule.contact.every_ms, 500, "when its file does not say");
}

/// How long goes by between two harms of a fluid: what its file says, within bounds.
#[test]
fn a_fluid_says_how_often_it_harms() {
    let paced = |every_ms: u32| {
        let paced = format!("resets_fall: true, every_ms: {every_ms}");
        fluid_file(SPREAD, MOTION).replace("resets_fall: true", &paced)
    };
    let file = paced(2000);
    let loaded = crate::test_support::shipped_with(&[("flow.ron", file.as_str())]).unwrap();
    let rule = loaded.rules.fluids.get("mossholm_survival:flow").unwrap();
    assert_eq!(rule.contact.every_ms, 2000);
    for wrong in [99, 600_001] {
        let found = errors(&[block("flow", &paced(wrong))]);
        let expected = format!("`contact.every_ms: {wrong}`, expected 100 to 600000");
        assert_has(&found, &expected);
    }
}

/// ADR 0047: every out-of-range value of a fluid is an error at the component's line, all at
/// once, and so are another trait or a shape beside it, `solid` or `opaque`, and the reserved
/// `fluid_level` and `fluid_falling` declared as properties.
#[test]
fn a_fluid_is_refused_where_it_cannot_flow() {
    let found = errors(&[block(
        "flow",
        &fluid_file(
            "delay_ms: 0, drain_delay_ms: 60001, drop_off: 8, slope_search: 9, renewable: Some((sources: 1, needs_support: true))",
            "half_life_ms: 0, sprint_half_life_ms: 10001, swim: -1.0, sprint: 20.5, rise: 1.0, sink: 1.0, current: 1.0",
        ),
    )]);
    for expected in [
        "flow.ron:2:",
        "`spread.delay_ms: 0`",
        "`spread.drain_delay_ms: 60001`",
        "`spread.drop_off: 8`",
        "`spread.slope_search: 9`",
        "`spread.renewable.sources: 1`",
        "motion: `swim: -1`",
        "motion: `sprint: 20.5`",
        "motion: `half_life_ms: 0`",
        "motion: `sprint_half_life_ms: 10001`",
    ] {
        assert_has(&found, expected);
    }
    for other in [
        "half",
        "placed",
        "replaceable",
        "orientable(family: axis)",
        "branching(solid_from: 3)",
        "shape(collision: full)",
        "requires_support(side: below)",
        r#"collapse(structure: "mossholm:flows", cap: 12)"#,
    ] {
        let kind = other.split('(').next().unwrap();
        let src = fluid_file(SPREAD, MOTION).replace("))])", &format!(")), {other}])"));
        let found = errors(&[block("flow", &src)]);
        assert_has(&found, &format!("`fluid` and `{kind}` on one block"));
    }
    for flag in ["solid: true", "opaque: true"] {
        let field = flag.split(':').next().unwrap();
        let src = fluid_file(SPREAD, MOTION).replace(&format!("{field}: false"), flag);
        let found = errors(&[block("flow", &src)]);
        assert_has(&found, "a `fluid` is never `solid` nor `opaque`");
    }
    for reserved in ["fluid_level", "fluid_falling"] {
        let found = errors(&[block(
            "flow",
            &format!(r#"(color: (1, 1, 1), properties: {{ "{reserved}": bool }})"#),
        )]);
        assert_has(
            &found,
            &format!("`{reserved}` is reserved: the `fluid` trait generates it"),
        );
    }
}

/// ADR 0047's pair rule from a pack: `holds_fluid` reaches the registry, which lets a fluid
/// share the cells of a passable holder but not those of a full cube that declares it, nor of
/// a block without it; a fluid never declares it.
#[test]
fn holds_fluid_reaches_the_pair_rule() {
    let registry = load(&[
        block("flow", &fluid_file(SPREAD, MOTION)),
        block(
            "weed",
            "(color: (1, 1, 1), solid: false, opaque: false, components: [holds_fluid])",
        ),
        block("post", "(color: (1, 1, 1), components: [holds_fluid])"),
        block("rock", "(color: (1, 1, 1))"),
    ])
    .unwrap();
    let id = |name: &str| registry.id_of(name).unwrap();
    let cell = |name: &str| game_voxel::Cell::single(id(name));
    let source = id("mossholm:flow[fluid_falling=false,fluid_level=0]");
    assert!(registry.type_holds_fluid(registry.type_of("mossholm:weed").unwrap()));
    assert!(registry.fits_fluid(cell("mossholm:weed"), source));
    assert!(
        !registry.fits_fluid(cell("mossholm:post"), source),
        "a full cube"
    );
    assert!(
        !registry.fits_fluid(cell("mossholm:rock"), source),
        "no holds_fluid"
    );
    let src = fluid_file(SPREAD, MOTION).replace("))])", ")), holds_fluid])");
    let found = errors(&[block("flow", &src)]);
    assert!(
        found
            .iter()
            .any(|error| error.contains("`holds_fluid`") && error.contains("`fluid`")),
        "{found:?}"
    );
}

/// ADR 0047: what a fluid makes with another and which fluids wash a block away are
/// server data under the block's name, and every name must be a block of the packs of the right
/// kind.
#[test]
fn reactions_and_floodable_name_blocks_of_the_packs() {
    let with = |reactions: &str| {
        fluid_file(SPREAD, MOTION).replace(
            "resets_fall: true))])",
            &format!("resets_fall: true), reactions: [{reactions}])])"),
        )
    };
    let good = "(with: \"mossholm:oil\", side: below, state: source, gives: \"mossholm:rock\")";
    let files = |flow: &str, reed: &str| {
        [
            block("flow", flow),
            block("oil", &fluid_file(SPREAD, MOTION)),
            block("rock", "(color: (1, 1, 1))"),
            block(
                "reed",
                &format!("(color: (1, 1, 1), solid: false, opaque: false, components: [{reed}])"),
            ),
        ]
    };
    // Names are judged once every pack is loaded: one may name another's blocks.
    let load = |files: &[(String, String)]| {
        let mut all = vec![block("air", AIR)];
        all.extend(files.iter().cloned());
        all.sort();
        crate::blocks::load_packs(&[crate::blocks::PackSource {
            dir: ENGINE_DIR,
            manifest: ENGINE_MANIFEST,
            block_files: &all,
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
        }])
    };
    let washed = "floodable(by: Some([\"mossholm:flow\"]))";
    assert!(load(&files(&with(good), washed)).is_ok());
    assert!(load(&files(&with(good), "floodable()")).is_ok());
    // A fluid may eat a block away.
    let eats = "(with: \"mossholm:rock\", side: any, turns: other, gives: \"mossholm:air\")";
    assert!(load(&files(&with(eats), washed)).is_ok());
    let rich = "(with: \"mossholm:oil\", side: any, state: source, turns: own, delay_ms: 60000, \
                gives: [(name: \"mossholm:rock\", weight: 9), (name: \"mossholm:oil\", weight: 1)]), \
                (with: \"mossholm:rock\", side: beside, turns: other, gives: \"mossholm:oil\")";
    let loaded = load(&files(&with(rich), washed)).unwrap();
    let [first, second] = loaded.rules.fluids["mossholm:flow"].reactions.as_slice() else {
        panic!("two reactions");
    };
    assert_eq!((first.gives.0.len(), first.gives.0[0].weight), (2, 9));
    assert_eq!((second.gives.0.len(), second.delay_ms), (1, 0));
    for (flow, reed, expected) in [
        (
            with(&good.replace("oil", "flow")),
            washed,
            "no other fluid nor block of the packs",
        ),
        (
            with(&good.replace("oil", "none")),
            washed,
            "no other fluid nor block of the packs",
        ),
        (
            with(&good.replace("rock", "none")),
            washed,
            "is no block of the packs",
        ),
        // What it makes is washed away at once, and made again, for ever.
        (
            with(&good.replace("rock", "reed")),
            washed,
            "which has `floodable`",
        ),
        (
            with(&good.replace("rock", "reed")),
            "requires_support(side: below)",
            "which has `requires_support`",
        ),
        (
            with(&good.replace("rock", "reed")),
            "holds_fluid",
            "which has `holds_fluid`",
        ),
        // A fluid takes the place of a source or a block, never of a flow.
        (
            with(
                &good
                    .replace("rock", "oil")
                    .replace("state: source", "state: any"),
            ),
            washed,
            "(`state: source`)",
        ),
        (
            with(
                &good
                    .replace("rock", "flow")
                    .replace("state: source", "turns: other"),
            ),
            washed,
            "(`with_state: source`)",
        ),
        (
            with(&good.replace("oil", "rock").replace("state:", "with_state:")),
            washed,
            "is for a fluid, and `mossholm:rock` is a block",
        ),
        (
            with(&format!(
                "{good}, (with: \"mossholm:rock\", side: any, turns: other, gives: \"mossholm:flow\")"
            )),
            washed,
            "they would go on for ever",
        ),
        // Nothing takes a fluid's place: it would stay, and turn again.
        (
            with(&good.replace("mossholm:rock", "mossholm:air")),
            washed,
            "`gives` `mossholm:air` in place of a fluid",
        ),
        (
            with(&good.replace("\"mossholm:rock\"", "[]")),
            washed,
            "gives` 0 things",
        ),
        (
            with(&good.replace(
                "\"mossholm:rock\"",
                "[(name: \"mossholm:rock\", weight: 0)]",
            )),
            washed,
            "with `weight: 0`",
        ),
        (
            with(&good.replace("side:", "delay_ms: 60001, side:")),
            washed,
            "`delay_ms: 60001` is past",
        ),
        (with(good), "floodable(by: Some([]))", "names 0 fluids"),
        (
            with(good),
            "floodable(by: Some([\"mossholm:rock\"]))",
            "is no fluid of the packs",
        ),
        (with(good), "floodable(), holds_fluid", "`floodable`"),
    ] {
        let Err(LoadError::Invalid(found)) = load(&files(&flow, reed)) else {
            panic!("loaded: {expected}");
        };
        let found: Vec<String> = found.iter().map(ToString::to_string).collect();
        assert_has(&found, expected);
    }
}

/// A pack that leaves its fluid placeable is refused: a source written among the blocks would
/// make its chunk unreadable.
#[test]
fn a_fluid_is_never_placeable() {
    let file = fluid_file(SPREAD, MOTION).replace(" placeable: false,", "");
    assert_has(
        &errors(&[block("flow", &file)]),
        "a `fluid` is never placed as a block",
    );
}

/// ADR 0086: what it gives it does not end, and it ends so many at most.
#[test]
fn a_fluid_does_not_end_the_status_it_gives() {
    let contact = |more: &str| {
        let file = fluid_file(SPREAD, MOTION);
        file.replace("resets_fall: true", &format!("resets_fall: true, {more}"))
    };
    let both = r#"gives: Some("m:wet"), ends: ["m:dry", "m:wet"]"#;
    let found = errors(&[block("flow", &contact(both))]);
    assert!(found[0].contains("does not end it"), "{found:?}");
    let many = vec![r#""m:dry""#; super::super::fluid::MAX_FLUID_ENDS + 1].join(", ");
    let found = errors(&[block("flow", &contact(&format!("ends: [{many}]")))]);
    assert!(found[0].contains("`contact.ends`"), "{found:?}");
}

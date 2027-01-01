//! Components that do nothing are told with their place, those that do something in one state at
//! least never, and none of the shipped packs'.

use super::*;
use crate::test_support::{
    ENGINE_BLOCK_FILES, ENGINE_DIR, ENGINE_MANIFEST, GAME_BLOCK_FILES, GAME_DIR, GAME_MANIFEST,
    shipped_registry,
};

/// The idle components of the engine pack holding air and `files`.
fn idle(files: &[(&str, &str)]) -> Vec<IdleComponent> {
    let mut all = vec![("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))")];
    all.extend(files);
    all.sort_unstable();
    let registry = crate::blocks::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &all).unwrap();
    let pack = PackSource {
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
    };
    idle_components(&[pack], &registry)
}

/// The names of the idle components of one block written `src`.
fn names(src: &str) -> Vec<&'static str> {
    let found = idle(&[("block.ron", src)]);
    found.iter().map(|one| one.component).collect()
}

/// Audit 2, COMPOSANTS-12: on a full opaque cube no body gets in, no fluid stays and no light
/// enters.
#[test]
fn what_a_full_cube_never_uses_is_told_where_it_is_written() {
    let found = idle(&[(
        "cube.ron",
        "(
    color: (1, 1, 1),
    components: [
        climbable(up: 3),
        holds_fluid,
        drag(speed: 500), lift(speed: 4),
        sky_cap(level: 5),
        dampens(level: 3),
        surface(slip: 900),
    ],
)",
    )]);
    let places: Vec<_> = found
        .iter()
        .map(|one| (one.component, one.line, one.col))
        .collect();
    assert_eq!(
        places,
        [
            ("climbable", 4, 9),
            ("holds_fluid", 5, 9),
            ("drag", 6, 9),
            ("lift", 6, 27),
            ("sky_cap", 7, 9),
            ("dampens", 8, 9),
        ]
    );
    let told = found[0].to_string();
    assert!(
        told.starts_with(&format!(
            "{ENGINE_DIR}/blocks/cube.ron:4:9: `climbable` does nothing on `mossholm:cube`: "
        )),
        "{told}"
    );
}

/// The same components, each on a block one state of which at least gets something from it.
#[test]
fn a_component_one_state_uses_is_not_told() {
    // Filled in one state, open in the other.
    assert!(
        names(
            r#"(color: (1, 1, 1), opaque: false, properties: { "grown": bool },
                components: [climbable(up: 3), holds_fluid, drag(speed: 500), lift(speed: 4),
                    sky_cap(level: 5), dampens(level: 3)],
                permutations: [(when: { "grown": false }, components: [
                    shape(collision: empty, selection: boxes([(2, 0, 2, 14, 12, 14)]))])])"#
        )
        .is_empty()
    );
    // A half fills its cell once doubled only.
    assert!(
        names(
            "(color: (1, 1, 1), components: [half_cell, holds_fluid, climbable(up: 3),
                shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])"
        )
        .is_empty()
    );
    // A lift that reaches the cells before it, and light through a cube that hides nothing.
    assert!(
        names(
            "(color: (1, 1, 1), opaque: false,
                components: [lift(reach: 3), sky_cap(level: 5), dampens(level: 3)])"
        )
        .is_empty()
    );
    // A thin cover's: read from the cell the feet are in, whatever is under it.
    assert!(
        names(
            "(color: (1, 1, 1), solid: false, opaque: false,
                components: [surface(slip: 900), orientable(family: horizontal),
                    carries(speed: 2), drag(speed: 500)])"
        )
        .is_empty()
    );
}

/// Written for the one state that fills its cell, a component does nothing, whatever the others
/// are; written for both, it is told once.
#[test]
fn only_the_states_that_have_a_component_count() {
    let block = |when: &str| {
        format!(
            r#"(color: (1, 1, 1), opaque: false, properties: {{ "grown": bool }}, permutations: [
                (when: {{ "grown": false }}, components: [
                    shape(collision: empty, selection: boxes([(2, 0, 2, 14, 12, 14)]))]),
                (when: {{ "grown": {when} }}, components: [climbable(up: 3)])])"#
        )
    };
    assert_eq!(names(&block("true")), ["climbable"]);
    assert!(names(&block("false")).is_empty());
    assert_eq!(
        names(
            r#"(color: (1, 1, 1), properties: { "grown": bool }, permutations: [
                (when: { "grown": false }, components: [climbable(up: 3)]),
                (when: { "grown": true }, components: [climbable(up: 5)])])"#
        ),
        ["climbable"]
    );
}

/// A block carries sideways only: one written for the ways up and down carries nothing.
#[test]
fn what_only_carries_up_or_down_is_told() {
    let block = |facing: &str| {
        format!(
            r#"(color: (1, 1, 1), components: [orientable(family: facing)], permutations: [
                (when: {{ "facing": {facing} }}, components: [carries(speed: 2)])])"#
        )
    };
    assert_eq!(names(&block(r#"["up", "down"]"#)), ["carries"]);
    assert!(names(&block(r#"["up", "north"]"#)).is_empty());
}

/// A false warning would teach authors to read none.
#[test]
fn the_shipped_packs_have_none() {
    let pack = |dir, manifest, block_files| PackSource {
        dir,
        manifest,
        block_files,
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
    };
    let packs = [
        pack(ENGINE_DIR, ENGINE_MANIFEST, &ENGINE_BLOCK_FILES[..]),
        pack(GAME_DIR, GAME_MANIFEST, &GAME_BLOCK_FILES[..]),
    ];
    let found = idle_components(&packs, &shipped_registry());
    assert!(found.is_empty(), "{found:#?}");
}

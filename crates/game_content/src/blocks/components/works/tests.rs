use super::*;
use crate::LoadError;
use crate::blocks::{LoadedPacks, PackSource, load_packs};
use crate::test_support::{ENGINE_BLOCK_FILES, ENGINE_DIR, ENGINE_MANIFEST};

const MANIFEST: &str = r#"(id: "m", version: "0.1.0", api_version: 1,
    depends: [(id: "mossholm", version: "^0.1")])"#;

const SCREEN: &str = r#"(
    slots: [
        (name: "in", count: 2, from: Block, makes: ["m:press"]),
        (name: "burns", count: 1, from: Block, accepts: Fuel),
        (name: "out", count: 3, from: Block, accepts: Nothing),
        (name: "bare", count: 1, from: Block),
        (name: "hotbar", count: 9),
    ],
    values: [
        (name: "lit", kind: Flag),
        (name: "done", kind: Number(min: 0, max: 100)),
        (name: "burning", kind: Number(min: -5, max: 5)),
    ],
)"#;

/// A block whose component is `works(..)`.
fn load(works: &str) -> Result<LoadedPacks, String> {
    load_with(works, SCREEN)
}

fn load_with(works: &str, screen: &str) -> Result<LoadedPacks, String> {
    let block = format!(
        "(color: (1, 1, 1), properties: {{ \"lit\": bool }}, default: {{ \"lit\": \"false\" }}, \
         components: [interact(action: use), push(reaction: stays), container(screen: \"m:oven\"), \
         works({works})])"
    );
    let engine = PackSource {
        dir: ENGINE_DIR,
        manifest: ENGINE_MANIFEST,
        block_files: &ENGINE_BLOCK_FILES[..],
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
    let pack = PackSource {
        dir: "content/m",
        manifest: MANIFEST,
        block_files: &[("oven.ron", block.as_str())],
        screen_files: &[("oven.ron", screen)],
        ..engine
    };
    load_packs(&[engine, pack]).map_err(|error| match error {
        LoadError::Invalid(errors) => {
            let errors: Vec<String> = errors.iter().map(ToString::to_string).collect();
            errors.join("\n")
        }
        other => panic!("{other:?}"),
    })
}

#[test]
fn what_it_names_is_found_in_its_screen() {
    let loaded = load(
        r#"input: "in", output: "out", fuel: "burns", speed: 150, takes_s: 2.5,
        state: { "lit": true }, done: "done", burning: "burning""#,
    )
    .unwrap();
    let expected = WorkingBlock {
        makes: vec!["m:press".to_owned()],
        columns: 2,
        input: 0..2,
        output: 3..6,
        fuel: Some(2..3),
        speed: 150,
        takes_ms: 2_500,
        state: [("lit".to_owned(), "true".to_owned())].into(),
        done: Some(WorkGauge {
            value: 1,
            min: 0,
            max: 100,
        }),
        burning: Some(WorkGauge {
            value: 2,
            min: -5,
            max: 5,
        }),
    };
    assert_eq!(loaded.rules.works.get("m:oven"), Some(&expected));
    // What a client is sent says nothing of what the slots take.
    let (_, screen) = loaded.screens.iter().next().unwrap();
    assert!((screen.slots.iter()).all(|group| group.accepts == crate::screens::Accepts::Anything));
}

#[test]
fn it_needs_neither_fuel_nor_gauges() {
    let loaded = load(r#"input: "in", output: "out""#).unwrap();
    let works = &loaded.rules.works["m:oven"];
    assert_eq!((works.speed, works.takes_ms), (100, 10_000));
    assert_eq!(
        (&works.fuel, works.done, works.burning),
        (&None, None, None)
    );
}

/// A button that waits for a gauge to stop would never be ready.
#[test]
fn no_action_commits_to_what_moves_by_itself() {
    let works = r#"input: "in", output: "out", done: "done""#;
    let with = |of: &str| {
        let says =
            format!(r#"actions: ["go"], confirms: [(action: "go", of: ["{of}"])], values: ["#);
        load_with(works, &SCREEN.replace("values: [", &says))
    };
    let error = with("done").unwrap_err();
    assert!(error.contains("no action commits"), "{error}");
    with("lit").unwrap();
}

#[test]
fn what_cannot_be_is_told() {
    for (works, told) in [
        (
            r#"input: "gone", output: "out""#,
            "`input: \"gone\"` is no group",
        ),
        (
            r#"input: "hotbar", output: "out""#,
            "`input: \"hotbar\"` is no group",
        ),
        (r#"input: "in", output: "in""#, "groups of their own"),
        (
            r#"input: "in", output: "out", fuel: "out""#,
            "groups of their own",
        ),
        (
            r#"input: "bare", output: "out""#,
            "the kinds of place it is",
        ),
        (r#"input: "in", output: "out", speed: 0"#, "`speed: 0`"),
        (r#"input: "in", output: "out", takes_s: 0"#, "0.05"),
        (
            r#"input: "in", output: "out", burning: "burning""#,
            "it has none",
        ),
        (
            r#"input: "in", output: "out", done: "lit""#,
            "no value `Number`",
        ),
        (
            r#"input: "in", output: "out", state: { "lit": "x" }"#,
            "`state` gives `lit`",
        ),
        (
            r#"input: "in", output: "out", state: { "on": true }"#,
            "`state` gives `on`",
        ),
    ] {
        let error = load(works).unwrap_err();
        assert!(error.contains(told), "{works}\n{error}");
    }
}

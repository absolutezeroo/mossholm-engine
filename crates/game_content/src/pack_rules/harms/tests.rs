use super::*;
use crate::blocks::{PackSource, load_packs};
use crate::harms::FallHarm;
use crate::pack::parse_manifest;
use crate::test_support::{GAME_DIR, GAME_HARM_FILES, GAME_MANIFEST, shipped};

const MANIFEST: &str = r#"(id: "m", version: "0.1.0", api_version: 1,
    depends: [(id: "mossholm", version: "*")])"#;
const LIFE: (&str, &str) = ("life.ron", "(max: 20, at_min: die)");

/// Every error of a pack of these gauges, blocks and harms, one a line.
fn load(
    gauge_files: &[(&str, &str)],
    block_files: &[(&str, &str)],
    files: &[(&str, &str)],
) -> Result<PackHarms, String> {
    let engine = PackSource {
        dir: crate::test_support::ENGINE_DIR,
        manifest: crate::test_support::ENGINE_MANIFEST,
        block_files: &crate::test_support::ENGINE_BLOCK_FILES,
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
        block_files,
        gauge_files,
        ..engine
    };
    let loaded = load_packs(&[engine, pack]).expect("the packs load");
    let manifest = parse_manifest(MANIFEST).unwrap();
    let source = HarmSource {
        dir: "content/m",
        manifest: &manifest,
        files,
    };
    load_harms(&[source], &loaded).map_err(|error| match error {
        LoadError::Invalid(errors) => {
            let errors: Vec<String> = errors.iter().map(ToString::to_string).collect();
            errors.join("\n")
        }
        other => panic!("{other:?}"),
    })
}

#[test]
fn a_file_is_a_harm_counted_in_thousandths() {
    let harms = load(
        &[LIFE],
        &[],
        &[
            (
                "fall.ron",
                r#"(takes_from: "m:life", fall: (free_blocks: 3, each_block: 0.5), words: "m.fall")"#,
            ),
            ("cold.ron", r#"(takes_from: "m:life")"#),
        ],
    )
    .unwrap();
    let harms: Vec<_> = harms.iter().collect();
    let (name, cold) = harms[0];
    assert_eq!((name, cold.fall, &cold.words), ("m:cold", None, &None));
    let (name, fall) = harms[1];
    assert_eq!((name, fall.words.as_deref()), ("m:fall", Some("m.fall")));
    let of_a_fall = FallHarm {
        free_blocks: 3,
        each_block: 500,
    };
    assert_eq!(fall.fall, Some(of_a_fall));
}

#[test]
fn each_rule_of_a_file_is_told() {
    let long = " ".repeat(MAX_HARM_FILE_BYTES) + r#"(takes_from: "m:life")"#;
    for (name, text, said) in [
        ("a.ron", "()", "takes_from"),
        ("a.ron", r#"(takes_from: "m:none")"#, "no loaded pack has"),
        (
            "a.ron",
            r#"(takes_from: "other:life")"#,
            "does not depend on",
        ),
        ("a.ron", r#"(takes_from: "life")"#, "is no name"),
        ("a.ron", r#"(takes_from: "m:life", speed: 1)"#, "speed"),
        (
            "a.ron",
            r#"(takes_from: "m:life", words: "You fell")"#,
            "is no key",
        ),
        (
            "a.ron",
            r#"(takes_from: "m:life", fall: (free_blocks: 513, each_block: 1))"#,
            "at most 512",
        ),
        (
            "a.ron",
            r#"(takes_from: "m:life", fall: (free_blocks: 3, each_block: 0))"#,
            "0.001 up",
        ),
        (
            "a.ron",
            r#"(takes_from: "m:life", fall: (free_blocks: 3, each_block: -1))"#,
            "0.001 up",
        ),
        ("a.ron", &long, "at most 16384"),
        ("A.ron", r#"(takes_from: "m:life")"#, "A.ron"),
    ] {
        let error = load(&[LIFE], &[], &[(name, text)]).unwrap_err();
        assert!(error.contains(said), "{text}: {error}");
        assert!(error.contains("content/m/rules/harms/"), "{error}");
    }
}

/// What names a harm is checked: a gauge that loses by it, a block and a fluid that do it.
#[test]
fn a_harm_that_is_not_there_is_said_of_what_names_it() {
    let falls = "(max: 20, changes: [(each_s: -1, harm: \"m:cold\")])";
    let block = r#"(color: (1, 1, 1), components: [
        hurts(harm: "m:cold", amount: 1),
    ])"#;
    let error = load(&[("life.ron", falls)], &[("thorn.ron", block)], &[]).unwrap_err();
    assert!(error.contains("gauge `m:life`"), "{error}");
    assert!(error.contains("block `m:thorn`"), "{error}");
    assert_eq!(error.matches("the harm `m:cold`").count(), 2, "{error}");
    // A block's rule names one too.
    let rule = r#"(color: (1, 1, 1), components: [responds(rules: [
        (on: [stepped_on], do: [harm(harm: "m:cold", amount: 1)])])])"#;
    let error = load(&[LIFE], &[("trap.ron", rule)], &[]).unwrap_err();
    assert!(error.contains("block `m:trap`"), "{error}");
    // What destroys the stacks that lie against it names one, and what an item survives is one.
    let pit = r#"(color: (1, 1, 1), components: [destroys_items(harm: "m:cold")])"#;
    let error = load(&[LIFE], &[("pit.ron", pit)], &[]).unwrap_err();
    assert!(error.contains("block `m:pit`"), "{error}");
    let cold = [("cold.ron", r#"(takes_from: "m:life")"#)];
    load(&[LIFE], &[("pit.ron", pit)], &cold).unwrap();
    // A file that is not read is the one fault told.
    let broken = [("cold.ron", "(")];
    let error = load(&[("life.ron", falls)], &[("thorn.ron", block)], &broken).unwrap_err();
    assert!(!error.contains("no loaded pack"), "{error}");

    let cold = [("cold.ron", r#"(takes_from: "m:life")"#)];
    load(&[("life.ron", falls)], &[("thorn.ron", block)], &cold).unwrap();
    // Another gauge's harm is none of a gauge's own.
    let gauges = [LIFE, ("warmth.ron", falls)];
    let error = load(&gauges, &[], &cold).unwrap_err();
    assert!(error.contains("takes from `m:life`"), "{error}");
}

#[test]
fn the_shipped_harms_load() {
    let manifest = parse_manifest(GAME_MANIFEST).unwrap();
    let source = HarmSource {
        dir: GAME_DIR,
        manifest: &manifest,
        files: &GAME_HARM_FILES,
    };
    let harms = load_harms(&[source], &shipped()).unwrap();
    assert!(harms.iter().any(|(_, rules)| rules.fall.is_some()));
}

#[test]
fn a_harm_is_a_kind_of_another_and_never_of_itself() {
    let of = |parent: &str| format!(r#"(takes_from: "m:life", kind_of: "m:{parent}")"#);
    let plain = r#"(takes_from: "m:life")"#;
    let (cold, heat) = (of("heat"), of("cold"));
    let harms = load(&[LIFE], &[], &[("cold.ron", &cold), ("heat.ron", plain)]).unwrap();
    let (_, rules) = harms.iter().next().unwrap();
    assert_eq!(rules.kind_of.as_deref(), Some("m:heat"));
    let error = load(&[LIFE], &[], &[("cold.ron", &cold)]).unwrap_err();
    assert!(
        error.contains("no loaded pack has the harm `m:heat`"),
        "{error}"
    );
    let error = load(&[LIFE], &[], &[("cold.ron", &cold), ("heat.ron", &heat)]).unwrap_err();
    assert_eq!(error.matches("leads back to itself").count(), 2, "{error}");
}

//! `matches`: what the server is given of it, and every way it is refused before the structures are read.

use super::*;
use crate::blocks::{MatchRule, PackSource, load_packs};

#[test]
fn a_core_names_its_structure_and_its_property() {
    let loaded = load_packs(&[PackSource {
        dir: ENGINE_DIR,
        manifest: ENGINE_MANIFEST,
        block_files: &[
            ("air.ron", AIR),
            (
                "core.ron",
                r#"(color: (1, 1, 1), properties: { "formed": bool }, components: [
                    matches(structure: "mossholm:one", property: "formed")])"#,
            ),
        ],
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
    .unwrap();
    let rule = MatchRule {
        structure: "mossholm:one".to_owned(),
        property: "formed".to_owned(),
    };
    assert_eq!(loaded.rules.matches["mossholm:core"], rule);
    assert_eq!(loaded.rules.matches.len(), 1);
}

#[test]
fn a_core_that_cannot_say_whether_it_is_there_is_refused() {
    for (properties, matches, others, expected) in [
        (
            r#""formed": bool"#,
            r#"structure: "one", property: "formed""#,
            "",
            "`one` is no name of a structure",
        ),
        (
            r#""formed": bool"#,
            r#"structure: "mossholm:one", property: "there""#,
            "",
            "`property` names `there`",
        ),
        (
            r#""formed": int(0, 1)"#,
            r#"structure: "mossholm:one", property: "formed""#,
            "",
            "`property` names `formed`",
        ),
        (
            r#""formed": bool"#,
            r#"structure: "mossholm:one", property: "formed""#,
            r#"interact(property: "formed", action: toggle)"#,
            "`interact` never writes it",
        ),
        (
            r#""formed": bool"#,
            r#"structure: "mossholm:one", property: "formed""#,
            r#"senses(counts: players, box: (0, 0, 0, 0, 0, 0), shows: "formed")"#,
            "`matches` never writes it",
        ),
    ] {
        let text = format!(
            "(color: (1, 1, 1), properties: {{ {properties} }}, components: [matches({matches}), \
             {others}])"
        );
        assert_has(&errors(&[block("one", &text)]), expected);
    }
}

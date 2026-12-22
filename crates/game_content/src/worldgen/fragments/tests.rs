//! Worldgen fragments (forests stage F7): merged in order, namespaced, replacing and disabling
//! by salt, conflicts naming both packs, the whole validated.

use super::*;
use crate::{LoadError, load_worldgen};

const SHIPPED_WORLDGEN: &str =
    include_str!("../../../../../content/mossholm_survival/worldgen.ron");

fn registry() -> BlockRegistry {
    crate::test_support::shipped_registry()
}

fn base() -> WorldgenSettings {
    load_worldgen(SHIPPED_WORLDGEN, &registry()).unwrap()
}

/// A mod's glade: its own biome (a box), a library, a kind and a placement there.
const GLADE: &str = r#"(
    biomes: [
        (
            name: "mymod:glade",
            climate: (temperature: 0.9, humidity: 0.9, erosion: 0.9, spread: Some((temperature: 0.05))),
            top: "mossholm_survival:grass_block",
            filler: "mossholm_survival:dirt",
        ),
    ],
    programs: { "mymod:stub": [["uu"]] },
    kinds: [
        (name: "mymod:stub", programs: "mymod:stub", stem: "mossholm_survival:oak_branch", taper: 1, limb_radius: 7),
    ],
    placements: [
        (
            biome: "mymod:glade",
            salt: "mymod:glade_stubs",
            cell: 8,
            spread: 3,
            chance: 0.5,
            groves: None,
            max_slope: 2,
            ground: ["mossholm_survival:grass_block"],
            kinds: [(kind: "mymod:stub", weight: 1)],
        ),
    ],
)"#;

fn source<'a>(pack: &'a str, file: &'a str, text: &'a str) -> FragmentSource<'a> {
    FragmentSource { pack, file, text }
}

/// Every message of a refused merge.
fn refused(fragments: &[FragmentSource<'_>]) -> Vec<String> {
    match merge_worldgen(&base(), fragments, &registry()) {
        Err(LoadError::Invalid(errors)) => errors.iter().map(ToString::to_string).collect(),
        other => panic!("expected a refused merge, got {other:?}"),
    }
}

fn has(errors: &[String], expected: &str) {
    assert!(
        errors.iter().any(|error| error.contains(expected)),
        "no `{expected}` in {errors:#?}"
    );
}

#[test]
fn a_fragment_adds_its_biome_library_kind_and_placement() {
    let base = base();
    let merged = merge_worldgen(
        &base,
        &[source("mymod", "mymod/worldgen/glade.ron", GLADE)],
        &registry(),
    )
    .unwrap();
    assert_eq!(merged.biomes.len(), base.biomes.len() + 1);
    assert_eq!(merged.biomes.last().unwrap().name, "mymod:glade");
    assert!(merged.features.programs.contains_key("mymod:stub"));
    assert_eq!(merged.features.kinds.len(), base.features.kinds.len() + 1);
    assert_eq!(
        merged.features.placements.last().unwrap().salt,
        "mymod:glade_stubs"
    );
    // Without fragments, the base itself.
    assert_eq!(merge_worldgen(&base, &[], &registry()).unwrap(), base);
}

#[test]
fn a_fragment_names_only_its_own_namespace() {
    let found = refused(&[source("othermod", "othermod/worldgen/glade.ron", GLADE)]);
    for what in [
        "the biome `mymod:glade`",
        "the program library `mymod:stub`",
        "the kind `mymod:stub`",
        "the placement salt `mymod:glade_stubs`",
    ] {
        has(&found, what);
    }
    has(&found, "othermod/worldgen/glade.ron");
}

/// A placement with an existing salt replaces it (keeping that salt, another pack's), and
/// `disable` removes one; two fragments touching one salt are refused, naming both.
#[test]
fn placements_are_replaced_or_disabled_by_salt_and_a_conflict_names_both() {
    let base = base();
    let plains = base
        .features
        .placements
        .iter()
        .find(|p| p.biome == "core:plains")
        .unwrap()
        .salt
        .clone();
    let replace = format!(
        r#"(placements: [(biome: "core:plains", salt: "{plains}", cell: 16, spread: 4, chance: 0.1, groves: None, max_slope: 2, ground: ["mossholm_survival:grass_block"], kinds: [(kind: "mossholm_survival:birch", weight: 1)])])"#
    );
    let merged = merge_worldgen(
        &base,
        &[source("mymod", "mymod/worldgen/plains.ron", &replace)],
        &registry(),
    )
    .unwrap();
    let now = merged
        .features
        .placements
        .iter()
        .find(|p| p.salt == plains)
        .unwrap();
    assert_eq!(
        (now.cell, now.kinds[0].kind.as_str()),
        (16, "mossholm_survival:birch")
    );
    assert_eq!(
        merged.features.placements.len(),
        base.features.placements.len()
    );

    let disable = format!(r#"(disable: ["{plains}"])"#);
    let merged = merge_worldgen(
        &base,
        &[source("mymod", "mymod/worldgen/quiet.ron", &disable)],
        &registry(),
    )
    .unwrap();
    assert!(merged.features.placements.iter().all(|p| p.salt != plains));

    let found = refused(&[
        source("mymod", "mymod/worldgen/plains.ron", &replace),
        source("othermod", "othermod/worldgen/quiet.ron", &disable),
    ]);
    has(
        &found,
        &format!(
            "placement `{plains}` is changed by both mymod/worldgen/plains.ron and othermod/worldgen/quiet.ron"
        ),
    );
    has(
        &refused(&[source(
            "mymod",
            "mymod/worldgen/quiet.ron",
            r#"(disable: ["mymod:nothing"])"#,
        )]),
        "`disable` names `mymod:nothing`, which no placement has",
    );
}

/// The merged settings are validated whole: a kind two packs both call the same, an unknown
/// block, a fragment that does not parse; every error at once.
#[test]
fn the_merge_is_validated_whole() {
    let found = refused(&[
        source("mymod", "mymod/worldgen/glade.ron", GLADE),
        source(
            "mymod",
            "mymod/worldgen/again.ron",
            r#"(kinds: [(name: "mymod:stub", programs: "mymod:stub", stem: "mossholm_survival:oak_branch", taper: 1, limb_radius: 7)])"#,
        ),
        source("mymod", "mymod/worldgen/broken.ron", "(kinds: [)"),
    ]);
    has(&found, "mymod:stub");
    has(&found, "mymod/worldgen/broken.ron");
}

/// Review of F7b: a placement a fragment adds is its own; another pack replacing or disabling
/// it is a conflict naming both, whatever the load order; a library already defined, a salt
/// given twice in one file and a list past its cap are refused.
#[test]
fn an_added_placement_belongs_to_its_pack_and_other_mistakes_are_refused() {
    let glade = source("mymod", "mymod/worldgen/glade.ron", GLADE);
    let replace = r#"(placements: [(biome: "mymod:glade", salt: "mymod:glade_stubs", cell: 16, spread: 4, chance: 0.1, groves: None, max_slope: 2, ground: ["mossholm_survival:grass_block"], kinds: [(kind: "mymod:stub", weight: 1)])])"#;
    let other = source("othermod", "othermod/worldgen/take.ron", replace);
    has(
        &refused(&[glade, other]),
        "placement `mymod:glade_stubs` is changed by both mymod/worldgen/glade.ron and othermod/worldgen/take.ron",
    );
    let disable = source(
        "othermod",
        "othermod/worldgen/off.ron",
        r#"(disable: ["mymod:glade_stubs"])"#,
    );
    has(
        &refused(&[glade, disable]),
        "placement `mymod:glade_stubs` is changed by both mymod/worldgen/glade.ron and othermod/worldgen/off.ron",
    );
    // Its own pack may change it in a later file.
    let own = source("mymod", "mymod/worldgen/tweak.ron", replace);
    assert!(merge_worldgen(&base(), &[glade, own], &registry()).is_ok());

    has(
        &refused(&[source(
            "mossholm_survival",
            "mossholm_survival/worldgen/again.ron",
            r#"(programs: { "mossholm_survival:oak": [["u"]] })"#,
        )]),
        "program library `mossholm_survival:oak` is already defined",
    );
    let twice = GLADE.replace(
        "    placements: [\n",
        "    placements: [\n        (biome: \"mymod:glade\", salt: \"mymod:glade_stubs\", cell: 8, spread: 3, chance: 0.5, groves: None, max_slope: 2, ground: [\"mossholm_survival:grass_block\"], kinds: [(kind: \"mymod:stub\", weight: 1)]),\n",
    );
    has(
        &refused(&[source("mymod", "mymod/worldgen/glade.ron", &twice)]),
        "placement `mymod:glade_stubs` is given twice in the file",
    );
    let many: String = (0..65).map(|i| format!("\"mymod:x{i}\", ")).collect();
    has(
        &refused(&[source(
            "mymod",
            "mymod/worldgen/many.ron",
            &format!("(disable: [{many}])"),
        )]),
        "`disable` holds 65 entries, past 64",
    );
}

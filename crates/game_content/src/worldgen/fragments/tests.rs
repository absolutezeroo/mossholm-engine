//! Worldgen fragments: merged in order, namespaced, replacing and disabling
//! by salt, conflicts naming both packs, the whole validated.

use super::*;
use crate::{
    LoadError,
    worldgen::{FieldNode, load_worldgen},
};

const SHIPPED_WORLDGEN: &str =
    include_str!("../../../../../content/mossholm_survival/world/worldgen.ron");

pub(super) fn registry() -> BlockRegistry {
    crate::test_support::shipped_registry()
}

pub(super) fn base() -> WorldgenSettings {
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

pub(super) fn source<'a>(pack: &'a str, file: &'a str, text: &'a str) -> FragmentSource<'a> {
    FragmentSource { pack, file, text }
}

/// Every message of a refused merge.
fn refused(fragments: &[FragmentSource<'_>]) -> Vec<String> {
    refused_on(&base(), fragments)
}

pub(super) fn refused_on(base: &WorldgenSettings, fragments: &[FragmentSource<'_>]) -> Vec<String> {
    match merge_worldgen(base, fragments, &registry()) {
        Err(LoadError::Invalid(errors)) => errors.iter().map(ToString::to_string).collect(),
        other => panic!("expected a refused merge, got {other:?}"),
    }
}

pub(super) fn has(errors: &[String], expected: &str) {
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
        &[source("mymod", "mymod/world/worldgen/glade.ron", GLADE)],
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
    let found = refused(&[source(
        "othermod",
        "othermod/world/worldgen/glade.ron",
        GLADE,
    )]);
    for what in [
        "the biome `mymod:glade`",
        "the program library `mymod:stub`",
        "the kind `mymod:stub`",
        "the placement salt `mymod:glade_stubs`",
    ] {
        has(&found, what);
    }
    has(&found, "othermod/world/worldgen/glade.ron");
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
        &[source("mymod", "mymod/world/worldgen/plains.ron", &replace)],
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
        &[source("mymod", "mymod/world/worldgen/quiet.ron", &disable)],
        &registry(),
    )
    .unwrap();
    assert!(merged.features.placements.iter().all(|p| p.salt != plains));

    let found = refused(&[
        source("mymod", "mymod/world/worldgen/plains.ron", &replace),
        source("othermod", "othermod/world/worldgen/quiet.ron", &disable),
    ]);
    has(
        &found,
        &format!(
            "`{plains}` is changed by both mymod/world/worldgen/plains.ron and othermod/world/worldgen/quiet.ron"
        ),
    );
    has(
        &refused(&[source(
            "mymod",
            "mymod/world/worldgen/quiet.ron",
            r#"(disable: ["mymod:nothing"])"#,
        )]),
        "`disable` names `mymod:nothing`, which no placement, scatter, vein, biome, kind or surface rule has",
    );
}

/// A desert elsewhere and otherwise made, and a birch of other boughs.
const DESERT: &str = r#"(biomes: [(
    name: "core:desert",
    climate: (temperature: 0.8, humidity: -0.6, erosion: 0.25),
    top: "mossholm_survival:stone",
    filler: "mossholm_survival:stone",
)])"#;
const BIRCH: &str = r#"(kinds: [(
    name: "mossholm_survival:birch",
    programs: "mossholm_survival:birch",
    stem: "mossholm_survival:oak_branch",
    taper: 2,
    limb_radius: 4,
)])"#;

/// A biome and a kind of the game pack are replaced by name, where they stand in
/// their list (of two biomes as near to a climate, the first has it). Failed before: a pack could
/// only add its own.
#[test]
fn a_biome_and_a_kind_are_replaced_by_name() {
    let base = base();
    let desert = source("mymod", "mymod/world/worldgen/desert.ron", DESERT);
    let birch = source("othermod", "othermod/world/worldgen/birch.ron", BIRCH);
    let merged = merge_worldgen(&base, &[desert, birch], &registry()).unwrap();

    let names = |settings: &WorldgenSettings| -> (Vec<String>, Vec<String>) {
        (
            settings.biomes.iter().map(|b| b.name.clone()).collect(),
            settings
                .features
                .kinds
                .iter()
                .map(|k| k.name.clone())
                .collect(),
        )
    };
    assert_eq!(names(&merged), names(&base), "one for one, in place");
    for (old, new) in base.biomes.iter().zip(&merged.biomes) {
        assert_eq!(old != new, old.name == "core:desert", "{}", old.name);
    }
    for (old, new) in base.features.kinds.iter().zip(&merged.features.kinds) {
        let theirs = old.name == "mossholm_survival:birch";
        assert_eq!(old != new, theirs, "{}", old.name);
    }
    assert_eq!(
        merge_worldgen(&base, &[birch, desert], &registry()).unwrap(),
        merged,
        "the load order has no part in it"
    );
}

/// `disable` takes a biome, a kind or a surface rule away by name. What still
/// names one that is gone is refused, never dropped unseen.
#[test]
fn a_biome_a_kind_and_a_surface_rule_are_disabled_by_name() {
    let base = base();
    let off = |names: &str| format!("(disable: [{names}])");
    // With all that names the grove: its trees, and what is scattered in it among others.
    let scattered = (base.features.scatters.iter())
        .filter(|one| one.biomes.iter().any(|biome| biome == "core:cherry_grove"))
        .map(|one| one.salt.as_str());
    let gone = [
        "core:cherry_grove",
        "mossholm_survival:cherry_trees",
        "mossholm_survival:cherry",
        "mossholm_survival:sea_gravel",
    ];
    let named: Vec<String> = (gone.into_iter().chain(scattered))
        .map(|name| format!("{name:?}"))
        .collect();
    let whole = off(&named.join(", "));
    let merged = merge_worldgen(
        &base,
        &[source(
            "mymod",
            "mymod/world/worldgen/no_cherry.ron",
            &whole,
        )],
        &registry(),
    )
    .unwrap();
    assert_eq!(merged.biomes.len(), base.biomes.len() - 1);
    assert!(merged.biomes.iter().all(|b| b.name != "core:cherry_grove"));
    assert_eq!(merged.features.kinds.len(), base.features.kinds.len() - 1);
    assert_eq!(merged.surface.len(), base.surface.len() - 1);
    assert!(
        merged
            .features
            .kinds
            .iter()
            .all(|k| k.name != "mossholm_survival:cherry")
    );

    // The trees of the grove still stand in it.
    for gone in ["core:cherry_grove", "mossholm_survival:cherry"] {
        let text = off(&format!("{gone:?}"));
        let found = refused(&[source("mymod", "mymod/world/worldgen/off.ron", &text)]);
        has(&found, gone);
        has(&found, "features.placements");
    }
}

/// A biome or a kind is changed by one pack, whatever the load order, as a
/// placement is.
#[test]
fn a_biome_and_a_kind_are_changed_by_one_pack() {
    let off = |name: &str| format!("(disable: [{name:?}])");
    for (what, name, replace) in [
        ("biome", "core:desert", DESERT),
        ("kind", "mossholm_survival:birch", BIRCH),
    ] {
        let off = off(name);
        let mine = source("mymod", "mymod/world/worldgen/mine.ron", replace);
        for theirs in [replace, off.as_str()] {
            let theirs = source("othermod", "othermod/world/worldgen/theirs.ron", theirs);
            for (first, second) in [(mine, theirs), (theirs, mine)] {
                has(
                    &refused(&[first, second]),
                    &format!(
                        "{what} `{name}` is written by both {} and {}",
                        first.file, second.file
                    ),
                );
            }
        }
        // Twice by one pack is a mistake too.
        let again = source("mymod", "mymod/world/worldgen/again.ron", replace);
        has(
            &refused(&[mine, again]),
            &format!("{what} `{name}` is already written in mymod/world/worldgen/mine.ron"),
        );
    }

    // What a pack adds is its own.
    let glade = source("mymod", "mymod/world/worldgen/glade.ron", GLADE);
    for name in ["mymod:glade", "mymod:stub"] {
        let off = off(name);
        let theirs = source("othermod", "othermod/world/worldgen/off.ron", &off);
        has(
            &refused(&[glade, theirs]),
            "is written by both mymod/world/worldgen/glade.ron and othermod/world/worldgen/off.ron",
        );
        has(
            &refused(&[theirs, glade]),
            &format!("`disable` names `{name}`, which no placement"),
        );
    }
}

/// The merged settings are validated whole: a kind two packs both call the same, an unknown
/// block, a fragment that does not parse; every error at once.
#[test]
fn the_merge_is_validated_whole() {
    let found = refused(&[
        source("mymod", "mymod/world/worldgen/glade.ron", GLADE),
        source(
            "mymod",
            "mymod/world/worldgen/again.ron",
            r#"(kinds: [(name: "mymod:stub", programs: "mymod:stub", stem: "mossholm_survival:oak_branch", taper: 1, limb_radius: 7)])"#,
        ),
        source("mymod", "mymod/world/worldgen/broken.ron", "(kinds: [)"),
    ]);
    has(&found, "mymod:stub");
    has(&found, "mymod/world/worldgen/broken.ron");
}

/// Scatters follow the rules of placements: added in the pack's namespace, replaced by salt where
/// they stand in the list, disabled, and changed by one pack alone.
#[test]
fn scatters_are_added_replaced_and_disabled_by_salt() {
    let strewn = |salt: &str, chance: f32| {
        format!(
            r#"(scatters: [(salt: "{salt}", biomes: ["mossholm_survival:sea"], chance: {chance}, depth: Some((min: 1, max: 9)), stacks: [(block: "mossholm_survival:stone", weight: 1)])])"#
        )
    };
    let salts = |settings: &WorldgenSettings| -> Vec<(String, f32)> {
        let scatters = settings.features.scatters.iter();
        scatters.map(|s| (s.salt.clone(), s.chance)).collect()
    };
    let mut base = base();
    base.features.scatters.clear();
    let (first, second) = (strewn("mymod:a", 0.5), strewn("mymod:b", 0.25));
    let first = source("mymod", "mymod/world/worldgen/a.ron", &first);
    let second = source("mymod", "mymod/world/worldgen/b.ron", &second);
    let merged = merge_worldgen(&base, &[first, second], &registry()).unwrap();
    let added = [("mymod:a".to_owned(), 0.5), ("mymod:b".to_owned(), 0.25)];
    assert_eq!(salts(&merged), added);

    // Another pack, over a world that has them already.
    let theirs = strewn("mymod:a", 1.0);
    let theirs = source("othermod", "othermod/world/worldgen/a.ron", &theirs);
    let replaced = merge_worldgen(&merged, &[theirs], &registry()).unwrap();
    assert_eq!(
        salts(&replaced),
        [("mymod:a".to_owned(), 1.0), added[1].clone()]
    );
    let off = source(
        "othermod",
        "othermod/world/worldgen/off.ron",
        r#"(disable: ["mymod:b"])"#,
    );
    let disabled = merge_worldgen(&merged, &[off], &registry()).unwrap();
    assert_eq!(salts(&disabled), added[..1]);

    has(
        &refused_on(&base, &[first, theirs]),
        "`mymod:a` is changed by both mymod/world/worldgen/a.ron and othermod/world/worldgen/a.ron",
    );
    has(&refused_on(&base, &[theirs]), "scatter salt `mymod:a`");
}

/// Veins follow them too: added in the pack's namespace, their regions' noise included, replaced
/// where they stand in the list, disabled, and changed by one pack alone.
#[test]
fn veins_are_added_replaced_and_disabled_by_salt() {
    let vein = |salt: &str, chance: f32, region: &str| {
        format!(
            r#"(veins: [(salt: "{salt}", block: "mossholm_survival:iron_ore", cell: 32, chance: {chance}, heights: level([(at: 0, share: 1.0)]), length: (min: 4, max: 8), radius: (min: 1.0, max: 2.0), region: Some((noise: (salt: "{region}", period: 512.0, octaves: 1, gain: 0.5, lacunarity: 2.0), threshold: 0.0)))])"#
        )
    };
    let salts = |settings: &WorldgenSettings| -> Vec<(String, f32)> {
        let veins = settings.veins.iter();
        veins.map(|v| (v.salt.clone(), v.chance)).collect()
    };
    let mut base = base();
    base.veins.clear();
    let first = vein("mymod:a", 0.5, "mymod:a_region");
    let second = vein("mymod:b", 0.25, "mymod:b_region");
    let first = source("mymod", "mymod/world/worldgen/a.ron", &first);
    let second = source("mymod", "mymod/world/worldgen/b.ron", &second);
    let merged = merge_worldgen(&base, &[first, second], &registry()).unwrap();
    let added = [("mymod:a".to_owned(), 0.5), ("mymod:b".to_owned(), 0.25)];
    assert_eq!(salts(&merged), added);

    // Another pack keeps the regions of the one it replaces, and may not take a third's name.
    let theirs = vein("mymod:a", 1.0, "mymod:a_region");
    let theirs = source("othermod", "othermod/world/worldgen/a.ron", &theirs);
    let replaced = merge_worldgen(&merged, &[theirs], &registry()).unwrap();
    assert_eq!(
        salts(&replaced),
        [("mymod:a".to_owned(), 1.0), added[1].clone()]
    );
    let stray = vein("mymod:a", 1.0, "mymod:elsewhere");
    let stray = source("othermod", "othermod/world/worldgen/a.ron", &stray);
    has(
        &refused_on(&merged, &[stray]),
        "vein region salt `mymod:elsewhere`",
    );
    let off = source(
        "othermod",
        "othermod/world/worldgen/off.ron",
        r#"(disable: ["mymod:b"])"#,
    );
    let disabled = merge_worldgen(&merged, &[off], &registry()).unwrap();
    assert_eq!(salts(&disabled), added[..1]);

    has(
        &refused_on(&base, &[first, theirs]),
        "`mymod:a` is changed by both mymod/world/worldgen/a.ron and othermod/world/worldgen/a.ron",
    );
    has(&refused_on(&base, &[theirs]), "vein salt `mymod:a`");
}

/// Review of F7b: a placement a fragment adds is its own; another pack replacing or disabling
/// it is a conflict naming both, whatever the load order; a library already defined, a salt
/// given twice in one file and a list past its cap are refused.
#[test]
fn an_added_placement_belongs_to_its_pack_and_other_mistakes_are_refused() {
    let glade = source("mymod", "mymod/world/worldgen/glade.ron", GLADE);
    let replace = r#"(placements: [(biome: "mymod:glade", salt: "mymod:glade_stubs", cell: 16, spread: 4, chance: 0.1, groves: None, max_slope: 2, ground: ["mossholm_survival:grass_block"], kinds: [(kind: "mymod:stub", weight: 1)])])"#;
    let other = source("othermod", "othermod/world/worldgen/take.ron", replace);
    has(
        &refused(&[glade, other]),
        "`mymod:glade_stubs` is changed by both mymod/world/worldgen/glade.ron and othermod/world/worldgen/take.ron",
    );
    let disable = source(
        "othermod",
        "othermod/world/worldgen/off.ron",
        r#"(disable: ["mymod:glade_stubs"])"#,
    );
    has(
        &refused(&[glade, disable]),
        "`mymod:glade_stubs` is changed by both mymod/world/worldgen/glade.ron and othermod/world/worldgen/off.ron",
    );
    // Its own pack may change it in a later file.
    let own = source("mymod", "mymod/world/worldgen/tweak.ron", replace);
    assert!(merge_worldgen(&base(), &[glade, own], &registry()).is_ok());

    has(
        &refused(&[source(
            "mossholm_survival",
            "mossholm_survival/world/worldgen/again.ron",
            r#"(programs: { "mossholm_survival:oak": [["u"]] })"#,
        )]),
        "program library `mossholm_survival:oak` is already defined",
    );
    let twice = GLADE.replace(
        "    placements: [\n",
        "    placements: [\n        (biome: \"mymod:glade\", salt: \"mymod:glade_stubs\", cell: 8, spread: 3, chance: 0.5, groves: None, max_slope: 2, ground: [\"mossholm_survival:grass_block\"], kinds: [(kind: \"mymod:stub\", weight: 1)]),\n",
    );
    has(
        &refused(&[source("mymod", "mymod/world/worldgen/glade.ron", &twice)]),
        "placement `mymod:glade_stubs` is given twice in the file",
    );
    let many: String = (0..193).map(|i| format!("\"mymod:x{i}\", ")).collect();
    has(
        &refused(&[source(
            "mymod",
            "mymod/world/worldgen/many.ron",
            &format!("(disable: [{many}])"),
        )]),
        "`disable` holds 193 entries, past 192",
    );
}

/// A mod's massif: its own fields, and what they do to the shape.
const MASSIF: &str = r#"(
    fields: {
        "mymod:massif": sum([const(60), product([noise(salt: Some("mymod:massif"), period: 512, octaves: 3), const(40)])]),
        "mymod:where": clamp(of: noise(salt: Some("mymod:where"), period: 4096, octaves: 2), low: 0, high: 1),
    },
    shape: [
        (slot: height, how: raise, by: "mymod:massif", mask: Some("mymod:where")),
        (slot: amplitude, how: scale, by: "mymod:where"),
    ],
    ranges: (height: Some((-160, 360))),
)"#;

/// Another mod's: a plain added everywhere and a ceiling.
const PLAIN: &str = r#"(
    fields: { "othermod:swell": product([noise(salt: Some("othermod:swell"), period: 900, octaves: 2), const(6)]) },
    shape: [
        (slot: height, how: add, by: "othermod:swell"),
        (slot: height, how: lower, by: "othermod:swell", mask: Some("mossholm_survival:erosion")),
    ],
)"#;

/// Two packs shape the same land; which loads first changes nothing.
#[test]
fn packs_shape_the_land_together_whatever_their_order() {
    let base = base();
    let massif = source("mymod", "mymod/world/worldgen/massif.ron", MASSIF);
    let plain = source("othermod", "othermod/world/worldgen/plain.ron", PLAIN);
    let one = merge_worldgen(&base, &[massif, plain], &registry()).unwrap();
    let other = merge_worldgen(&base, &[plain, massif], &registry()).unwrap();
    assert_eq!(one.shape, other.shape);
    assert_eq!(one.fields, other.fields);
    assert_eq!(one.shape.height.range, (-160.0, 360.0));
    assert_eq!(one.shape.amplitude.range, base.shape.amplitude.range);
    // Scale, add, raise, lower, from the inside out: the last one is outermost.
    let FieldNode::Min(lowered) = &one.shape.height.value else {
        panic!("{:?}", one.shape.height.value);
    };
    let FieldNode::Max(raised) = &lowered[0] else {
        panic!("{lowered:?}");
    };
    let FieldNode::Sum(added) = &raised[0] else {
        panic!("{raised:?}");
    };
    assert_eq!(added[0], base.shape.height.value);
    assert_eq!(added[1], FieldNode::Field("othermod:swell".to_owned()));
    // A mask at 0 gives the slot's lowest value, which raises nothing.
    assert_eq!(
        raised[1],
        FieldNode::Mix {
            from: Box::new(FieldNode::Const(-160.0)),
            to: Box::new(FieldNode::Field("mymod:massif".to_owned())),
            by: Box::new(FieldNode::Field("mymod:where".to_owned())),
        }
    );
}

/// A field of the game pack is replaced by name, keeping its salt; a biome of the pack shapes
/// the land through a field of its own.
#[test]
fn a_fragment_replaces_a_field_and_shapes_its_biome() {
    let base = base();
    let replace = r#"(fields: {
        "mossholm_survival:detail": noise(salt: Some("core:height"), period: 200, octaves: 4),
        "mymod:in_glade": biome(name: "mymod:glade", fade: 0.2),
        "mymod:low": product([biome(name: "core:desert", fade: 0.3), const(-4)]),
    }, shape: [(slot: height, how: add, by: "mymod:low", mask: Some("mymod:in_glade"))])"#;
    let merged = merge_worldgen(
        &base,
        &[
            source("mymod", "mymod/world/worldgen/glade.ron", GLADE),
            source("mymod", "mymod/world/worldgen/land.ron", replace),
        ],
        &registry(),
    )
    .unwrap();
    assert_eq!(merged.fields.len(), base.fields.len() + 2);
    assert_ne!(
        merged.fields["mossholm_survival:detail"],
        base.fields["mossholm_survival:detail"]
    );
}

#[test]
fn field_mistakes_and_conflicts_name_their_file() {
    let detail = |pack: &str| {
        format!(
            r#"(fields: {{ "mossholm_survival:detail": noise(salt: Some("{pack}:n"), period: 200, octaves: 4) }})"#
        )
    };
    let (mine, theirs) = (detail("mymod"), detail("othermod"));
    has(
        &refused(&[
            source("mymod", "mymod/world/worldgen/a.ron", &mine),
            source("othermod", "othermod/world/worldgen/b.ron", &theirs),
        ]),
        "field `mossholm_survival:detail` is written by both mymod/world/worldgen/a.ron and othermod/world/worldgen/b.ron",
    );
    has(
        &refused(&[
            source("mymod", "mymod/world/worldgen/a.ron", &mine),
            source("mymod", "mymod/world/worldgen/b.ron", &mine),
        ]),
        "field `mossholm_survival:detail` is already written in mymod/world/worldgen/a.ron",
    );
    let found = refused(&[source(
        "mymod",
        "mymod/world/worldgen/c.ron",
        r#"(
            fields: {
                "othermod:x": const(1),
                "mymod:n": noise(salt: Some("core:height"), period: 200, octaves: 4),
                "mymod:gone": biome(name: "mymod:nowhere", fade: 0.2),
                "mymod:thin": biome(name: "core:desert", fade: 0),
            },
            shape: [
                (slot: height, how: add, by: "mymod:missing"),
                (slot: height, how: add, by: "mymod:n"),
                (slot: height, how: add, by: "mymod:n"),
            ],
        )"#,
    )]);
    for expected in [
        "`othermod:x`",
        "the noise salt `core:height`",
        "mymod:nowhere",
        "a number from 0.01 to 4",
        "`shape` names the field `mymod:missing`, which no pack has",
        "the shape is changed twice by `mymod:n`",
        "mymod/world/worldgen/c.ron",
    ] {
        has(&found, expected);
    }
}

/// The climate chooses the biomes, so it may not read one: refused, not an endless loop.
#[test]
fn the_climate_reads_no_biome() {
    let circular = r#"(fields: {
        "mossholm_survival:temperature": biome(name: "core:desert", fade: 0.3),
    })"#;
    has(
        &refused(&[source("mymod", "mymod/world/worldgen/loop.ron", circular)]),
        "no biome behind the climate",
    );
}

/// Surface rules are added, or replaced by name; two packs replacing one are refused, and the
/// packs' load order changes nothing.
#[test]
fn packs_add_surface_rules_and_replace_them_by_name() {
    let cap = |pack: &str, top: &str| {
        format!(
            r#"(surface: [(name: "{pack}:cap", height: Some((90, 511)), top: "mossholm_survival:{top}")])"#
        )
    };
    let (mine, theirs) = (cap("mymod", "snow_block"), cap("othermod", "dirt"));
    let mine = source("mymod", "mymod/world/worldgen/cap.ron", &mine);
    let theirs = source("othermod", "othermod/world/worldgen/cap.ron", &theirs);
    // Without the shipped pack's own.
    let mut bare = base();
    bare.surface.clear();
    let order = |fragments: &[FragmentSource<'_>]| -> Vec<String> {
        let merged = merge_worldgen(&bare, fragments, &registry()).unwrap();
        crate::worldgen::surface_order(&merged.surface)
            .iter()
            .map(|rule| rule.name.clone())
            .collect()
    };
    assert_eq!(order(&[mine, theirs]), ["mymod:cap", "othermod:cap"]);
    assert_eq!(order(&[theirs, mine]), ["mymod:cap", "othermod:cap"]);

    let taken = cap("mymod", "dirt");
    let taken = source("othermod", "othermod/world/worldgen/take.ron", &taken);
    has(
        &refused(&[mine, taken]),
        "surface rule `mymod:cap` is written by both mymod/world/worldgen/cap.ron and othermod/world/worldgen/take.ron",
    );
    has(
        &refused(&[taken]),
        "the surface rule (that no pack loaded before has to replace) `mymod:cap` is not in the pack's namespace",
    );
}

/// The example of a land (`content/examples_land`): its region and its place join the game's, in the groups they
/// say, its pools and its mouth the game's own, and move nothing of the others, whatever other pack is there.
#[test]
fn the_example_land_joins_the_game() {
    let base = base();
    let land = source(
        "examples_land",
        "examples_land/world/worldgen/red_hills.ron",
        include_str!("../../../../../content/examples_land/world/worldgen/red_hills.ron"),
    );
    let water = source(
        "examples_land",
        "examples_land/world/worldgen/red_pools.ron",
        include_str!("../../../../../content/examples_land/world/worldgen/red_pools.ron"),
    );
    let rock = source(
        "examples_land",
        "examples_land/world/worldgen/red_rock.ron",
        include_str!("../../../../../content/examples_land/world/worldgen/red_rock.ron"),
    );
    let glade = source("mymod", "mymod/world/worldgen/glade.ron", GLADE);
    for fragments in [
        &[land, rock, water][..],
        &[land, rock, water, glade],
        &[glade, land, rock, water],
    ] {
        let merged = merge_worldgen(&base, fragments, &registry()).unwrap();
        assert_eq!(merged.biomes[..base.biomes.len()], base.biomes);
        let hot = merged.biomes.iter();
        let hot: Vec<&str> = hot
            .filter(|biome| biome.is_named("#mossholm_survival:hot"))
            .map(|biome| biome.name.as_str())
            .collect();
        assert!(hot.contains(&"examples_land:red_hills"), "{hot:?}");
        assert!(hot.contains(&"core:desert"), "{hot:?}");
        assert_eq!(merged.surface.len(), base.surface.len() + 1);
        assert_eq!(
            merged.features.scatters.len(),
            base.features.scatters.len() + 1
        );
        assert_ne!(merged.shape.height.value, base.shape.height.value);
        assert_eq!(merged.shape.height.range, base.shape.height.range);

        // Its country lies after the game's, its halls, its geodes and its caves too.
        let (rocks, before) = (
            merged.geology.as_ref().unwrap(),
            base.geology.as_ref().unwrap(),
        );
        assert_eq!(rocks.provinces[..before.provinces.len()], before.provinces);
        assert_eq!(
            rocks.provinces.last().unwrap().name,
            "examples_land:red_rock"
        );
        assert_eq!(rocks.rocks.len(), before.rocks.len() + 1);
        assert_eq!(merged.veins.len(), base.veins.len() + 1);
        let (caves, before) = (merged.caves.as_ref().unwrap(), base.caves.as_ref().unwrap());
        assert_eq!(caves.terms.len(), before.terms.len() + 1);
        assert_eq!(caves.biomes.len(), before.biomes.len() + 1);

        let wet = merged.biomes.iter();
        let mut wet = wet.filter(|biome| biome.is_named("#mossholm_survival:wet"));
        assert!(wet.any(|biome| biome.name == "examples_land:waterside"));
        let (own, game) = (merged.courses.unwrap(), base.courses.as_ref().unwrap());
        assert_eq!(own.pools.len(), game.pools.len() + 1);
        // The game's deltas are tried first: theirs is every river wide enough.
        let mouths = crate::worldgen::course_mouths(&own.mouths);
        let mouths: Vec<&str> = mouths.iter().map(|mouth| mouth.name.as_str()).collect();
        assert_eq!(mouths, ["mossholm_survival:delta", "examples_land:fork"]);
    }
}

/// A pack's place within a group of the game's regions; one the game has is replaced and taken away.
#[test]
fn a_pack_brings_a_place_changes_one_and_takes_one_away() {
    let place = |name: &str, top: &str| {
        format!(
            r##"(
                fields: {{ "mymod:mask": x }},
                biomes: [(
                    name: "{name}",
                    place: Some((within: ["#mossholm_survival:open"], where: "mymod:mask")),
                    top: "mossholm_survival:{top}", filler: "mossholm_survival:dirt",
                )],
            )"##
        )
    };
    let merged = |base: &WorldgenSettings, text: &str| {
        let fragment = source("mymod", "mymod/world/worldgen/hollow.ron", text);
        merge_worldgen(base, &[fragment], &registry()).unwrap()
    };
    let top = |land: &WorldgenSettings, name: &str| {
        let hollow = land.biomes.iter().find(|biome| biome.name == name);
        hollow.map(|biome| biome.top.clone())
    };
    let gravel = Some("mossholm_survival:gravel".to_owned());
    let brought = merged(&base(), &place("mymod:hollow", "gravel"));
    assert_eq!(top(&brought, "mymod:hollow"), gravel);

    let mut game = base();
    let mut own = brought.biomes.last().unwrap().clone();
    own.name = "core:hollow".into();
    own.place.as_mut().unwrap().mask = "mossholm_survival:detail".into();
    own.top = "mossholm_survival:stone".into();
    game.biomes.push(own);
    let changed = merged(&game, &place("core:hollow", "gravel"));
    assert_eq!(top(&changed, "core:hollow"), gravel);
    assert_eq!(changed.biomes.len(), game.biomes.len());
    let gone = merged(&game, r#"(disable: ["core:hollow"])"#);
    assert_eq!(top(&gone, "core:hollow"), None);
}

/// The places the game ships are named by its rules and its plants: a pack takes one away by the field that
/// says where it is.
#[test]
fn a_pack_takes_a_shipped_place_away_by_its_field() {
    let game = base();
    let places = game.biomes.iter().filter_map(|biome| biome.place.as_ref());
    let masks: Vec<&str> = places.map(|place| place.mask.as_str()).collect();
    assert!(masks.len() >= 7, "{masks:?}");
    for mask in masks {
        let text = format!(r#"(fields: {{ "{mask}": const(0) }})"#);
        let fragment = source("mymod", "mymod/world/worldgen/gone.ron", &text);
        let land = merge_worldgen(&game, &[fragment], &registry()).unwrap();
        let graph = land.field_graph().unwrap();
        assert_eq!(
            graph.bounds(graph.field(mask).unwrap()),
            Some((0.0, 0.0)),
            "{mask}"
        );
    }
}

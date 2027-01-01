//! What items say of the fluids they hold: read, resolved, and what a file may not say.

use super::*;
use crate::LoadError;
use crate::blocks::{LoadedPacks, PackSource, load_packs};
use crate::items::ItemTags;
use crate::pack::parse_manifest;
use crate::recipes::{RecipeSource, load_recipes};
use crate::test_support::{ENGINE_BLOCK_FILES, ENGINE_DIR, ENGINE_MANIFEST};

const MANIFEST: &str = r#"(id: "m", version: "0.1.0", api_version: 1,
    depends: [(id: "mossholm", version: "^0.1")])"#;
const FLUID: &str = r#"(color: (1, 1, 1), solid: false, opaque: false, breakable: false, placeable: false,
    components: [fluid(
        spread: (delay_ms: 250, drain_delay_ms: 100, drop_off: 1, slope_search: 4),
        motion: (half_life_ms: 155, sprint_half_life_ms: 329, swim: 2.0, sprint: 4.0, rise: 3.5, sink: 0.5,
            current: 1.4),
        contact: (breathable: true, damage: 0, resets_fall: true),
    )])"#;

/// The jar of oil, whose `pours` is as `pours` says, beside a jar of tar.
fn load(pours: &str) -> Result<(LoadedPacks, PoursTable), String> {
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
    let washed = |by: &str| {
        format!("(color: (1, 1, 2), solid: false, opaque: false, components: [floodable({by})])")
    };
    let (any, tar_only) = (washed(""), washed(r#"by: Some(["m:tar"])"#));
    let blocks = [
        ("oil.ron", FLUID),
        ("rock.ron", "(color: (1, 1, 3))"),
        ("tar.ron", FLUID),
        ("tuft.ron", any.as_str()),
        ("wax.ron", tar_only.as_str()),
    ];
    let oil = format!("(stack: (max: 1), {pours})");
    let items = [
        ("drill.ron", "(durability: (max: 9))"),
        ("jar.ron", "(stack: (max: 16))"),
        ("oil_jar.ron", oil.as_str()),
        ("slow.ron", "(cooldown: (lasts_s: 1))"),
        (
            "tar_jar.ron",
            r#"(pours: (fluid: "m:tar", empty: "m:jar"))"#,
        ),
    ];
    let pack = PackSource {
        dir: "content/m",
        manifest: MANIFEST,
        block_files: &blocks,
        item_files: &items,
        item_change_files: &[],
        ..engine
    };
    let told = |error| match error {
        LoadError::Invalid(errors) => {
            let errors: Vec<String> = errors.iter().map(ToString::to_string).collect();
            errors.join("\n")
        }
        other => panic!("{other:?}"),
    };
    let loaded = load_packs(&[engine, pack]).map_err(told)?;
    let manifest = parse_manifest(MANIFEST).unwrap();
    let source = RecipeSource {
        dir: "content/m",
        manifest: &manifest,
        recipes: &[],
        kinds: &[],
    };
    let recipes = load_recipes::<&str>(&[source], &loaded, &ItemTags::default()).map_err(told)?;
    let pours = recipes.worked().pours().clone();
    Ok((loaded, pours))
}

const OIL: &str = r#"pours: (fluid: "m:oil", empty: "m:jar", poured_sound: "m:glug")"#;

#[test]
fn one_empty_item_takes_each_fluid_that_a_full_one_names() {
    let (packs, pours) = load(OIL).unwrap();
    let registry = &packs.registry;
    let item = |name: &str| packs.items.id_of(name).unwrap();
    let state = |name: &str, level: u8| {
        let key = format!("{name}[fluid_falling=false,fluid_level={level}]");
        registry.id_of(&key).unwrap()
    };
    let filled = |with: &str, id| {
        let vessel = pours.filled(registry, item(with), id);
        vessel.map(|vessel| packs.items.get(vessel.full).unwrap().name.as_str())
    };
    assert_eq!(filled("m:jar", state("m:oil", 0)), Some("m:oil_jar"));
    assert_eq!(filled("m:jar", state("m:tar", 0)), Some("m:tar_jar"));
    // A flow, no fluid, no state there is; by one that is full, and by one that takes none.
    assert_eq!(filled("m:jar", state("m:oil", 1)), None);
    for id in ["m:rock", "mossholm:air"] {
        assert_eq!(filled("m:jar", registry.id_of(id).unwrap()), None, "{id}");
    }
    assert_eq!(filled("m:jar", BlockId(u16::MAX)), None);
    assert_eq!(filled("m:oil_jar", state("m:oil", 0)), None);
    assert_eq!(filled("m:drill", state("m:oil", 0)), None);
    assert!(pours.takes(item("m:jar")) && !pours.takes(item("m:oil_jar")));

    let (oil, vessel) = pours.poured_by(item("m:oil_jar")).unwrap();
    assert_eq!(oil.source(registry), Some(state("m:oil", 0)));
    assert_eq!(vessel.empty, item("m:jar"));
    assert_eq!(vessel.poured_sound.as_deref(), Some("m:glug"));
    assert_eq!(vessel.taken_sound, None);
    assert!(pours.poured_by(item("m:jar")).is_none());
}

#[test]
fn a_poured_fluid_knows_what_it_washes_away() {
    let (packs, pours) = load(OIL).unwrap();
    let washes = |item: &str, block: &str| {
        let (fluid, _) = pours.poured_by(packs.items.id_of(item).unwrap()).unwrap();
        fluid.washes(&packs.registry, packs.registry.id_of(block).unwrap())
    };
    for (item, block, expected) in [
        ("m:oil_jar", "m:tuft", true),
        ("m:oil_jar", "m:wax", false),
        ("m:oil_jar", "m:rock", false),
        ("m:tar_jar", "m:tuft", true),
        ("m:tar_jar", "m:wax", true),
    ] {
        assert_eq!(washes(item, block), expected, "{item} on {block}");
    }
}

#[test]
fn what_a_file_may_not_say_is_told_with_its_item() {
    for (pours, expected) in [
        (
            r#"pours: (fluid: "m:rock", empty: "m:jar")"#,
            "`m:rock`: it is no fluid",
        ),
        (
            r#"pours: (fluid: "m:none", empty: "m:jar")"#,
            "`m:none`: it is no fluid",
        ),
        (
            r#"pours: (fluid: "other:oil", empty: "m:jar")"#,
            "does not depend on `other`",
        ),
        (
            r#"pours: (fluid: "m:oil", empty: "m:none")"#,
            "item `m:oil_jar`, `pours`: no loaded pack has the item `m:none`",
        ),
        (
            r#"pours: (fluid: "m:tar", empty: "m:jar")"#,
            "`m:jar` filled with `m:tar` is `m:oil_jar` already",
        ),
        (
            r#"pours: (fluid: "m:oil", empty: "m:oil_jar")"#,
            "is what another is without its own",
        ),
        (
            r#"pours: (fluid: "m:oil", empty: "m:tar_jar")"#,
            "is what another is without its own",
        ),
        (
            r#"pours: (fluid: "m:oil", empty: "m:drill")"#,
            "does not wear",
        ),
        (
            r#"pours: (fluid: "m:oil", empty: "m:slow")"#,
            "wait for no `cooldown`",
        ),
        (
            r#"pours: (fluid: "m:oil", empty: "m:jar", taken_sound: "Glug")"#,
            "no name of a sound",
        ),
        (
            r#"places: "m:rock", pours: (fluid: "m:oil", empty: "m:jar")"#,
            "places a block",
        ),
    ] {
        match load(pours) {
            Ok(_) => panic!("{pours} is taken"),
            Err(told) => assert!(told.contains(expected), "{pours}: {told}"),
        }
    }
}

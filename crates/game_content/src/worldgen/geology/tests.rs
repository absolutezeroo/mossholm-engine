//! The rules of the `geology` section, one broken at a time, and what packs change of it.

use super::*;
use crate::worldgen::{
    FieldNode, FragmentSource, WorldgenSettings, load_worldgen, merge_worldgen, validate_worldgen,
};
use crate::{LoadError, parse_ron, test_support::shipped_registry};

const SHIPPED_WORLDGEN: &str =
    include_str!("../../../../../content/mossholm_survival/world/worldgen.ron");

const PLAIN: &str = r#"(
    axes: ("t:crust", "t:age"),
    fold: Some("t:fold"),
    rocks: [(
        block: "mossholm_survival:sandstone",
        veins: {"mossholm_survival:coal_ore": "mossholm_survival:iron_ore"},
    )],
    provinces: [
        (name: "t:old", at: (0.5, 0.0), spread: (0.1, 0.2), layers: [
            (block: "mossholm_survival:sandstone", from: Some(40)),
            (block: "mossholm_survival:stone", from: Some(-20)),
            (block: "mossholm_survival:obsidian"),
        ]),
        (name: "t:young", at: (-0.5, 0.0), layers: [(block: "mossholm_survival:stone")]),
    ],
)"#;

/// The shipped land, over the rocks of [`PLAIN`].
fn land() -> WorldgenSettings {
    let mut settings = load_worldgen(SHIPPED_WORLDGEN, &shipped_registry()).unwrap();
    // The game's own provinces, and what is there alone: the fields that ask for one, those that read them, and so on.
    let asks = |node: &FieldNode, gone: &[String]| {
        let text = format!("{node:?}");
        text.contains("Province(") || gone.iter().any(|name| text.contains(&format!("{name:?}")))
    };
    let mut gone: Vec<String> = Vec::new();
    loop {
        let before = gone.len();
        let found = settings.fields.iter().filter(|(_, node)| asks(node, &gone));
        gone = found.map(|(name, _)| name.clone()).collect();
        if gone.len() == before {
            break;
        }
    }
    settings.fields.retain(|name, _| !gone.contains(name));
    settings.veins.clear();
    settings.caves = None;
    for (name, node) in [
        ("t:crust", "noise(period: 900, octaves: 2)"),
        ("t:age", "noise(period: 700, octaves: 2)"),
        (
            "t:fold",
            "product([const(20), noise(salt: Some(\"t:fold\"), period: 400, octaves: 1)])",
        ),
        ("t:wet", "course(distance)"),
        ("t:named", "biome(name: \"core:desert\", fade: 1)"),
        ("t:rough", "noise(period: 16384, octaves: 14)"),
        ("t:in_old", "province(\"t:old\")"),
    ] {
        settings
            .fields
            .insert(name.into(), parse_ron(node).unwrap());
    }
    settings.geology = Some(parse_ron(PLAIN).unwrap());
    settings
}

fn paths(settings: &WorldgenSettings) -> Vec<String> {
    let errors = validate_worldgen(settings, &shipped_registry());
    let path = |error: &ContentError| match error {
        ContentError::OutOfRange { at, .. }
        | ContentError::InvalidId { at, .. }
        | ContentError::DuplicateId { at, .. }
        | ContentError::UnknownName { at, .. }
        | ContentError::NotGround { at, .. }
        | ContentError::UnknownBlock { at, .. } => at.clone(),
        other => format!("{other:?}"),
    };
    errors.iter().map(path).collect()
}

#[test]
fn every_mistake_is_refused_at_its_path() {
    assert_eq!(paths(&land()), [""; 0]);
    type Change = fn(&mut GeologySettings);
    let cases: &[(Change, &str)] = &[
        (|g| g.axes.0 = "t:gone".into(), "geology.axes.0"),
        (|g| g.axes.1 = "t:wet".into(), "geology.axes.1"),
        (|g| g.axes.1 = "t:rough".into(), "geology"),
        (|g| g.fold = Some("t:gone".into()), "geology.fold"),
        (|g| g.fold = Some("t:wet".into()), "geology.fold"),
        (
            |g| g.fold = Some("mossholm_survival:base_height".into()),
            "geology.fold",
        ),
        (|g| g.provinces.clear(), "geology.provinces"),
        (
            |g| g.provinces[1].name = "young".into(),
            "geology.provinces[1].name",
        ),
        (
            |g| g.provinces[1].name = "t:old".into(),
            "geology.provinces[1].name",
        ),
        (
            |g| g.provinces[0].at.0 = f32::NAN,
            "geology.provinces[0].at",
        ),
        (|g| g.provinces[0].at.1 = 4.1, "geology.provinces[0].at"),
        (
            |g| g.provinces[0].spread.0 = -0.1,
            "geology.provinces[0].spread",
        ),
        (
            |g| g.provinces[0].spread.1 = f32::INFINITY,
            "geology.provinces[0].spread",
        ),
        (
            |g| g.provinces[0].layers.clear(),
            "geology.provinces[0].layers",
        ),
        (
            |g| {
                let layer = g.provinces[0].layers[2].clone();
                g.provinces[0].layers = vec![layer; 9];
            },
            "geology.provinces[0].layers",
        ),
        (
            |g| g.provinces[0].layers[0].from = None,
            "geology.provinces[0].layers",
        ),
        (
            |g| g.provinces[0].layers[0].from = Some(-20),
            "geology.provinces[0].layers",
        ),
        (
            |g| g.provinces[0].layers[0].from = Some(600),
            "geology.provinces[0].layers",
        ),
        (
            |g| g.provinces[0].layers[2].from = Some(-90),
            "geology.provinces[0].layers",
        ),
        (
            |g| g.provinces[0].layers[1].block = "t:gone".into(),
            "geology.provinces[0].layers[1].block",
        ),
        (
            |g| g.provinces[0].layers[1].block = "mossholm_survival:cobweb".into(),
            "geology.provinces[0].layers[1].block",
        ),
        (
            |g| g.rocks.push(g.rocks[0].clone()),
            "geology.rocks[1].block",
        ),
        (
            |g| {
                let veins = &mut g.rocks[0].veins;
                veins.insert("mossholm_survival:iron_ore".into(), "t:gone".into());
            },
            "geology.rocks[0].veins.\"mossholm_survival:iron_ore\"",
        ),
    ];
    for (i, &(change, at)) in cases.iter().enumerate() {
        let mut settings = land();
        // Nothing but the axes may be wrong with a province of an axis that is.
        settings.fields.remove("t:in_old");
        change(settings.geology.as_mut().unwrap());
        assert_eq!(paths(&settings), [at], "{i}");
    }
}

#[test]
fn an_axis_reads_the_place_alone() {
    let mut settings = land();
    settings.fields.remove("t:in_old");
    settings.geology.as_mut().unwrap().axes.1 = "t:named".into();
    assert!(paths(&settings).contains(&"geology.axes.1".to_owned()));
}

/// An axis that asks where a province is would wait for itself.
#[test]
fn a_province_is_refused_behind_itself() {
    let mut settings = land();
    settings.geology.as_mut().unwrap().axes.0 = "t:in_old".into();
    let errors = validate_worldgen(&settings, &shipped_registry());
    assert!(
        matches!(&errors[..], [ContentError::FieldCycle(names), ..] if names.contains(&"t:in_old".to_owned())),
        "{errors:?}"
    );
}

#[test]
fn a_field_names_a_province_there_is() {
    let mut settings = land();
    let unknown = parse_ron("province(\"t:gone\")").unwrap();
    settings.fields.insert("t:in_old".into(), unknown);
    assert_eq!(paths(&settings), ["fields.\"t:in_old\""]);
    // In a land of one rock no place is in a province, and nothing that asks is wrong.
    settings = land();
    settings.geology = None;
    assert_eq!(paths(&settings), [""; 0]);
    let node = settings.field_graph().unwrap();
    let node = (node.field("t:in_old")).and_then(|field| node.bounds(field));
    assert_eq!(node, Some((-1.0, -1.0)));
}

fn merged(base: &WorldgenSettings, files: &[(&str, &str)]) -> Result<WorldgenSettings, String> {
    let names: Vec<String> = files
        .iter()
        .map(|(pack, _)| format!("{pack}/world/worldgen/a.ron"))
        .collect();
    let sources: Vec<FragmentSource<'_>> = files
        .iter()
        .zip(&names)
        .map(|(&(pack, text), file)| FragmentSource { pack, file, text })
        .collect();
    merge_worldgen(base, &sources, &shipped_registry()).map_err(|error| match error {
        LoadError::Invalid(errors) => {
            let errors: Vec<String> = errors.iter().map(ToString::to_string).collect();
            errors.join("; ")
        }
        other => other.to_string(),
    })
}

fn names(settings: &WorldgenSettings) -> Vec<&str> {
    let geology = settings.geology.as_ref().unwrap();
    geology.provinces.iter().map(|p| p.name.as_str()).collect()
}

#[test]
fn a_pack_adds_replaces_and_takes_away() {
    let base = land();
    let mine = (
        "mymod",
        r#"(geology: Some((
            rocks: [(block: "mossholm_survival:sandstone", veins: {"mossholm_survival:gold_ore": "mossholm_survival:iron_ore"})],
            provinces: [
                (name: "mymod:red", at: (0, 1), layers: [(block: "mossholm_survival:red_sandstone")]),
                (name: "t:young", at: (-0.6, 0), layers: [(block: "mossholm_survival:obsidian")]),
            ],
        )))"#,
    );
    let land = merged(&base, &[mine]).unwrap();
    assert_eq!(names(&land), ["t:old", "t:young", "mymod:red"]);
    let geology = land.geology.as_ref().unwrap();
    assert_eq!(geology.provinces[1].at, (-0.6, 0.0));
    assert_eq!(geology.axes, base.geology.as_ref().unwrap().axes);
    // What was said of the rock stays said.
    assert_eq!((geology.rocks.len(), geology.rocks[0].veins.len()), (1, 2));

    let without = ("other", r#"(geology: Some((disable: ["t:young"])))"#);
    let error = merged(&base, &[mine, without]).unwrap_err();
    assert!(
        error.contains("other") && error.contains("mymod"),
        "{error}"
    );
    let none = ("other", "(without: [geology])");
    assert_eq!(merged(&base, &[none]).unwrap().geology, None);
    let gone = ("other", r#"(geology: Some((disable: ["t:gone"])))"#);
    assert!(merged(&base, &[gone]).unwrap_err().contains("t:gone"));
    let foreign = (
        "other",
        r#"(geology: Some((provinces: [(name: "t:new", at: (0, 1), layers: [(block: "mossholm_survival:stone")])])))"#,
    );
    assert!(merged(&base, &[foreign]).unwrap_err().contains("other:"));
}

/// Together, packs may give rocks to a land that has one.
#[test]
fn packs_give_a_geology_to_a_land_without() {
    let mut base = land();
    base.fields.remove("t:in_old");
    base.geology = None;
    let half = ("mymod", r#"(geology: Some((fold: Some("t:fold"))))"#);
    let error = merged(&base, &[half]).unwrap_err();
    assert!(error.contains("`axes`, `provinces`"), "{error}");
    let whole = (
        "other",
        r#"(geology: Some((
            axes: Some(("t:crust", "t:age")),
            provinces: [(name: "other:all", at: (0, 0), layers: [(block: "mossholm_survival:sandstone")])],
        )))"#,
    );
    let land = merged(&base, &[half, whole]).unwrap();
    assert_eq!(names(&land), ["other:all"]);
    assert_eq!(land.geology.unwrap().fold.as_deref(), Some("t:fold"));
}

/// The word is taken where the ground is made of something, and nowhere else.
#[test]
fn the_ground_may_be_the_rock() {
    let mut settings = land();
    let rock = || ROCK.to_owned();
    let biome = &mut settings.biomes[0];
    (biome.top, biome.filler) = (rock(), rock());
    settings.surface[0].top = rock();
    settings.features.placements[0].ground = vec![rock()];
    settings.features.scatters[0].ground = vec![rock()];
    assert_eq!(paths(&settings), [""; 0]);
    settings.default_block = rock();
    settings.shore_block = rock();
    assert_eq!(paths(&settings), ["default_block", "shore_block"]);
}

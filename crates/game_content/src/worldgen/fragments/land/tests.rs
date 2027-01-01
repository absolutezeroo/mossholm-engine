//! The land, its courses and its caves changed by packs: whatever their load order, each value by
//! one of them, every conflict naming both files.

use super::super::tests::{base, has, refused_on, registry, source};
use super::*;
use crate::worldgen::fragments::merge_worldgen;
use crate::{parse_ron, worldgen::course_heads};

const MINE: &str = "mymod/world/worldgen/a.ron";
const THEIRS: &str = "othermod/world/worldgen/b.ron";

/// The shipped settings, their kinds of pools named `t:head0`, `t:head1`...
fn named() -> WorldgenSettings {
    let mut land = base();
    land.courses.as_mut().unwrap().heads.truncate(3);
    for (i, head) in land.courses.as_mut().unwrap().heads.iter_mut().enumerate() {
        head.name = format!("t:head{i}");
    }
    land
}

/// `base` with one fragment of `mymod`.
fn merged(base: &WorldgenSettings, text: &str) -> WorldgenSettings {
    merge_worldgen(base, &[source("mymod", MINE, text)], &registry()).unwrap()
}

/// `base` with a fragment of `mymod` and one of `othermod`, the same in both load orders.
fn merged_both(base: &WorldgenSettings, mine: &str, theirs: &str) -> WorldgenSettings {
    let (mine, theirs) = (
        source("mymod", MINE, mine),
        source("othermod", THEIRS, theirs),
    );
    let one = merge_worldgen(base, &[mine, theirs], &registry()).unwrap();
    let other = merge_worldgen(base, &[theirs, mine], &registry()).unwrap();
    assert_eq!(one, other);
    one
}

fn refused(base: &WorldgenSettings, text: &str) -> Vec<String> {
    refused_on(base, &[source("mymod", MINE, text)])
}

fn head(name: &str, priority: i32) -> String {
    format!(
        r#"(name: "{name}", priority: {priority}, chance: 0.1, radius: (4, 6), depth: 3, uneven: 8)"#
    )
}

fn pools(salt: &str) -> String {
    format!(
        r#"(fluid: "mossholm_survival:lava", surfaces: (lowest: -100, highest: -100, every: 24), depth: 6, bed: 2, noise: (salt: "{salt}", period: 96, octaves: 1, gain: 0.5, lacunarity: 2), threshold: 0.4, rim: 0.3)"#
    )
}

fn chambers(salt: &str) -> String {
    format!(
        r#"chambers(noise: (salt: "{salt}", period: 128, octaves: 1, gain: 0.5, lacunarity: 2), y_scale: 1, threshold: 0.5, taper: 40)"#
    )
}

fn cave_biome(name: &str, salt: &str) -> String {
    format!(
        r#"(name: "{name}", climate: (temperature: 0.8, humidity: 0.8), depth: (min: 20, max: 90), scatter: [(block: "mossholm_survival:moss_block", on: floor, chance: 0.1, salt: "{salt}")])"#
    )
}

fn head_names(land: &WorldgenSettings) -> Vec<&str> {
    let heads = &land.courses.as_ref().unwrap().heads;
    heads.iter().map(|head| head.name.as_str()).collect()
}

#[test]
fn a_pack_writes_the_values_of_the_land_over() {
    let base = base();
    let land = merged(
        &base,
        r#"(
            sea_level: Some(12),
            sea: Some((fluid: "mossholm_survival:lava")),
            default_block: Some("mossholm_survival:dirt"),
            shore_block: Some("mossholm_survival:stone"),
            surface_depth: Some(6),
            floor: Some((block: "mossholm_survival:stone", max_layers: 5, salt: "mymod:floor")),
            overhang: Some((noise: (salt: "core:density", period: 64, octaves: 1, gain: 0.5, lacunarity: 2), y_scale: 1)),
        )"#,
    );
    let mut expected = base;
    expected.sea_level = 12;
    expected.sea.as_mut().unwrap().fluid = "mossholm_survival:lava".into();
    expected.default_block = "mossholm_survival:dirt".into();
    expected.shore_block = "mossholm_survival:stone".into();
    expected.surface_depth = 6;
    let floor = expected.floor.as_mut().unwrap();
    floor.block = "mossholm_survival:stone".into();
    floor.max_layers = 5;
    floor.salt = "mymod:floor".into();
    expected.shape.overhang.noise.period = 64.0;
    expected.shape.overhang.y_scale = 1.0;
    assert_eq!(land, expected);
}

#[test]
fn a_pack_takes_parts_of_the_land_away() {
    let base = base();
    let mut dry = base.clone();
    dry.sea = None;
    assert_eq!(merged(&base, "(without: [sea])"), dry);

    let mut bare = dry.clone();
    bare.floor = None;
    bare.courses = None;
    let caves = bare.caves.as_mut().unwrap();
    caves.region = None;
    caves.entrances = None;
    let land = merged(
        &base,
        "(without: [cave_entrances, floor, sea, courses, cave_region])",
    );
    assert_eq!(land, bare);
    bare.caves = None;
    assert_eq!(
        merged(&base, "(without: [caves, sea, floor, courses])"),
        bare
    );

    let found = refused(&dry, "(without: [sea])");
    has(&found, "`without` takes `sea` away, which is not there");
    has(&found, MINE);
    let found = refused(&bare, "(without: [cave_region, courses])");
    has(&found, "`caves.region` away, which is not there");
    has(&found, "`courses` away, which is not there");
}

/// One value, one kind of pools, or all of the courses but nothing else.
#[test]
fn a_pack_changes_the_courses_alone() {
    let base = named();
    let land = merged(
        &base,
        "(courses: Some((width: Some([(x: 0.25, y: 8), (x: 32, y: 60)]))))",
    );
    let mut wide = base.clone();
    let courses = wide.courses.as_mut().unwrap();
    courses.width = vec![
        SplinePoint { x: 0.25, y: 8.0 },
        SplinePoint { x: 32.0, y: 60.0 },
    ];
    assert_eq!(land, wide);

    let land = merged(
        &base,
        r#"(courses: Some((fluid: Some(block("mossholm_survival:lava")))))"#,
    );
    assert_eq!(land.course_fluid(), Some("mossholm_survival:lava"));
    let mut molten = base.clone();
    molten.courses.as_mut().unwrap().fluid = CourseFluid::Block("mossholm_survival:lava".into());
    assert_eq!(land, molten);

    // Written whole: what it leaves out has its default.
    let land = merged(
        &base,
        r#"(courses: Some((supply: Some("mossholm_survival:erosion"), shore: Some((rise: 3)))))"#,
    );
    let courses = land.courses.unwrap();
    assert_eq!(courses.supply.as_deref(), Some("mossholm_survival:erosion"));
    assert_eq!(
        courses.shore,
        CourseShore {
            rise: 3.0,
            ..CourseShore::default()
        }
    );
}

/// A kind of pools of a higher priority is tried before the shipped ones, the last of which
/// takes every beginning left.
#[test]
fn a_pack_adds_a_kind_of_pools_before_the_shipped_ones() {
    let base = base();
    let land = merged(
        &base,
        &format!("(courses: Some((heads: [{}])))", head("mymod:hot", 10)),
    );
    let heads = &land.courses.as_ref().unwrap().heads;
    let shipped = &base.courses.as_ref().unwrap().heads;
    assert_eq!(heads[..shipped.len()], shipped[..]);
    assert_eq!(heads.len(), shipped.len() + 1);
    assert_eq!(course_heads(heads)[0].name, "mymod:hot");
}

#[test]
fn kinds_of_pools_are_replaced_or_disabled_by_name() {
    let base = named();
    let land = merged(
        &base,
        &format!(
            r#"(courses: Some((heads: [{}, {}], disable: ["t:head0"])))"#,
            head("mymod:hot", 0),
            head("t:head1", 0)
        ),
    );
    assert_eq!(head_names(&land), ["t:head1", "t:head2", "mymod:hot"]);
    let courses = land.courses.unwrap();
    assert_eq!(courses.heads[0].radius, (4.0, 6.0));
    assert_eq!(courses.heads[1], base.courses.unwrap().heads[2]);
}

/// The pools that stand alone: added, replaced and taken away as the heads are, by names of their own.
#[test]
fn lone_pools_are_added_replaced_or_disabled_by_name() {
    let lone =
        |name: &str| format!(r#"(name: "{name}", cell: 256, radius: (4, 6), depth: 3, uneven: 8)"#);
    let mut base = named();
    base.courses.as_mut().unwrap().pools.clear();
    let base = merged(
        &base,
        &format!(
            r#"(courses: Some((pools: [{}, {}])))"#,
            lone("mymod:old"),
            lone("mymod:gone")
        ),
    );
    let text = format!(
        r#"(courses: Some((pools: [{}], disable: ["mymod:gone"])))"#,
        lone("mymod:new")
    );
    let land = merged(&base, &text);
    let pools = &land.courses.as_ref().unwrap().pools;
    let names: Vec<&str> = pools.iter().map(|pool| pool.name.as_str()).collect();
    assert_eq!(names, ["mymod:old", "mymod:new"]);
    has(
        &refused(
            &base,
            &format!("(courses: Some((pools: [{}])))", lone("othermod:x")),
        ),
        "othermod:x",
    );
    // The mouths too, in a list of their own.
    let mouth = |name: &str, arms: u32| {
        format!(
            r#"(name: "{name}", width_from: 9, reach: (90, 200), arms: ({arms}, 5), depth: 2, rise: 1)"#
        )
    };
    let one = format!("(courses: Some((mouths: [{}])))", mouth("mymod:fan", 2));
    let with = merged(&base, &one);
    let other = format!("(courses: Some((mouths: [{}])))", mouth("mymod:fan", 4));
    let courses = merged(&with, &other).courses.unwrap();
    let mut fans = courses.mouths.iter();
    let fan = fans.find(|mouth| mouth.name == "mymod:fan");
    assert_eq!(fan.unwrap().arms, (4, 5));
    let gone = merged(&with, r#"(courses: Some((disable: ["mymod:fan"])))"#);
    assert_eq!(gone.courses.unwrap().mouths, base.courses.unwrap().mouths);
}

/// Two packs add to every list and change values; which loads first changes nothing.
#[test]
fn packs_change_the_land_together_whatever_their_order() {
    let base = named();
    let mine = format!(
        r#"(
            sea_level: Some(3),
            courses: Some((bank: Some(2), heads: [{}], disable: ["t:head0"])),
            caves: Some((terms: [{}], biomes: [{}], pools: [{}], disable: ["mossholm_survival:pillars"])),
        )"#,
        head("mymod:hot", 10),
        chambers("mymod:halls"),
        cave_biome("mymod:garden", "mymod:garden_floor"),
        pools("mymod:pools"),
    );
    let theirs = format!(
        r#"(
            without: [floor],
            courses: Some((blend: Some(40), heads: [{}, {}])),
            caves: Some((band: Some((bottom: -200, clearance: 12)), terms: [{}], biomes: [{}], pools: [{}])),
        )"#,
        head("othermod:b", 0),
        head("othermod:a", 0),
        chambers("othermod:halls"),
        cave_biome("othermod:garden", "othermod:garden_floor"),
        pools("othermod:pools"),
    );
    let land = merged_both(&base, &mine, &theirs);
    assert_eq!((land.sea_level, &land.floor), (3, &None));
    assert_eq!(
        head_names(&land),
        [
            "t:head1",
            "t:head2",
            "mymod:hot",
            "othermod:a",
            "othermod:b"
        ]
    );
    let courses = land.courses.as_ref().unwrap();
    assert_eq!((courses.bank, courses.blend), (2.0, 40.0));
    let caves = land.caves.as_ref().unwrap();
    assert_eq!(caves.band.bottom, -200);
    let terms: Vec<&str> = caves.terms.iter().map(term_key).collect();
    assert_eq!(terms[terms.len() - 2..], ["mymod:halls", "othermod:halls"]);
    assert!(!terms.contains(&"mossholm_survival:pillars"));
    let biomes: Vec<&str> = caves.biomes.iter().map(biome_key).collect();
    assert_eq!(
        biomes[biomes.len() - 2..],
        ["mymod:garden", "othermod:garden"]
    );
    let families: Vec<&str> = caves.pools.iter().map(pools_key).collect();
    assert_eq!(
        families[families.len() - 2..],
        ["mymod:pools", "othermod:pools"]
    );
}

/// What two packs both change is refused in both load orders, by a message naming both files.
#[test]
fn every_conflict_names_both_files() {
    let base = named();
    let taken_head = format!("(courses: Some((heads: [{}])))", head("t:head1", 0));
    let new_head = format!("(courses: Some((heads: [{}])))", head("mymod:hot", 0));
    let new_pools = format!("(caves: Some((pools: [{}])))", pools("mymod:pools"));
    let taken_pools = format!(
        "(caves: Some((pools: [{}])))",
        pools("mossholm_survival:lava_pools")
    );
    let cases: [(&str, &str, &str); 13] = [
        (
            "(sea_level: Some(1))",
            "(sea_level: Some(1))",
            "`sea_level`",
        ),
        (
            r#"(sea: Some((fluid: "mossholm_survival:lava")))"#,
            "(without: [sea])",
            "`sea` is taken away",
        ),
        (
            "(without: [sea])",
            "(without: [sea])",
            "the removal of `sea`",
        ),
        (
            "(courses: Some((ramp: Some(3))))",
            "(courses: Some((ramp: Some(2))))",
            "`courses.ramp`",
        ),
        (
            "(courses: Some((fluid: Some(dry))))",
            "(without: [courses])",
            "`courses` is taken away",
        ),
        (
            &taken_head,
            r#"(courses: Some((disable: ["t:head1"])))"#,
            "`courses.t:head1`",
        ),
        // What a pack adds is its own.
        (
            &new_head,
            r#"(courses: Some((disable: ["mymod:hot"])))"#,
            "`courses.mymod:hot`",
        ),
        (
            &new_head,
            "(without: [courses])",
            "`courses.mymod:hot` changed",
        ),
        (
            &taken_pools,
            r#"(caves: Some((disable: ["mossholm_survival:lava_pools"])))"#,
            "`caves.mossholm_survival:lava_pools`",
        ),
        (
            &new_pools,
            r#"(caves: Some((disable: ["mymod:pools"])))"#,
            "`caves.mymod:pools`",
        ),
        (&new_pools, "(without: [caves])", "`caves` is taken away"),
        (
            "(caves: Some((band: Some((bottom: -200, clearance: 8)))))",
            "(caves: Some((band: Some((bottom: -210, clearance: 8)))))",
            "`caves.band`",
        ),
        (
            "(without: [cave_region])",
            "(without: [caves])",
            "`caves.region` changed",
        ),
    ];
    for (mine, theirs, expected) in cases {
        let (a, b) = (
            source("mymod", MINE, mine),
            source("othermod", THEIRS, theirs),
        );
        for order in [[a, b], [b, a]] {
            let found = refused_on(&base, &order);
            assert!(
                found.iter().any(|error| error.contains(expected)
                    && error.contains(MINE)
                    && error.contains(THEIRS)),
                "no `{expected}` with both files in {found:#?}"
            );
            assert!(
                !found.iter().any(|error| error.contains("which no")
                    || error.contains("which nothing")
                    || error.contains("not there")),
                "a conflict told as something missing: {found:#?}"
            );
        }
    }
    // One file against itself.
    has(
        &refused(
            &base,
            r#"(without: [sea], sea: Some((fluid: "mossholm_survival:lava")))"#,
        ),
        "`sea` is taken away",
    );
    has(
        &refused(&base, "(without: [sea, sea])"),
        "the removal of `sea` is already written in mymod/world/worldgen/a.ron",
    );
}

/// Courses with only what they cannot leave out.
const LEAST: [(&str, &str); 10] = [
    ("salt", r#""mymod:courses""#),
    ("order", r#""mossholm_survival:course_order""#),
    ("level", r#""mossholm_survival:course_level""#),
    ("outlet_area", "1"),
    ("wander", "8"),
    ("max_cut", "12"),
    ("catchment", "0.25"),
    ("min_length", "512"),
    ("width", "[(x: 1, y: 9)]"),
    ("depth", "[(x: 1, y: 2)]"),
];

/// A world without courses gets those packs write together: at least what has no default, and the
/// defaults are those of `worldgen.ron`.
#[test]
fn packs_give_courses_to_a_world_without() {
    let mut bare = base();
    bare.courses = None;
    let fields = |form: fn(&str) -> String, but: &[&str]| -> String {
        LEAST
            .iter()
            .filter(|(field, _)| !but.contains(field))
            .map(|(field, value)| format!("{field}: {}, ", form(value)))
            .collect()
    };
    let changed = |value: &str| format!("Some({value})");
    let plain: CourseSettings =
        parse_ron(&format!("({})", fields(|value| value.to_owned(), &[]))).unwrap();
    let whole = format!("(courses: Some(({})))", fields(changed, &[]));
    assert_eq!(merged(&bare, &whole).courses, Some(plain.clone()));

    // One pack gives the depth and a kind of pools to the courses of the other.
    let most = format!("(courses: Some(({})))", fields(changed, &["depth"]));
    let rest = format!(
        "(courses: Some((depth: Some([(x: 1, y: 2)]), heads: [{}])))",
        head("othermod:hot", 0)
    );
    let courses = merged_both(&bare, &most, &rest).courses.unwrap();
    assert_eq!(courses.heads.len(), 1);
    assert_eq!(
        CourseSettings {
            heads: Vec::new(),
            ..courses
        },
        plain
    );

    // Every field missing is named, in one error.
    let part = format!(
        "(courses: Some(({})))",
        fields(changed, &["order", "min_length", "depth"])
    );
    let found = refused(&bare, &part);
    assert_eq!(found.len(), 1, "{found:#?}");
    has(
        &found,
        "no pack has courses yet, so `courses` must also give `order`, `min_length`, `depth`",
    );
    let names: Vec<&str> = LEAST.iter().map(|&(field, _)| field).collect();
    assert_eq!(names, REQUIRED);
    has(
        &refused(&bare, "(courses: Some(()))"),
        &format!("`{}`", REQUIRED.join("`, `")),
    );
}

#[test]
fn packs_give_caves_to_a_world_without() {
    let mut bare = base();
    bare.caves = None;
    let mine = format!(
        "(caves: Some((band: Some((bottom: -200, clearance: 8)), terms: [{}])))",
        chambers("mymod:halls")
    );
    let theirs = format!("(caves: Some((pools: [{}])))", pools("othermod:pools"));
    let caves = merged_both(&bare, &mine, &theirs).caves.unwrap();
    assert_eq!(caves.band.bottom, -200);
    assert_eq!((caves.terms.len(), caves.pools.len()), (1, 1));
    assert!(caves.biomes.is_empty() && caves.region.is_none() && caves.entrances.is_none());

    let found = refused(&bare, &theirs.replace("othermod", "mymod"));
    assert_eq!(found.len(), 1, "{found:#?}");
    has(
        &found,
        "no pack has caves yet, so `caves` must also give `band`, `terms`",
    );
    let bottomless = format!("(caves: Some((terms: [{}])))", chambers("mymod:halls"));
    has(&refused(&bare, &bottomless), "must also give `band`");
}

/// The caves' entries are replaced in their place and keep the salts they had; the others go by
/// their key, whatever they are.
#[test]
fn cave_entries_are_replaced_or_disabled_by_key() {
    let base = base();
    let shipped = base.caves.as_ref().unwrap();
    let text = format!(
        r#"(caves: Some((
            region: Some((noise: (salt: "mossholm_survival:cave_region", period: 900, octaves: 1, gain: 0.5, lacunarity: 2), threshold: 0.2)),
            terms: [{}],
            biomes: [{}],
            pools: [{}],
            disable: ["mossholm_survival:tunnel_a", "mossholm_survival:mossy_caves", "mossholm_survival:water_pools"],
        )))"#,
        chambers("mossholm_survival:chambers"),
        cave_biome(
            "mossholm_survival:crystal_caves",
            "mossholm_survival:floor_crystals"
        ),
        pools("mossholm_survival:lava_pools"),
    );
    let caves = merged(&base, &text).caves.unwrap();
    let keys = |caves: &CaveSettings| -> Vec<String> {
        let terms = caves.terms.iter().map(term_key);
        let biomes = caves.biomes.iter().map(biome_key);
        let pools = caves.pools.iter().map(pools_key);
        let keys = terms.chain(biomes).chain(pools);
        keys.map(str::to_owned).collect()
    };
    let mut expected = keys(shipped);
    expected.retain(|key| {
        ![
            "mossholm_survival:tunnel_a",
            "mossholm_survival:mossy_caves",
            "mossholm_survival:water_pools",
        ]
        .contains(&key.as_str())
    });
    assert_eq!(keys(&caves), expected);
    assert_eq!(caves.region.unwrap().noise.period, 900.0);
    assert_eq!(caves.pools[0].depth, 6);
    assert_eq!(caves.entrances, shipped.entrances);
}

/// Every new name and salt is in the pack's namespace; all the others are refused at once.
#[test]
fn new_names_and_salts_are_the_packs_own() {
    let text = format!(
        r#"(
            floor: Some((block: "mossholm_survival:stone", max_layers: 2, salt: "other:floor")),
            overhang: Some((noise: (salt: "other:overhang", period: 64, octaves: 1, gain: 0.5, lacunarity: 2), y_scale: 1)),
            courses: Some((salt: Some("other:courses"), heads: [{}, (radius: (4, 6), depth: 3, uneven: 8)])),
            caves: Some((
                region: Some((noise: (salt: "other:region", period: 900, octaves: 1, gain: 0.5, lacunarity: 2), threshold: 0.2)),
                terms: [{}],
                biomes: [{}],
                pools: [{}],
            )),
        )"#,
        head("other:head", 0),
        chambers("other:halls"),
        cave_biome("other:garden", "other:garden_floor"),
        pools("other:pools"),
    );
    let found = refused(&base(), &text);
    for name in [
        "floor",
        "overhang",
        "courses",
        "head",
        "region",
        "halls",
        "garden",
        "garden_floor",
        "pools",
    ] {
        has(
            &found,
            &format!("`other:{name}` is not in the pack's namespace `mymod:`"),
        );
    }
    has(&found, "`courses.heads[1]` has no `name`");
    // A salt already there, but not of what is replaced, is no pack's to take.
    let taken = format!(
        "(caves: Some((biomes: [{}])))",
        cave_biome("mymod:garden", "mossholm_survival:floor_crystals")
    );
    has(
        &refused(&base(), &taken),
        "`mossholm_survival:floor_crystals` is not in the pack's namespace",
    );
}

#[test]
fn what_is_not_there_cannot_be_disabled() {
    let found = refused(
        &base(),
        r#"(courses: Some((disable: ["mymod:none", ""])), caves: Some((disable: ["mymod:gone"])))"#,
    );
    has(&found, "`courses.disable` names `mymod:none`");
    // The shipped kinds without a name stay.
    has(&found, "`courses.disable` names ``");
    has(&found, "`caves.disable` names `mymod:gone`");
}

/// A list past its cap is refused before any merge work, whatever else is wrong in it.
#[test]
fn a_long_list_is_refused_before_any_merge() {
    let many = |entry: &str, count: usize| format!("{entry}, ").repeat(count);
    let cases = [
        (
            format!("(without: [{}])", many("sea", 7)),
            "`without` holds 7 entries, past 6",
        ),
        (
            format!(
                "(courses: Some((heads: [{}])))",
                many(&head("other:x", 0), 17)
            ),
            "`courses.heads` holds 17 entries, past 16",
        ),
        (
            format!("(courses: Some((disable: [{}])))", many(r#""other:x""#, 41)),
            "`courses.disable` holds 41 entries, past 40",
        ),
        (
            format!(
                "(caves: Some((terms: [{}])))",
                many(&chambers("other:x"), 9)
            ),
            "`caves.terms` holds 9 entries, past 8",
        ),
        (
            format!(
                "(caves: Some((biomes: [{}])))",
                many(&cave_biome("other:x", "other:y"), 17)
            ),
            "`caves.biomes` holds 17 entries, past 16",
        ),
        (
            format!("(caves: Some((pools: [{}])))", many(&pools("other:x"), 9)),
            "`caves.pools` holds 9 entries, past 8",
        ),
        (
            format!("(caves: Some((disable: [{}])))", many(r#""other:x""#, 33)),
            "`caves.disable` holds 33 entries, past 32",
        ),
    ];
    let base = base();
    for (text, expected) in &cases {
        let found = refused(&base, text);
        assert_eq!(found.len(), 1, "{found:#?}");
        has(&found, expected);
    }
}

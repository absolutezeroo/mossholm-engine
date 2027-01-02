//! Which rock lies where, against the definition: each province and each layer measured one by one, and a
//! column alone against its chunk column.

use game_content::worldgen::{
    FeatureScatter, ROCK, RockSettings, ScatterBase, ScatterStack, Span, SurfaceRule, VeinHeights,
    VeinRadius, VeinSettings, VeinShare, WorldgenSettings,
};
use game_voxel::registry::BlockDef;
use game_voxel::{
    BlockFlags, BlockPos, ChunkPos, ChunkStorage, LocalPos, TILE_SAMPLES, far::TileKey,
};

use super::*;
use crate::fields::Program;
use crate::{TilePath, WorldGenerator};

/// What the frozen settings name, then four rocks, a mineral and what it is in one of them.
fn registry() -> BlockRegistry {
    let names = [
        "mossholm:air",
        "mossholm_survival:stone",
        "mossholm_survival:dirt",
        "mossholm_survival:grass_block",
        "mossholm_survival:sand",
        "mossholm_survival:bedrock",
        "t:red",
        "t:white",
        "t:black",
        "t:grey",
        "t:ore",
        "t:red_ore",
    ];
    let defs = names.iter().enumerate().map(|(i, name)| BlockDef {
        name: (*name).to_owned(),
        flags: if i == 0 {
            BlockFlags::default()
        } else {
            BlockFlags::SOLID.union(BlockFlags::OPAQUE)
        },
        color: [0; 3],
    });
    BlockRegistry::new(defs.collect()).unwrap()
}

/// The frozen land over three provinces, a few hundred blocks wide each so that a small place has borders, with
/// a fold. Its grounds are never stone: what is stone is the default block.
fn land() -> WorldgenSettings {
    let fields = r#"fields: {
        "t:a": noise(salt: None, period: 700, octaves: 2, gain: 0.5, lacunarity: 2),
        "t:b": noise(salt: None, period: 500, octaves: 1, gain: 0.5, lacunarity: 2),
        "t:fold": product([
            const(40),
            noise(salt: Some("t:fold"), period: 300, octaves: 2, gain: 0.5, lacunarity: 2),
        ]),
        "t:in_red": province("t:red"),"#;
    let geology = r#"geology: Some((
        axes: ("t:a", "t:b"),
        fold: Some("t:fold"),
        provinces: [
            (name: "t:red", at: (0.3, 0), spread: (0.05, 0.1), layers: [
                (block: "t:red", from: Some(20)),
                (block: "mossholm_survival:stone", from: Some(-30)),
                (block: "t:red", from: Some(-200)),
                (block: "t:black"),
            ]),
            (name: "t:white", at: (-0.3, 0.1), layers: [
                (block: "t:white", from: Some(0)),
                (block: "t:black"),
            ]),
            (name: "t:grey", at: (0, -0.4), layers: [(block: "t:grey")]),
        ],
    )),
    climate: ("#;
    let frozen = include_str!("../../tests/data/worldgen.ron");
    let text = frozen.replacen("fields: {", fields, 1);
    // The section, not a biome's own.
    let text = text.replacen("\n    climate: (", &format!("\n    {geology}"), 1);
    let mut settings = game_content::worldgen::parse_worldgen(&text).unwrap();
    for biome in &mut settings.biomes {
        for block in [&mut biome.top, &mut biome.filler] {
            if block == "mossholm_survival:stone" {
                *block = "mossholm_survival:sand".into();
            }
        }
    }
    settings
}

fn rocks(settings: &WorldgenSettings) -> Rocks {
    let graph = settings.field_graph().unwrap();
    let geology = settings.geology.as_ref().unwrap();
    let rocks = Rocks::new(42, geology, &graph, &registry()).unwrap();
    rocks.unwrap()
}

/// Places all over, each side of 0.
fn places(count: i32) -> impl Iterator<Item = (i32, i32)> {
    (0..count).map(|i| {
        let along = |step: i32| (i * step).rem_euclid(50_000) - 25_000;
        (along(7919), along(10_007))
    })
}

/// At the corners of the squares, where nothing is in between, the province is the nearest and the layer the one
/// that holds the height.
#[test]
fn the_nearest_province_is_there() {
    let settings = land();
    let (rocks, graph) = (rocks(&settings), settings.field_graph().unwrap());
    let node = |name: &str| graph.field(name).unwrap();
    let fields = Program::new(42, &graph, [node("t:a"), node("t:b"), node("t:fold")]);
    let geology = settings.geology.as_ref().unwrap();
    let mut met = [0; 3];
    for (x, z) in places(2000) {
        let (x, z) = (x.div_euclid(16) * 16, z.div_euclid(16) * 16);
        let [a, b, fold] = fields.at(x, z);
        let away = |(middle, half): AxesBox| {
            let past = |at: f32, i: usize| ((at - middle[i]).abs() - half[i]).max(0.0);
            (past(a, 0) * past(a, 0) + past(b, 1) * past(b, 1)).sqrt()
        };
        let own = rocks.province(x, z);
        let least = geology.provinces.iter().map(|p| away(p.in_axes()));
        let least = least.fold(f32::INFINITY, f32::min);
        let province = &geology.provinces[usize::from(own)];
        assert!(away(province.in_axes()) <= least + 1e-6, "({x}, {z})");
        assert_eq!(rocks.name(own), Some(province.name.as_str()));
        met[usize::from(own)] += 1;
        for y in [-300, -201, -200, -31, -30, -1, 0, 19, 20, 21, 90] {
            let lifted = y - fold.floor() as i32;
            let holds = |from: Option<i32>| from.is_none_or(|from| lifted >= from);
            let layer = province.layers.iter().find(|layer| holds(layer.from));
            let block = registry().id_of(&layer.unwrap().block).unwrap();
            assert_eq!(rocks.alone(x, y, z), block, "({x}, {y}, {z})");
        }
    }
    assert!(met.iter().all(|&count| count > 100), "{met:?}");
}

/// `province(..)` is above 0 in the province it names; near a border the rocks follow straight lines, 16 blocks
/// long, and may differ.
#[test]
fn a_field_says_the_province_it_is_in() {
    let settings = land();
    let (rocks, graph) = (rocks(&settings), settings.field_graph().unwrap());
    let field = Program::new(42, &graph, [graph.field("t:in_red").unwrap()]);
    let mut told = 0;
    for (x, z) in places(3000) {
        let [inside] = field.at(x, z);
        if inside.abs() > 0.02 {
            assert_eq!(
                rocks.province(x, z) == 0,
                inside > 0.0,
                "({x}, {z}): {inside}"
            );
            told += 1;
        }
    }
    assert!(told > 2500, "{told}");
}

/// A column alone, in its chunk column and across a border is one.
#[test]
fn a_column_is_the_same_alone() {
    let rocks = rocks(&land());
    for (cx, cz) in [(0, 0), (-1, 0), (-1, -1), (5, -9), (-31, 12)] {
        let column = rocks.column(cx, cz);
        for i in 0..COLUMNS {
            let (x, z) = (cx * 32 + i as i32 % 32, cz * 32 + i as i32 / 32);
            let mut pile = rocks.under(&column, i);
            for y in (-260..90).rev().step_by(3) {
                assert_eq!(pile.at(y), rocks.alone(x, y, z), "({x}, {y}, {z})");
            }
        }
    }
    // Far outside the world too.
    rocks.alone(i32::MAX, 0, i32::MIN);
}

/// One rock where every cell is one, and never where they are not.
#[test]
fn only_one_rock_is_only_one() {
    let rocks = rocks(&land());
    let (mut one, mut several) = (0, 0);
    for (cx, cz) in places(60).map(|(x, z)| (x.div_euclid(32), z.div_euclid(32))) {
        let column = rocks.column(cx, cz);
        for cy in -9..3 {
            let (low, high) = (cy * 32, cy * 32 + 31);
            let mut cells = (0..COLUMNS).flat_map(|i| {
                let mut pile = rocks.under(&column, i);
                (low..=high)
                    .rev()
                    .map(move |y| pile.at(y))
                    .collect::<Vec<_>>()
            });
            let first = cells.next().unwrap();
            let is_one = cells.all(|block| block == first);
            let found = rocks.only(&column, low, high);
            assert_eq!(found, is_one.then_some(first), "({cx}, {cy}, {cz})");
            if is_one { one += 1 } else { several += 1 }
        }
    }
    assert!(one > 100 && several > 100, "{one} and {several}");
}

fn generator(settings: &WorldgenSettings) -> WorldGenerator {
    WorldGenerator::new(42, settings, &registry()).unwrap()
}

/// The same land with and without rocks: what was the default block is the rock of its place, and nothing else
/// changed.
#[test]
fn a_chunk_is_its_columns_and_their_rocks() {
    let settings = land();
    let mut plain = settings.clone();
    plain.geology = None;
    plain.fields.remove("t:in_red");
    let (land, plain, rocks) = (generator(&settings), generator(&plain), rocks(&settings));
    let stone = registry().id_of("mossholm_survival:stone").unwrap();
    for (cx, cz) in [(0, 0), (-7, 3), (20, -41)] {
        for cy in [-16, -8, -7, -2, -1, 0, 1] {
            let pos = ChunkPos::new(cx, cy, cz);
            let (own, before) = (land.generate_chunk(pos), plain.generate_chunk(pos));
            for local in LocalPos::all() {
                let at = pos.block(local);
                let expected = match before.get(local) {
                    block if block == stone => rocks.alone(at.x, at.y, at.z),
                    block => block,
                };
                assert_eq!(own.get(local), expected, "{at:?}");
            }
        }
    }
}

/// Deep in a province of one rock nothing is stored but its name, by either of the two early exits.
#[test]
fn a_deep_chunk_of_one_rock_stays_uniform() {
    let settings = land();
    let (land, rocks) = (generator(&settings), rocks(&settings));
    let mut seen = 0;
    for (cx, cz) in places(40).map(|(x, z)| (x.div_euclid(32), z.div_euclid(32))) {
        for cy in [-12, -5] {
            let column = rocks.column(cx, cz);
            let Some(rock) = rocks.only(&column, cy * 32, cy * 32 + 31) else {
                continue;
            };
            let chunk = land.generate_chunk(ChunkPos::new(cx, cy, cz));
            assert!(
                matches!(chunk, ChunkStorage::Uniform(block) if block == rock),
                "({cx}, {cy}, {cz})"
            );
            seen += 1;
        }
    }
    assert!(seen > 20, "{seen}");
}

#[test]
fn a_generator_names_the_province_of_a_place() {
    let settings = land();
    let (land, rocks) = (generator(&settings), rocks(&settings));
    for (x, z) in places(50) {
        assert_eq!(land.province(x, z), rocks.name(rocks.province(x, z)));
    }
    assert_eq!(crate::tests::generator().province(0, 0), None);
}

/// Rock on the slopes from `low` up, top and filler.
fn bare(low: f32) -> SurfaceRule {
    SurfaceRule {
        name: "t:bare".into(),
        priority: 0,
        biomes: Vec::new(),
        height: None,
        offset: None,
        slope: Some((low, 1024.0)),
        course: None,
        mask: None,
        top: ROCK.into(),
        filler: Some(ROCK.into()),
        layers: Vec::new(),
    }
}

/// Where the ground is the rock, each block of it is the one of its own height.
#[test]
fn a_cliff_shows_its_layers() {
    let mut settings = land();
    settings.surface = vec![bare(1.0)];
    let (land, rocks) = (generator(&settings), rocks(&settings));
    let (mut cliffs, mut met) = (0, std::collections::BTreeSet::new());
    let mut chunks = std::collections::BTreeMap::new();
    for (x, z) in places(6000) {
        let column = land.column(x, z);
        if column.rule.is_none() || cliffs == 80 {
            continue;
        }
        cliffs += 1;
        for y in column.height - 6..=column.height {
            let (chunk, local) = BlockPos::new(x, y, z).split();
            let chunk = chunks
                .entry(chunk)
                .or_insert_with(|| land.generate_chunk(chunk));
            let block = chunk.get(local);
            if block != BlockId::AIR {
                assert_eq!(block, rocks.alone(x, y, z), "({x}, {y}, {z})");
                met.insert(block);
            }
        }
    }
    assert!(cliffs > 50 && met.len() > 2, "{cliffs} with {met:?}");
}

/// Near and far show the rock the chunks hold, over the borders of the provinces too.
#[test]
fn near_and_far_show_one_rock() {
    let mut settings = land();
    settings.surface = vec![bare(0.0)];
    let (land, rocks) = (generator(&settings), rocks(&settings));
    let mut chunks = std::collections::BTreeMap::new();
    let mut borders = 0;
    for (tx, tz) in [(0, 0), (-3, 2), (5, 1), (-7, -6), (11, -4), (2, 9)] {
        for (level, path) in [
            (1, TilePath::Exact),
            (1, TilePath::Estimated),
            (4, TilePath::Estimated),
        ] {
            let key = TileKey::new(level, tx, tz).unwrap();
            let tile = land.surface_tile(key, path);
            let mut met = [false; 3];
            for (sx, sz) in (0..TILE_SAMPLES).flat_map(|z| (0..TILE_SAMPLES).map(move |x| (x, z))) {
                let ((x, z), top) = (key.sample_column(sx, sz), tile.get(sx, sz));
                let y = i32::from(top.height);
                met[usize::from(rocks.province(x, z))] = true;
                assert_eq!(top.block, rocks.alone(x, y, z), "{path:?}: ({x}, {y}, {z})");
                if matches!(path, TilePath::Exact) {
                    let (chunk, local) = BlockPos::new(x, y, z).split();
                    let chunk = chunks
                        .entry(chunk)
                        .or_insert_with(|| land.generate_chunk(chunk));
                    assert_eq!(chunk.get(local), top.block, "({x}, {y}, {z})");
                }
            }
            borders += u32::from(met.iter().filter(|&&met| met).count() > 1);
        }
    }
    assert!(borders > 2, "{borders}");
}

#[test]
fn without_geology_rock_is_the_default_block() {
    let mut settings = land();
    settings.geology = None;
    settings.fields.remove("t:in_red");
    settings.surface = vec![bare(0.0)];
    let land = generator(&settings);
    let stone = registry().id_of(&settings.default_block).unwrap();
    for (x, z) in places(20) {
        let column = land.column(x, z);
        assert_eq!(land.layers(&column), (stone, stone));
        let (chunk, local) = BlockPos::new(x, column.height, z).split();
        assert_eq!(land.generate_chunk(chunk).get(local), stone);
    }
}

/// What lies on the rock lies on each of them, and on nothing else.
#[test]
fn a_list_that_names_the_rock_takes_them_all() {
    let mut settings = land();
    settings.surface = vec![bare(1.0)];
    settings.features.scatters = vec![FeatureScatter {
        salt: "t:strewn".into(),
        biomes: settings.biomes.iter().map(|b| b.name.clone()).collect(),
        ground: vec![ROCK.into()],
        chance: 1.0,
        groves: None,
        depth: None,
        on: ScatterBase::Ground,
        stacks: vec![ScatterStack {
            block: "mossholm_survival:dirt".into(),
            top: None,
            height: Span { min: 1, max: 1 },
            weight: 1,
        }],
    }];
    let land = generator(&settings);
    let mut met = [0; 2];
    for (x, z) in places(2000).filter(|&(x, z)| x % 4 == 0 || land.column(x, z).rule.is_some()) {
        let column = land.column(x, z);
        let (chunk, local) = BlockPos::new(x, 0, z).split();
        let strewn = land.feature_tops(chunk.x, chunk.z)[local.index() % COLUMNS] > column.height;
        assert_eq!(strewn, column.rule.is_some(), "({x}, {z})");
        met[usize::from(strewn)] += 1;
    }
    assert!(met.iter().all(|&count| count > 20), "{met:?}");
}

/// In a rock with a look of its mineral a vein wears that look; it goes round a rock that is known and says nothing of
/// it, unless it asks for that one by name; every other takes its own block.
#[test]
fn a_vein_wears_the_rock_it_is_in() {
    let id = |name: &str| registry().id_of(name).unwrap();
    let mut settings = land();
    let (mine, look) = ("t:ore".to_owned(), "t:red_ore".to_owned());
    settings.geology.as_mut().unwrap().rocks = vec![
        RockSettings {
            block: "t:red".into(),
            veins: [(mine.clone(), look)].into(),
        },
        RockSettings {
            block: "t:white".into(),
            veins: [].into(),
        },
    ];
    let plain = generator(&settings);
    for named in [false, true] {
        settings.veins = vec![VeinSettings {
            salt: "t:veins".into(),
            block: mine.clone(),
            into: if named {
                vec!["t:white".into(), "t:red".into()]
            } else {
                Vec::new()
            },
            cell: 16,
            chance: 1.0,
            heights: VeinHeights::Level(vec![VeinShare { at: 0, share: 1.0 }]),
            length: Span { min: 6, max: 14 },
            radius: VeinRadius { min: 1.5, max: 3.0 },
            taper: 0.6,
            rise: 1.0,
            y_scale: 1.0,
            fill: 1.0,
            shells: Vec::new(),
            hollow: None,
            region: None,
            mask: None,
            biomes: Vec::new(),
        }];
        let veined = generator(&settings);
        let mut met = std::collections::BTreeMap::new();
        for (cx, cz) in places(30).map(|(x, z)| (x.div_euclid(32), z.div_euclid(32))) {
            for cy in [-8, -7, -2, -1] {
                let pos = ChunkPos::new(cx, cy, cz);
                let (new, old) = (veined.generate_chunk(pos), plain.generate_chunk(pos));
                for at in LocalPos::all().filter(|&at| new.get(at) != old.get(at)) {
                    *met.entry((old.get(at), new.get(at))).or_insert(0) += 1;
                }
            }
        }
        let met: Vec<(BlockId, BlockId)> = met.into_keys().collect();
        let taken = if named {
            vec![("t:red", "t:red_ore"), ("t:white", "t:ore")]
        } else {
            vec![
                ("mossholm_survival:stone", "t:ore"),
                ("t:red", "t:red_ore"),
                ("t:black", "t:ore"),
                ("t:grey", "t:ore"),
            ]
        };
        let taken: Vec<_> = (taken.iter().map(|&(rock, laid)| (id(rock), id(laid)))).collect();
        assert_eq!(met, taken, "named: {named}");
    }
}

//! Caves told where to be, against the same caves told nothing: theirs where the field holds, the bare rock elsewhere.

use game_content::worldgen::{
    CaveBiome, CaveClimate, CaveSettings, CaveTerm, FieldNode, WorldgenSettings,
};
use game_voxel::{BlockPos, ChunkPos, LocalPos};

use super::*;
use crate::WorldGenerator;
use crate::caves::tests::{SEED, no_cave_air_where_proved, reference, registry, sample, settings};

fn noise(period: f32) -> FieldNode {
    FieldNode::Noise {
        salt: None,
        period,
        octaves: 1,
        gain: 0.5,
        lacunarity: 2.0,
        fractal: Default::default(),
        basis: Default::default(),
        warp: None,
    }
}

/// The frozen land with two fields whose patches are smaller than a few chunks, and its caves changed.
fn land(change: impl FnOnce(&mut CaveSettings)) -> WorldgenSettings {
    let mut settings = settings();
    settings.fields.insert("t:a".into(), noise(90.0));
    settings.fields.insert("t:b".into(), noise(140.0));
    settings
        .fields
        .insert("t:one".into(), FieldNode::Const(1.0));
    change(settings.caves.as_mut().unwrap());
    settings
}

fn generator(settings: &WorldgenSettings) -> WorldGenerator {
    WorldGenerator::new(SEED, settings, &registry()).unwrap()
}

fn mask_of(term: &mut CaveTerm) -> &mut Option<String> {
    match term {
        CaveTerm::Tunnels { mask, .. }
        | CaveTerm::Noodles { mask, .. }
        | CaveTerm::Chambers { mask, .. }
        | CaveTerm::Pillars { mask, .. } => mask,
    }
}

fn mask(settings: &WorldgenSettings, field: &str) -> Mask {
    Mask::new(SEED, &settings.field_graph().unwrap(), Some(field))
}

/// A column beside a chunk column has there the answer it has at home, and at a square's corner that of its field.
#[test]
fn a_column_has_one_answer() {
    let mask = mask(&land(|_| {}), "t:a");
    let side = CHUNK_SIZE as usize;
    let of_chunk =
        |cx: i32, cz: i32| held_in_chunk(&mask, (cx * CHUNK_SIZE, cz * CHUNK_SIZE)).unwrap();
    let (mut yes, mut no) = (0, 0);
    for (cx, cz) in [(0, 0), (-1, 4), (7, -3), (-9, -9)] {
        let corner = (cx * CHUNK_SIZE, cz * CHUNK_SIZE);
        let (from, to) = (
            (corner.0 - 1, corner.1 - 1),
            (corner.0 + CHUNK_SIZE, corner.1 + CHUNK_SIZE),
        );
        let wide = held(&mask, from, to).unwrap();
        for (i, &is_held) in wide.iter().enumerate() {
            let x = corner.0 - 1 + (i % (side + 2)) as i32;
            let z = corner.1 - 1 + (i / (side + 2)) as i32;
            let (chunk, local) = BlockPos::new(x, 0, z).split();
            let own = of_chunk(chunk.x, chunk.z);
            let at = usize::from(local.x()) + side * usize::from(local.z());
            assert_eq!(is_held, own[at], "({x}, {z})");
            if x % SQUARE == 0 && z % SQUARE == 0 {
                assert_eq!(is_held, mask.is_at(x, z), "({x}, {z})");
            }
            if is_held { yes += 1 } else { no += 1 }
        }
    }
    assert!(yes > 500 && no > 500, "{yes} held, {no} not");
    // Any area, longer one way than the other, on both sides of 0.
    let (from, to) = ((-41, -3), (20, 8));
    let between = held(&mask, from, to).unwrap();
    let columns = (from.1..=to.1).flat_map(|z| (from.0..=to.0).map(move |x| (x, z)));
    assert_eq!(between.len(), 62 * 12);
    for ((x, z), &is_held) in columns.zip(&between) {
        let (chunk, local) = BlockPos::new(x, 0, z).split();
        let at = usize::from(local.x()) + side * usize::from(local.z());
        assert_eq!(is_held, of_chunk(chunk.x, chunk.z)[at], "({x}, {z})");
    }
}

/// Each kind alone, then the region: where the field holds, what there is without a condition; elsewhere, what there
/// is without caves.
#[test]
fn a_term_stays_where_it_is_told() {
    // No cover nor formation: one of a place may reach over into the next.
    let bare = |caves: &mut CaveSettings| {
        caves.biomes.clear();
        caves.region = None;
    };
    let rock = generator(&{
        let mut settings = land(|_| {});
        settings.caves = None;
        settings
    });
    // Past the three kinds that carve, the region.
    for which in 0..4 {
        let kept = |caves: &mut CaveSettings| {
            if which < 3 {
                let own = caves.terms[which].clone();
                caves.terms = vec![own];
            }
        };
        let everywhere = generator(&land(|caves| {
            bare(caves);
            kept(caves);
        }));
        let told = land(|caves| {
            let region = caves.region.take();
            bare(caves);
            kept(caves);
            if which < 3 {
                *mask_of(&mut caves.terms[0]) = Some("t:a".into());
            } else {
                // Closed by its noise wherever it is.
                caves.region = region.map(|mut region| {
                    region.threshold = 1.0;
                    region.also = Some("t:a".into());
                    region
                });
            }
        });
        let (mask, told) = (mask(&told, "t:a"), generator(&told));
        let (mut inside, mut outside) = (0, 0);
        for pos in sample() {
            let origin = pos.block(LocalPos::default());
            let there = held_in_chunk(&mask, (origin.x, origin.z)).unwrap();
            let (got, free) = (told.generate_chunk(pos), everywhere.generate_chunk(pos));
            let bare = rock.generate_chunk(pos);
            for local in LocalPos::all() {
                let column = usize::from(local.x()) + 32 * usize::from(local.z());
                let (free, bare) = (free.get(local), bare.get(local));
                let expected = if there[column] { free } else { bare };
                assert_eq!(got.get(local), expected, "{which} {pos:?} {local:?}");
                if free != bare {
                    if there[column] {
                        inside += 1;
                    } else {
                        outside += 1;
                    }
                }
            }
        }
        assert!(inside > 200 && outside > 200, "{which}: {inside} {outside}");
    }
}

/// Every kind with a field of its own, in regions of which some are opened by another.
fn told() -> WorldgenSettings {
    land(|caves| {
        for (term, field) in caves.terms.iter_mut().zip(["t:a", "t:b", "t:b", "t:a"]) {
            *mask_of(term) = Some(field.into());
        }
        let region = caves.region.as_mut().unwrap();
        region.threshold = 0.1;
        region.also = Some("t:b".into());
    })
}

/// No proof drops a cave that is there: every chunk is the one made without any.
#[test]
fn a_proof_holds_with_conditions() {
    let generator = generator(&told());
    let mut carved = 0;
    for pos in sample() {
        let chunk = generator.generate_chunk(pos);
        assert_eq!(chunk, reference(&generator, pos), "{pos:?}");
        let columns = generator.column_data(pos);
        let caves = generator.caves.as_ref().unwrap();
        carved += usize::from(caves.chunk(pos, &columns, true, None, None).is_some());
    }
    assert!(carved > 5, "{carved}");
    no_cave_air_where_proved(&generator);
}

/// What is told of a field that holds everywhere, or of every biome there is, is where it was.
#[test]
fn caves_without_conditions_do_not_move() {
    let always = generator(&land(|caves| {
        for term in &mut caves.terms {
            *mask_of(term) = Some("t:one".into());
        }
        for biome in &mut caves.biomes {
            biome.within = ["core:plains", "core:desert", "core:mountains"]
                .map(String::from)
                .into();
        }
    }));
    let plain = crate::caves::tests::caves();
    for pos in sample() {
        assert_eq!(
            always.generate_chunk(pos),
            plain.generate_chunk(pos),
            "{pos:?}"
        );
    }
}

/// The frozen caves over two countries of rock, with a cave biome for what is under the deserts and one for what is
/// deep in the second country.
fn under() -> WorldgenSettings {
    let geology = r#"geology: Some((
        axes: ("t:axis", "t:axis"),
        provinces: [
            (name: "t:low", at: (-0.3, -0.3), layers: [(block: "mossholm_survival:stone")]),
            (name: "t:high", at: (0.3, 0.3), layers: [(block: "mossholm_survival:dirt")]),
        ],
    )),
    climate: ("#;
    let axis = r#"fields: {
        "t:axis": noise(salt: None, period: 200, octaves: 1),"#;
    let text = include_str!("../../../tests/data/worldgen_caves.ron");
    let text = text.replacen("fields: {", axis, 1);
    // The section, not a biome's own.
    let text = text.replacen("\n    climate: (", &format!("\n    {geology}"), 1);
    let mut settings = game_content::worldgen::parse_worldgen(&text).unwrap();
    let biomes = &mut settings.caves.as_mut().unwrap().biomes;
    let of = |name: &str, depth: (i32, i32), block: &str| {
        let mut biome = CaveBiome {
            name: name.into(),
            // Further from every column than the others'.
            climate: CaveClimate {
                temperature: 1.0,
                humidity: 1.0,
            },
            ..biomes[1].clone()
        };
        (biome.depth.min, biome.depth.max) = depth;
        biome.floor.as_mut().unwrap().block = block.into();
        biome
    };
    let mut desert = of("t:under_desert", (1, 100), "mossholm_survival:sand");
    desert.within = vec!["core:desert".into()];
    let mut high = of("t:deep_high", (101, 1024), "mossholm_survival:oak_leaves");
    high.provinces = vec!["t:high".into()];
    biomes.extend([desert, high]);
    settings
}

/// The cave biomes that say where they are come first, there alone; a chunk has them where a block asked alone does.
#[test]
fn a_cave_biome_asks_what_is_above() {
    let settings = under();
    let generator = generator(&settings);
    let mut met = [0_usize; 4];
    for (x, z) in (0..400).map(|i| ((i * 7919) % 6000 - 3000, (i * 10_007) % 6000 - 3000)) {
        let column = generator.column(x, z);
        let is_desert = generator.biome_name(column.biome) == Some("core:desert");
        let is_high = generator.province(x, z) == Some("t:high");
        for depth in [0, 1, 50, 100, 101, 190, 300] {
            let got = generator.cave_biome_at(x, column.height - depth, z);
            let told = match depth {
                1..=100 if is_desert => Some(2),
                101.. if is_high => Some(3),
                _ => None,
            };
            match told {
                Some(_) => assert_eq!(got, told, "({x}, {z}) {depth}"),
                None => assert!(got.is_none_or(|i| i < 2), "({x}, {z}) {depth}: {got:?}"),
            }
            if let Some(i) = got {
                met[i] += 1;
            }
        }
    }
    assert!(met.iter().all(|&n| n > 20), "{met:?}");
    let mut covers = 0;
    let leaves = registry().id_of("mossholm_survival:oak_leaves").unwrap();
    for pos in (-8..8).map(|i| ChunkPos::new(i * 5, -5, i * 3)) {
        let chunk = generator.generate_chunk(pos);
        assert_eq!(chunk, reference(&generator, pos), "{pos:?}");
        for at in LocalPos::all().filter(|&at| chunk.get(at) == leaves) {
            let at = pos.block(at);
            assert_eq!(generator.province(at.x, at.z), Some("t:high"), "{at:?}");
            covers += 1;
        }
    }
    assert!(covers > 0);
}

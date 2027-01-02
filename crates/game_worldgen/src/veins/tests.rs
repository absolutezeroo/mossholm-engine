//! Veins against the same land without any, on the frozen settings of the goldens.

use game_content::worldgen::{
    NoiseSettings, Span, VeinFloor, VeinHollow, VeinRadius, VeinRegion, VeinShell,
};
use game_voxel::registry::BlockDef;
use game_voxel::{BlockFlags, ChunkStorage};

use super::*;
use crate::WorldGenerator;
use crate::tests::settings;

const ORE: &str = "test:ore";

/// The blocks the frozen settings name, an ore after them (id 6), then what a hollow vein is made of.
fn registry() -> BlockRegistry {
    let names = [
        "mossholm:air",
        "mossholm_survival:stone",
        "mossholm_survival:dirt",
        "mossholm_survival:grass_block",
        "mossholm_survival:sand",
        "mossholm_survival:bedrock",
        ORE,
        "test:crust",
        "test:bud",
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

/// Many of them, at every height.
fn plenty() -> VeinSettings {
    VeinSettings {
        salt: "test:veins".into(),
        block: ORE.into(),
        into: vec![],
        cell: 32,
        chance: 1.0,
        heights: VeinHeights::Level(vec![VeinShare { at: 0, share: 1.0 }]),
        length: Span { min: 6, max: 20 },
        radius: VeinRadius { min: 1.5, max: 3.0 },
        taper: 0.6,
        rise: 1.0,
        y_scale: 1.5,
        fill: 0.8,
        shells: Vec::new(),
        hollow: None,
        region: None,
        mask: None,
        biomes: vec![],
    }
}

fn generator(veins: Vec<VeinSettings>) -> WorldGenerator {
    let mut settings = settings();
    settings.veins = veins;
    WorldGenerator::new(42, &settings, &registry()).unwrap()
}

fn ore() -> BlockId {
    registry().id_of(ORE).unwrap()
}

/// The veins whose middles lie in the cubes `-side..side` across, over the world's height.
fn drawn(generator: &WorldGenerator, side: i32) -> Vec<Vein<'_>> {
    let kind = &generator.veins.as_ref().unwrap().0[0];
    let mut found = Vec::new();
    for cx in -side..side {
        for cz in -side..side {
            for cy in (-512 / kind.cell)..(512 / kind.cell) {
                found.extend(kind.vein(42, [cx, cy, cz], &generator.sampler));
            }
        }
    }
    found
}

/// What the cells of a chunk hold of it: how many, and their places folded in order.
fn fingerprint(chunk: &ChunkStorage) -> (usize, u64) {
    let ore = ore();
    LocalPos::all()
        .filter(|&at| chunk.get(at) == ore)
        .fold((0, 0), |(count, hash), at| {
            (count + 1, hash::splitmix64(hash ^ at.index() as u64))
        })
}

/// GOLDEN: computed by a second implementation, written apart from this one, on 32-bit floats; it
/// moves only with an intended change of the veins, with human review. Deep chunks, so that no
/// noise has a part in it: a mismatch on one system alone is float drift.
const GOLDEN: &[((i32, i32, i32), (usize, u64))] = &[
    ((0, -8, 0), (106, 0xEC4E9BE45A17819F)),
    ((-1, -9, 0), (117, 0xC95AC83EC292748B)),
    ((5, -12, -7), (86, 0xFF5A5DB437E8C689)),
    ((-1024, -10, 1023), (78, 0x1ED7A5C587349C36)),
];

#[test]
fn golden_veins() {
    let mut steep = plenty();
    steep.salt = "test:steep".into();
    steep.cell = 16;
    steep.chance = 0.4;
    steep.heights = VeinHeights::Level(vec![
        VeinShare {
            at: -400,
            share: 0.0,
        },
        VeinShare {
            at: -250,
            share: 1.0,
        },
    ]);
    steep.length = Span { min: 0, max: 9 };
    steep.radius = VeinRadius { min: 0.5, max: 1.7 };
    steep.rise = 6.0;
    steep.y_scale = 0.5;
    steep.taper = 1.0;
    let generator = generator(vec![plenty(), steep]);
    let actual: Vec<_> = GOLDEN
        .iter()
        .map(|&((x, y, z), _)| {
            let chunk = generator.generate_chunk(ChunkPos::new(x, y, z));
            ((x, y, z), fingerprint(&chunk))
        })
        .collect();
    assert_eq!(actual, GOLDEN);
}

/// No cube a vein could reach a chunk from is left out: asking farther finds nothing more.
#[test]
fn a_chunk_asks_every_cube_that_reaches_it() {
    let mut long = plenty();
    long.length = Span { min: 40, max: 56 };
    long.radius = VeinRadius { min: 1.0, max: 4.0 };
    for vein in [plenty(), long] {
        let generator = generator(vec![vein]);
        let veins = generator.veins.as_ref().unwrap();
        let mut laid = 0;
        for (x, y, z) in [(0, -9, 0), (-1, -9, 0), (5, -12, -7)] {
            let pos = ChunkPos::new(x, y, z);
            let lay = |wider| {
                let mut blocks = vec![generator.blocks.default_block; game_voxel::CHUNK_VOLUME];
                if let Some(near) = veins.within(42, pos, &generator.sampler, None, wider) {
                    near.lay(&Over::default(), &mut blocks);
                }
                blocks
            };
            let near = lay(0);
            assert!(near == lay(64), "{pos:?}");
            laid += near.iter().filter(|&&block| block == ore()).count();
        }
        assert!(laid > 100, "{laid} blocks laid: the test proves nothing");
    }
}

/// The deep chunks filled apart are what the full fill gives, from the floor to the sky, and what
/// the generator proves uniform holds no vein.
#[test]
fn early_exits_agree_with_the_full_fill() {
    let mut rare = plenty();
    rare.chance = 0.05;
    for vein in [plenty(), rare, hollow()] {
        let generator = generator(vec![vein]);
        let mut exits = 0;
        for (cx, cz) in [(0, 0), (3, -9), (-4, 1)] {
            let columns = generator.column_data(ChunkPos::new(cx, 0, cz));
            for cy in -16..4 {
                let pos = ChunkPos::new(cx, cy, cz);
                let fast = generator.generate_chunk(pos);
                let full = generator.fill_chunk(pos, &columns, None, None).blocks;
                assert_eq!(fast, full, "{pos:?}");
                exits += usize::from(matches!(fast, ChunkStorage::Uniform(_)));
            }
        }
        assert!(exits > 0);
        assert!(generator.work().veined > 0);
    }
}

/// A vein takes the blocks it names and nothing else, and never the top of a column, which the far
/// view and the features read without the chunk.
#[test]
fn only_named_blocks_are_taken_and_every_top_stays() {
    let mut vein = plenty();
    vein.cell = 16;
    vein.into = vec![
        "mossholm_survival:stone".into(),
        "mossholm_survival:grass_block".into(),
        "mossholm_survival:dirt".into(),
    ];
    let (with, without) = (generator(vec![vein]), generator(vec![]));
    let registry = registry();
    let (mut taken, mut kept) = (0, 0);
    for (cx, cz) in [(0, 0), (3, -9), (-4, 1), (-31, 7)] {
        let columns = with.column_data(ChunkPos::new(cx, 0, cz));
        for cy in -2..4 {
            let pos = ChunkPos::new(cx, cy, cz);
            let (new, old) = (with.generate_chunk(pos), without.generate_chunk(pos));
            for at in LocalPos::all() {
                let (new, old) = (new.get(at), old.get(at));
                let is_top = columns.columns[at.index() % COLUMNS].height == pos.block(at).y;
                kept += usize::from(is_top);
                if new == old {
                    continue;
                }
                assert_eq!(new, ore());
                let old = registry.name(old).unwrap();
                assert!(old != "mossholm:air" && old != "mossholm_survival:sand");
                assert!(!is_top, "{:?}", pos.block(at));
                taken += 1;
            }
        }
        assert_eq!(with.column_tops(cx, cz), without.column_tops(cx, cz));
    }
    assert!(taken > 1_000 && kept > 1_000, "{taken} taken, {kept} tops");
}

/// Without any kind, the land is what it was before veins existed.
#[test]
fn no_kind_is_no_work() {
    let generator = generator(vec![]);
    assert!(generator.veins.is_none());
    let _ = generator.generate_chunk(ChunkPos::new(0, -8, 0));
    assert_eq!(generator.work().vein_draws, 0);
}

/// Above and below their heights there is none, and the chunks out of reach of them stay uniform.
#[test]
fn veins_keep_to_their_heights() {
    let mut vein = plenty();
    vein.heights = VeinHeights::Level(vec![
        VeinShare {
            at: -350,
            share: 0.0,
        },
        VeinShare {
            at: -300,
            share: 1.0,
        },
        VeinShare {
            at: -250,
            share: 0.0,
        },
    ]);
    let generator = generator(vec![vein]);
    let found = drawn(&generator, 4);
    assert!(found.len() > 50, "{}", found.len());
    assert!(
        found
            .iter()
            .all(|vein| (-349..-250).contains(&vein.middle.y))
    );
    // Chunks from -416 to -385, and from -224 to -193: farther than a vein reaches.
    for y in [-13, -7] {
        let chunk = generator.generate_chunk(ChunkPos::new(0, y, 0));
        assert_eq!(chunk, ChunkStorage::Uniform(generator.blocks.default_block));
    }
}

#[test]
fn the_share_goes_in_a_straight_line_between_two_points() {
    let heights = Heights {
        under_ground: false,
        points: Box::from([
            VeinShare {
                at: -100,
                share: 0.0,
            },
            VeinShare { at: 0, share: 1.0 },
            VeinShare {
                at: 200,
                share: 0.5,
            },
        ]),
    };
    let expected = [
        (-500, 0.0),
        (-100, 0.0),
        (-50, 0.5),
        (0, 1.0),
        (100, 0.75),
        (200, 0.5),
        (400, 0.5),
    ];
    for (at, share) in expected {
        assert_eq!(heights.share(at), share, "at {at}");
    }
    assert!(!heights.may_hold(-200, -100));
    assert!(heights.may_hold(-200, -99) && heights.may_hold(300, 400));
}

/// A depth is counted from the ground over the vein's own middle.
#[test]
fn depths_follow_the_ground() {
    let mut vein = plenty();
    let share = |at, share| VeinShare { at, share };
    vein.heights = VeinHeights::Depth(vec![share(20, 0.0), share(30, 1.0), share(60, 0.0)]);
    let generator = generator(vec![vein]);
    let found = drawn(&generator, 6);
    assert!(found.len() > 50, "{}", found.len());
    let mut grounds = std::collections::BTreeSet::new();
    for vein in &found {
        let ground = generator.estimate(vein.middle.x, vein.middle.z).surface;
        assert!((21..60).contains(&(ground - vein.middle.y)));
        grounds.insert(ground);
    }
    // The land goes up and down over them.
    assert!(grounds.len() > 5, "{grounds:?}");
}

#[test]
fn veins_keep_to_their_biomes_and_regions() {
    // Three thousand blocks each way: some land of every biome.
    let mut vein = plenty();
    vein.cell = 128;
    let mut other = vein.clone();
    other.salt = "test:everywhere".into();
    vein.biomes = vec!["core:desert".into()];
    vein.region = Some(VeinRegion {
        noise: NoiseSettings {
            salt: "test:region".into(),
            period: 256.0,
            octaves: 1,
            gain: 0.5,
            lacunarity: 2.0,
        },
        threshold: 0.1,
    });
    let somewhere = generator(vec![vein]);
    let found = drawn(&somewhere, 24);
    let everywhere = generator(vec![other]);
    let all = drawn(&everywhere, 24).len();
    assert!(!found.is_empty() && found.len() < all / 2);
    let kind = &somewhere.veins.as_ref().unwrap().0[0];
    let (noise, threshold) = kind.region.as_ref().unwrap();
    for vein in &found {
        let BlockPos { x, z, .. } = vein.middle;
        let biome = somewhere.estimate(x, z).biome;
        assert_eq!(somewhere.biome_name(biome), Some("core:desert"));
        assert!(noise.sample(x, z) > *threshold);
    }
}

/// A field keeps the veins whose middle is where it is above 0, and moves none.
#[test]
fn a_vein_stays_where_it_is_told() {
    let mut vein = plenty();
    vein.cell = 128;
    let middles = |vein: &VeinSettings| -> Vec<BlockPos> {
        let generator = generator(vec![vein.clone()]);
        let found = drawn(&generator, 16);
        found.iter().map(|vein| vein.middle).collect()
    };
    let all = middles(&vein);
    vein.mask = Some("core:erosion".into());
    let there = middles(&vein);
    let field = crate::FieldSampler::new(42, &settings(), "core:erosion");
    let field = field.unwrap().unwrap();
    let expected: Vec<BlockPos> = (all.iter().copied())
        .filter(|at| field.at(at.x, at.z) > 0.0)
        .collect();
    assert_eq!(there, expected);
    assert!(there.len() > 50 && there.len() < all.len() - 50);
}

/// A lump is a ball; a long one is thinner at its ends, and a flat one lower than wide.
#[test]
fn the_shape_is_what_the_settings_say() {
    let cells = |change: fn(&mut VeinSettings)| {
        let mut vein = plenty();
        vein.radius = VeinRadius { min: 2.0, max: 2.0 };
        vein.length = Span { min: 0, max: 0 };
        vein.y_scale = 1.0;
        change(&mut vein);
        let generator = generator(vec![vein]);
        let vein = drawn(&generator, 1).swap_remove(0);
        let mut held = Vec::new();
        for y in -30..=30 {
            for z in -30..=30 {
                for x in -30..=30 {
                    let BlockPos {
                        x: mx,
                        y: my,
                        z: mz,
                    } = vein.middle;
                    if vein.holds(BlockPos::new(mx + x, my + y, mz + z)) {
                        held.push([x, y, z]);
                        let far = [x, y, z].map(i32::abs);
                        assert!((0..3).all(|axis| far[axis] <= vein.far[axis]));
                    }
                }
            }
        }
        held
    };
    let extent =
        |cells: &[[i32; 3]], axis: usize| cells.iter().map(|at| at[axis].abs()).max().unwrap_or(0);
    // The whole cells at most 2 from its middle.
    assert_eq!(cells(|_| {}).len(), 33);
    let flat = cells(|vein| vein.y_scale = 2.0);
    assert_eq!((extent(&flat, 0), extent(&flat, 1)), (2, 1));
    let level = cells(|vein| {
        vein.length = Span { min: 20, max: 20 };
        vein.rise = 0.0;
    });
    assert_eq!(extent(&level, 1), 2);
    let pointed = cells(|vein| {
        vein.length = Span { min: 20, max: 20 };
        vein.rise = 0.0;
        vein.taper = 1.0;
    });
    assert!(pointed.len() < level.len() && level.len() > 100);
}

/// `fill` leaves rock in a vein, the same whichever chunk asks.
#[test]
fn a_share_of_a_vein_is_there() {
    let generator = generator(vec![plenty()]);
    let kind = &generator.veins.as_ref().unwrap().0[0];
    let there = (0..10_000)
        .filter(|&i| kind.is_filled(42, BlockPos::new(i % 100, i / 100, -i)))
        .count();
    assert!((7_700..8_300).contains(&there), "{there} of 10,000");
}

/// Large ones with a crust, air inside and something on their floor.
fn hollow() -> VeinSettings {
    VeinSettings {
        length: Span { min: 0, max: 10 },
        radius: VeinRadius { min: 4.0, max: 7.0 },
        y_scale: 1.0,
        fill: 1.0,
        shells: vec![VeinShell {
            block: "test:crust".into(),
            thick: 1.0,
        }],
        hollow: Some(VeinHollow {
            lining: 1.2,
            floor: Some(VeinFloor {
                block: "test:bud".into(),
                chance: 0.3,
            }),
        }),
        ..plenty()
    }
}

#[test]
fn shells_lie_one_in_the_other() {
    let crust = registry().id_of("test:crust").unwrap();
    let mut lump = hollow();
    lump.length = Span { min: 0, max: 0 };
    lump.radius = VeinRadius { min: 6.0, max: 6.0 };
    let generator = generator(vec![lump]);
    for vein in drawn(&generator, 1) {
        for face in Face::ALL {
            let mut at = vein.middle;
            let mut met = Vec::new();
            while let Some(part) = vein.part(at) {
                met.push(part);
                at = face.neighbor(at);
            }
            // 0 to 6 blocks from the middle: the wall is from 3.8 to 5, the crust to 6.
            let mut expected = vec![Part::Air; 4];
            expected.extend([Part::Own, Part::Own, Part::Shell(crust)]);
            assert_eq!(met, expected, "{face:?}");
        }
    }
}

/// Whatever its shape, no cell beside one of air is out of the wall.
#[test]
fn a_hollow_is_closed() {
    let mut flat = hollow();
    (flat.y_scale, flat.taper, flat.rise) = (3.0, 1.0, 4.0);
    flat.hollow.as_mut().unwrap().lining = 0.5;
    let mut tall = hollow();
    (tall.y_scale, tall.taper) = (0.5, 0.0);
    for settings in [hollow(), flat, tall] {
        let generator = generator(vec![settings]);
        let (mut air, mut shut) = (0, 0);
        for vein in drawn(&generator, 1).iter().take(20) {
            let [x, y, z] = vein.far;
            let cells = (-y..=y).flat_map(|y| (-z..=z).map(move |z| (y, z)));
            let cells = cells.flat_map(|(y, z)| (-x..=x).map(move |x| (x, y, z)));
            for (x, y, z) in cells {
                let BlockPos {
                    x: mx,
                    y: my,
                    z: mz,
                } = vein.middle;
                let at = BlockPos::new(mx + x, my + y, mz + z);
                if vein.part(at) != Some(Part::Air) {
                    continue;
                }
                air += 1;
                for face in Face::ALL {
                    let beside = vein.part(face.neighbor(at));
                    assert!(
                        matches!(beside, Some(Part::Air | Part::Own)),
                        "{at:?} {face:?}"
                    );
                    shut += usize::from(beside == Some(Part::Own));
                }
            }
        }
        assert!(air > 200 && shut > 200, "{air} of air, {shut} sides shut");
    }
}

/// In the chunks: no rock nor crust beside the air, across their borders too; no top moves and none comes near one;
/// what stands on a floor stands on the wall.
#[test]
fn a_hollow_opens_nothing() {
    let (with, without) = (generator(vec![hollow()]), generator(vec![]));
    let [wall, crust, bud] =
        [ORE, "test:crust", "test:bud"].map(|name| registry().id_of(name).unwrap());
    let mut chunks = BTreeMap::new();
    let mut new = |pos: BlockPos| {
        let (chunk, local) = pos.split();
        let made = chunks.entry(chunk);
        made.or_insert_with(|| with.generate_chunk(chunk))
            .get(local)
    };
    let (mut opened, mut stood) = (0, 0);
    for (cx, cz) in [(0, 0), (1, 0), (3, -9), (-31, 7)] {
        let columns = with.column_data(ChunkPos::new(cx, 0, cz));
        for cy in -5..4 {
            let pos = ChunkPos::new(cx, cy, cz);
            let old = without.generate_chunk(pos);
            for local in LocalPos::all().filter(|&at| old.get(at) != BlockId::AIR) {
                let at = pos.block(local);
                let block = new(at);
                if block != BlockId::AIR && block != bud {
                    continue;
                }
                opened += 1;
                let top = columns.columns[local.index() % COLUMNS].height;
                // The frozen ground is 4 blocks deep.
                assert!(at.y < top - 4, "{at:?} under {top}");
                for face in Face::ALL {
                    let beside = new(face.neighbor(at));
                    assert!(
                        [wall, crust, bud, BlockId::AIR].contains(&beside),
                        "{at:?} {face:?}: {beside:?}"
                    );
                }
                if block == bud {
                    stood += 1;
                    // The crust of another that was there first.
                    let under = new(Face::NegY.neighbor(at));
                    assert!(under == wall || under == crust, "{at:?} on {under:?}");
                }
            }
        }
        assert_eq!(with.column_tops(cx, cz), without.column_tops(cx, cz));
    }
    assert!(
        opened > 1_000 && stood > 50,
        "{opened} opened, {stood} stand"
    );
}

//! The shipped rocks (`docs/specs/geography.md`, delivery 3): the countries lie under the whole land whatever grows
//! over them, and every world begins over rock that a tool is made of.

use std::collections::{BTreeMap, BTreeSet};

use game_content::worldgen::{FragmentSource, WorldgenSettings, merge_worldgen};
use game_voxel::{BlockId, BlockPos, BlockRegistry, CHUNK_SIZE, ChunkPos, LocalPos};
use game_worldgen::WorldGenerator;

/// What breaks into what a tool is made of (`#mossholm_survival:tool_rock`).
const ROCKS: [&str; 6] = ["stone", "granite", "diorite", "andesite", "calcite", "tuff"];

#[expect(clippy::unwrap_used, reason = "test helper: the shipped pack loads")]
fn shipped() -> (BlockRegistry, WorldgenSettings) {
    let registry = game_content::test_support::shipped_registry();
    let settings = game_content::worldgen::load_worldgen(
        include_str!("../../../content/mossholm_survival/world/worldgen.ron"),
        &registry,
    );
    (registry, settings.unwrap())
}

#[expect(
    clippy::unwrap_used,
    reason = "test helper: the shipped pack generates"
)]
fn generator(seed: u64, registry: &BlockRegistry, settings: &WorldgenSettings) -> WorldGenerator {
    let fluids = game_content::test_support::shipped_fluids();
    WorldGenerator::with_fluids(seed, settings, registry, &fluids).unwrap()
}

/// No country is rare, and none is the business of one biome.
#[test]
fn a_province_lies_under_three_biomes() {
    let (registry, settings) = shipped();
    for seed in [1, 42] {
        let generator = generator(seed, &registry, &settings);
        let mut over: BTreeMap<&str, BTreeMap<&str, usize>> = BTreeMap::new();
        let line = || (-20_000..=20_000).step_by(320);
        for (x, z) in line().flat_map(|z| line().map(move |x| (x, z))) {
            let at = generator.estimate(x, z);
            if at.surface <= settings.sea_level {
                continue;
            }
            let province = generator.province(x, z).unwrap();
            let biome = generator.biome_name(at.biome).unwrap();
            *over.entry(province).or_default().entry(biome).or_default() += 1;
        }
        let provinces = &settings.geology.as_ref().unwrap().provinces;
        assert_eq!(over.len(), provinces.len(), "seed {seed}: {over:?}");
        let all: usize = over.values().flat_map(BTreeMap::values).sum();
        for (province, biomes) in &over {
            let own: usize = biomes.values().sum();
            assert!(own * 12 > all, "seed {seed}, {province}: {own} of {all}");
            let common = biomes.values().filter(|&&cells| cells * 20 > own);
            assert!(common.count() >= 3, "seed {seed}, {province}: {biomes:?}");
        }
    }
}

/// Where a world begins one digs to a rock for the first tools, and there is one country around.
#[test]
fn every_start_finds_tool_rock() {
    let (registry, settings) = shipped();
    for seed in 0..10 {
        let generator = generator(seed, &registry, &settings);
        for (x, z) in [(0, 0), (150, -150), (-300, 200)] {
            let around = generator.province(x, z);
            assert_eq!(around, Some("mossholm_survival:old_basin"), "seed {seed}");
        }
        let top = generator.column(5, 5).height;
        // The two chunks that hold the thirty blocks, each made once.
        let mut chunks = BTreeMap::new();
        let found: BTreeSet<&str> = (top - 30..=top)
            .filter_map(|y| {
                let (pos, local) = BlockPos::new(5, y, 5).split();
                let chunk = chunks
                    .entry(pos)
                    .or_insert_with(|| generator.generate_chunk(pos));
                registry.name(chunk.get(local))
            })
            .filter_map(|name| name.strip_prefix("mossholm_survival:"))
            .collect();
        let any = ROCKS.iter().any(|rock| found.contains(rock));
        assert!(any, "seed {seed}: {found:?}");
    }
}

const MINERALS: [&str; 4] = ["coal", "iron", "copper", "gold"];

/// The chunk columns, at most `most`, whose four corners and middle are in the province `name`, on the land.
fn inside(generator: &WorldGenerator, name: &str, most: usize) -> Vec<(i32, i32)> {
    let places = (0..1000).map(|i| ((i * 97) % 1000 - 500, (i * 61) % 1000 - 500));
    let within = places.filter(|&(cx, cz)| {
        let (x, z) = (cx * CHUNK_SIZE, cz * CHUNK_SIZE);
        let around = [(0, 0), (31, 0), (0, 31), (31, 31), (16, 16)];
        generator.estimate(x + 16, z + 16).surface > 4
            && (around.iter()).all(|&(dx, dz)| generator.province(x + dx, z + dz) == Some(name))
    });
    within.take(most).collect()
}

/// Under each country one finds what the first tools need, and each is best at one mineral; but for the limestone,
/// whose caves are the reason to go there.
#[test]
fn each_province_has_what_it_needs_and_what_is_its_own() {
    let (registry, settings) = shipped();
    let generator = generator(42, &registry, &settings);
    let mineral = |block| {
        let name = registry.name(block)?.strip_suffix("_ore")?;
        MINERALS.iter().position(|mineral| name.ends_with(mineral))
    };
    let provinces = &settings.geology.as_ref().unwrap().provinces;
    let mut each: BTreeMap<&str, [f64; 4]> = BTreeMap::new();
    for province in provinces {
        let places = inside(&generator, &province.name, 24);
        assert!(places.len() > 12, "{}: {}", province.name, places.len());
        let (mut all, mut shallow) = ([0_u32; 4], [0_u32; 4]);
        for &(cx, cz) in &places {
            let ground = generator.estimate(cx * 32 + 16, cz * 32 + 16).surface;
            let mut near = [false; 4];
            for cy in -11..=ground.div_euclid(CHUNK_SIZE) {
                let pos = ChunkPos::new(cx, cy, cz);
                let chunk = generator.generate_chunk(pos);
                for at in LocalPos::all() {
                    if let Some(one) = mineral(chunk.get(at)) {
                        all[one] += 1;
                        near[one] |= ground - pos.block(at).y <= 60;
                    }
                }
            }
            for (count, near) in shallow.iter_mut().zip(near) {
                *count += u32::from(near);
            }
        }
        // Within a chunk or two of wherever one digs.
        for one in 0..2 {
            let found = shallow[one] as usize;
            let rock = MINERALS[one];
            assert!(
                found * 3 > places.len(),
                "{rock} in {}: {found}",
                province.name
            );
        }
        let own = all.map(|count| f64::from(count) / places.len() as f64);
        each.insert(&province.name, own);
    }
    println!("blocks of each mineral in a chunk column: {each:#?}");
    for (name, best) in [
        ("old_basin", 0),
        ("grey_shield", 1),
        ("ash_lands", 2),
        ("granite_massif", 3),
    ] {
        let name = format!("mossholm_survival:{name}");
        let others = each.iter().filter(|&(&other, _)| other != name);
        let mut others: Vec<f64> = others.map(|(_, all)| all[best]).collect();
        others.sort_by(f64::total_cmp);
        // Between the two in the middle.
        let middle = (others[1] + others[2]) / 2.0;
        let own = each[name.as_str()][best];
        assert!(
            own > 1.5 * middle,
            "{} in {name}: {own}, elsewhere {middle}",
            MINERALS[best]
        );
    }
}

/// The limestone is the country of the caves: twice as much air under it as under any other, some of it flooded, and
/// pale.
#[test]
fn the_limestone_is_hollow_and_flooded() {
    let (registry, settings) = shipped();
    let generator = generator(42, &registry, &settings);
    let biomes = &settings.caves.as_ref().unwrap().biomes;
    let pale = biomes
        .iter()
        .position(|biome| biome.name.ends_with(":karst_caves"));
    let (mut hollow, mut flooded) = (BTreeMap::new(), 0_u32);
    for province in &settings.geology.as_ref().unwrap().provinces {
        let places = inside(&generator, &province.name, 12);
        let is_karst = province.name.ends_with(":white_karst");
        let (mut open, mut all) = (0_u32, 0_u32);
        for &(cx, cz) in &places {
            let tops: Vec<i32> = (0..CHUNK_SIZE * CHUNK_SIZE)
                .map(|i| BlockPos::new(cx * 32 + i % 32, 0, cz * 32 + i / 32))
                .map(|at| generator.column(at.x, at.z).height)
                .collect();
            if is_karst {
                let (x, z) = (cx * 32, cz * 32);
                assert_eq!(generator.cave_biome_at(x, tops[0] - 40, z), pale);
            }
            for cy in -4..=1 {
                let pos = ChunkPos::new(cx, cy, cz);
                let made = generator.generate(pos);
                for local in LocalPos::all() {
                    let top = tops[local.index() % tops.len()];
                    if pos.block(local).y > top - 12 {
                        continue;
                    }
                    all += 1;
                    if made.blocks.get(local) == BlockId::AIR {
                        open += 1;
                        let fluid = made.fluids.as_ref().map(|fluids| fluids.get(local));
                        flooded += u32::from(is_karst && fluid.is_some_and(|f| f != BlockId::AIR));
                    }
                }
            }
        }
        hollow.insert(&*province.name, f64::from(open) / f64::from(all));
    }
    println!(
        "share of air from y -128 to 12 blocks under the ground: {hollow:#?}, {flooded} flooded"
    );
    let first = inside(&generator, "mossholm_survival:white_karst", 1);
    println!("the first chunk column of limestone: {first:?}");
    let karst = hollow.remove("mossholm_survival:white_karst").unwrap();
    let most = hollow.values().copied().fold(0.0, f64::max);
    assert!(karst > 2.0 * most, "{karst} against {most}");
    assert!(flooded > 500, "{flooded}");
}

/// Where a river begins in a glacier, the caves under it are of ice.
#[test]
fn ice_covers_the_caves_under_a_glacier() {
    let (registry, settings) = shipped();
    let generator = generator(42, &registry, &settings);
    let ice = registry.id_of("mossholm_survival:packed_ice").unwrap();
    let is_glacier = |x, z| {
        let biome = generator.estimate(x, z).biome;
        generator.biome_name(biome) == Some("mossholm_survival:glacier")
    };
    let courses = generator.courses().unwrap();
    let heads = courses.pools().iter();
    let around = heads.flat_map(|pool| {
        [(50, 0), (-50, 0), (0, 50), (0, -50)].map(|(dx, dz)| (pool.x + dx, pool.z + dz))
    });
    let places: Vec<(i32, i32)> = around.filter(|&(x, z)| is_glacier(x, z)).take(24).collect();
    assert!(places.len() > 8, "{}", places.len());
    let mut iced = 0;
    for &(x, z) in &places {
        let pos = BlockPos::new(x, generator.column(x, z).height - 40, z)
            .split()
            .0;
        let chunk = generator.generate_chunk(pos);
        for at in LocalPos::all().filter(|&at| chunk.get(at) == ice) {
            let at = pos.block(at);
            let depth = generator.column(at.x, at.z).height - at.y;
            // Under the 20 blocks the glacier itself is.
            iced += u32::from((22..=64).contains(&depth));
        }
    }
    let first = places.first();
    println!(
        "{iced} blocks of ice under {} places, the first {first:?}",
        places.len()
    );
    assert!(iced > 200, "{iced}");
}

/// Deep enough, every country has stone: what is made of its cobbles alone is never a journey away.
#[test]
fn stone_lies_under_every_country() {
    let (_, settings) = shipped();
    for province in &settings.geology.as_ref().unwrap().provinces {
        let mut layers = province.layers.iter();
        let has_stone = layers.any(|layer| layer.block == "mossholm_survival:stone");
        assert!(has_stone, "{}", province.name);
    }
}

/// In the ash lands and in the shield, closed or cut by a cave, and nowhere else. Where one is, is printed: it is not
/// found by chance.
#[test]
fn geodes_hide_in_two_countries() {
    let (registry, settings) = shipped();
    let generator = generator(42, &registry, &settings);
    let id = |name: &str| {
        registry
            .id_of(&format!("mossholm_survival:{name}"))
            .unwrap()
    };
    let (wall, grown) = (id("amethyst_block"), id("crystal_bud[stage=3]"));
    for (name, has_some) in [
        ("ash_lands", true),
        ("grey_shield", true),
        ("old_basin", false),
    ] {
        let places = inside(&generator, &format!("mossholm_survival:{name}"), 120);
        assert!(places.len() > 40, "{name}: {}", places.len());
        let (mut walls, mut crystals, mut first) = (0, 0, None);
        for &(cx, cz) in &places {
            for cy in -6..=0 {
                let pos = ChunkPos::new(cx, cy, cz);
                let chunk = generator.generate_chunk(pos);
                for local in LocalPos::all() {
                    let block = chunk.get(local);
                    walls += u32::from(block == wall);
                    if block == grown {
                        crystals += 1;
                        first = first.or(Some(pos.block(local)));
                    }
                }
            }
        }
        println!("{name}: {walls} blocks of amethyst, {crystals} crystals, one at {first:?}");
        assert_eq!(
            walls > 100 && crystals > 0,
            has_some,
            "{name}: {walls}, {crystals}"
        );
        assert!(
            has_some || walls + crystals == 0,
            "{name}: {walls}, {crystals}"
        );
    }
}

/// What another pack says of the rock (`content/examples_land`): its country is on the map, its rock is there with the
/// game's coal in it, its halls and its geodes; the game's own countries are all still there.
#[test]
fn another_pack_has_its_country() {
    let (registry, settings) = shipped();
    let file = "examples_land/world/worldgen/red_rock.ron";
    let text = include_str!("../../../content/examples_land/world/worldgen/red_rock.ron");
    let source = FragmentSource {
        pack: "examples_land",
        file,
        text,
    };
    let settings = merge_worldgen(&settings, &[source], &registry).unwrap();
    let generator = generator(42, &registry, &settings);
    let line = || (-20_000..=20_000).step_by(320);
    let mut found: BTreeMap<&str, usize> = BTreeMap::new();
    let mut ours = Vec::new();
    for (x, z) in line().flat_map(|z| line().map(move |x| (x, z))) {
        let name = generator.province(x, z).unwrap();
        *found.entry(name).or_default() += 1;
        if name == "examples_land:red_rock" && generator.estimate(x, z).surface > 20 {
            ours.push(BlockPos::new(x, 0, z).chunk());
        }
    }
    assert_eq!(found.len(), 6, "{found:?}");
    assert!(ours.len() > 30, "{found:?}");
    let name = |block: BlockId| registry.name(block).unwrap();
    let mut met: BTreeMap<&str, usize> = BTreeMap::new();
    // From one end of its lands to the other: few columns have a geode.
    for pos in ours.iter().step_by(ours.len().div_ceil(240)) {
        for cy in [-1, 0] {
            let chunk = generator.generate_chunk(ChunkPos::new(pos.x, cy, pos.z));
            for at in LocalPos::all() {
                *met.entry(name(chunk.get(at))).or_default() += 1;
            }
        }
    }
    let count = |block: &str| met.get(&*format!("mossholm_survival:{block}")).copied();
    let rock = count("red_sandstone").unwrap_or(0);
    let coal = count("coal_ore").unwrap_or(0);
    // Not its wall: the same crystal grows in the game's caves.
    let crust = count("calcite").unwrap_or(0);
    let grown = count("crystal_bud[stage=3]").unwrap_or(0);
    println!("{rock} of red rock, {coal} of coal, {crust} of crust, {grown} crystals");
    assert!(rock > 500_000 && coal > 300, "{met:?}");
    assert!(crust > 200 && grown > 3, "{crust}, {grown}: {met:?}");
}

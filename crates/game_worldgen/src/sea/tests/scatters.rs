//! What is strewn over the sea's ground and its surface (`features.scatters`, step R5 of
//! `docs/specs/worldgen.md`): which columns, how high, and that the rest of the world, the sea and
//! the features stay as they were.

use game_content::worldgen::{
    FeatureKind, FeaturePlacement, FeatureScatter, Groves, KindWeight, NoiseSettings, ScatterBase,
    ScatterStack, Span,
};

use super::biomes::{SHALLOW, with_sea_biomes};
use super::*;

const LEVEL: i32 = 14;
const TOP: &str = "mossholm_survival:oak_log";
const SHEET: &str = "mossholm_survival:grass_block";

/// Stacks of [`SHARING`] ending in [`TOP`], 2 to 9 high, in the shallow biome.
fn grown() -> FeatureScatter {
    FeatureScatter {
        salt: "t:grown".to_owned(),
        biomes: vec!["t:shallow".to_owned()],
        ground: vec!["mossholm_survival:dirt".to_owned()],
        chance: 0.5,
        groves: None,
        depth: Some(Span { min: 5, max: 11 }),
        on: ScatterBase::Ground,
        stacks: vec![ScatterStack {
            block: SHARING.to_owned(),
            top: Some(TOP.to_owned()),
            height: Span { min: 2, max: 9 },
            weight: 1,
        }],
    }
}

/// One cell of [`SHEET`] at the sea's surface, over its whole biomes.
fn sheet(on: ScatterBase) -> FeatureScatter {
    FeatureScatter {
        salt: "t:sheet".to_owned(),
        biomes: vec!["t:shallow".to_owned(), "t:deep".to_owned()],
        ground: Vec::new(),
        chance: 1.0,
        depth: Some(Span { min: 1, max: 1024 }),
        on,
        stacks: vec![ScatterStack {
            block: SHEET.to_owned(),
            top: None,
            height: Span { min: 1, max: 1 },
            weight: 1,
        }],
        ..grown()
    }
}

fn world(change: impl FnOnce(&mut WorldgenSettings)) -> WorldGenerator {
    let mut settings = with_sea_biomes();
    change(&mut settings);
    WorldGenerator::new(42, &settings, &registry()).unwrap()
}

fn with_scatters(scatters: Vec<FeatureScatter>) -> WorldGenerator {
    world(|settings| settings.features.scatters = scatters)
}

/// Hooks of stone on the ground of the shallow biome, all of them under the sea's level.
fn hooked(settings: &mut WorldgenSettings) {
    settings
        .features
        .programs
        .insert("t:hooks".to_owned(), vec![vec!["uuu[ee]u".to_owned()]]);
    settings.features.kinds.push(FeatureKind {
        name: "t:hook".to_owned(),
        programs: "t:hooks".to_owned(),
        stem: "mossholm_survival:stone".to_owned(),
        taper: 1,
        limb_radius: 7,
        cover: None,
        widen: None,
        lift: 0,
    });
    settings.features.placements.push(FeaturePlacement {
        biome: "t:shallow".to_owned(),
        salt: "t:hooks_here".to_owned(),
        cell: 4,
        spread: 1,
        chance: 1.0,
        groves: None,
        max_slope: 16,
        ground: vec!["mossholm_survival:dirt".to_owned()],
        above_sea: Some(Span { min: -12, max: -6 }),
        kinds: vec![KindWeight {
            kind: "t:hook".to_owned(),
            weight: 1,
            climate: None,
        }],
        density: None,
        dither: 0,
    });
}

/// The block columns swept.
fn swept() -> impl Iterator<Item = (i32, i32)> {
    COLUMNS_SWEPT
        .into_iter()
        .flat_map(|(cx, cz)| (0..COLUMNS as i32).map(move |i| (cx * 32 + i % 32, cz * 32 + i / 32)))
}

fn cells(generator: &WorldGenerator) -> Cells<'_> {
    Cells {
        generator,
        chunks: BTreeMap::new(),
    }
}

fn id(name: &str) -> BlockId {
    registry().id_of(name).unwrap()
}

/// Every cell that differs between two worlds, column by column, from -64 to 128.
fn changes<'a>(
    with: &'a mut Cells<'_>,
    without: &'a mut Cells<'_>,
) -> impl Iterator<Item = ((i32, i32), Vec<(i32, BlockId)>)> + 'a {
    swept().map(|(x, z)| {
        let changed = (-64..=128)
            .filter_map(|y| {
                let at = BlockPos::new(x, y, z);
                let (now, before) = (with.at(at).0, without.at(at).0);
                (now != before).then(|| {
                    assert_eq!(before, BlockId::AIR, "{at:?} was not air");
                    (y, now)
                })
            })
            .collect();
        ((x, z), changed)
    })
}

/// A stack stands on its ground, unbroken from the cell over it, as high as it says or up to the
/// surface, its own block on top; about as many columns as its chance, those of its depths alone.
/// What shares its cells with the sea still does, and nothing it leaves can flow.
#[test]
fn a_stack_stands_under_the_sea_in_its_biome_at_its_depths() {
    let (plain, generator) = (world(|_| {}), with_scatters(vec![grown()]));
    let (stem, top) = (id(SHARING), id(TOP));
    let (mut sown, mut asked, mut heights) = (0, 0, std::collections::BTreeSet::new());
    let mut with = cells(&generator);
    for ((x, z), stack) in changes(&mut with, &mut cells(&plain)) {
        let column = generator.column(x, z);
        let deep = LEVEL - column.height;
        let own = column.biome.0 == SHALLOW && (5..=11).contains(&deep);
        asked += i32::from(own);
        let Some(&(highest, _)) = stack.last() else {
            continue;
        };
        assert!(own, "({x}, {z}) {column:?}");
        assert!(highest <= LEVEL, "({x}, {z}) out of the sea");
        assert!(stack.len() >= 2, "({x}, {z}) {stack:?}");
        for (i, &(y, block)) in (1..).zip(&stack) {
            assert_eq!(y, column.height + i, "({x}, {z}) {stack:?}");
            assert_eq!(block, if y == highest { top } else { stem });
        }
        heights.insert(stack.len());
        sown += 1;
    }
    assert!(asked > 500, "{asked}");
    let share = f64::from(sown) / f64::from(asked);
    assert!((0.45..0.55).contains(&share), "{sown} of {asked}");
    assert_eq!(
        heights.into_iter().collect::<Vec<_>>(),
        (2..=9).collect::<Vec<_>>()
    );
    let source = id(SOURCE);
    let mut shared = 0;
    for (pos, chunk) in &with.chunks {
        for local in LocalPos::all().filter(|&at| chunk.blocks.get(at) == stem) {
            let at = pos.block(local);
            let column = generator.column(at.x, at.z);
            if column.biome.0 == SHALLOW && at.y > column.height {
                assert_eq!(chunk.fluids.as_ref().unwrap().get(local), source, "{at:?}");
                shared += 1;
            }
        }
    }
    assert!(shared > 1_000, "{shared}");
}

/// A sheet lies in the highest cell of the sea, or floats over it, in every column of its biomes;
/// what grows on the ground stops under the sheet.
#[test]
fn a_sheet_covers_the_sea_over_what_grows_in_it() {
    let plain = world(|_| {});
    for (on, at) in [
        (ScatterBase::SeaTop, LEVEL),
        (ScatterBase::OverSea, LEVEL + 1),
    ] {
        let generator = with_scatters(vec![grown(), sheet(on)]);
        let (mut covered, mut under) = (0, 0);
        for ((x, z), mut found) in changes(&mut cells(&generator), &mut cells(&plain)) {
            let column = generator.column(x, z);
            // The land's overhangs may stand over the sea in its biomes too.
            if column.biome.0 < SHALLOW || column.height >= LEVEL || generator.breached(x, z) {
                assert_eq!(found, [], "({x}, {z}) {column:?}");
                continue;
            }
            assert_eq!(found.pop(), Some((at, id(SHEET))), "({x}, {z})");
            covered += 1;
            if let Some(&(highest, block)) = found.last() {
                assert!(highest < at && found.len() >= 2, "({x}, {z}) {found:?}");
                assert_eq!(block, id(TOP));
                under += 1;
            }
        }
        assert!(covered > 2_000 && under > 200, "{covered} {under}");
    }
}

/// The first scatter of the list that leaves a stack has the column, and weights share out the
/// stacks of one.
#[test]
fn the_first_scatter_has_the_column() {
    let mut everywhere = grown();
    everywhere.salt = "t:everywhere".to_owned();
    everywhere.chance = 1.0;
    everywhere.stacks = [
        ("mossholm_survival:sand", 3),
        ("mossholm_survival:stone", 1),
    ]
    .map(|(block, weight)| ScatterStack {
        block: block.to_owned(),
        top: None,
        height: Span { min: 1, max: 1 },
        weight,
    })
    .to_vec();
    let alone = with_scatters(vec![grown()]);
    let both = with_scatters(vec![grown(), everywhere.clone()]);
    let covered = with_scatters(vec![everywhere, grown()]);
    let (mut alone, mut both, mut covered) = (cells(&alone), cells(&both), cells(&covered));
    let mut counts = BTreeMap::new();
    for (x, z) in swept() {
        let column = alone.generator.column(x, z);
        if column.biome.0 != SHALLOW || !(5..=11).contains(&(LEVEL - column.height)) {
            continue;
        }
        let over = BlockPos::new(x, column.height + 1, z);
        let first = alone.at(over).0;
        let second = both.at(over).0;
        if first != BlockId::AIR {
            assert_eq!(second, first, "{over:?}");
        } else {
            *counts.entry(second).or_insert(0) += 1;
        }
        assert_ne!(covered.at(over).0, id(SHARING), "{over:?}");
    }
    let of = |name: &str| f64::from(counts.get(&id(name)).copied().unwrap_or(0));
    let (sand, stone) = (of("mossholm_survival:sand"), of("mossholm_survival:stone"));
    assert_eq!(counts.len(), 2, "{counts:?}");
    assert!((2.5..3.6).contains(&(sand / stone)), "{counts:?}");
}

/// Where its noise is low there is none, whatever the chance.
#[test]
fn groves_gather_a_scatter() {
    let mut patches = grown();
    patches.chance = 1.0;
    patches.groves = Some(Groves {
        noise: NoiseSettings {
            salt: "t:patches".to_owned(),
            period: 24.0,
            octaves: 1,
            gain: 0.5,
            lacunarity: 2.0,
        },
        low: 0.0,
        high: 0.001,
    });
    let generator = with_scatters(vec![patches.clone()]);
    let noise = crate::noise::Noise2d::new(42, &patches.groves.unwrap().noise);
    let mut seen = [0, 0];
    for ((x, z), stack) in changes(&mut cells(&generator), &mut cells(&world(|_| {}))) {
        let column = generator.column(x, z);
        if column.biome.0 != SHALLOW || !(5..=11).contains(&(LEVEL - column.height)) {
            continue;
        }
        let value = noise.sample(x, z);
        if value <= 0.0 || value >= 0.001 {
            assert_eq!(stack.is_empty(), value <= 0.0, "({x}, {z}) {value}");
            seen[usize::from(value > 0.0)] += 1;
        }
    }
    assert!(seen.iter().all(|&columns| columns > 100), "{seen:?}");
}

/// A feature keeps every cell it has: a stack stops under it, or is not there. (Its stem is a full
/// cube: the same block at every radius.)
#[test]
fn a_stack_yields_to_the_features() {
    let hooks = world(hooked);
    let both = world(|settings| {
        hooked(settings);
        let mut dense = grown();
        dense.chance = 1.0;
        settings.features.scatters.push(dense);
    });
    let (mut stopped, mut stacks) = (0, 0);
    let mut held = cells(&hooks);
    for ((x, z), stack) in changes(&mut cells(&both), &mut cells(&hooks)) {
        let Some(&(highest, block)) = stack.last() else {
            continue;
        };
        assert_eq!(block, id(TOP), "({x}, {z})");
        assert_eq!(stack[0].0, both.column(x, z).height + 1, "({x}, {z})");
        assert_eq!(
            stack.len() as i32,
            highest - stack[0].0 + 1,
            "({x}, {z}) goes on over a feature"
        );
        stacks += 1;
        stopped += i32::from(held.at(BlockPos::new(x, highest + 1, z)).0 != BlockId::AIR);
    }
    assert!(stacks > 500 && stopped > 50, "{stacks} {stopped}");
}

/// What lies on the sea passes over a feature that stays under it, whole: no hole around a keel.
#[test]
fn what_lies_on_the_sea_passes_over_what_it_drowns() {
    let hooks = world(hooked);
    let both = world(|settings| {
        hooked(settings);
        settings.features.scatters = vec![sheet(ScatterBase::SeaTop)];
    });
    let mut held = cells(&hooks);
    let (mut covered, mut over) = (0, 0);
    for ((x, z), stack) in changes(&mut cells(&both), &mut cells(&hooks)) {
        let column = both.column(x, z);
        if column.height >= LEVEL || column.course || stack.is_empty() && column.biome.0 < SHALLOW {
            continue;
        }
        assert_eq!(stack, [(LEVEL, id(SHEET))], "({x}, {z}) {column:?}");
        covered += 1;
        let hook =
            (column.height + 1..LEVEL).any(|y| held.at(BlockPos::new(x, y, z)).0 != BlockId::AIR);
        over += i32::from(hook);
    }
    assert!(covered > 1_000 && over > 50, "{covered} {over}");
}

/// Without a depth, dry ground alone, on the land's biomes as on another; without a sea, what
/// needs one is left out and the ground under its level is dry.
#[test]
fn a_scatter_without_a_depth_takes_dry_ground() {
    let mut dry = grown();
    dry.biomes = with_sea_biomes()
        .biomes
        .into_iter()
        .map(|b| b.name)
        .collect();
    dry.ground = Vec::new();
    dry.depth = None;
    dry.chance = 1.0;
    dry.stacks[0].height = Span { min: 3, max: 3 };
    let sea = with_scatters(vec![dry.clone()]);
    let none = world(|settings| {
        settings.sea = None;
        settings.features.scatters = vec![sheet(ScatterBase::SeaTop), dry.clone()];
    });
    let bare = world(|settings| settings.sea = None);
    for (generator, plain, everywhere) in [(&sea, &world(|_| {}), false), (&none, &bare, true)] {
        let mut sown = [0, 0];
        for ((x, z), stack) in changes(&mut cells(generator), &mut cells(plain)) {
            let column = generator.column(x, z);
            let under = column.height < LEVEL;
            let expected = (everywhere || !under) && !generator.breached(x, z);
            assert_eq!(stack.len(), if expected { 3 } else { 0 }, "({x}, {z})");
            sown[usize::from(under)] += i32::from(expected);
        }
        assert!(
            sown[0] > 1_000 && (sown[1] > 1_000) == everywhere,
            "{sown:?}"
        );
    }
}

/// What one walks through is left out of the tiles, on the land as over the sea, by both paths;
/// a sheet of a full block is there.
#[test]
fn far_tiles_leave_out_what_one_walks_through() {
    let through = |salt: &str, on, depth| {
        let mut strewn = sheet(on);
        strewn.salt = salt.to_owned();
        strewn.biomes = with_sea_biomes()
            .biomes
            .into_iter()
            .map(|biome| biome.name)
            .collect();
        strewn.depth = depth;
        strewn.stacks[0].block = SHARING.to_owned();
        strewn.stacks[0].height = Span { min: 1, max: 9 };
        strewn
    };
    let plain = world(|_| {});
    let covered = with_scatters(vec![
        through(
            "t:over",
            ScatterBase::OverSea,
            Some(Span { min: 1, max: 1024 }),
        ),
        through("t:land", ScatterBase::Ground, None),
    ]);
    let closed = with_scatters(vec![sheet(ScatterBase::SeaTop)]);
    let (mut raised, mut closing) = (0, 0);
    for key in [TileKey::new(1, -2, 0), TileKey::new(1, 0, 0)] {
        let key = key.unwrap();
        for path in [TilePath::Exact, TilePath::Estimated] {
            let bare = plain.surface_tile(key, path);
            assert_eq!(covered.surface_tile(key, path), bare, "{path:?}");
            closing += u32::from(closed.surface_tile(key, path) != bare);
        }
        for (sx, sz) in (0..TILE_SAMPLES).flat_map(|z| (0..TILE_SAMPLES).map(move |x| (x, z))) {
            let (x, z) = key.sample_column(sx, sz);
            let (chunk, local) = BlockPos::new(x, 0, z).split();
            let highest = covered.feature_tops(chunk.x, chunk.z)[local.index()];
            raised += i32::from(highest > plain.column(x, z).height.max(LEVEL));
        }
    }
    assert!(raised > 500, "{raised}");
    assert!(closing >= 2, "by both paths, where there is sea: {closing}");
}

/// The tops the sky and the spawn read count the stacks, and the early exits never lose one:
/// high over the ground, a sheet over deep sea.
#[test]
fn tops_and_early_exits_count_the_stacks() {
    let mut tall = sheet(ScatterBase::OverSea);
    tall.stacks[0] = ScatterStack {
        block: SHARING.to_owned(),
        top: None,
        height: Span { min: 20, max: 32 },
        weight: 1,
    };
    let mut opaque = grown();
    opaque.stacks[0].top = None;
    opaque.stacks[0].block = SHEET.to_owned();
    let generator = with_scatters(vec![tall, opaque]);
    let mut cells = cells(&generator);
    let mut raised = [0, 0];
    for (cx, cz) in COLUMNS_SWEPT {
        let (sky, tops) = (
            generator.column_tops(cx, cz),
            generator.feature_tops(cx, cz),
        );
        for i in 0..COLUMNS as i32 {
            let (x, z) = (cx * 32 + i % 32, cz * 32 + i / 32);
            let mut found = (i32::MIN, i32::MIN);
            for y in (-40..=128).rev() {
                let block = cells.at(BlockPos::new(x, y, z)).0;
                if block != BlockId::AIR {
                    found.1 = found.1.max(y);
                    if block != id(SHARING) {
                        found.0 = y;
                        break;
                    }
                }
            }
            assert_eq!((sky[i as usize], tops[i as usize]), found, "({x}, {z})");
            let ground = generator.column(x, z).height;
            raised[0] += i32::from(found.0 > ground);
            raised[1] += i32::from(found.1 > LEVEL + 19);
        }
    }
    assert!(raised.iter().all(|&columns| columns > 200), "{raised:?}");
}

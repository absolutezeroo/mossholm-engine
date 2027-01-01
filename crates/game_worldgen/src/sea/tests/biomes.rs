//! Biomes of the sea (step R5 of `docs/specs/worldgen.md`): who gets one, what covers its
//! ground, and that the land stays as it was.

use game_content::worldgen::{BiomeClimate, BiomeSettings, BiomeShore, Span};

use super::*;
use crate::Biome;

/// The first biome of the sea in [`with_sea_biomes`]' table.
pub(super) const SHALLOW: u8 = 3;
/// How far under the sea the land's shores go there.
const SHORE: i32 = 3;

/// The frozen settings and two biomes of the sea: over the first 12 blocks of it, and under them
/// to 40 blocks deep.
pub(super) fn with_sea_biomes() -> WorldgenSettings {
    let mut settings = without_sea_biomes();
    let sea = |name: &str, block: &str, min, max| BiomeSettings {
        name: name.to_owned(),
        tags: Vec::new(),
        climate: BiomeClimate {
            temperature: 0.0,
            humidity: 0.0,
            erosion: 0.0,
            spread: None,
        },
        top: block.to_owned(),
        filler: block.to_owned(),
        layers: Vec::new(),
        shore: None,
        place: None,
        depth: Some(Span { min, max }),
    };
    settings.biomes.extend([
        sea("t:shallow", "mossholm_survival:dirt", 1, 12),
        sea("t:deep", "mossholm_survival:stone", 13, 40),
    ]);
    settings
}

/// The land alone: every biome with a shore of its own, [`SHORE`] deep.
fn without_sea_biomes() -> WorldgenSettings {
    let mut settings = renamed(settings(14));
    assert_eq!(settings.biomes.len(), usize::from(SHALLOW));
    for biome in &mut settings.biomes {
        biome.shore = Some(BiomeShore {
            block: "mossholm_survival:sand".to_owned(),
            depth: SHORE,
        });
    }
    settings
}

fn worlds() -> [WorldGenerator; 2] {
    [without_sea_biomes(), with_sea_biomes()]
        .map(|settings| WorldGenerator::new(42, &settings, &registry()).unwrap())
}

/// A column has the same biome alone, in its chunk column and in an estimate; it is one of the
/// sea exactly where the ground lies at its depth, past the land's own shore, and everywhere
/// else the one it has in a world without them.
#[test]
fn a_column_takes_the_biome_of_its_depth() {
    let [plain, generator] = worlds();
    let mut seen = [0; 3];
    for (cx, cz) in COLUMNS_SWEPT {
        for i in 0..COLUMNS as i32 {
            let (x, z) = (cx * 32 + i % 32, cz * 32 + i / 32);
            let estimate = generator.estimate(x, z);
            let land = plain.estimate(x, z);
            assert_eq!(estimate.surface, land.surface, "({x}, {z})");
            let expected = match 14 - estimate.surface {
                depth if depth <= SHORE => land.biome,
                4..=12 => Biome(SHALLOW),
                13..=40 => Biome(SHALLOW + 1),
                _ => land.biome,
            };
            assert_eq!(estimate.biome, expected, "({x}, {z}) {estimate:?}");
            assert_eq!(generator.column(x, z).biome, expected, "({x}, {z})");
            assert_eq!(generator.sampler.exact_column(x, z).biome, expected);
            assert_eq!(generator.sampler.land_biome(x, z), land.biome);
            seen[usize::from(expected.0.saturating_sub(SHALLOW - 1))] += 1;
        }
    }
    assert!(seen.iter().all(|&columns| columns > 200), "{seen:?}");
}

/// The ground of a biome of the sea is its own block, `surface_depth` deep as on the land, and
/// nothing else of the world changes.
#[test]
fn a_biome_of_the_sea_covers_its_ground_alone() {
    let [plain, generator] = worlds();
    let blocks = registry();
    let covers = ["mossholm_survival:dirt", "mossholm_survival:stone"]
        .map(|name| blocks.id_of(name).unwrap());
    let (mut covered, mut changed) = (0, 0);
    for (cx, cz) in COLUMNS_SWEPT {
        for cy in -3..=2 {
            let pos = ChunkPos::new(cx, cy, cz);
            let (with, without) = (generator.generate(pos), plain.generate(pos));
            assert_eq!(with.fluids, without.fluids, "{pos:?}");
            for local in LocalPos::all() {
                let at = pos.block(local);
                let column = generator.column(at.x, at.z);
                let under = column.biome.0.checked_sub(SHALLOW).map(usize::from);
                let (now, before) = (with.blocks.get(local), without.blocks.get(local));
                if let Some(cover) = under.and_then(|i| covers.get(i))
                    && at.y == column.height
                    && !generator.breached(at.x, at.z)
                {
                    assert_eq!(now, *cover, "{at:?}");
                    covered += 1;
                }
                if now != before {
                    changed += 1;
                    assert!(under.is_some(), "{at:?} is of the land");
                    assert!(
                        (column.height - 40..=column.height).contains(&at.y),
                        "{at:?}"
                    );
                    assert!(now != BlockId::AIR && before != BlockId::AIR, "{at:?}");
                }
            }
        }
    }
    assert!(covered > 1_000 && changed > 1_000, "{covered} {changed}");
}

/// Without a sea to lie under, the land goes on whatever its height.
#[test]
fn a_world_without_a_sea_has_none_of_its_biomes() {
    let mut settings = with_sea_biomes();
    settings.sea = None;
    let generator = WorldGenerator::new(42, &settings, &registry()).unwrap();
    for (cx, cz) in COLUMNS_SWEPT {
        for column in &generator.column_data(ChunkPos::new(cx, 0, cz)).columns {
            assert!(column.biome.0 < SHALLOW, "{column:?}");
        }
    }
}

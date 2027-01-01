//! Every value of a square against what was said of the square: one outside, and a tree of the world is gone.

use game_content::worldgen::{FieldGraph, WorldgenSettings};

use super::*;
use crate::WorldGenerator;
use crate::fields::FluidNear;

fn shipped() -> WorldgenSettings {
    game_content::worldgen::load_worldgen(
        include_str!("../../../../../content/mossholm_survival/world/worldgen.ron"),
        &game_content::test_support::shipped_registry(),
    )
    .unwrap()
}

/// Squares all over the world, of each size: the first column and the last.
fn squares(count: i32) -> impl Iterator<Item = ((i32, i32), (i32, i32))> {
    (0..count).map(|i| {
        let along = |step: i32| (i * step).rem_euclid(60_000) - 30_000;
        let (x, z) = (along(7919), along(10_007));
        let side = [0, 7, 43, 200][i as usize % 4];
        ((x, z), (x + side, z + side))
    })
}

/// Sixteen columns of a square, its corners among them.
fn columns(from: (i32, i32), to: (i32, i32)) -> ([i32; 16], [i32; 16]) {
    let along = |from: i32, to: i32, i: i32| from + (to - from) * i / 3;
    (
        std::array::from_fn(|i| along(from.0, to.0, i as i32 % 4)),
        std::array::from_fn(|i| along(from.1, to.1, i as i32 / 4)),
    )
}

/// Every field of the game, which between them use each operation, whatever the fluid near is.
#[test]
fn a_square_holds_the_value_of_each_of_its_columns() {
    let settings = shipped();
    let graph: FieldGraph = settings.field_graph().unwrap();
    let mut close = 0;
    for name in settings.fields.keys() {
        let program = Program::new(42, &graph, [graph.field(name).unwrap()]);
        for (from, to) in squares(120) {
            let [(low, high)] = program.between(from, to);
            let (xs, zs) = columns(from, to);
            let near = || -> FluidNear<16> {
                let of = |most: f32, step: i32| {
                    std::array::from_fn(|i| most * ((i as i32 * step) % 16) as f32 / 16.0)
                };
                [of(600.0, 3), of(90.0, 5), of(40.0, 7), of(60_000.0, 11)]
            };
            let [values] = program.run_near(&xs, &zs, &near);
            for ((value, x), z) in values.into_iter().zip(xs).zip(zs) {
                assert!(
                    (low..=high).contains(&value),
                    "{name} at ({x}, {z}) is {value}, not from {low} to {high}"
                );
            }
            close += usize::from(high - low < 0.05);
        }
    }
    assert!(close > 1_000, "{close}: bounds that say nothing");
}

/// What the anchors leave out grows nowhere in the square: no biome found there was not named, and most were not.
#[test]
fn a_square_names_all_its_biomes_and_few_others() {
    let registry = game_content::test_support::shipped_registry();
    let fluids = game_content::test_support::shipped_fluids();
    let settings = shipped();
    let generator = WorldGenerator::with_fluids(42, &settings, &registry, &fluids).unwrap();
    let (mut named, mut asked) = (0, 0);
    for (from, to) in squares(400) {
        let may_be = generator.sampler.land_biomes_in(from, to);
        assert_eq!(may_be.len(), settings.biomes.len());
        named += may_be.iter().filter(|&&may_be| may_be).count();
        asked += may_be.len();
        let (xs, zs) = columns(from, to);
        for (x, z) in xs.into_iter().zip(zs) {
            let biome = generator.sampler.land_biome(x, z);
            assert!(may_be[usize::from(biome.0)], "{biome:?} at ({x}, {z})");
        }
    }
    assert!(2 * named < asked, "{named} of {asked}");
}

//! The rules of the features, their kinds and their placements, every error collected.

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::{BlockId, BlockRegistry, shape::MAX_BRANCH_RADIUS};

use super::scatter::validate_scatters;
use super::{
    ABOVE_SEA, ClimateFit, FeatureSettings, GRID_CELLS, KindBounds, MAX_CLASS_PROGRAMS,
    MAX_COVER_HEIGHT, MAX_COVER_RADIUS, MAX_DITHER, MAX_DRAWN_REACH, MAX_FEATURE_CELLS,
    MAX_FEATURE_HEIGHT, MAX_FEATURE_REACH, MAX_GROUND, MAX_KINDS, MAX_LIBRARIES, MAX_LIFT,
    MAX_PLACEMENT_KINDS, MAX_PLACEMENTS, MAX_ROOT_DEPTH, MAX_SIZE_CLASSES, MAX_SLOPE,
    MAX_STEM_REACH, MAX_TAPER, MAX_WEIGHT, MAX_WIDEN, stem_states,
};
use crate::ContentError;
use crate::worldgen::programs::decode_program;
use crate::worldgen::validate::check_noise;
use crate::worldgen::{BiomeSettings, ROCK};

/// A climate fit's rules: at least one bump, each centred in -2 to 2 with a
/// half width over 0 and at most 4, all finite.
fn check_fit(errors: &mut Vec<ContentError>, at: impl Fn(&str) -> String, fit: &ClimateFit) {
    if fit.temperature.is_none() && fit.humidity.is_none() {
        errors.push(ContentError::EmptyTable(at("temperature")));
    }
    for (what, bump) in [("temperature", fit.temperature), ("humidity", fit.humidity)] {
        let Some(bump) = bump else {
            continue;
        };
        if !(bump.center.is_finite() && (-2.0..=2.0).contains(&bump.center)) {
            errors.push(ContentError::OutOfRange {
                at: at(&format!("{what}.center")),
                expected: "a number from -2 to 2",
            });
        }
        if !(bump.half_width.is_finite() && bump.half_width > 0.0 && bump.half_width <= 4.0) {
            errors.push(ContentError::OutOfRange {
                at: at(&format!("{what}.half_width")),
                expected: "a number over 0, at most 4",
            });
        }
    }
}

/// Pushes every violation of the features' rules onto `errors` (salts are checked by
/// `validate_worldgen` with the file's others), and returns how many blocks they may stand above
/// the top of their column or the sea, 0 when none is placed. `sea`: its fluid, if there is one.
pub(in crate::worldgen) fn validate_features(
    features: &FeatureSettings,
    biomes: &[BiomeSettings],
    sea: Option<&str>,
    registry: &BlockRegistry,
    errors: &mut Vec<ContentError>,
) -> i32 {
    let out_of_range = |errors: &mut Vec<ContentError>, at: String, expected: &'static str| {
        errors.push(ContentError::OutOfRange { at, expected });
    };
    let check_block = |errors: &mut Vec<ContentError>, at: String, name: &str| {
        super::super::check_block(errors, at, name, registry);
    };

    if features.programs.len() > MAX_LIBRARIES {
        out_of_range(errors, "features.programs".into(), "at most 64 libraries");
    }
    for (name, classes) in &features.programs {
        let at = format!("features.programs[{name:?}]");
        if classes.is_empty() {
            errors.push(ContentError::EmptyTable(at.clone()));
        } else if classes.len() > MAX_SIZE_CLASSES {
            out_of_range(errors, at.clone(), "at most 8 size classes");
        }
        for (c, class) in classes.iter().enumerate() {
            let at = format!("{at}[{c}]");
            if class.is_empty() {
                errors.push(ContentError::EmptyTable(at.clone()));
            } else if class.len() > MAX_CLASS_PROGRAMS {
                out_of_range(errors, at.clone(), "at most 32 programs a size class");
            }
            for (p, text) in class.iter().enumerate() {
                if let Err(error) = decode_program(text) {
                    errors.push(ContentError::InvalidProgram {
                        at: format!("{at}[{p}]"),
                        error,
                    });
                }
            }
        }
    }

    if features.kinds.len() > MAX_KINDS {
        out_of_range(errors, "features.kinds".into(), "at most 64 kinds");
    }
    let mut kind_names = BTreeSet::new();
    let mut measured: BTreeMap<&str, KindBounds> = BTreeMap::new();
    for (i, kind) in features.kinds.iter().enumerate() {
        let at = |what: &str| format!("features.kinds[{i}].{what}");
        // Its validity as an id and its uniqueness among every salt: `validate_worldgen`.
        kind_names.insert(kind.name.as_str());
        if !features.programs.contains_key(&kind.programs) {
            errors.push(ContentError::UnknownName {
                at: at("programs"),
                kind: "program library",
                name: kind.programs.clone(),
            });
        }
        if stem_states(registry, &kind.stem).is_none() {
            out_of_range(
                errors,
                at("stem"),
                "a branching block type with states `[radius=1]` to `[radius=8]`, or a full cube",
            );
        }
        if !(1..=MAX_TAPER).contains(&kind.taper) {
            out_of_range(errors, at("taper"), "1 to 64");
        }
        if !(1..MAX_BRANCH_RADIUS).contains(&kind.limb_radius) {
            out_of_range(errors, at("limb_radius"), "1 to 7");
        }
        if kind
            .widen
            .is_some_and(|area| !(1..=MAX_WIDEN).contains(&area))
        {
            out_of_range(errors, at("widen"), "an area from 1 to 4096");
        }
        if let Some(cover) = &kind.cover {
            check_block(errors, at("cover.block"), &cover.block);
            if registry.id_of(&cover.block) == Some(BlockId::AIR) {
                out_of_range(errors, at("cover.block"), "a block other than air");
            }
            if !(1..=MAX_BRANCH_RADIUS).contains(&cover.around) {
                out_of_range(errors, at("cover.around"), "1 to 8");
            }
            if !(0..=MAX_COVER_RADIUS).contains(&cover.radius) {
                out_of_range(errors, at("cover.radius"), "0 to 4");
            }
            if !(0..=MAX_COVER_HEIGHT).contains(&cover.height) {
                out_of_range(errors, at("cover.height"), "0 to 3");
            }
            if !(cover.skip.is_finite() && (0.0..=1.0).contains(&cover.skip)) {
                out_of_range(errors, at("cover.skip"), "a number from 0 to 1");
            }
        }
        let bounds = kind.bounds(&features.programs);
        // Clamped: a radius out of its range has its own error above.
        let cover_radius = kind
            .cover
            .as_ref()
            .map_or(0, |cover| cover.radius.clamp(0, MAX_COVER_RADIUS));
        if !(0..=MAX_LIFT).contains(&kind.lift) {
            out_of_range(errors, at("lift"), "0 to 8");
        }
        if kind.lift == 0 && bounds.bottom < 0 {
            out_of_range(
                errors,
                at("programs"),
                "programs never below their origin (u, never d, under it) without a `lift`",
            );
        } else if bounds.bottom < -MAX_ROOT_DEPTH {
            out_of_range(
                errors,
                at("programs"),
                "programs at most 24 below their origin",
            );
        }
        // Measured once per kind (each decodes and stamps every program): the work bound
        // below reads them per placement and biome.
        measured.insert(kind.name.as_str(), bounds);
        if bounds.stem_reach > MAX_STEM_REACH {
            out_of_range(
                errors,
                at("programs"),
                "stems within 10 blocks of their anchor sideways (features yield to each other exactly)",
            );
        } else if 2 * bounds.stem_reach + cover_radius > MAX_DRAWN_REACH {
            out_of_range(
                errors,
                at("cover.radius"),
                "twice the stem's reach plus the cover's radius at most 21 (features yield to each other exactly)",
            );
        }
        if bounds.reach > MAX_FEATURE_REACH {
            out_of_range(
                errors,
                at("cover.radius"),
                "a feature within 32 blocks of its anchor sideways (stem reach + cover radius)",
            );
        }
        if bounds.top >= MAX_FEATURE_HEIGHT {
            out_of_range(
                errors,
                at("programs"),
                "a feature at most 32 blocks tall (highest stem cell + cover height)",
            );
        }
    }

    if features.placements.len() > MAX_PLACEMENTS {
        out_of_range(
            errors,
            "features.placements".into(),
            "at most 64 placements",
        );
    }
    for (i, placement) in features.placements.iter().enumerate() {
        let at = |what: &str| format!("features.placements[{i}].{what}");
        let mut named = biomes.iter().filter(|b| b.is_named(&placement.biome));
        match named.next() {
            None => errors.push(ContentError::UnknownName {
                at: at("biome"),
                kind: "biome",
                name: placement.biome.clone(),
            }),
            Some(first) => {
                if named.any(|b| b.depth.is_some() != first.depth.is_some()) {
                    out_of_range(
                        errors,
                        at("biome"),
                        "biomes all of the land, or all of the sea",
                    );
                }
            }
        }
        if !GRID_CELLS.contains(&placement.cell) {
            out_of_range(errors, at("cell"), "4, 8, 16 or 32");
        } else if !(0..placement.cell / 2).contains(&placement.spread) {
            out_of_range(
                errors,
                at("spread"),
                "0 to cell / 2 - 1 (anchors in their cell, features apart)",
            );
        }
        if !(placement.chance.is_finite() && (0.0..=1.0).contains(&placement.chance)) {
            out_of_range(errors, at("chance"), "a number from 0 to 1");
        }
        if let Some(groves) = &placement.groves {
            check_noise(
                errors,
                |what| at(&format!("groves.noise.{what}")),
                &groves.noise,
            );
            if !(groves.low.is_finite() && groves.high.is_finite() && groves.low < groves.high) {
                out_of_range(errors, at("groves"), "finite numbers with low < high");
            }
        }
        if !(0..=MAX_SLOPE).contains(&placement.max_slope) {
            out_of_range(errors, at("max_slope"), "0 to 16");
        }
        if placement.ground.is_empty() {
            errors.push(ContentError::EmptyTable(at("ground")));
        } else if placement.ground.len() > MAX_GROUND {
            out_of_range(errors, at("ground"), "at most 16 blocks");
        }
        for (j, ground) in placement.ground.iter().enumerate() {
            if ground != ROCK {
                check_block(errors, at(&format!("ground[{j}]")), ground);
            }
        }
        if let Some(band) = &placement.above_sea
            && !(ABOVE_SEA.contains(&band.min)
                && ABOVE_SEA.contains(&band.max)
                && band.min <= band.max)
        {
            out_of_range(errors, at("above_sea"), "-1024 to 64, min <= max");
        }
        if placement.kinds.is_empty() {
            errors.push(ContentError::EmptyTable(at("kinds")));
        } else if placement.kinds.len() > MAX_PLACEMENT_KINDS {
            out_of_range(errors, at("kinds"), "at most 16 kinds");
        }
        let mut named = BTreeSet::new();
        for (j, entry) in placement.kinds.iter().enumerate() {
            let at = |what: &str| at(&format!("kinds[{j}].{what}"));
            if !kind_names.contains(entry.kind.as_str()) {
                errors.push(ContentError::UnknownName {
                    at: at("kind"),
                    kind: "feature kind",
                    name: entry.kind.clone(),
                });
            } else if !named.insert(entry.kind.as_str()) {
                errors.push(ContentError::DuplicateId {
                    at: at("kind"),
                    name: entry.kind.clone(),
                });
            }
            let lifted = features
                .kinds
                .iter()
                .any(|kind| kind.name == entry.kind && kind.lift > 0);
            if lifted && placement.above_sea.is_none() {
                out_of_range(
                    errors,
                    at("kind"),
                    "a kind with a `lift` only in a placement with an `above_sea`",
                );
            }
            if !(1..=MAX_WEIGHT).contains(&entry.weight) {
                out_of_range(errors, at("weight"), "1 to 1000");
            }
            if let Some(fit) = &entry.climate {
                check_fit(errors, |what| at(&format!("climate.{what}")), fit);
            }
        }
        if let Some(fit) = &placement.density {
            check_fit(errors, |what| at(&format!("density.{what}")), fit);
        }
        if !(0..=MAX_DITHER).contains(&placement.dither) {
            out_of_range(errors, at("dither"), "0 to 16 blocks");
        }
    }

    // The work bound, per biome, from the placements whose cell and kinds are valid.
    for biome in biomes {
        let cells: i64 = features
            .placements
            .iter()
            .filter(|p| biome.is_named(&p.biome) && GRID_CELLS.contains(&p.cell))
            .map(|p| {
                let per_side = i64::from(32 / p.cell);
                let worst = p
                    .kinds
                    .iter()
                    .filter_map(|w| measured.get(w.kind.as_str()))
                    .map(|bounds| bounds.cells)
                    .max()
                    .unwrap_or(0);
                (per_side * per_side).saturating_mul(worst)
            })
            .fold(0, i64::saturating_add);
        if cells > MAX_FEATURE_CELLS {
            out_of_range(
                errors,
                format!("features.placements (biome {})", biome.name),
                "at most 65536 feature cells per chunk column of a biome (features per chunk column × cells per feature)",
            );
        }
    }
    validate_scatters(&features.scatters, biomes, sea, registry, errors);
    features.reach_up(
        features
            .kinds
            .iter()
            .filter_map(|kind| Some((kind, *measured.get(kind.name.as_str())?))),
    )
}

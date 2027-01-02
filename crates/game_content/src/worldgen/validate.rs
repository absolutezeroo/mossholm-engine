//! The rules of `worldgen.ron` that serde cannot check, every error collected.

use std::collections::BTreeSet;

use game_voxel::{
    BlockRegistry, WORLD_MAX_Y, WORLD_MIN_Y, fluid::FluidState, registry::is_valid_name,
    shape::ALL_FACES,
};

use super::caves::{self, CaveSettings, cave_floor};
use super::{
    BiomeClimate, BiomePlace, BiomeSettings, FieldGraph, GroundLayer, MAX_BIOME_DEPTH,
    MAX_BIOME_TAGS, MAX_BIOMES, MAX_COURSE_RELIEF, MAX_FIELD_OCTAVES, MAX_FLOOR_LAYERS,
    MAX_GROUND_LAYERS, MAX_OCTAVES, MAX_PLACES, MAX_SURFACE_DEPTH, NoiseSettings, WorldgenSettings,
    biome_places, courses, features, fields, surface, veins,
};
use crate::ContentError;

/// A fluid the generator lays, by name: its source, the only state generation writes.
pub(super) fn check_source(
    errors: &mut Vec<ContentError>,
    at: String,
    name: &str,
    registry: &BlockRegistry,
) {
    // A fluid's bare name is its default state, a source.
    let block = registry
        .resolve_name(name)
        .and_then(|key| registry.id_of(&key));
    match block {
        None => errors.push(ContentError::UnknownBlock {
            at,
            name: name.to_owned(),
        }),
        Some(id) if !registry.fluid(id).is_some_and(FluidState::is_source) => {
            errors.push(ContentError::OutOfRange {
                at,
                expected: "a block with the `fluid` trait, its source",
            });
        }
        Some(_) => {}
    }
}

/// The node of a field named at `at`, or the error that there is none.
pub(super) fn check_field(
    errors: &mut Vec<ContentError>,
    at: String,
    name: &str,
    graph: &FieldGraph,
) -> Option<usize> {
    let node = graph.field(name);
    if node.is_none() {
        errors.push(ContentError::UnknownName {
            at,
            kind: "field",
            name: name.to_owned(),
        });
    }
    node
}

/// A block the generator writes, by its full name: known, and of one cell, since generation
/// writes each cell alone and a part without the others goes (ADR 0056).
pub(super) fn check_block(
    errors: &mut Vec<ContentError>,
    at: String,
    name: &str,
    registry: &BlockRegistry,
) {
    match registry.id_of(name) {
        None => errors.push(ContentError::UnknownBlock {
            at,
            name: name.to_owned(),
        }),
        Some(id) if registry.is_part(id) => errors.push(ContentError::OutOfRange {
            at,
            expected: "a block of one cell: generation writes no `multi_cell` one whole",
        }),
        Some(_) => {}
    }
}

/// Checks what serde cannot and returns **every** violation (empty = valid): positive
/// finite periods, octave counts, finite gains and lacunarities, unique salts and biome
/// names, fields that resolve and stay in bounds (`fields` module), surface
/// depth and floor layer ranges, blocks (terrain, floor, biomes, features) that exist in
/// `registry`, those of the land full solid cubes (`check_ground`), and the features' rules
/// (`features` module: each species' box within the reach
/// and height program_bounds, grid cells dividing 32, spreads keeping anchors in their cell and the
/// anchors of one grid apart, chances from 0 to 1, known biomes and species; salts unique
/// with the others), and, once all that holds, a land and features that fit in the world's
/// height.
#[must_use]
pub fn validate_worldgen(
    settings: &WorldgenSettings,
    registry: &BlockRegistry,
) -> Vec<ContentError> {
    let mut errors = Vec::new();
    let out_of_range = |errors: &mut Vec<ContentError>, at: String, expected: &'static str| {
        errors.push(ContentError::OutOfRange { at, expected });
    };
    let check_block = |errors: &mut Vec<ContentError>, at: String, name: &str| {
        check_block(errors, at, name, registry);
    };

    let graph = match settings.field_graph() {
        Ok(graph) => Some(graph),
        Err(broken) => {
            errors.extend(broken);
            None
        }
    };
    // What the land is made of: a block that is refused already is not reported twice.
    let check_ground = |errors: &mut Vec<ContentError>, at: String, name: &String| {
        let before = errors.len();
        check_block(errors, at.clone(), name);
        if errors.len() == before {
            check_ground(errors, at, name, registry);
        }
    };
    let overhang = &settings.shape.overhang;
    check_noise(
        &mut errors,
        |what| format!("shape.overhang.noise.{what}"),
        &overhang.noise,
    );
    // A cave term's bounds: beyond them the lattice cannot follow the noise, and far beyond a
    // height leaves the integers of the noise library's grid.
    if !(0.25..=4.0).contains(&overhang.y_scale) {
        out_of_range(
            &mut errors,
            "shape.overhang.y_scale".into(),
            "a number from 0.25 to 4",
        );
    }

    if !(WORLD_MIN_Y..=WORLD_MAX_Y).contains(&settings.sea_level) {
        out_of_range(&mut errors, "sea_level".into(), "-512 to 512");
    }
    if !(1..=MAX_SURFACE_DEPTH).contains(&settings.surface_depth) {
        out_of_range(&mut errors, "surface_depth".into(), "1 to 32");
    }
    check_ground(&mut errors, "default_block".into(), &settings.default_block);
    check_ground(&mut errors, "shore_block".into(), &settings.shore_block);
    if let Some(sea) = &settings.sea {
        check_source(&mut errors, "sea.fluid".into(), &sea.fluid, registry);
    }
    if let Some(floor) = &settings.floor {
        if !(1..=MAX_FLOOR_LAYERS).contains(&floor.max_layers) {
            out_of_range(&mut errors, "floor.max_layers".into(), "1 to 32");
        }
        check_ground(&mut errors, "floor.block".into(), &floor.block);
    }

    let mut salts = BTreeSet::new();
    let floor_salt = settings
        .floor
        .as_ref()
        .map(|b| ("floor.salt".to_owned(), &b.salt));
    let all_salts = fields::salts(&settings.fields, &settings.climate, &settings.shape)
        .into_iter()
        .chain(floor_salt)
        .chain(settings.features.salts())
        .chain(
            settings
                .courses
                .iter()
                .map(|c| ("courses.salt".to_owned(), &c.salt)),
        )
        .chain(settings.caves.iter().flat_map(CaveSettings::salts))
        .chain(veins::salts(&settings.veins));
    for (at, salt) in all_salts {
        if !is_valid_name(salt) {
            errors.push(ContentError::InvalidId {
                at,
                name: salt.clone(),
            });
        } else if !salts.insert(salt.as_str()) {
            errors.push(ContentError::DuplicateId {
                at,
                name: salt.clone(),
            });
        }
    }

    if settings.biomes.is_empty() {
        errors.push(ContentError::EmptyTable("biomes".into()));
    } else if !settings.biomes.iter().any(BiomeSettings::is_of_the_land) {
        out_of_range(
            &mut errors,
            "biomes".into(),
            "at least one biome without `depth` nor `place`: the land's",
        );
    }
    if settings.biomes.len() > MAX_BIOMES {
        errors.push(ContentError::OutOfRange {
            at: "biomes".into(),
            expected: "at most 256 biomes",
        });
    }
    let mut names = BTreeSet::new();
    for (i, biome) in settings.biomes.iter().enumerate() {
        let at = |what: &str| format!("biomes[{i}].{what}");
        if !is_valid_name(&biome.name) {
            errors.push(ContentError::InvalidId {
                at: at("name"),
                name: biome.name.clone(),
            });
        } else if !names.insert(biome.name.as_str()) {
            errors.push(ContentError::DuplicateId {
                at: at("name"),
                name: biome.name.clone(),
            });
        }
        if biome.tags.len() > MAX_BIOME_TAGS {
            out_of_range(&mut errors, at("tags"), "at most 16 tags");
        }
        let mut tags = BTreeSet::new();
        for (j, tag) in biome.tags.iter().enumerate() {
            let (at, name) = (at(&format!("tags[{j}]")), tag.clone());
            if !is_valid_name(tag) {
                errors.push(ContentError::InvalidId { at, name });
            } else if !tags.insert(tag.as_str()) {
                errors.push(ContentError::DuplicateId { at, name });
            }
        }
        let c = biome.climate;
        if biome.place.is_some() {
            if c != BiomeClimate::NOWHERE {
                out_of_range(
                    &mut errors,
                    at("climate"),
                    "none: a field says where a `place` is",
                );
            }
        } else if ![c.temperature, c.humidity, c.erosion]
            .iter()
            .all(|v| v.is_finite())
        {
            errors.push(ContentError::OutOfRange {
                at: at("climate"),
                expected: "finite numbers",
            });
        }
        if let Some(spread) = c.spread
            && ![spread.temperature, spread.humidity, spread.erosion]
                .iter()
                .all(|v| v.is_finite() && (0.0..=2.0).contains(v))
        {
            errors.push(ContentError::OutOfRange {
                at: at("climate.spread"),
                expected: "half widths from 0 to 2",
            });
        }
        check_ground(&mut errors, at("top"), &biome.top);
        check_ground(&mut errors, at("filler"), &biome.filler);
        check_layers(&mut errors, &at("layers"), &biome.layers, registry);
        if let Some(shore) = &biome.shore {
            check_ground(&mut errors, at("shore.block"), &shore.block);
            if !(0..=64).contains(&shore.depth) {
                errors.push(ContentError::OutOfRange {
                    at: at("shore.depth"),
                    expected: "0 to 64",
                });
            }
        }
        if let Some(place) = &biome.place {
            check_place(
                &mut errors,
                &at("place"),
                place,
                &settings.biomes,
                graph.as_ref(),
            );
            if biome.depth.is_some() {
                out_of_range(&mut errors, at("depth"), "none: a `place` is on the land");
            }
        }
        if let Some(depth) = biome.depth {
            if !(1 <= depth.min && depth.min <= depth.max && depth.max <= MAX_BIOME_DEPTH) {
                out_of_range(&mut errors, at("depth"), "1 <= min <= max <= 1024");
            }
            if biome.shore.is_some() {
                out_of_range(
                    &mut errors,
                    at("shore"),
                    "none: a biome with a `depth` has no shore",
                );
            }
        }
    }
    if settings.course_relief.len() > MAX_COURSE_RELIEF {
        out_of_range(&mut errors, "course_relief".into(), "at most 64 changes");
    }
    let places = biome_places(&settings.biomes);
    if places.len() > MAX_PLACES {
        out_of_range(&mut errors, "biomes".into(), "at most 32 with a `place`");
    }
    if let Some(graph) = &graph {
        // Each place asks its own field: counted for each.
        let octaves = |(_, place): &(usize, &BiomePlace)| {
            graph
                .field(&place.mask)
                .map(|node| graph.octaves_behind(&[node]))
        };
        if places.iter().filter_map(octaves).sum::<u32>() > 2 * MAX_FIELD_OCTAVES {
            out_of_range(
                &mut errors,
                "biomes".into(),
                "at most 96 noise octaves in all behind the places' fields",
            );
        }
    }
    if let Some(courses) = &settings.courses {
        courses::validate(courses, graph.as_ref(), registry, &mut errors);
    }
    surface::validate(
        &settings.surface,
        &settings.biomes,
        graph.as_ref(),
        registry,
        &mut errors,
    );
    let features = features::validate_features(
        &settings.features,
        &settings.biomes,
        settings.sea.as_ref().map(|sea| sea.fluid.as_str()),
        registry,
        &mut errors,
    );
    if let Some(caves) = &settings.caves {
        let floor = cave_floor(settings.floor.as_ref().map(|b| b.max_layers));
        caves::validate_caves(caves, floor, registry, &mut errors);
    }
    veins::validate(&settings.veins, &settings.biomes, registry, &mut errors);
    // Last, on settings that hold: their numbers are bounded, so these are exact.
    if errors.is_empty()
        && let Some(graph) = &graph
    {
        let (lowest, land) = settings.land_heights(graph);
        // Features stand on the land or on the sea, whichever is higher.
        let highest = match features {
            0 => land,
            _ => land.max(settings.sea_level) + features,
        };
        if lowest < WORLD_MIN_Y || highest >= WORLD_MAX_Y {
            errors.push(ContentError::LandOutOfWorld { lowest, highest });
        }
    }
    errors
}

/// What a local place takes over, at `at`: regions of the land there are, and a field.
fn check_place(
    errors: &mut Vec<ContentError>,
    at: &str,
    place: &BiomePlace,
    biomes: &[BiomeSettings],
    graph: Option<&FieldGraph>,
) {
    if !(-1000..=1000).contains(&place.priority) {
        errors.push(ContentError::OutOfRange {
            at: format!("{at}.priority"),
            expected: "-1000 to 1000",
        });
    }
    if place.within.is_empty() {
        errors.push(ContentError::OutOfRange {
            at: format!("{at}.within"),
            expected: "at least one biome of the land",
        });
    }
    for (i, name) in place.within.iter().enumerate() {
        let at = format!("{at}.within[{i}]");
        let mut named = biomes
            .iter()
            .filter(|biome| biome.is_named(name))
            .peekable();
        if named.peek().is_none() {
            errors.push(ContentError::UnknownName {
                at,
                kind: "biome",
                name: name.clone(),
            });
        } else if !named.any(BiomeSettings::is_of_the_land) {
            errors.push(ContentError::OutOfRange {
                at,
                expected: "a biome of the land, without `depth` nor `place`",
            });
        }
    }
    if let Some(graph) = graph {
        check_field(errors, format!("{at}.where"), &place.mask, graph);
    }
}

/// A block the land is made of, by its full name (an unknown one is another check's): solid, a
/// full opaque cube, that needs no support. The generator counts on it without looking at the
/// block: the sky stops at a column's highest ground, supports, light and sight take the land
/// for full, and each cell is written without asking what is under it.
pub(super) fn check_ground(
    errors: &mut Vec<ContentError>,
    at: String,
    name: &str,
    registry: &BlockRegistry,
) {
    let Some(id) = registry.id_of(name) else {
        return;
    };
    let fits = registry.collision(id).is_full()
        && registry.occluded_faces(id) == ALL_FACES
        && registry.required_support(id).is_none();
    if !fits {
        errors.push(ContentError::NotGround {
            at,
            name: name.to_owned(),
        });
    }
}

/// The `layers` of the ground, at `at`: blocks the land is made of, no deeper in all than the generator looks
/// above a block for the air that decides its layer.
pub(super) fn check_layers(
    errors: &mut Vec<ContentError>,
    at: &str,
    layers: &[GroundLayer],
    registry: &BlockRegistry,
) {
    if layers.len() > MAX_GROUND_LAYERS {
        errors.push(ContentError::OutOfRange {
            at: at.to_owned(),
            expected: "at most 8 layers",
        });
        return;
    }
    let mut all = 1_i32;
    for (i, layer) in layers.iter().enumerate() {
        let block = format!("{at}[{i}].block");
        let before = errors.len();
        check_block(errors, block.clone(), &layer.block, registry);
        if errors.len() == before {
            check_ground(errors, block, &layer.block, registry);
        }
        if (1..MAX_SURFACE_DEPTH).contains(&layer.thick) {
            all += layer.thick;
        } else {
            errors.push(ContentError::OutOfRange {
                at: format!("{at}[{i}].thick"),
                expected: "1 to 31",
            });
        }
    }
    if all > MAX_SURFACE_DEPTH {
        errors.push(ContentError::OutOfRange {
            at: at.to_owned(),
            expected: "at most 31 blocks in all",
        });
    }
}

/// Pushes the violations of one noise's settings, each at `at(field)`.
pub(super) fn check_noise(
    errors: &mut Vec<ContentError>,
    at: impl Fn(&str) -> String,
    noise: &NoiseSettings,
) {
    let mut out_of_range = |at: String, expected: &'static str| {
        errors.push(ContentError::OutOfRange { at, expected });
    };
    // Beyond these a noise is a constant or static, and its sums could leave the finite numbers.
    if !(1.0..=1_000_000.0).contains(&noise.period) {
        out_of_range(at("period"), "blocks, from 1 to 1,000,000");
    }
    if !(1..=MAX_OCTAVES).contains(&noise.octaves) {
        out_of_range(at("octaves"), "1 to 16");
    }
    if !(0.0..=2.0).contains(&noise.gain) {
        out_of_range(at("gain"), "a number from 0 to 2");
    }
    if !(1.0..=4.0).contains(&noise.lacunarity) {
        out_of_range(at("lacunarity"), "a number from 1 to 4");
    }
    // Finer than a block is static, and far finer overflows the noise library's grid.
    let finest =
        (1..noise.octaves.min(MAX_OCTAVES)).fold(noise.period, |p, _| p / noise.lacunarity);
    if noise.period >= 1.0 && finest < 1.0 {
        out_of_range(
            at("octaves"),
            "a last octave of at least 1 block (each divides the period by `lacunarity`)",
        );
    }
}

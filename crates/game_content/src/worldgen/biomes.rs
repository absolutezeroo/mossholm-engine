//! What a biome may be: the rules of `biomes` that serde cannot check, its local place included.

use std::collections::BTreeSet;

use game_voxel::{BlockRegistry, registry::is_valid_name};

use super::validate::{check_field, check_land_block, check_layers};
use super::{
    BiomeClimate, BiomePlace, BiomeSettings, FieldGraph, MAX_BIOME_DEPTH, MAX_BIOME_TAGS,
    MAX_BIOMES, MAX_FIELD_OCTAVES, MAX_PLACES, biome_places,
};
use crate::ContentError;

fn refuse(errors: &mut Vec<ContentError>, at: String, expected: &'static str) {
    errors.push(ContentError::OutOfRange { at, expected });
}

/// Pushes every violation of the biomes; `graph` is the settings' own, `None` when it is refused (its
/// errors are already listed).
pub(super) fn validate(
    biomes: &[BiomeSettings],
    graph: Option<&FieldGraph>,
    registry: &BlockRegistry,
    errors: &mut Vec<ContentError>,
) {
    if biomes.is_empty() {
        errors.push(ContentError::EmptyTable("biomes".into()));
    } else if !biomes.iter().any(BiomeSettings::is_of_the_land) {
        let expected = "at least one biome without `depth` nor `place`: the land's";
        refuse(errors, "biomes".into(), expected);
    }
    if biomes.len() > MAX_BIOMES {
        refuse(errors, "biomes".into(), "at most 256 biomes");
    }
    let mut names = BTreeSet::new();
    for (i, biome) in biomes.iter().enumerate() {
        let at = format!("biomes[{i}]");
        check_name(&mut names, format!("{at}.name"), &biome.name, errors);
        if biome.tags.len() > MAX_BIOME_TAGS {
            refuse(errors, format!("{at}.tags"), "at most 16 tags");
        }
        let mut tags = BTreeSet::new();
        for (j, tag) in biome.tags.iter().enumerate() {
            check_name(&mut tags, format!("{at}.tags[{j}]"), tag, errors);
        }
        check_climate(biome, &at, errors);
        check_blocks(biome, &at, registry, errors);
        if let Some(place) = &biome.place {
            check_place(place, &format!("{at}.place"), biomes, graph, errors);
            if biome.depth.is_some() {
                let expected = "none: a `place` is on the land";
                refuse(errors, format!("{at}.depth"), expected);
            }
        }
        if let Some(depth) = biome.depth {
            if !(1 <= depth.min && depth.min <= depth.max && depth.max <= MAX_BIOME_DEPTH) {
                refuse(errors, format!("{at}.depth"), "1 <= min <= max <= 1024");
            }
            if biome.shore.is_some() {
                let expected = "none: a biome with a `depth` has no shore";
                refuse(errors, format!("{at}.shore"), expected);
            }
        }
    }
    let places = biome_places(biomes);
    if places.len() > MAX_PLACES {
        refuse(errors, "biomes".into(), "at most 32 with a `place`");
    }
    if let Some(graph) = graph {
        // Each place asks its own field: counted for each.
        let fields = places
            .iter()
            .filter_map(|(_, place)| graph.field(&place.mask));
        let octaves: u32 = fields.map(|node| graph.octaves_behind(&[node])).sum();
        if octaves > 2 * MAX_FIELD_OCTAVES {
            let expected = "at most 96 noise octaves in all behind the places' fields";
            refuse(errors, "biomes".into(), expected);
        }
    }
}

/// A `namespace:name`, of which `known` holds those before it.
fn check_name<'a>(
    known: &mut BTreeSet<&'a str>,
    at: String,
    name: &'a str,
    errors: &mut Vec<ContentError>,
) {
    if !is_valid_name(name) {
        let name = name.to_owned();
        errors.push(ContentError::InvalidId { at, name });
    } else if !known.insert(name) {
        let name = name.to_owned();
        errors.push(ContentError::DuplicateId { at, name });
    }
}

fn check_climate(biome: &BiomeSettings, at: &str, errors: &mut Vec<ContentError>) {
    let c = biome.climate;
    let axes = [c.temperature, c.humidity, c.erosion];
    if biome.place.is_some() {
        if c != BiomeClimate::NOWHERE {
            let expected = "none: a field says where a `place` is";
            refuse(errors, format!("{at}.climate"), expected);
        }
    } else if !axes.iter().all(|v| v.is_finite()) {
        refuse(errors, format!("{at}.climate"), "finite numbers");
    }
    if let Some(spread) = c.spread
        && ![spread.temperature, spread.humidity, spread.erosion]
            .iter()
            .all(|v| v.is_finite() && (0.0..=2.0).contains(v))
    {
        let expected = "half widths from 0 to 2";
        refuse(errors, format!("{at}.climate.spread"), expected);
    }
}

fn check_blocks(
    biome: &BiomeSettings,
    at: &str,
    registry: &BlockRegistry,
    errors: &mut Vec<ContentError>,
) {
    check_land_block(errors, format!("{at}.top"), &biome.top, registry);
    check_land_block(errors, format!("{at}.filler"), &biome.filler, registry);
    check_layers(errors, &format!("{at}.layers"), &biome.layers, registry);
    if let Some(shore) = &biome.shore {
        check_land_block(errors, format!("{at}.shore.block"), &shore.block, registry);
        if !(0..=64).contains(&shore.depth) {
            refuse(errors, format!("{at}.shore.depth"), "0 to 64");
        }
    }
}

/// What a local place takes over, at `at`: regions of the land there are, and a field.
fn check_place(
    place: &BiomePlace,
    at: &str,
    biomes: &[BiomeSettings],
    graph: Option<&FieldGraph>,
    errors: &mut Vec<ContentError>,
) {
    if !(-1000..=1000).contains(&place.priority) {
        refuse(errors, format!("{at}.priority"), "-1000 to 1000");
    }
    if place.within.is_empty() {
        let expected = "at least one biome of the land";
        refuse(errors, format!("{at}.within"), expected);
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
            let expected = "a biome of the land, without `depth` nor `place`";
            refuse(errors, at, expected);
        }
    }
    if let Some(graph) = graph {
        check_field(errors, format!("{at}.where"), &place.mask, graph);
    }
}

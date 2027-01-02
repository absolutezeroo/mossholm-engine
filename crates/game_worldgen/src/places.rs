//! Local places (`docs/specs/geography.md` mechanism 6): biomes that no climate chooses. Each takes
//! over the regions it is `within` where a field of its own is above 0; the field may read the
//! fluid near, so a place can be what a course makes of the land it crosses.
//!
//! A place is a biome like any other for all that reads one: it is put in the region's place right
//! after the climate chose that one, before the sea is asked.

use game_content::worldgen::{FieldGraph, WorldgenSettings, biome_places};

use crate::biome::Biome;
use crate::fields::holds;

/// Every place, the first that holds a column having it. Their fields are branches of the programs of whoever asks.
pub(crate) struct Places(Box<[Place]>);

struct Place {
    biome: Biome,
    /// By biome index.
    within: Box<[bool]>,
}

impl Places {
    /// The places, and the node of `graph` that says where each is, in the same order. `graph` is the settings' own;
    /// both are valid (`game_content::worldgen::validate_worldgen`).
    pub(crate) fn new(settings: &WorldgenSettings, graph: &FieldGraph) -> (Self, Vec<usize>) {
        let (places, masks): (Vec<Place>, Vec<usize>) = biome_places(&settings.biomes)
            .into_iter()
            .filter_map(|(biome, place)| {
                let regions = settings.biomes.iter();
                let mask = graph.field(&place.mask)?;
                let place = Place {
                    biome: Biome(u8::try_from(biome).ok()?),
                    within: regions
                        .map(|region| {
                            let mut names = place.within.iter();
                            region.is_of_the_land() && names.any(|name| region.is_named(name))
                        })
                        .collect(),
                };
                Some((place, mask))
            })
            .unzip();
        (Self(places.into()), masks)
    }

    /// The places that may take over some of `region`.
    pub(crate) fn within(&self, region: Biome) -> impl Iterator<Item = Biome> {
        let places = self.0.iter();
        places
            .filter(move |place| place.within.get(usize::from(region.0)) == Some(&true))
            .map(|place| place.biome)
    }

    /// Puts in `biomes`, those of the land's climates in some block columns, the places that take
    /// them over. `read` gives what the field of a place, by its number, is worth in those columns.
    pub(crate) fn take_over<const N: usize>(
        &self,
        biomes: &mut [Biome; N],
        read: &mut dyn FnMut(usize) -> [f32; N],
    ) {
        let regions = *biomes;
        let mut taken = [false; N];
        for (number, place) in self.0.iter().enumerate() {
            let wanted: [bool; N] = std::array::from_fn(|i| {
                !taken[i] && place.within.get(usize::from(regions[i].0)) == Some(&true)
            });
            // Most columns are in no region of most places: their fields are not read.
            if !wanted.contains(&true) {
                continue;
            }
            let mask = read(number);
            let held = wanted.iter().zip(mask);
            let held = held.map(|(&wanted, mask)| wanted && holds(mask));
            for ((biome, taken), held) in biomes.iter_mut().zip(&mut taken).zip(held) {
                if held {
                    (*biome, *taken) = (place.biome, true);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;

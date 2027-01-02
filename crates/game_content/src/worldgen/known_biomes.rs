//! The biomes of every land of a world, each under a number of its own ([`WorldBiomes`]). A land numbers its biomes by their
//! place in its file, and two lands may not have the same ones: what names biomes from outside (where creatures come from,
//! what blocks give) is asked in whatever realm, by these numbers.

use std::collections::BTreeSet;

use super::{BiomeSettings, WorldgenSettings};

/// Every biome, numbered from 0: first those of the main land, as it numbers them itself, then those that the lands of the
/// realms add.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct WorldBiomes {
    /// Each with its name and the groups it is in.
    surface: Vec<(String, Vec<String>)>,
    /// By name: those of the caves are in no group.
    caves: Vec<String>,
}

/// The numbers in a [`WorldBiomes`] of the biomes of one land, by their place there; `None` for one that no land has any more,
/// which nothing can name.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct BiomeNumbers {
    pub surface: Vec<Option<u16>>,
    pub caves: Vec<Option<u16>>,
}

fn named(biome: &BiomeSettings) -> (String, Vec<String>) {
    (biome.name.clone(), biome.tags.clone())
}

fn caves_of(land: &WorldgenSettings) -> impl Iterator<Item = &String> {
    let caves = land.caves.iter().flat_map(|caves| &caves.biomes);
    caves.map(|biome| &biome.name)
}

/// The places of those that `is_wanted`.
fn places<T>(all: &[T], is_wanted: impl Fn(&T) -> bool) -> impl Iterator<Item = u16> {
    (0..=u16::MAX)
        .zip(all)
        .filter_map(move |(number, one)| is_wanted(one).then_some(number))
}

impl WorldBiomes {
    /// Those of `land`, by their place there.
    #[must_use]
    pub fn of(land: &WorldgenSettings) -> Self {
        Self {
            surface: land.biomes.iter().map(named).collect(),
            caves: caves_of(land).cloned().collect(),
        }
    }

    /// And those of `land` that are not among them: one of the same name in other groups is another.
    pub fn add(&mut self, land: &WorldgenSettings) {
        for biome in land.biomes.iter().map(named) {
            if !self.surface.contains(&biome) {
                self.surface.push(biome);
            }
        }
        for biome in caves_of(land) {
            if !self.caves.contains(biome) {
                self.caves.push(biome.clone());
            }
        }
    }

    /// The numbers of the biomes of `land`, which a world may have kept since before its packs changed: each is in the groups it
    /// is in `today`, if it is there still. One whose groups are not those of any goes by its name.
    #[must_use]
    pub fn numbers_of(
        &self,
        land: &WorldgenSettings,
        today: Option<&WorldgenSettings>,
    ) -> BiomeNumbers {
        let surface = land.biomes.iter().map(|biome| {
            let mut now = today.iter().flat_map(|today| &today.biomes);
            let own = named(now.find(|now| now.name == biome.name).unwrap_or(biome));
            let mut same = places(&self.surface, |known| *known == own);
            let mut alike = places(&self.surface, |(name, _)| *name == own.0);
            same.next().or_else(|| alike.next())
        });
        let caves = caves_of(land).map(|biome| places(&self.caves, |known| known == biome).next());
        BiomeNumbers {
            surface: surface.collect(),
            caves: caves.collect(),
        }
    }

    /// Those of the surface, by number: two have one name when their groups are not the same.
    pub fn surface_names(&self) -> impl ExactSizeIterator<Item = &str> {
        self.surface.iter().map(|(name, _)| name.as_str())
    }

    /// Those of the caves, by number.
    pub fn cave_names(&self) -> impl ExactSizeIterator<Item = &str> {
        self.caves.iter().map(String::as_str)
    }

    /// The numbers of those of the surface that one of `wanted` says, each a name or `#` and a group.
    #[must_use]
    pub fn surface_named(&self, wanted: &[String]) -> BTreeSet<u16> {
        let is_wanted = |(name, tags): &(String, Vec<String>)| {
            wanted.iter().any(|wanted| match wanted.strip_prefix('#') {
                Some(tag) => tags.iter().any(|own| own == tag),
                None => name == wanted,
            })
        };
        places(&self.surface, is_wanted).collect()
    }

    /// The numbers of those of the caves among `wanted`.
    #[must_use]
    pub fn caves_named(&self, wanted: &[String]) -> BTreeSet<u16> {
        places(&self.caves, |name| wanted.contains(name)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::shipped_registry;
    use crate::worldgen::load_worldgen;

    const SHIPPED_WORLDGEN: &str =
        include_str!("../../../../content/mossholm_survival/world/worldgen.ron");

    fn land_of(biomes: &[(&str, &[&str])], caves: &[&str]) -> WorldgenSettings {
        let mut land = load_worldgen(SHIPPED_WORLDGEN, &shipped_registry()).unwrap();
        let first = land.biomes[0].clone();
        land.biomes = (biomes.iter())
            .map(|(name, tags)| BiomeSettings {
                name: (*name).to_owned(),
                tags: tags.iter().map(|&tag| tag.to_owned()).collect(),
                ..first.clone()
            })
            .collect();
        let own = &mut land.caves.as_mut().unwrap().biomes;
        let cave = own[0].clone();
        *own = (caves.iter())
            .map(|&name| {
                let mut cave = cave.clone();
                cave.name = name.to_owned();
                cave
            })
            .collect();
        land
    }

    #[test]
    fn each_biome_has_one_number_in_whatever_land() {
        let main = land_of(&[("a:low", &[]), ("a:high", &["a:cold"])], &["a:moss"]);
        let other = land_of(
            &[
                ("b:ash", &["a:cold"]),
                ("a:high", &["a:cold"]),
                ("a:low", &["b:deep"]),
            ],
            &["b:glow", "a:moss"],
        );
        let mut all = WorldBiomes::of(&main);
        all.add(&other);
        let own = BiomeNumbers {
            surface: vec![Some(0), Some(1)],
            caves: vec![Some(0)],
        };
        assert_eq!(all.numbers_of(&main, None), own, "as it numbers them");
        let others = all.numbers_of(&other, None);
        // `a:low` is in a group there: another, which the main land's rules do not take for theirs.
        assert_eq!(others.surface, [Some(2), Some(1), Some(3)]);
        assert_eq!(others.caves, [Some(1), Some(0)]);

        let named = |wanted: &str| all.surface_named(&[wanted.to_owned()]);
        assert_eq!(named("#a:cold"), BTreeSet::from([1, 2]));
        assert_eq!(named("#b:deep"), BTreeSet::from([3]));
        assert_eq!(named("a:low"), BTreeSet::from([0, 3]));
        assert_eq!(all.caves_named(&["b:glow".to_owned()]), BTreeSet::from([1]));

        // A land kept since before its biome had groups, and one whose biome is gone.
        let kept = land_of(&[("a:low", &[]), ("b:gone", &[])], &["b:gone"]);
        let kept = all.numbers_of(&kept, Some(&other));
        assert_eq!(
            (kept.surface, kept.caves),
            (vec![Some(3), None], vec![None])
        );
    }
}

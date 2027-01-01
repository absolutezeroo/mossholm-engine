//! Which surface rule covers a column (`game_content::worldgen::SurfaceRule`, `docs/specs/worldgen.md` step
//! M3): asked once, when the column is computed, so chunks, tops, features and far tiles agree.
//! A rule's cheap conditions come first; its fields and the slope are computed only for the
//! columns that reach them.

use game_content::worldgen::{FieldGraph, WorldgenSettings, surface_order};

use crate::biome::Biome;
use crate::fields::Program;

/// The settings' rules in the order they are asked.
pub(crate) struct SurfaceRules(Box<[Rule]>);

struct Rule {
    /// By biome index; `None` for every biome.
    biomes: Option<Box<[bool]>>,
    height: Option<(i32, i32)>,
    offset: Option<Program<1>>,
    slope: Option<(f32, f32)>,
    course: Option<(f32, f32)>,
    mask: Option<Program<1>>,
}

impl SurfaceRules {
    /// `graph` is the settings' own; both are valid (`game_content::worldgen::validate_worldgen`).
    pub(crate) fn new(seed: u64, settings: &WorldgenSettings, graph: &FieldGraph) -> Self {
        let program = |field: &Option<String>| {
            let node = graph.field(field.as_ref()?)?;
            Some(Program::new(seed, graph, [node]))
        };
        let rules = surface_order(&settings.surface)
            .into_iter()
            .map(|rule| Rule {
                biomes: (!rule.biomes.is_empty()).then(|| {
                    settings
                        .biomes
                        .iter()
                        .map(|biome| rule.biomes.iter().any(|name| biome.is_named(name)))
                        .collect()
                }),
                height: rule.height,
                offset: program(&rule.offset),
                slope: rule.slope,
                course: rule.course,
                mask: program(&rule.mask),
            })
            .collect();
        Self(rules)
    }

    /// The first rule that covers the column `(x, z)`, whose top block is at `height` and which is
    /// `edge` blocks from a course's edge (infinite without one near): its index in the order they
    /// are asked. `rise` is the land's slope there, asked at most once.
    pub(crate) fn pick(
        &self,
        (x, z): (i32, i32),
        height: i32,
        edge: f32,
        biome: Biome,
        rise: impl FnOnce() -> f32,
    ) -> Option<u8> {
        let mut rise = Some(rise);
        let mut known = None;
        let found = self.0.iter().position(|rule| {
            let in_biome = match &rule.biomes {
                Some(biomes) => biomes.get(usize::from(biome.0)) == Some(&true),
                None => true,
            };
            in_biome
                && rule.height.is_none_or(|(low, high)| match &rule.offset {
                    None => (low..=high).contains(&height),
                    Some(offset) => {
                        let [offset] = offset.at(x, z);
                        (low as f32..=high as f32).contains(&(height as f32 + offset))
                    }
                })
                && rule
                    .course
                    .is_none_or(|(near, far)| (near..=far).contains(&edge))
                && rule.slope.is_none_or(|(low, high)| {
                    if let Some(rise) = rise.take() {
                        known = Some(rise());
                    }
                    known.is_some_and(|rise| (low..=high).contains(&rise))
                })
                && rule.mask.as_ref().is_none_or(|mask| {
                    let [mask] = mask.at(x, z);
                    mask > 0.0
                })
        })?;
        // At most `game_content::worldgen::MAX_SURFACE_RULES` (64).
        u8::try_from(found).ok()
    }
}

/// The land's slope from the heights of the columns beside one, in blocks per block: the larger
/// of the two central differences.
pub(crate) fn rise([west, east, north, south]: [f32; 4]) -> f32 {
    let (across, along) = ((east - west).abs(), (south - north).abs());
    0.5 * if along > across { along } else { across }
}

#[cfg(test)]
mod tests;

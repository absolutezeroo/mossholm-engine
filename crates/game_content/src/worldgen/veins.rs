//! The `veins` section of `worldgen.ron` (`docs/specs/veins.md`): lodes of a block laid in the
//! rock. Space is cut in cubes of `cell` blocks, each tries one vein: a spindle from one end to
//! the other, thickest in its middle. How often one is there changes with the height (or with the
//! depth under the ground), and may be asked of a slow noise (rich regions) and of the biomes.
//! This module parses and validates them; `game_worldgen` lays them.

use game_voxel::{BlockRegistry, Face, WORLD_MAX_Y, WORLD_MIN_Y};
use serde::Deserialize;

use super::validate::{check_block, check_land_block, check_mask, check_noise};
use super::{CavePools, FieldGraph, NoiseSettings, Span, WorldgenSettings};
use crate::ContentError;

/// At most this many kinds of veins, every pack's together.
pub const MAX_VEINS: usize = 64;
/// The sides a vein's cube may have, in blocks: a chunk's, half of it, or some whole ones.
pub const VEIN_CELLS: [i32; 4] = [16, 32, 64, 128];
/// The farthest a vein reaches from its middle, in blocks: what bounds the cubes a chunk asks.
pub const MAX_VEIN_REACH: i32 = 32;
/// The most points `heights` has.
pub const MAX_VEIN_HEIGHTS: usize = 16;
/// The most `shells` a vein has.
pub const MAX_VEIN_SHELLS: usize = 4;
/// The most blocks looked at in a chunk for every kind together, on average, a noise octave at one place counted as
/// 4 of them (`OCTAVE_WORK`): the work bound of the packs.
pub const MAX_VEIN_WORK: f32 = 1_000_000.0;
/// How many blocks are looked at in the time of one noise octave.
const OCTAVE_WORK: f32 = 4.0;
// The validation messages spell these bounds out (`&'static str`), the work too: changing a constant
// must change its message.
const _: () = assert!(
    MAX_VEINS == 64 && MAX_VEIN_REACH == 32 && MAX_VEIN_HEIGHTS == 16 && MAX_VEIN_SHELLS == 4
);

/// One kind of vein. The kinds are laid in the order of the file: a later one takes the place of
/// an earlier one only if its `into` names that one's block.
///
/// ```ron
/// (
///     salt: "ns:metal_veins",
///     block: "ns:metal_in_rock",
///     cell: 32,
///     chance: 0.6,
///     heights: level([(at: -240, share: 0.0), (at: -60, share: 1.0), (at: 40, share: 0.0)]),
///     length: (min: 6, max: 14),
///     radius: (min: 1.0, max: 2.5),
/// )
/// ```
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VeinSettings {
    /// Name hashed into the world seed, and what another pack replaces or disables this kind by:
    /// renaming it moves every vein. Unique among every salt of the file.
    pub salt: String,
    /// What it is made of, by name: a full solid block that needs no support. In a rock that has its own look of
    /// it (`geology.rocks`), that one.
    pub block: String,
    /// The blocks it takes the place of, by name; left out, the `default_block` and every rock of the `geology`, but
    /// for those of its `rocks` that say nothing of this block: it goes round them. The block at the top of a
    /// column always stays.
    #[serde(default)]
    pub into: Vec<String>,
    /// Each cube of this many blocks a side tries one vein: 16, 32, 64 or 128.
    pub cell: i32,
    /// The chance, from 0 to 1, that a cube has one where `heights` says 1.
    pub chance: f32,
    /// How the chance changes with the height or the depth of the vein's middle.
    pub heights: VeinHeights,
    /// Blocks from one end to the other, drawn for each vein; 0 for a lump.
    pub length: Span,
    /// Blocks from its axis to its side, in its middle, drawn for each vein.
    pub radius: VeinRadius,
    /// How much thinner its ends are: 0 as thick as the middle, 1 a point.
    #[serde(default = "default_taper")]
    pub taper: f32,
    /// The steepest it runs, in blocks up for each block across, 0 to 8: 0 lies flat, 1 climbs at 45°
    /// at most.
    #[serde(default = "default_rise")]
    pub rise: f32,
    /// How flat its section is, 0.25 to 4: 2 is half as thick up and down as across, a seam.
    #[serde(default = "default_y_scale")]
    pub y_scale: f32,
    /// The share of its blocks that are there, above 0 to 1: less leaves rock in it. Its shells are whole, and so is a
    /// `hollow` one: 1.
    #[serde(default = "default_fill")]
    pub fill: f32,
    /// What lies around its block, from the outside in, at most 4: each takes its part of the `radius`.
    #[serde(default)]
    pub shells: Vec<VeinShell>,
    /// Air in its middle, its block being a wall around it. It opens nothing above nor under it: near the ground
    /// over it, a cave or what holds a fluid the wall is whole, and none is where a pool of the caves may be. A kind laid before it, in
    /// the order of the file, leaves its blocks inside.
    #[serde(default)]
    pub hollow: Option<VeinHollow>,
    /// Only where this noise is above its threshold: rich regions, and others without any; left
    /// out, everywhere.
    #[serde(default)]
    pub region: Option<VeinRegion>,
    /// A field: only the veins whose middle is where it is above 0. It may read the biomes and the provinces
    /// (`province(..)`), not the courses. Left out, everywhere.
    #[serde(default, rename = "where")]
    pub mask: Option<String>,
    /// Only under these biomes, by name or by tag (`"#ns:tag"`); every one when empty.
    #[serde(default)]
    pub biomes: Vec<String>,
}

fn default_taper() -> f32 {
    0.6
}

fn default_rise() -> f32 {
    1.0
}

fn default_y_scale() -> f32 {
    1.0
}

fn default_fill() -> f32 {
    1.0
}

/// Points between which the share goes in a straight line; below the first and above the last, it
/// is theirs. `at` goes up from one to the next.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VeinHeights {
    /// `at` is a height of the world: `level([(at: -200, share: 0.0), (at: -40, share: 1.0)])`.
    Level(Vec<VeinShare>),
    /// `at` counts the blocks under the ground above the vein, whatever its height: the same in a
    /// mountain and in a plain.
    Depth(Vec<VeinShare>),
}

impl VeinHeights {
    /// Its points, whatever they count.
    #[must_use]
    pub fn points(&self) -> &[VeinShare] {
        match self {
            Self::Level(points) | Self::Depth(points) => points,
        }
    }
}

/// One point of [`VeinHeights`].
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VeinShare {
    /// A height, or a depth under the ground, in blocks.
    pub at: i32,
    /// What `chance` is multiplied by there, 0 to 1.
    pub share: f32,
}

/// The radius of a vein's middle, in blocks.
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VeinRadius {
    /// 0.5 or more.
    pub min: f32,
    /// `min` or more, 16 at most.
    pub max: f32,
}

/// Where a kind of vein is found, seen from above.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VeinRegion {
    /// Its `period` is the size of the regions.
    pub noise: NoiseSettings,
    /// Veins where the noise is above this, -1 to 1: 0 leaves about half the world without.
    pub threshold: f32,
}

/// A layer around a vein's block.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VeinShell {
    /// As the vein's own: a full solid block that needs no support. It is the same in every rock.
    pub block: String,
    /// 0.5 to 16 blocks.
    pub thick: f32,
}

/// The air in the middle of a vein.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VeinHollow {
    /// How thick the vein's block is around it, inside the shells: 0.5 to 16 blocks. Where the whole is no thicker
    /// than its walls, there is no air.
    pub lining: f32,
    /// What stands on its floor.
    #[serde(default)]
    pub floor: Option<VeinFloor>,
}

/// What stands on the floor of a hollow vein.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VeinFloor {
    /// Any block of one cell, in any of its states (`"ns:block[lit=true]"`), that holds on the
    /// vein's own and asks for nothing else; no fluid.
    pub block: String,
    /// The chance, above 0 to 1, of each cell of air over the floor.
    pub chance: f32,
}

impl VeinSettings {
    /// The farthest one of its blocks is from its middle along any axis, whatever is drawn.
    #[must_use]
    pub fn reach(&self) -> i32 {
        let thickest = self.radius.max / self.y_scale.min(1.0);
        // A cast of what is not in bounds saturates: `validate` refuses it.
        (self.length.max as f32 * 0.5 + thickest).ceil() as i32
    }

    /// The blocks a chunk looks at for this kind, on average, where its share is 1. `pools`: those of the caves, and
    /// `graph` the settings' own.
    fn work(&self, pools: &[CavePools], graph: Option<&FieldGraph>) -> f32 {
        let cube = |side: f32| side * side * side;
        let (cell, reach) = (self.cell as f32, self.reach() as f32);
        let blocks = self.chance * cube(32.0 / cell) * cube(2.0 * reach + 1.0);
        // Each cube a chunk asks reads the region and the field at the middle of its vein.
        let asked = self.chance * cube((31.0 + 2.0 * reach) / cell + 1.0);
        let region = (self.region.as_ref()).map_or(0, |region| region.noise.octaves);
        let field = self.mask.as_ref().zip(graph);
        let field =
            field.and_then(|(name, graph)| Some(graph.octaves_behind(&[graph.field(name)?])));
        let octaves = (region + field.unwrap_or(0)) as f32;
        let work = blocks + asked * octaves * OCTAVE_WORK;
        if self.hollow.is_none() {
            return work;
        }
        // Of one that reaches the chunk, each block column and one around are asked for the pools; each block asks the
        // six beside it.
        let side = 2.0 * reach + 3.0;
        let near = self.chance * cube((32.0 + 2.0 * reach) / cell);
        let pools: f32 = pools.iter().map(|pools| pools.octaves_in(side)).sum();
        work + 6.0 * blocks + near * side * side * pools * OCTAVE_WORK
    }
}

/// Every salt the veins hash into the seed, with its path.
pub(super) fn salts(veins: &[VeinSettings]) -> impl Iterator<Item = (String, &String)> {
    veins.iter().enumerate().flat_map(|(i, vein)| {
        let region = vein
            .region
            .as_ref()
            .map(|region| (format!("veins[{i}].region.noise.salt"), &region.noise.salt));
        std::iter::once((format!("veins[{i}].salt"), &vein.salt)).chain(region)
    })
}

/// What stands on the floor of a hollow: one cell that holds on each of `walls`, the vein's block in every rock, and
/// asks nothing of its other sides.
fn check_floor<'a>(
    errors: &mut Vec<ContentError>,
    at: String,
    name: &str,
    mut walls: impl Iterator<Item = &'a String>,
    registry: &BlockRegistry,
) {
    let before = errors.len();
    check_block(errors, at.clone(), name, registry);
    let Some(id) = registry.id_of(name).filter(|_| errors.len() == before) else {
        return;
    };
    let need = registry.required_support(id);
    let holds = registry.fluid(id).is_none()
        && need.is_none_or(|need| need.face == Face::NegY)
        && walls.all(|wall| (registry.id_of(wall)).is_none_or(|wall| registry.stands_on(id, wall)));
    if !holds {
        errors.push(ContentError::OutOfRange {
            at,
            expected: "no fluid, and a block that holds on the vein's own, under it, and on nothing else",
        });
    }
}

/// Pushes every violation of the veins' rules onto `errors`; `graph` is the settings' own, `None` when it is refused
/// (its errors are already listed; salts are checked by
/// `validate_worldgen` with the file's others).
pub(super) fn validate(
    settings: &WorldgenSettings,
    graph: Option<&FieldGraph>,
    registry: &BlockRegistry,
    errors: &mut Vec<ContentError>,
) {
    let (veins, biomes) = (&settings.veins, &settings.biomes);
    let rocks = settings.geology.iter().flat_map(|geology| &geology.rocks);
    if veins.len() > MAX_VEINS {
        errors.push(ContentError::OutOfRange {
            at: "veins".into(),
            expected: "at most 64 kinds",
        });
        return;
    }
    let before = errors.len();
    for (i, vein) in veins.iter().enumerate() {
        let at = |what: &str| format!("veins[{i}].{what}");
        let named = std::iter::once((at("block"), &vein.block)).chain(
            vein.into
                .iter()
                .enumerate()
                .map(|(j, name)| (at(&format!("into[{j}]")), name)),
        );
        for (at, name) in named {
            // One refused already is not reported twice.
            check_land_block(errors, at, name, registry);
        }
        if let Some(region) = &vein.region {
            check_noise(
                errors,
                |what| at(&format!("region.noise.{what}")),
                &region.noise,
            );
        }
        check_mask(errors, at("where"), vein.mask.as_ref(), graph);
        for (j, shell) in vein.shells.iter().enumerate() {
            let at = |what: &str| at(&format!("shells[{j}].{what}"));
            check_land_block(errors, at("block"), &shell.block, registry);
        }
        if let Some(floor) = vein
            .hollow
            .as_ref()
            .and_then(|hollow| hollow.floor.as_ref())
        {
            let looks = rocks.clone().filter_map(|rock| rock.veins.get(&vein.block));
            let walls = std::iter::once(&vein.block).chain(looks);
            check_floor(
                errors,
                at("hollow.floor.block"),
                &floor.block,
                walls,
                registry,
            );
        }
        for (j, name) in vein.biomes.iter().enumerate() {
            if !biomes.iter().any(|biome| biome.is_named(name)) {
                errors.push(ContentError::UnknownName {
                    at: at(&format!("biomes[{j}]")),
                    kind: "biome",
                    name: name.clone(),
                });
            }
        }
        for (what, expected) in broken(vein) {
            errors.push(ContentError::OutOfRange {
                at: at(what),
                expected,
            });
        }
    }
    // Of numbers that hold only: what is out of bounds is reported above.
    let pools = (settings.caves.as_ref()).map_or(&[][..], |caves| &caves.pools);
    let work = || -> f32 { veins.iter().map(|vein| vein.work(pools, graph)).sum() };
    if errors.len() == before && work() > MAX_VEIN_WORK {
        errors.push(ContentError::OutOfRange {
            at: "veins".into(),
            expected: "at most 1,000,000 blocks looked at in a chunk, a noise octave for 4: fewer, smaller or rarer \
                       veins, or less noise behind their `where` and the caves' pools",
        });
    }
}

/// The fields of `vein` whose numbers break a rule, and what they must be. Written so that a number
/// that is none is refused.
fn broken(vein: &VeinSettings) -> Vec<(&'static str, &'static str)> {
    let unit = |v: f32| (0.0..=1.0).contains(&v);
    let mut broken = Vec::new();
    let mut check = |holds: bool, what, expected| {
        if !holds {
            broken.push((what, expected));
        }
    };
    check(
        VEIN_CELLS.contains(&vein.cell),
        "cell",
        "16, 32, 64 or 128 blocks",
    );
    check(unit(vein.chance), "chance", "a number from 0 to 1");
    let points = vein.heights.points();
    let height = match vein.heights {
        VeinHeights::Level(_) => WORLD_MIN_Y..=WORLD_MAX_Y,
        VeinHeights::Depth(_) => 0..=WORLD_MAX_Y - WORLD_MIN_Y,
    };
    check(
        (1..=MAX_VEIN_HEIGHTS).contains(&points.len()),
        "heights",
        "1 to 16 points",
    );
    check(
        points
            .iter()
            .all(|point| height.contains(&point.at) && unit(point.share)),
        "heights",
        "heights inside the world (depths from 0 to 1024), each with a share from 0 to 1",
    );
    check(
        points.is_sorted_by(|a, b| a.at < b.at),
        "heights",
        "points that go up: each `at` above the one before",
    );
    let length = 0 <= vein.length.min
        && vein.length.min <= vein.length.max
        && vein.length.max <= 2 * MAX_VEIN_REACH;
    check(length, "length", "0 <= min <= max <= 64");
    let radius =
        0.5 <= vein.radius.min && vein.radius.min <= vein.radius.max && vein.radius.max <= 16.0;
    check(radius, "radius", "0.5 <= min <= max <= 16");
    let y_scale = (0.25..=4.0).contains(&vein.y_scale);
    check(y_scale, "y_scale", "a number from 0.25 to 4");
    if length && radius && y_scale {
        check(
            vein.reach() <= MAX_VEIN_REACH,
            "length",
            "a vein within 32 blocks of its middle: half its length and its radius (divided by \
             `y_scale` below 1) together",
        );
    }
    check(unit(vein.taper), "taper", "a number from 0 to 1");
    check(
        (0.0..=8.0).contains(&vein.rise),
        "rise",
        "a number from 0 to 8",
    );
    check(
        vein.fill > 0.0 && vein.fill <= 1.0,
        "fill",
        "a number above 0, at most 1",
    );
    let thick = |v: f32| (0.5..=16.0).contains(&v);
    let shells =
        vein.shells.len() <= MAX_VEIN_SHELLS && vein.shells.iter().all(|shell| thick(shell.thick));
    let mut around: f32 = vein.shells.iter().map(|shell| shell.thick).sum();
    check(shells, "shells", "at most 4, each 0.5 to 16 blocks thick");
    if let Some(hollow) = &vein.hollow {
        check(
            thick(hollow.lining),
            "hollow.lining",
            "a number from 0.5 to 16",
        );
        around += hollow.lining;
        check(
            vein.fill >= 1.0,
            "fill",
            "1 for a hollow vein: its wall is whole",
        );
        if let Some(floor) = &hollow.floor {
            check(
                floor.chance > 0.0 && floor.chance <= 1.0,
                "hollow.floor.chance",
                "a number above 0, at most 1",
            );
        }
    }
    // Of numbers that hold only.
    if shells && radius && around.is_finite() {
        check(
            around < vein.radius.max,
            "radius",
            "a `max` above what its shells and its lining take together",
        );
    }
    if let Some(region) = &vein.region {
        check(
            (-1.0..=1.0).contains(&region.threshold),
            "region.threshold",
            "a number from -1 to 1",
        );
    }
    broken
}

#[cfg(test)]
mod tests;

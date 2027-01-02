//! Which rock lies where (`game_content::worldgen::GeologySettings`, `docs/specs/geography.md`, "Geology"): the
//! nearest province on two fields of the place, then its layer at that height, lifted by a fold.
//!
//! The fields are read at the corners of squares of 16 blocks, aligned on the world, and straight between: nine
//! places for a chunk column, whoever asks. A block column has one province from top to bottom, so two of
//! them meet along an upright face, and a chunk that no border, no layer's end crosses is one rock
//! ([`RockColumn::only`]): it stays uniform.
//!
//! What is written over the rock (the ground, caves, veins, the floor) is the business of who writes it.

use game_content::worldgen::{AxesBox, FieldGraph, GeologySettings};
use game_voxel::{BlockId, BlockRegistry, CHUNK_SIZE};

use crate::column::COLUMNS;
use crate::density::lerp;
use crate::fields::{Program, outside};
use crate::{WorldGenError, block_id};

/// Side of a square, in blocks; a chunk's is a multiple of it.
const SQUARE: i32 = 16;
/// Corners along a chunk column's side.
const CORNERS: usize = (CHUNK_SIZE / SQUARE) as usize + 1;

/// The rocks of a generator, resolved.
pub(crate) struct Rocks {
    axes: Program<2>,
    fold: Option<Program<1>>,
    provinces: Box<[Province]>,
}

struct Province {
    name: String,
    own: AxesBox,
    /// From the top down, each with the lowest height it is at: the last one's is the lowest there is.
    layers: Box<[(BlockId, i32)]>,
}

/// What the three fields are worth at a corner.
#[derive(Clone, Copy, Default)]
struct Corner {
    axes: [f32; 2],
    fold: f32,
}

/// The rocks under one chunk column.
pub(crate) struct RockColumn {
    /// By block column, `x + 32 z`: its province, and how far its layers are lifted.
    columns: Box<[(u8, i16)]>,
    /// Each province there, with the least and the most of its columns' folds.
    there: Box<[(u8, i16, i16)]>,
}

/// The rocks of one block column read from the top down.
pub(crate) struct Pile<'a> {
    below: &'a [(BlockId, i32)],
    fold: i32,
    block: BlockId,
    lowest: i32,
}

impl RockColumn {
    /// The province of block column `i` (`x + 32 z`).
    pub(crate) fn province(&self, i: usize) -> Option<u8> {
        self.columns.get(i).map(|&(province, _)| province)
    }
}

impl Pile<'_> {
    /// `block` alone, however deep.
    pub(crate) fn of_one(block: BlockId) -> Self {
        Self {
            below: &[],
            fold: 0,
            block,
            lowest: i32::MIN,
        }
    }

    /// The rock at height `y`, never higher than the one asked before.
    pub(crate) fn at(&mut self, y: i32) -> BlockId {
        while y < self.lowest
            && let Some((&(block, from), below)) = self.below.split_first()
        {
            (self.block, self.lowest) = (block, from.saturating_add(self.fold));
            self.below = below;
        }
        self.block
    }
}

impl Corner {
    /// What they are worth in a square whose corners are `[north-west, north-east, south-west, south-east]`, `dx`
    /// and `dz` blocks from its north-west.
    fn inside([a, b, c, d]: [Self; 4], dx: i32, dz: i32) -> Self {
        // Sixteenths: exact.
        let (tx, tz) = (dx as f32 / SQUARE as f32, dz as f32 / SQUARE as f32);
        let mixed = |of: fn(&Self) -> f32| {
            let (north, south) = (lerp(of(&a), of(&b), tx), lerp(of(&c), of(&d), tx));
            lerp(north, south, tz)
        };
        Self {
            axes: [
                mixed(|corner| corner.axes[0]),
                mixed(|corner| corner.axes[1]),
            ],
            fold: mixed(|corner| corner.fold),
        }
    }
}

impl Rocks {
    /// `graph` is the settings' own; both are valid (`game_content::worldgen::validate_worldgen`).
    pub(crate) fn new(
        seed: u64,
        geology: &GeologySettings,
        graph: &FieldGraph,
        registry: &BlockRegistry,
    ) -> Result<Option<Self>, WorldGenError> {
        let field = |name: &String| graph.field(name);
        let (Some(first), Some(second)) = (field(&geology.axes.0), field(&geology.axes.1)) else {
            return Ok(None);
        };
        let provinces = geology.provinces.iter().map(|province| {
            let layers = province.layers.iter().map(|layer| {
                let block = block_id(registry, &layer.block)?;
                Ok((block, layer.from.unwrap_or(i32::MIN)))
            });
            Ok(Province {
                name: province.name.clone(),
                own: province.in_axes(),
                layers: layers.collect::<Result<_, WorldGenError>>()?,
            })
        });
        let fold = geology.fold.as_ref().and_then(field);
        Ok(Some(Self {
            axes: Program::new(seed, graph, [first, second]),
            fold: fold.map(|node| Program::new(seed, graph, [node])),
            provinces: provinces.collect::<Result<_, WorldGenError>>()?,
        }))
    }

    /// Every rock of the layers, some more than once.
    pub(crate) fn blocks(&self) -> impl Iterator<Item = BlockId> {
        let layers = self.provinces.iter().flat_map(|province| &province.layers);
        layers.map(|&(block, _)| block)
    }

    pub(crate) fn name(&self, province: u8) -> Option<&str> {
        let province = self.provinces.get(usize::from(province))?;
        Some(&province.name)
    }

    /// The fields at each of `places`.
    fn corners(&self, places: &[(i32, i32)]) -> Vec<Corner> {
        let axes = self.axes.over(places);
        let fold = match &self.fold {
            Some(fold) => fold.over(places),
            None => vec![[0.0]; places.len()],
        };
        let corners = axes.into_iter().zip(fold);
        corners
            .map(|(axes, [fold])| Corner { axes, fold })
            .collect()
    }

    /// The province and the fold of a place.
    fn of(&self, place: Corner) -> (u8, i16) {
        let mut nearest = (f32::INFINITY, 0);
        for (i, province) in (0..).zip(&self.provinces) {
            let (middle, half) = province.own;
            let away = outside(place.axes, middle, half);
            // The first of two as near.
            if away < nearest.0 {
                nearest = (away, i);
            }
        }
        // Within 64 blocks (validated).
        (nearest.1, place.fold.floor() as i16)
    }

    /// The rocks under chunk column `(cx, cz)`.
    pub(crate) fn column(&self, cx: i32, cz: i32) -> RockColumn {
        let (x0, z0) = (cx * CHUNK_SIZE, cz * CHUNK_SIZE);
        let places: Vec<(i32, i32)> = (0..(CORNERS * CORNERS) as i32)
            .map(|i| (i % CORNERS as i32, i / CORNERS as i32))
            .map(|(x, z)| (x0 + x * SQUARE, z0 + z * SQUARE))
            .collect();
        let corners = self.corners(&places);
        let corner = |x: usize, z: usize| corners.get(x + CORNERS * z).copied().unwrap_or_default();
        let columns: Box<[(u8, i16)]> = (0..COLUMNS as i32)
            .map(|i| (i % CHUNK_SIZE, i / CHUNK_SIZE))
            .map(|(x, z)| {
                let (cell_x, cell_z) = ((x / SQUARE) as usize, (z / SQUARE) as usize);
                let around = [(0, 0), (1, 0), (0, 1), (1, 1)];
                let around = around.map(|(dx, dz)| corner(cell_x + dx, cell_z + dz));
                self.of(Corner::inside(around, x % SQUARE, z % SQUARE))
            })
            .collect();
        let mut there: Vec<(u8, i16, i16)> = Vec::new();
        for &(province, fold) in &columns {
            match there.iter_mut().find(|known| known.0 == province) {
                Some((_, least, most)) => {
                    (*least, *most) = ((*least).min(fold), (*most).max(fold));
                }
                None => there.push((province, fold, fold)),
            }
        }
        RockColumn {
            columns,
            there: there.into(),
        }
    }

    /// The province and the fold of the block column `(x, z)`, bit for bit those of its chunk column.
    fn at(&self, x: i32, z: i32) -> (u8, i16) {
        // Saturating: any column may be asked, far outside the world too.
        let corner = |v: i32, by: i32| v.saturating_sub(v.rem_euclid(SQUARE)).saturating_add(by);
        let places = [(0, 0), (SQUARE, 0), (0, SQUARE), (SQUARE, SQUARE)];
        let places = places.map(|(dx, dz)| (corner(x, dx), corner(z, dz)));
        let corners = self.corners(&places);
        let around = std::array::from_fn(|i| corners.get(i).copied().unwrap_or_default());
        self.of(Corner::inside(
            around,
            x.rem_euclid(SQUARE),
            z.rem_euclid(SQUARE),
        ))
    }

    /// The province of the block column `(x, z)`.
    pub(crate) fn province(&self, x: i32, z: i32) -> u8 {
        self.at(x, z).0
    }

    /// The rock of one cell.
    pub(crate) fn alone(&self, x: i32, y: i32, z: i32) -> BlockId {
        self.pile(self.at(x, z)).at(y)
    }

    /// The rocks of a block column of that province and fold.
    fn pile(&self, (province, fold): (u8, i16)) -> Pile<'_> {
        let province = self.provinces.get(usize::from(province));
        Pile {
            below: province.map_or(&[], |province| &province.layers),
            fold: i32::from(fold),
            // Never read: a province has a layer as deep as there is (validated).
            block: BlockId::AIR,
            lowest: i32::MAX,
        }
    }

    /// The rocks of block column `i` of `column`.
    pub(crate) fn under(&self, column: &RockColumn, i: usize) -> Pile<'_> {
        self.pile(column.columns.get(i).copied().unwrap_or_default())
    }

    /// The one rock of the cells of `column` from `low` to `high`, `None` when there are several.
    pub(crate) fn only(&self, column: &RockColumn, low: i32, high: i32) -> Option<BlockId> {
        let mut found = None;
        for &(province, least, most) in &column.there {
            let layers = &self.provinces.get(usize::from(province))?.layers;
            // The highest cell where the pile is lowest, and the lowest where it is highest: every other one is in
            // the layers between theirs.
            let layer = |height: i32| layers.iter().position(|&(_, from)| height >= from);
            let (top, bottom) = (
                layer(high - i32::from(least))?,
                layer(low - i32::from(most))?,
            );
            for &(block, _) in layers.get(top..=bottom)? {
                if *found.get_or_insert(block) != block {
                    return None;
                }
            }
        }
        found
    }
}

#[cfg(test)]
mod tests;

//! Placed features (ADR 0015 amendments of 2026-12-20 and 2026-12-21): drawn
//! from the pre-grown programs of the `features` section of `worldgen.ron`
//! (`game_content::worldgen::FeatureSettings`).
//!
//! **Pull, never push.** Each placement lays a grid over the world whose cells divide 32, so
//! every cell lies in one chunk column, and picks at most one anchor per cell, a hash of the
//! seed, its salt and the cell (level one, [`Features::anchors`], cached per chunk column).
//! Every test that keeps or rejects a candidate reads only its own block column (biome,
//! `Column::height`, the top block, the slope from its four neighbours, which the jitter keeps
//! inside the chunk column) and pure noises, never another feature. Its chance and its groves are
//! asked first, then the biome from the 2D noises alone, and the real column (its top after the
//! density) only for a candidate that passed them ([`Surface::column`]): a chunk
//! column's anchors never need its whole terrain. A candidate draws from hashes its kind, its
//! size class, its program and one of four quarter turns.
//!
//! **Yielding by priority.** A feature's stem reaches at most 10 blocks sideways, twice that and
//! its cover's radius at most 21 (`game_content::worldgen::MAX_DRAWN_REACH`), so every stem that could
//! touch one reaching a chunk column, by its cover alone too, is among the anchors of the 3×3
//! chunk columns around it (level two, [`FeatureView`], also cached). Each feature has a priority (its hash,
//! then its anchor); a feature drops every stem cell, with what grows from it, that would touch
//! or take a cell of a higher feature's **unpruned** stem, so each chunk decides alike from
//! the same raw stems, without chains of decisions (the topology invariant of ADR 0034's
//! amendment then holds between features). What is left is thickened bottom-up by the pipe
//! model (a cell's area its `taper` plus its children's, its radius the rounded-up square root,
//! at most 8, a sideways step at most `limb_radius`, never thicker than its parent), and its
//! cover stamped around every cell of radius `around` or less.
//!
//! **A commutative merge.** A feature writes only into terrain air; where features overlap,
//! each cell takes the candidate of highest [`key`] (a stem above a cover, then the feature's
//! hash, then the block), a maximum, so the result never depends on the order chunks or
//! features are visited. The same rule gives each block column's highest sky blocker
//! ([`FeatureView::sky_tops`]): what the server's sky predicts for a chunk never saved.
//!
//! **Roots** (ADR 0015). A kind with a `lift` stands above the ground or the sea, and
//! its programs go below their origin. Every column draws them above its own terrain top only
//! (never into the ground, nor into a cave under it), so a root ends on whatever ground it meets
//! and no chunk asks another where.
//!
//! Only integer arithmetic and comparisons, and the floats the crate allows (`+ − × ÷`,
//! conversions) for the chances.

mod anchors;
mod crowns;
mod scatter;
mod shapes;
mod view;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use game_content::{
    ContentError,
    worldgen::{
        BiomeSettings, ClimateFit, FeatureSettings, ProgramCell, cover_offsets, decoded_library,
        stem_states,
    },
};
use game_voxel::{BlockId, BlockRegistry, CHUNK_SIZE, light::is_sky_blocker};

use crate::biome::Biome;
use crate::column::{COLUMNS, Column};
use crate::noise::Noise2d;
use crate::{WorldGenError, block_id, hash};
use crowns::Crowns;
use shapes::{FACES, step_offsets};

pub(crate) use anchors::Surface;
use scatter::Scatters;
pub(crate) use view::FeatureView;

/// The resolved features of a generator: blocks by id, salts hashed, programs decoded.
pub(crate) struct Features {
    kinds: Box<[Kind]>,
    placements: Box<[Placement]>,
    /// By biome index: whether it is one of the sea.
    under: Box<[bool]>,
    /// By biome index: the placements the far view shows there.
    shown: Box<[Box<[u16]>]>,
    /// The blocks the far view shows as another.
    shown_as: BTreeMap<BlockId, BlockId>,
    /// The blocks the far view leaves out of a crown.
    unseen: BTreeSet<BlockId>,
    /// What each program shows from above, drawn when the far view first asks.
    crowns: OnceLock<Crowns>,
    scatters: Scatters,
    /// How many cells anything placed may take over its column's top, or over the sea where that
    /// is higher.
    pub(crate) up: i32,
}

/// A kind, resolved.
struct Kind {
    /// `hash::salt` of its name: its choices and skipped cover.
    salt: u64,
    /// Size classes of decoded programs (each origin first, every cell after its parent).
    classes: Box<[Box<[Box<[ProgramCell]>]>]>,
    /// The stem's state of each radius, radius `r` at `r - 1`.
    stem: [Part; 8],
    taper: u64,
    limb_radius: u8,
    /// The area from which a stem cell takes its 2×2 column (`FeatureKind::widen`).
    widen: Option<u64>,
    cover: Option<Cover>,
    /// Its farthest cell sideways from the anchor, stem and cover.
    reach: i32,
    /// How far above the ground or the sea its anchor stands (`FeatureKind::lift`).
    lift: i32,
    /// Its lowest stem cell from the anchor, 0 or below.
    bottom: i32,
}

/// A kind's cover, resolved.
struct Cover {
    part: Part,
    around: u8,
    /// Whether the stem cells below the origin have it too.
    roots: bool,
    /// The offsets it stamps around a stem cell, each with whether it is on the rim.
    offsets: Box<[([i32; 3], bool)]>,
    /// Per face direction `d` (`FACES`), what a stem cell stamps when the covered stem cell
    /// at `-d` from it stamps too: `offsets` less what that neighbour's disc already writes
    /// whatever its rim draws ([`step_offsets`]).
    steps: [Box<[([i32; 3], bool)]>; 6],
    /// The farthest offset on each axis: what a stem cell's disc can reach.
    reach: [i32; 3],
    skip: f32,
}

/// A block a feature writes, with what the merge and the sky need of it.
#[derive(Clone, Copy)]
struct Part {
    block: BlockId,
    /// 2 for a stem cell, 1 for a cover cell: a stem always wins a cell over a cover.
    rank: u64,
    blocks_sky: bool,
}

/// A placement, resolved.
struct Placement {
    /// By biome index: whether it grows there.
    biomes: Box<[bool]>,
    /// Whether those are biomes of the sea.
    under: bool,
    salt: u64,
    cell: i32,
    spread: i32,
    chance: f32,
    groves: Option<Groves>,
    max_slope: i32,
    ground: Box<[BlockId]>,
    /// The ground's height from the sea level, lowest and highest.
    above_sea: Option<(i32, i32)>,
    /// `(kind index, weight, climate fit)`.
    kinds: Box<[(u16, u32, Option<ClimateFit>)]>,
    /// The farthest of its kinds' reaches.
    reach: i32,
    /// The weights' sum, at least 1.
    total: u32,
    /// Density by climate: the chance times this fit at the anchor.
    density: Option<ClimateFit>,
    /// Border dithering: the biome read up to this far from the anchor.
    dither: i32,
}

struct Groves {
    noise: Noise2d,
    low: f32,
    high: f32,
}

/// One feature placed by a grid: its anchor (the air cell above its column's terrain top), its
/// kind and program, and the hash that orders it against other features.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Anchor {
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) z: i32,
    kind: u16,
    class: u8,
    program: u16,
    /// Quarter turns counter-clockwise seen from above.
    turns: u8,
    /// Its kind's reach, for [`Anchor::meets`].
    reach: i32,
    pub(crate) hash: u64,
}

impl Anchor {
    /// Whether the feature's box meets the block columns `x0..x0 + 32`, `z0..z0 + 32`.
    fn meets(&self, x0: i32, z0: i32) -> bool {
        let size = CHUNK_SIZE;
        self.x + self.reach >= x0
            && self.x - self.reach < x0 + size
            && self.z + self.reach >= z0
            && self.z - self.reach < z0 + size
    }

    /// Its priority: its hash, then its anchor (a total order over features).
    fn priority(&self) -> (u64, i32, i32) {
        (self.hash, self.x, self.z)
    }
}

/// A merge key: a stem above a cover, then the feature's hash, then the block. Never 0 (the rank
/// is at least 1), so 0 means "no feature here".
fn key(part: Part, feature_hash: u64) -> u64 {
    (part.rank << 62) | ((feature_hash >> 18) << 16) | u64::from(part.block.0)
}

/// The value in `[0, 1)` of a hash's 24 high bits (exact in `f32`).
fn unit(hash: u64) -> f32 {
    (hash >> 40) as f32 / 16_777_216.0
}

/// A name `validate_worldgen` should have refused (defensive: `new` validates first).
fn unknown(kind: &'static str, name: &str) -> WorldGenError {
    WorldGenError::Invalid(vec![ContentError::UnknownName {
        at: "features".to_owned(),
        kind,
        name: name.to_owned(),
    }])
}

/// One feature drawn: its stem cells (world positions, each after its parent) with their
/// radii, once pruned and thickened.
#[derive(Clone)]
pub(crate) struct Shape {
    pub(crate) anchor: Anchor,
    stem: Box<[([i32; 3], u8)]>,
    /// Its highest cell, cover included.
    top: i32,
    /// No cell of it is lower.
    bottom: i32,
    /// Whether it is drawn above each column's terrain top only (a lifted kind).
    rooted: bool,
}
impl Features {
    /// Resolves `settings` (validated by `game_content::worldgen::validate_worldgen`); `None` when there
    /// is no placement and no scatter (nothing is ever placed: chunks stay as without features).
    /// `sea`: the world has one.
    pub(crate) fn new(
        seed: u64,
        settings: &FeatureSettings,
        biomes: &[BiomeSettings],
        sea: bool,
        registry: &BlockRegistry,
    ) -> Result<Option<Self>, WorldGenError> {
        if settings.placements.is_empty() && settings.scatters.is_empty() {
            return Ok(None);
        }
        let part = |block: BlockId, rank: u64| Part {
            block,
            rank,
            blocks_sky: is_sky_blocker(registry, block),
        };
        let mut measured = Vec::new();
        let kinds = settings
            .kinds
            .iter()
            .map(|k| {
                let stem =
                    stem_states(registry, &k.stem).ok_or_else(|| unknown("stem", &k.stem))?;
                let cover = k
                    .cover
                    .as_ref()
                    .map(|c| -> Result<Cover, WorldGenError> {
                        Ok(Cover {
                            part: part(block_id(registry, &c.block)?, 1),
                            around: c.around,
                            roots: c.roots,
                            reach: [c.radius.max(0), c.height.max(0), c.radius.max(0)],
                            offsets: cover_offsets(c.radius, c.height).into_boxed_slice(),
                            steps: FACES.map(|d| step_offsets(c.radius, c.height, d)),
                            skip: c.skip,
                        })
                    })
                    .transpose()?;
                let bounds = k.bounds(&settings.programs);
                measured.push((k, bounds));
                Ok(Kind {
                    salt: hash::salt(&k.name),
                    classes: decoded_library(&settings.programs, &k.programs)
                        .into_iter()
                        .map(|class| class.into_iter().map(Vec::into_boxed_slice).collect())
                        .collect(),
                    stem: stem.map(|block| part(block, 2)),
                    taper: u64::from(k.taper),
                    limb_radius: k.limb_radius,
                    widen: k.widen.map(u64::from),
                    cover,
                    reach: bounds.reach,
                    lift: k.lift,
                    bottom: bounds.bottom,
                })
            })
            .collect::<Result<Box<[_]>, WorldGenError>>()?;
        let index_of = |name: &str| {
            settings
                .kinds
                .iter()
                .position(|k| k.name == name)
                .and_then(|i| u16::try_from(i).ok())
        };
        let under: Box<[bool]> = biomes.iter().map(|b| b.depth.is_some()).collect();
        let resolved: &[Kind] = &kinds;
        let placements = settings
            .placements
            .iter()
            .map(|p| {
                let first = biomes
                    .iter()
                    .position(|b| b.is_named(&p.biome))
                    .ok_or_else(|| unknown("biome", &p.biome))?;
                let kinds = p
                    .kinds
                    .iter()
                    .map(|w| {
                        index_of(&w.kind)
                            .map(|i| (i, w.weight, w.climate))
                            .ok_or_else(|| unknown("feature kind", &w.kind))
                    })
                    .collect::<Result<Box<[_]>, _>>()?;
                Ok(Placement {
                    biomes: biomes.iter().map(|b| b.is_named(&p.biome)).collect(),
                    under: under.get(first) == Some(&true),
                    salt: hash::salt(&p.salt),
                    cell: p.cell,
                    spread: p.spread,
                    chance: p.chance,
                    groves: p.groves.as_ref().map(|g| Groves {
                        noise: Noise2d::new(seed, &g.noise),
                        low: g.low,
                        high: g.high,
                    }),
                    max_slope: p.max_slope,
                    above_sea: p.above_sea.map(|band| (band.min, band.max)),
                    ground: p
                        .ground
                        .iter()
                        .map(|name| block_id(registry, name))
                        .collect::<Result<_, _>>()?,
                    reach: kinds
                        .iter()
                        .filter_map(|&(kind, ..)| resolved.get(usize::from(kind)))
                        .map(|kind| kind.reach)
                        .max()
                        .unwrap_or(0),
                    total: kinds.iter().map(|&(_, w, _)| w).sum::<u32>().max(1),
                    kinds,
                    density: p.density,
                    dither: p.dither,
                })
            })
            .collect::<Result<Box<[_]>, WorldGenError>>()?;
        Ok(Some(Self {
            shown: crowns::shown(&placements, &kinds, biomes.len()),
            shown_as: crowns::shown_as(&kinds),
            unseen: crowns::unseen(&kinds, registry),
            crowns: OnceLock::new(),
            kinds,
            placements,
            under,
            scatters: Scatters::new(seed, &settings.scatters, biomes, sea, registry)?,
            up: settings.reach_up(measured),
        }))
    }

    /// Whether something may be strewn on the sea in `biome`.
    pub(crate) fn cover_the_sea(&self, biome: Biome) -> bool {
        self.scatters.cover_the_sea(biome)
    }

    /// What is strewn on the sea in block column `at`, for the far view, which knows an estimate
    /// of `column` alone: its highest cell and its block there.
    pub(crate) fn on_the_sea(
        &self,
        seed: u64,
        at: (i32, i32),
        column: &Column,
        surface: &impl Surface,
    ) -> Option<(i32, BlockId)> {
        self.scatters.on_the_sea(seed, at, column, surface)
    }
}

const _: () = assert!(COLUMNS == (CHUNK_SIZE * CHUNK_SIZE) as usize);

fn splitmix(x: u64) -> u64 {
    hash::splitmix64(x)
}

#[cfg(test)]
mod tests;

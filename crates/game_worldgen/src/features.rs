//! Placed features (ADR 0015 amendments of 2026-12-20 and 2026-12-21, forests stage G2): drawn
//! from the pre-grown programs of the `features` section of `worldgen.ron`
//! (`game_content::FeatureSettings`).
//!
//! **Pull, never push.** Each placement lays a grid over the world whose cells divide 32, so
//! every cell lies in one chunk column, and picks at most one anchor per cell, a hash of the
//! seed, its salt and the cell (level one, [`Features::anchors`], cached per chunk column).
//! Every test that keeps or rejects a candidate reads only its own block column (biome,
//! `Column::height`, the top block, the slope from its four neighbours, which the jitter keeps
//! inside the chunk column) and pure noises, never another feature. The biome is read first
//! from the 2D noises alone, and the real column (its top after the density) only for a
//! candidate that passed it and its chance ([`Surface::column`], forests step F1b): a chunk
//! column's anchors never need its whole terrain. A candidate draws from hashes its kind, its
//! size class, its program and one of four quarter turns.
//!
//! **Yielding by priority.** A feature's stem reaches at most 10 blocks sideways, so every stem
//! that could touch one reaching a chunk column is among the anchors of the 3×3 chunk columns
//! around it (level two, [`FeatureView`], also cached). Each feature has a priority (its hash,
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
//! **Roots** (ADR 0015, step W10d). A kind with a `lift` stands above the ground or the sea, and
//! its programs go below their origin. Every column draws them above its own terrain top only
//! (never into the ground, nor into a cave under it), so a root ends on whatever ground it meets
//! and no chunk asks another where.
//!
//! Only integer arithmetic and comparisons, and the floats the crate allows (`+ − × ÷`,
//! conversions) for the chances.

use std::collections::{BTreeMap, HashMap};

use game_content::{
    BiomeSettings, ClimateFit, ContentError, FeatureSettings, ProgramCell, cover_offsets,
    decoded_library, stem_states,
};
use game_voxel::{BlockId, BlockRegistry, CHUNK_SIZE, is_sky_blocker};

use crate::biome::Biome;
use crate::climate::Climate;
use crate::column::{COLUMNS, Column, ColumnData};
use crate::noise::Noise2d;
use crate::{WorldGenError, block_id, hash};

/// The resolved features of a generator: blocks by id, salts hashed, programs decoded.
pub(crate) struct Features {
    kinds: Box<[Kind]>,
    placements: Box<[Placement]>,
    /// The highest any kind reaches above its anchor's place on the ground (its column's top
    /// plus one).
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
    biome: Biome,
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
    /// The weights' sum, at least 1.
    total: u32,
    /// Density by climate (forests stage F6): the chance times this fit at the anchor.
    density: Option<ClimateFit>,
    /// Border dithering (forests stage F6): the biome read up to this far from the anchor.
    dither: i32,
}

/// Hashed into a candidate's jitter for its dithered biome lookup (stage F6), apart from the
/// draws that existed before it (a placement without `dither` draws exactly as before).
const DITHER_SALT: u64 = 0x6469_7468_6572_6564;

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
/// What the terrain of one block column needs from the features' resolver: its biome, the
/// column itself, the block a feature would stand on there.
pub(crate) trait Surface {
    /// The biome of block column `(x, z)`, from its climate alone (cheap: 2D noises).
    fn biome(&self, x: i32, z: i32) -> Biome;
    /// The climate of block column `(x, z)` (2D noises: stage F6's fits).
    fn climate(&self, x: i32, z: i32) -> Climate;
    /// Block column `(x, z)` exactly as its chunk column's terrain gives it.
    fn column(&self, x: i32, z: i32) -> Column;
    /// The block at `column.height` in block column `(x, z)`.
    fn surface_block(&self, column: &Column, x: i32, z: i32) -> BlockId;
    /// Whether a cave entrance carves block column `(x, z)`'s top (no feature there).
    fn breached(&self, x: i32, z: i32) -> bool;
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

/// The smallest whole number whose square is at least `area`.
fn ceil_sqrt(area: u64) -> u64 {
    let mut root = (area as f64).sqrt() as u64;
    while root * root > area {
        root -= 1;
    }
    while root * root < area {
        root += 1;
    }
    root
}

/// `pos` turned `turns` quarter turns counter-clockwise seen from above (north to west, as
/// `game_content::decode_program_turned` turns a program's steps).
fn turned(pos: [i16; 3], turns: u8) -> [i32; 3] {
    let (mut x, mut z) = (i32::from(pos[0]), i32::from(pos[2]));
    for _ in 0..turns % 4 {
        (x, z) = (z, -x);
    }
    [x, i32::from(pos[1]), z]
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
    /// Resolves `settings` (validated by `game_content::validate_worldgen`); `None` when there
    /// is no placement (nothing is ever placed: chunks stay as without features).
    pub(crate) fn new(
        seed: u64,
        settings: &FeatureSettings,
        biomes: &[BiomeSettings],
        registry: &BlockRegistry,
    ) -> Result<Option<Self>, WorldGenError> {
        if settings.placements.is_empty() {
            return Ok(None);
        }
        let part = |block: BlockId, rank: u64| Part {
            block,
            rank,
            blocks_sky: is_sky_blocker(registry, block),
        };
        let mut up = 0;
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
                            reach: [c.radius.max(0), c.height.max(0), c.radius.max(0)],
                            offsets: cover_offsets(c.radius, c.height).into_boxed_slice(),
                            steps: FACES.map(|d| step_offsets(c.radius, c.height, d)),
                            skip: c.skip,
                        })
                    })
                    .transpose()?;
                let bounds = k.bounds(&settings.programs);
                // A lifted anchor counts from the sea level over a ground below it.
                let under_sea = settings
                    .placements
                    .iter()
                    .filter(|p| k.lift > 0 && p.kinds.iter().any(|w| w.kind == k.name))
                    .filter_map(|p| p.above_sea.map(|band| -band.min))
                    .fold(0, i32::max);
                up = up.max(bounds.top + k.lift + under_sea);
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
        let placements = settings
            .placements
            .iter()
            .map(|p| {
                let biome = biomes
                    .iter()
                    .position(|b| b.name == p.biome)
                    .and_then(|i| u8::try_from(i).ok())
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
                    biome: Biome(biome),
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
                    total: kinds.iter().map(|&(_, w, _)| w).sum::<u32>().max(1),
                    kinds,
                    density: p.density,
                    dither: p.dither,
                })
            })
            .collect::<Result<Box<[_]>, WorldGenError>>()?;
        Ok(Some(Self {
            kinds,
            placements,
            up,
        }))
    }

    /// The features anchored in chunk column `(cx, cz)` (level one): every candidate tested on
    /// its own column alone, read through `surface`.
    pub(crate) fn anchors(
        &self,
        seed: u64,
        cx: i32,
        cz: i32,
        surface: &impl Surface,
    ) -> Box<[Anchor]> {
        let mut found = Vec::new();
        let (x0, z0) = (cx * CHUNK_SIZE, cz * CHUNK_SIZE);
        for placement in &self.placements {
            let cells = CHUNK_SIZE / placement.cell;
            for (i, j) in (0..cells).flat_map(|j| (0..cells).map(move |i| (i, j))) {
                let (ox, oz) = (x0 + i * placement.cell, z0 + j * placement.cell);
                let cell = hash::column(
                    seed,
                    placement.salt,
                    ox.div_euclid(placement.cell),
                    oz.div_euclid(placement.cell),
                );
                if let Some(anchor) = self.candidate(placement, cell, ox, oz, x0, z0, surface) {
                    found.push(anchor);
                }
            }
        }
        found.into_boxed_slice()
    }

    /// The feature of one grid cell (origin `(ox, oz)`, hash `cell`), if the cell grows one.
    #[expect(
        clippy::too_many_arguments,
        reason = "one cell's inputs, called from one place"
    )]
    fn candidate(
        &self,
        placement: &Placement,
        cell: u64,
        ox: i32,
        oz: i32,
        x0: i32,
        z0: i32,
        surface: &impl Surface,
    ) -> Option<Anchor> {
        // The anchor: `cell / 2 - spread` to `cell / 2 + spread - 1` from the cell's origin, so
        // at least one column from its sides (validated `spread <= cell / 2 - 1`): the four
        // neighbours of the slope test are in the same chunk column.
        let jitter = splitmix(cell);
        let offset = |bits: u64| {
            let base = placement.cell / 2 - placement.spread;
            if placement.spread == 0 {
                placement.cell / 2
            } else {
                base + ((bits & 0xFFFF) % (2 * placement.spread) as u64) as i32
            }
        };
        let (x, z) = (ox + offset(jitter), oz + offset(jitter >> 32));
        // A block column of this chunk column, `None` outside it (never wrapped into a row).
        let local = |x: i32, z: i32| {
            let (lx, lz) = (x - x0, z - z0);
            let inside = |v: i32| (0..CHUNK_SIZE).contains(&v);
            (inside(lx) && inside(lz)).then(|| (lx + CHUNK_SIZE * lz) as usize)
        };
        local(x, z)?;
        // Stage F6: the biome read a hashed offset away from the anchor, so neighbouring
        // biomes' features interleave along their border (the surface keeps it sharp).
        let (bx, bz) = if placement.dither > 0 {
            let bits = splitmix(jitter ^ DITHER_SALT);
            let span = (2 * placement.dither + 1) as u64;
            let shift = |bits: u64| (bits % span) as i32 - placement.dither;
            (x + shift(bits & 0xFFFF), z + shift((bits >> 16) & 0xFFFF))
        } else {
            (x, z)
        };
        if surface.biome(bx, bz) != placement.biome {
            return None;
        }
        let roll = splitmix(jitter);
        let mut chance = placement.chance;
        if let Some(groves) = &placement.groves {
            let n = groves.noise.sample(x, z);
            chance *= ((n - groves.low) / (groves.high - groves.low)).clamp(0.0, 1.0);
        }
        // Stage F6: denser where the anchor's climate suits the placement.
        if let Some(fit) = placement.density {
            let climate = surface.climate(x, z);
            chance *= fit.at(climate.temperature, climate.humidity);
        }
        // Written so a chance that is not a number keeps nothing.
        let kept = unit(roll) < chance;
        if !kept {
            return None;
        }
        let column = surface.column(x, z);
        // Nothing stands in a course: what flows there is exact, cell by cell.
        if column.course {
            return None;
        }
        if placement
            .above_sea
            .is_some_and(|(low, high)| !(low..=high).contains(&(column.height - column.level)))
        {
            return None;
        }
        if !placement
            .ground
            .contains(&surface.surface_block(&column, x, z))
        {
            return None;
        }
        let steep = [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|&(dx, dz)| {
            local(x + dx, z + dz).is_none()
                || (surface.column(x + dx, z + dz).height - column.height).abs()
                    > placement.max_slope
        });
        if steep || surface.breached(x, z) {
            return None;
        }
        let choice = splitmix(roll);
        let kind_index = if placement.kinds.iter().any(|&(_, _, fit)| fit.is_some()) {
            // Stage F6: each weight times its kind's fit at the anchor's climate; nothing
            // grows where every kind's weight fell to 0.
            let climate = surface.climate(x, z);
            let weight = |&(_, weight, fit): &(u16, u32, Option<ClimateFit>)| {
                weight as f32 * fit.map_or(1.0, |fit| fit.at(climate.temperature, climate.humidity))
            };
            let total: f32 = placement.kinds.iter().map(weight).sum();
            // Written so a total that is not a number grows nothing.
            if total.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
                return None;
            }
            let mut left = unit(choice) * total;
            let mut chosen = None;
            for entry in placement.kinds.iter() {
                let w = weight(entry);
                if w > 0.0 {
                    chosen = Some(entry.0);
                    if left < w {
                        break;
                    }
                    left -= w;
                }
            }
            chosen?
        } else {
            let mut left = (choice % u64::from(placement.total)) as u32;
            placement
                .kinds
                .iter()
                .find(|&&(_, weight, _)| {
                    if left < weight {
                        true
                    } else {
                        left -= weight;
                        false
                    }
                })?
                .0
        };
        let kind = self.kinds.get(usize::from(kind_index))?;
        let picks = splitmix(choice ^ kind.salt);
        let class = (picks & 0xFFFF) as usize % kind.classes.len().max(1);
        let programs = kind.classes.get(class)?.len();
        if programs == 0 {
            return None;
        }
        let program = ((picks >> 16) & 0xFFFF) as usize % programs;
        let stands_on = if kind.lift > 0 {
            column.height.max(column.level) + kind.lift
        } else {
            column.height
        };
        Some(Anchor {
            x,
            y: stands_on + 1,
            z,
            kind: kind_index,
            class: u8::try_from(class).ok()?,
            program: u16::try_from(program).ok()?,
            turns: ((picks >> 32) & 3) as u8,
            reach: kind.reach,
            hash: cell,
        })
    }

    /// The decoded program of `anchor`, `None` for one its kind does not have.
    fn program(&self, anchor: &Anchor) -> Option<(&Kind, &[ProgramCell])> {
        let kind = self.kinds.get(usize::from(anchor.kind))?;
        let cells = kind
            .classes
            .get(usize::from(anchor.class))?
            .get(usize::from(anchor.program))?;
        Some((kind, cells))
    }

    /// `anchor`'s program cells in world positions (each after its parent), before any
    /// pruning.
    fn program_cells(&self, anchor: &Anchor) -> Vec<[i32; 3]> {
        self.program(anchor)
            .map(|(_, cells)| {
                cells
                    .iter()
                    .map(|cell| {
                        let at = turned(cell.pos, anchor.turns);
                        [anchor.x + at[0], anchor.y + at[1], anchor.z + at[2]]
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// `anchor`'s raw stem: its program cells and, for a kind that widens, the 2×2 column of
    /// every cell whose unpruned area reaches its `widen` (a superset of every cell it may
    /// draw: what lower features yield to).
    fn raw_stem(&self, anchor: &Anchor) -> Vec<[i32; 3]> {
        let mut raw = self.program_cells(anchor);
        if let Some((kind, cells)) = self.program(anchor)
            && let Some(widen) = kind.widen
        {
            let area = areas(kind, cells, |_| true);
            let wide: Vec<[i32; 3]> = raw
                .iter()
                .zip(&area)
                .filter(|&(_, &a)| a >= widen)
                .flat_map(|(at, _)| FOOTPRINT.map(|d| [at[0] + d[0], at[1], at[2] + d[2]]))
                .collect();
            raw.extend(wide);
        }
        raw
    }

    /// `anchor` drawn: its stem pruned where it would touch or take a cell of a higher feature's
    /// raw stem (`higher(pos)`: the highest priority among the other features' raw stem cells
    /// at `pos`), every pruned cell's descendants with it, then thickened by the pipe model.
    fn shape(
        &self,
        anchor: &Anchor,
        raw: &[[i32; 3]],
        higher: impl Fn([i32; 3]) -> Option<(u64, i32, i32)>,
    ) -> Option<Shape> {
        let (kind, cells) = self.program(anchor)?;
        let own = anchor.priority();
        let conflicts = |at: [i32; 3]| {
            std::iter::once([0, 0, 0]).chain(NEIGHBOURS).any(|d| {
                higher([at[0] + d[0], at[1] + d[1], at[2] + d[2]]).is_some_and(|p| p > own)
            })
        };
        let parent = |i: usize| cells.get(i).and_then(|cell| cell.parent).map(usize::from);
        let mut keep = vec![false; cells.len()];
        for (i, &at) in raw.iter().enumerate() {
            let parent_kept = parent(i).is_none_or(|p| keep.get(p).copied().unwrap_or(false));
            if let Some(slot) = keep.get_mut(i) {
                *slot = parent_kept && !conflicts(at);
            }
        }
        let area = areas(kind, cells, |i| keep.get(i).copied().unwrap_or(false));
        let mut radius = vec![0_u8; cells.len()];
        let mut stem = Vec::new();
        let mut top = i32::MIN;
        let cover_height = kind.cover.as_ref().map_or(0, |cover| {
            cover.offsets.iter().map(|(o, _)| o[1]).max().unwrap_or(0)
        });
        for (i, &at) in raw.iter().enumerate() {
            if !keep.get(i).copied().unwrap_or(false) {
                continue;
            }
            let mut r = ceil_sqrt(area.get(i).copied().unwrap_or(1)).clamp(1, 8) as u8;
            if let Some(p) = parent(i) {
                let from = raw.get(p).copied().unwrap_or(at);
                if from[1] == at[1] {
                    r = r.min(kind.limb_radius);
                }
                r = r.min(radius.get(p).copied().unwrap_or(8));
            }
            // A thick stem: the 2×2 column it starts, when none of it touches a higher
            // feature (else the cell stays one wide).
            let wide = kind.widen.is_some_and(|widen| {
                area.get(i).is_some_and(|&a| a >= widen)
                    && FOOTPRINT
                        .iter()
                        .all(|d| !conflicts([at[0] + d[0], at[1], at[2] + d[2]]))
            });
            if wide {
                r = 8;
                for d in FOOTPRINT {
                    stem.push(([at[0] + d[0], at[1], at[2] + d[2]], 8));
                }
            }
            if let Some(slot) = radius.get_mut(i) {
                *slot = r;
            }
            stem.push((at, r));
            top = top.max(at[1] + cover_height);
        }
        Some(Shape {
            anchor: *anchor,
            stem: stem.into_boxed_slice(),
            top,
            bottom: anchor.y + kind.bottom - cover_height,
            rooted: kind.lift > 0,
        })
    }

    /// Calls `f(x, y, z, key, blocks_sky, block)` for every cell of `shape`: its stem, then
    /// its cover. The one definition of a feature's cells: the chunk fill and the tops both
    /// read it.
    fn cells(
        &self,
        shape: &Shape,
        within: Within,
        mut f: impl FnMut(i32, i32, i32, u64, bool, BlockId),
    ) {
        let Some(kind) = self.kinds.get(usize::from(shape.anchor.kind)) else {
            return;
        };
        for &(at, r) in shape.stem.iter() {
            if !within.holds(at, [0; 3]) {
                continue;
            }
            let Some(part) = kind.stem.get(usize::from(r.saturating_sub(1))) else {
                continue;
            };
            f(
                at[0],
                at[1],
                at[2],
                key(*part, shape.anchor.hash),
                part.blocks_sky,
                part.block,
            );
        }
        let Some(cover) = &kind.cover else {
            return;
        };
        let cover_key = key(cover.part, shape.anchor.hash);
        // The last stem cell with a cover: when it is a face neighbour of the next one, the
        // next stamps only what its disc adds (`Cover::steps`). Exact whatever the order: the
        // cells written are a union, a rim cell's draw is the cell's own, and a neighbour whose
        // disc misses the box only leaves out cells outside it.
        let mut previous: Option<[i32; 3]> = None;
        for &(at, r) in shape.stem.iter() {
            // Roots are bare.
            if r > cover.around || at[1] < shape.anchor.y {
                continue;
            }
            let offsets = previous
                .and_then(|p| {
                    let d = [at[0] - p[0], at[1] - p[1], at[2] - p[2]];
                    FACES.iter().position(|&face| face == d)
                })
                .and_then(|face| cover.steps.get(face))
                .unwrap_or(&cover.offsets);
            previous = Some(at);
            // A stem cell whose disc cannot reach the box stamps nothing there.
            if !within.holds(at, cover.reach) {
                continue;
            }
            for &(offset, rim) in offsets.iter() {
                let (x, y, z) = (at[0] + offset[0], at[1] + offset[1], at[2] + offset[2]);
                if !within.holds([x, y, z], [0; 3]) {
                    continue;
                }
                if rim && cover.skip > 0.0 {
                    // By the cell, so stamps of two stem cells agree on it.
                    let cell = (x as u32 as u64) | (z as u32 as u64) << 32;
                    let mixed = splitmix(
                        shape.anchor.hash ^ kind.salt ^ cell ^ (y as u32 as u64).rotate_left(17),
                    );
                    if unit(mixed) < cover.skip {
                        continue;
                    }
                }
                f(x, y, z, cover_key, cover.part.blocks_sky, cover.part.block);
            }
        }
    }

    /// [`Self::cells`] the plain way (tests: the oracle's reference): every stem cell, then
    /// every offset of every covered stem cell's disc, nothing clipped, nothing left out.
    #[cfg(test)]
    fn cells_reference(&self, shape: &Shape, mut f: impl FnMut(i32, i32, i32, u64, BlockId)) {
        let Some(kind) = self.kinds.get(usize::from(shape.anchor.kind)) else {
            return;
        };
        for &(at, r) in shape.stem.iter() {
            if let Some(part) = kind.stem.get(usize::from(r.saturating_sub(1))) {
                f(
                    at[0],
                    at[1],
                    at[2],
                    key(*part, shape.anchor.hash),
                    part.block,
                );
            }
        }
        let Some(cover) = &kind.cover else {
            return;
        };
        for &(at, r) in shape.stem.iter() {
            // Roots are bare.
            if r > cover.around || at[1] < shape.anchor.y {
                continue;
            }
            for &(offset, rim) in cover.offsets.iter() {
                let (x, y, z) = (at[0] + offset[0], at[1] + offset[1], at[2] + offset[2]);
                let cell = (x as u32 as u64) | (z as u32 as u64) << 32;
                let mixed = splitmix(
                    shape.anchor.hash ^ kind.salt ^ cell ^ (y as u32 as u64).rotate_left(17),
                );
                if rim && cover.skip > 0.0 && unit(mixed) < cover.skip {
                    continue;
                }
                f(
                    x,
                    y,
                    z,
                    key(cover.part, shape.anchor.hash),
                    cover.part.block,
                );
            }
        }
    }

    /// The features reaching chunk column `(cx, cz)`, drawn from the anchors of the 3×3 chunk
    /// columns around it (`anchors_of(cx, cz)`), and the tops of its block columns over
    /// `columns` (level two).
    pub(crate) fn view(
        &self,
        cx: i32,
        cz: i32,
        columns: &ColumnData,
        anchors_of: impl Fn(i32, i32) -> std::sync::Arc<Box<[Anchor]>>,
    ) -> FeatureView {
        let (x0, z0) = (cx * CHUNK_SIZE, cz * CHUNK_SIZE);
        let mut all: Vec<Anchor> = (-1..=1)
            .flat_map(|dz| (-1..=1).map(move |dx| (dx, dz)))
            .flat_map(|(dx, dz)| {
                anchors_of(cx + dx, cz + dz)
                    .iter()
                    .copied()
                    .collect::<Vec<_>>()
            })
            .collect();
        all.sort_unstable_by_key(|anchor| (anchor.priority(), anchor.kind));
        let raws: Vec<Vec<[i32; 3]>> = all.iter().map(|anchor| self.raw_stem(anchor)).collect();
        // Per cell of a raw stem, the two highest priorities taking it and the first's feature.
        type Owners = ((u64, i32, i32), usize, Option<(u64, i32, i32)>);
        // Looked up, never iterated (the crate's rule): a hash map's order never shows.
        let mut owners: HashMap<[i32; 3], Owners> =
            HashMap::with_capacity(raws.iter().map(Vec::len).sum());
        for (index, (anchor, raw)) in all.iter().zip(&raws).enumerate() {
            let p = anchor.priority();
            for &at in raw {
                owners
                    .entry(at)
                    .and_modify(|(best, who, second)| {
                        if *who == index {
                            return;
                        }
                        if p > *best {
                            *second = Some(*best);
                            (*best, *who) = (p, index);
                        } else if second.is_none_or(|s| p > s) {
                            *second = Some(p);
                        }
                    })
                    .or_insert((p, index, None));
            }
        }
        let mut shapes: Vec<Shape> = Vec::new();
        for (index, anchor) in all.iter().enumerate() {
            if !anchor.meets(x0, z0) {
                continue;
            }
            let higher = |at: [i32; 3]| {
                owners.get(&at).and_then(
                    |&(best, who, second)| {
                        if who == index { second } else { Some(best) }
                    },
                )
            };
            if let Some(shape) = self.shape(anchor, &self.program_cells(anchor), higher) {
                shapes.push(shape);
            }
        }
        // Every cell above its column's terrain top: there the terrain is air, so the cell's
        // winner (largest key) is what the chunk holds.
        let mut above = Vec::new();
        for shape in &shapes {
            self.cells(
                shape,
                Within::column(x0, z0),
                |x, y, z, key, blocks_sky, _| {
                    let (lx, lz) = (x - x0, z - z0);
                    if !(0..CHUNK_SIZE).contains(&lx) || !(0..CHUNK_SIZE).contains(&lz) {
                        return;
                    }
                    let i = (lx + CHUNK_SIZE * lz) as usize;
                    let free = |c: &Column| y > c.height && (!c.course || y > c.level);
                    if columns.columns.get(i).is_some_and(free) {
                        above.push((i, y, key, blocks_sky));
                    }
                },
            );
        }
        // Per cell, the winner first.
        above.sort_unstable_by(|a, b| (a.0, a.1, b.2).cmp(&(b.0, b.1, a.2)));
        above.dedup_by_key(|&mut (i, y, ..)| (i, y));
        let mut tops: Box<[i32]> = columns.columns.iter().map(|c| c.height).collect();
        let mut sky_tops = tops.clone();
        for &(i, y, _, blocks_sky) in &above {
            if let Some(top) = tops.get_mut(i) {
                *top = (*top).max(y);
            }
            if blocks_sky && let Some(top) = sky_tops.get_mut(i) {
                *top = (*top).max(y);
            }
        }
        // The terrain's highest is a course's fluid at times.
        let highest = tops.iter().copied().fold(columns.highest, i32::max);
        let lowest = shapes
            .iter()
            .map(|shape| shape.bottom)
            .min()
            .unwrap_or(i32::MAX);
        FeatureView {
            shapes: shapes.into_boxed_slice(),
            ground: columns.columns.iter().map(|c| c.height).collect(),
            filled: columns
                .columns
                .iter()
                .map(|c| if c.course { c.level } else { i32::MIN })
                .collect(),
            tops,
            sky_tops,
            lowest,
            highest,
        }
    }

    /// Writes the features of `view` into one chunk's terrain, `blocks` (indexed like
    /// `LocalPos::index`, from block `(x0, y_min, z0)`): each cell of terrain air takes the
    /// candidate of largest key.
    pub(crate) fn paste(
        &self,
        view: &FeatureView,
        x0: i32,
        y_min: i32,
        z0: i32,
        blocks: &mut [BlockId],
    ) {
        let y_max = y_min + CHUNK_SIZE - 1;
        if view.highest < y_min || view.lowest > y_max {
            return;
        }
        // 0: terrain (or nothing yet); a feature's key otherwise.
        let mut keys = vec![0_u64; blocks.len()];
        for shape in view.shapes.iter() {
            if shape.bottom > y_max || shape.top < y_min {
                continue;
            }
            self.cells(
                shape,
                Within::chunk(x0, y_min, z0),
                |x, y, z, key, _, block| {
                    let (lx, ly, lz) = (x - x0, y - y_min, z - z0);
                    let inside = |v: i32| (0..CHUNK_SIZE).contains(&v);
                    if !(inside(lx) && inside(ly) && inside(lz)) {
                        return;
                    }
                    let i = (lx + CHUNK_SIZE * lz + CHUNK_SIZE * CHUNK_SIZE * ly) as usize;
                    // A root ends on the ground: the cells under it are another place's air.
                    let ground = view.ground.get(i % COLUMNS);
                    if shape.rooted && ground.is_none_or(|&ground| y <= ground) {
                        return;
                    }
                    if view
                        .filled
                        .get(i % COLUMNS)
                        .is_none_or(|&filled| y <= filled)
                    {
                        return;
                    }
                    let (Some(cell), Some(owner)) = (blocks.get_mut(i), keys.get_mut(i)) else {
                        return;
                    };
                    if (*owner != 0 || *cell == BlockId::AIR) && key > *owner {
                        *owner = key;
                        *cell = block;
                    }
                },
            );
        }
    }
}

/// The six face directions, in `Cover::steps`' order.
const FACES: [[i32; 3]; 6] = [
    [1, 0, 0],
    [-1, 0, 0],
    [0, 1, 0],
    [0, -1, 0],
    [0, 0, 1],
    [0, 0, -1],
];

/// The offsets (with their rim flag) a stem cell's cover stamps when the stem cell at `-d`
/// from it stamps its own: an offset its neighbour writes inside its disc's interior is left
/// out, and so is a rim offset on its neighbour's rim (the same cell, the same draw); an
/// interior offset on its neighbour's rim stays (the neighbour may have skipped it).
fn step_offsets(radius: i32, height: i32, d: [i32; 3]) -> Box<[([i32; 3], bool)]> {
    let all = cover_offsets(radius, height);
    let theirs: BTreeMap<[i32; 3], bool> = all.iter().copied().collect();
    all.iter()
        .copied()
        .filter(
            |&(o, rim)| match theirs.get(&[o[0] + d[0], o[1] + d[1], o[2] + d[2]]) {
                None => true,
                Some(&their_rim) => their_rim && !rim,
            },
        )
        .collect()
}

/// The box [`Features::cells`] emits into (inclusive): only what lands there is drawn, so a
/// feature mostly outside a chunk costs little there.
#[derive(Clone, Copy)]
struct Within {
    min: [i32; 3],
    max: [i32; 3],
}

impl Within {
    /// Everywhere.
    #[cfg(test)]
    const ALL: Self = Self {
        min: [i32::MIN; 3],
        max: [i32::MAX; 3],
    };

    /// The block columns of the chunk column at `(x0, z0)`, every height.
    const fn column(x0: i32, z0: i32) -> Self {
        Self {
            min: [x0, i32::MIN, z0],
            max: [x0 + CHUNK_SIZE - 1, i32::MAX, z0 + CHUNK_SIZE - 1],
        }
    }

    /// The chunk whose lowest corner is `(x0, y0, z0)`.
    const fn chunk(x0: i32, y0: i32, z0: i32) -> Self {
        Self {
            min: [x0, y0, z0],
            max: [
                x0 + CHUNK_SIZE - 1,
                y0 + CHUNK_SIZE - 1,
                z0 + CHUNK_SIZE - 1,
            ],
        }
    }

    /// Whether `at`, grown by `reach` on each axis, meets the box.
    fn holds(&self, at: [i32; 3], reach: [i32; 3]) -> bool {
        (0..3).all(|axis| {
            at[axis].saturating_add(reach[axis]) >= self.min[axis]
                && at[axis].saturating_sub(reach[axis]) <= self.max[axis]
        })
    }
}

/// The cells a thick stem cell adds: east, south and south-east of it (world axes).
const FOOTPRINT: [[i32; 3]; 3] = [[1, 0, 0], [0, 0, 1], [1, 0, 1]];

/// The pipe model's area of every cell of `cells` that `kept` keeps (bottom-up: a cell's
/// area is its kind's taper plus its kept children's; children come after their parents);
/// 0 for the others.
fn areas(kind: &Kind, cells: &[ProgramCell], kept: impl Fn(usize) -> bool) -> Vec<u64> {
    let mut area = vec![0_u64; cells.len()];
    for i in (0..cells.len()).rev() {
        if !kept(i) {
            continue;
        }
        let own = area.get(i).copied().unwrap_or(0) + kind.taper;
        if let Some(slot) = area.get_mut(i) {
            *slot = own;
        }
        if let Some(p) = cells.get(i).and_then(|cell| cell.parent).map(usize::from)
            && let Some(slot) = area.get_mut(p)
        {
            *slot += own;
        }
    }
    area
}

/// The six face neighbours of a cell.
const NEIGHBOURS: [[i32; 3]; 6] = [
    [-1, 0, 0],
    [1, 0, 0],
    [0, -1, 0],
    [0, 1, 0],
    [0, 0, -1],
    [0, 0, 1],
];
/// The features reaching one chunk column and its block columns' tops (level two).
pub(crate) struct FeatureView {
    /// The features whose box meets the chunk column, drawn (pruned and thickened), in
    /// priority order: the order never changes a chunk (the merge is a maximum), but a fixed
    /// one keeps every walk reproducible.
    pub(crate) shapes: Box<[Shape]>,
    /// Per block column (`x + 32 z`): the terrain top, which roots stop at.
    pub(crate) ground: Box<[i32]>,
    /// Per block column: the highest cell a course fills, `i32::MIN` outside any. No feature is
    /// written there or lower.
    pub(crate) filled: Box<[i32]>,
    /// Per block column (`x + 32 z`): the highest generated block, terrain or feature.
    pub(crate) tops: Box<[i32]>,
    /// Per block column: the highest generated sky blocker (the terrain top or a stem cell of
    /// radius 8).
    pub(crate) sky_tops: Box<[i32]>,
    /// The lowest cell its features may take (`i32::MAX` for none).
    pub(crate) lowest: i32,
    /// The highest of `tops`.
    pub(crate) highest: i32,
}
const _: () = assert!(COLUMNS == (CHUNK_SIZE * CHUNK_SIZE) as usize);

fn splitmix(x: u64) -> u64 {
    hash::splitmix64(x)
}

#[cfg(test)]
mod tests;

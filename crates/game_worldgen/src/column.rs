//! Per-column terrain: the pack's fields → climate, surface height and density shape, then the 3D
//! density lattice and the actual top solid block, plus the biome. Computed once per 32×32
//! chunk column (`ColumnData`) and shared by `Arc` between its 32 vertical chunks through a
//! bounded cache.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use game_content::worldgen::{FieldGraph, WorldgenSettings};
use game_voxel::CHUNK_SIZE;

use crate::biome::{Biome, Biomes};
use crate::climate::Climate;
use crate::courses::{CourseLand, DRY, Local, MARGIN, Settled, Spread, Wet, dry_land, settle};
use crate::density::{DensityNoise, Lattice, LatticeColumn, Shape};
use crate::fields::{FluidNear, Program};
use crate::places::Places;
use crate::sea::Beside;
use crate::surface::{SurfaceRules, rise};

/// Block columns in a chunk column.
pub(crate) const COLUMNS: usize = (CHUNK_SIZE * CHUNK_SIZE) as usize;

/// Default number of chunk columns each cache of a generator keeps. One weighs about 80 KiB in
/// all of them together: 36 of columns and shapes, about 4 of lattice, 40 of what is derived from
/// them (seals, neighbours, tops, the features' view), plus the features' own cells where some
/// stand. So about 80 MiB, and the server has two generators, chunks and far view. Its
/// configuration may change it ([`crate::WorldGenerator::with_column_cache`]).
// ponytail: default is a guess; ADR 0015 leaves the size to be measured with the streaming
// radius.
pub const DEFAULT_COLUMN_CACHE: usize = 1024;

/// Generated data of one block column.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Column {
    /// y of the top solid block, after the 3D density (overhangs included).
    pub height: i32,
    pub biome: Biome,
    pub climate: Climate,
    /// The surface rule covering it, in the order the rules are asked
    /// (`game_content::worldgen::surface_order`); `None` for its biome's or the shore's blocks.
    pub rule: Option<u8>,
    /// The highest cell fluid may fill in it: its course's, else the sea level. Its shore, its
    /// features and its caves count from it, with or without fluid there.
    pub level: i32,
    /// Whether a course runs over it.
    pub course: bool,
}

/// What a block column's 2D noises say, without its 3D density ([`WorldGenerator::estimate`]):
/// enough to survey climate and biomes over wide areas cheaply.
///
/// [`WorldGenerator::estimate`]: crate::WorldGenerator::estimate
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ColumnEstimate {
    pub climate: Climate,
    /// The biome [`Column::biome`] gives: it reads the climate and the 2D surface.
    pub biome: Biome,
    /// The W2 surface: [`Column::height`] lies within the density's band around it.
    pub surface: i32,
    /// [`Column::level`].
    pub level: i32,
    /// [`Column::course`].
    pub course: bool,
    /// Where the course over it stands, whether it holds a fluid there or not.
    pub course_level: Option<i32>,
}

/// The block columns of one chunk column, with their bounds for the early exits.
pub(crate) struct ColumnData {
    /// `COLUMNS` entries, indexed like `LocalPos::index` in the y = 0 layer (x + 32 z).
    pub(crate) columns: Box<[Column]>,
    /// Density shape of each column, same indexing.
    pub(crate) shapes: Box<[Shape]>,
    /// Noise lattice covering every column's density band.
    pub(crate) lattice: Lattice,
    /// Every column is solid at and below this y (lowest air block of any column - 1).
    pub(crate) solid_up_to: i32,
    /// Highest top solid block, or fluid of a course: everything above is air.
    pub(crate) highest: i32,
    /// No [`Column::level`] of its columns, nor of those just beside it, is higher.
    pub(crate) level: i32,
    /// What the courses fill of each column; `None` where none comes near.
    pub(crate) courses: Option<Box<[Option<Wet>]>>,
}

impl ColumnData {
    /// What block column `i` is to those beside it: `None` past the last.
    pub(crate) fn beside(&self, i: usize) -> Option<Beside> {
        Some(Beside {
            open: self.shapes.get(i)?.band_bottom(),
            level: self.columns.get(i)?.level,
        })
    }

    /// Solid or air at block `(x, y, z)` of this chunk column; `i` is the column's index.
    /// One block at a time: generation interpolates whole columns (`Lattice::column`).
    #[cfg(test)]
    pub(crate) fn is_solid(&self, i: usize, x: i32, y: i32, z: i32) -> bool {
        self.shapes[i].is_solid(y, || self.lattice.sample(x, y, z))
    }
}

/// Which output of [`ColumnSampler::land`] is the height, and which the amplitude.
const HEIGHT: usize = 3;
const AMPLITUDE: usize = 4;
/// Side of the square of columns whose courses decide a chunk column's (`courses::settle`).
const WINDOW: usize = ROW + 2 * MARGIN;

/// The land's heights just outside a chunk column, side by side with its own.
struct Margin {
    west: [f32; ROW],
    east: [f32; ROW],
    north: [f32; ROW],
    south: [f32; ROW],
}

impl Margin {
    /// West, east, north and south of the column `(lx, lz)` of the chunk column whose own
    /// heights are `inside` (x + 32 z).
    fn beside(&self, inside: &[f32], lx: usize, lz: usize) -> [f32; 4] {
        let at = |x: usize, z: usize| inside[x + ROW * z];
        [
            if lx == 0 {
                self.west[lz]
            } else {
                at(lx - 1, lz)
            },
            if lx + 1 == ROW {
                self.east[lz]
            } else {
                at(lx + 1, lz)
            },
            if lz == 0 {
                self.north[lx]
            } else {
                at(lx, lz - 1)
            },
            if lz + 1 == ROW {
                self.south[lx]
            } else {
                at(lx, lz + 1)
            },
        ]
    }
}

/// Block columns along a chunk's side: the batch a chunk column's fields are read in.
const ROW: usize = CHUNK_SIZE as usize;

/// Pure function of the seed and settings: block column → `Column`.
pub(crate) struct ColumnSampler {
    /// Temperature, humidity, erosion, then the shape's height and amplitude; the field of each place for branches.
    land: Program<5>,
    /// The first three alone, bit for bit those of `land`, with the same branches.
    climate: Program<3>,
    /// The shape's height alone, bit for bit that of `land`.
    height: Program<1>,
    rules: SurfaceRules,
    density: DensityNoise,
    biomes: Biomes,
    places: Places,
    sea_level: i32,
    courses: Option<Arc<CourseLand>>,
    /// What the fields read of the fluid without courses.
    dry: [f32; 4],
    /// What lies in the courses; `None` for dry beds.
    held: Option<Held>,
}

/// What the courses hold, as far as their columns need to know.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Held {
    /// How their fluid spreads.
    pub(crate) spread: Spread,
    /// The level of a sea of that same fluid: at it or under, nothing holds a course's sides,
    /// fluid beside fluid needs no bank.
    pub(crate) sea: Option<i32>,
    /// The level of a sea of another fluid: at it or under, a course holds nothing of its own. It
    /// ends one column before, against a bank, and the two never touch.
    pub(crate) foreign_sea: Option<i32>,
}

impl Held {
    /// Whether a course at `level` holds its fluid there.
    fn fills(&self, level: i32) -> bool {
        self.foreign_sea.is_none_or(|sea| level > sea)
    }
}

/// The climate and density shape `land`'s outputs give.
fn shaped([temperature, humidity, erosion, height, amplitude]: [f32; 5]) -> (Climate, Shape) {
    (
        Climate::new([temperature, humidity, erosion]),
        // Within the slot's range, so the cast is lossless. `floor` is exact.
        Shape::new(height.floor() as i32, amplitude),
    )
}

/// The climate of each column of a program whose first outputs are its three axes.
fn climates<const N: usize, const OUT: usize>(outputs: &[[f32; N]; OUT]) -> [Climate; N] {
    std::array::from_fn(|i| Climate::new(std::array::from_fn(|axis| outputs[axis][i])))
}

impl ColumnSampler {
    /// `graph` is the settings' own ([`WorldgenSettings::field_graph`]); `held` what
    /// its courses hold, `None` for dry beds.
    pub(crate) fn new(
        seed: u64,
        settings: &WorldgenSettings,
        graph: &FieldGraph,
        held: Option<Held>,
    ) -> Self {
        let slots = graph.slots();
        let overhang = &settings.shape.overhang;
        let climate = [slots.temperature, slots.humidity, slots.erosion];
        let [t, h, e] = climate;
        let (places, masks) = Places::new(settings, graph);
        Self {
            land: Program::branching(
                seed,
                graph,
                [t, h, e, slots.land_height, slots.land_amplitude],
                &masks,
            ),
            climate: Program::branching(seed, graph, climate, &masks),
            height: Program::new(seed, graph, [slots.land_height]),
            rules: SurfaceRules::new(seed, settings, graph),
            density: DensityNoise::new(seed, &overhang.noise, overhang.y_scale),
            biomes: Biomes::new(&settings.biomes, settings.sea.is_some()),
            places,
            sea_level: settings.sea_level,
            courses: CourseLand::new(seed, settings, graph).map(Arc::new),
            dry: dry_land(settings),
            held,
        }
    }

    /// The courses, `None` without any in the settings.
    pub(crate) fn courses(&self) -> Option<&Arc<CourseLand>> {
        self.courses.as_ref()
    }

    /// Reads the courses `courses` found, those of the same seed and settings.
    pub(crate) fn share_courses(&mut self, courses: Arc<CourseLand>) {
        self.courses = Some(courses);
    }

    /// What `program` is worth in the block columns `(xs[i], zs[i])`, by the fluid near them where it
    /// asks for it.
    fn read<const OUT: usize, const N: usize>(
        &self,
        program: &Program<OUT>,
        xs: &[i32; N],
        zs: &[i32; N],
    ) -> [[f32; N]; OUT] {
        program.run_near(xs, zs, &|| self.near(xs, zs))
    }

    /// What fluid is near the block columns `(xs[i], zs[i])`, as the fields read it.
    fn near<const N: usize>(&self, xs: &[i32; N], zs: &[i32; N]) -> FluidNear<N> {
        let near: [[f32; 4]; N] = std::array::from_fn(|i| match &self.courses {
            Some(courses) => courses.near(xs[i], zs[i]),
            None => self.dry,
        });
        std::array::from_fn(|value| near.map(|own| own[value]))
    }

    /// The outputs of `land` in one block column.
    fn land_at(&self, x: i32, z: i32) -> [f32; 5] {
        self.read(&self.land, &[x], &[z]).map(|[value]| value)
    }

    /// [`Self::read`] of one value in one block column.
    fn value(&self, program: &Program<1>, x: i32, z: i32) -> f32 {
        let [[value]] = self.read(program, &[x], &[z]);
        value
    }

    /// The courses that shape the columns of chunk column `(cx, cz)` or decide what fills them.
    /// Where there are some, no column stands alone: [`Self::chunk_column`] gives them all.
    pub(crate) fn courses_near(&self, cx: i32, cz: i32) -> Option<Local<'_>> {
        let margin = MARGIN as i32;
        let (x0, z0) = (cx * CHUNK_SIZE, cz * CHUNK_SIZE);
        self.courses.as_ref()?.around(
            (x0 - margin, z0 - margin),
            (x0 + CHUNK_SIZE - 1 + margin, z0 + CHUNK_SIZE - 1 + margin),
            0.0,
        )
    }

    /// Whether [`Self::courses_near`] may give some, without looking at any: never a wrong no.
    pub(crate) fn may_meet_course(&self, cx: i32, cz: i32) -> bool {
        let margin = MARGIN as i32;
        let (x0, z0) = (cx * CHUNK_SIZE, cz * CHUNK_SIZE);
        self.courses.as_ref().is_some_and(|courses| {
            courses.may_reach(
                (x0 - margin, z0 - margin),
                (x0 + CHUNK_SIZE - 1 + margin, z0 + CHUNK_SIZE - 1 + margin),
            )
        })
    }

    /// Climate and density shape of the block column `(x, z)` (no 3D noise yet), where no course
    /// comes near ([`Self::courses_near`]).
    pub(crate) fn sample(&self, x: i32, z: i32) -> (Climate, Shape) {
        shaped(self.land_at(x, z))
    }

    /// The block column `(x, z)`, where no course comes near, exactly as [`Self::chunk_column`]
    /// gives it (its real top after the density, biome and climate), without its chunk column's
    /// lattice: its own four node columns over its own band (`Lattice::column_alone`,
    /// bit-identical). What a feature's anchor tests read in a neighbouring chunk column.
    pub(crate) fn exact_column(&self, x: i32, z: i32) -> Column {
        let (land, [region]) = self.placed(&self.land, &[x], &[z]);
        let (climate, shape) = shaped(land.map(|[value]| value));
        let height = self.top_alone(x, z, &shape);
        self.covered(
            (x, z),
            height,
            self.biome_of(region, &climate, shape.surface, None),
            climate,
            None,
            None,
        )
    }

    /// The height of [`Self::exact_column`], without asking what covers it.
    pub(crate) fn exact_height(&self, x: i32, z: i32) -> i32 {
        let (_, shape) = self.sample(x, z);
        self.top_alone(x, z, &shape)
    }

    /// The top solid block of the block column `(x, z)`, whose density shape is `shape`.
    fn top_alone(&self, x: i32, z: i32, shape: &Shape) -> i32 {
        let mut noise = LatticeColumn::default();
        Lattice::column_alone(
            &self.density,
            x,
            z,
            shape.band_bottom(),
            shape.band_top(),
            &mut noise,
        );
        top_block(shape, |y| noise.sample(y))
    }

    /// The climate and the top solid block of any block column `(x, z)`, in a course too, without
    /// its chunk column. Only the rocks and banks that hold a course's fluid are left out.
    pub(crate) fn climate_and_top(&self, x: i32, z: i32) -> (Climate, i32) {
        let mut own = self.land_at(x, z);
        if let Some(local) = NearestCourses::new(self, 0.0).around(x, z) {
            let carved = local.land(x, z, own[HEIGHT], 0.0);
            own[HEIGHT] = carved.height;
            own[AMPLITUDE] *= carved.relief;
        }
        let (climate, shape) = shaped(own);
        (climate, self.top_alone(x, z, &shape))
    }

    /// The column `(x, z)` of a known top, with the surface rule covering it. `courses`: those that
    /// may shape the land just beside it. `filled`: the level of the course shown over it, maybe
    /// wider than it is (its bed is then as wide); `None` outside every course.
    pub(crate) fn covered(
        &self,
        (x, z): (i32, i32),
        height: i32,
        biome: Biome,
        climate: Climate,
        courses: Option<&Local<'_>>,
        filled: Option<i32>,
    ) -> Column {
        let edge = courses.map_or(f32::INFINITY, |courses| courses.edge(x, z));
        // Just inside: at the very edge, the rule of its banks covers it as well as that of its bed.
        let edge = if filled.is_some() {
            edge.min(-f32::EPSILON)
        } else {
            edge
        };
        let value = |field: &Program<1>| self.value(field, x, z);
        let rule = self.rules.pick(value, height, edge, biome, || {
            // Saturating: the fields read any column, far outside the world too.
            let xs = [x.saturating_sub(1), x.saturating_add(1), x, x];
            let zs = [z, z, z.saturating_sub(1), z.saturating_add(1)];
            let [mut beside] = self.read(&self.height, &xs, &zs);
            carve(courses, &xs, &zs, &mut beside);
            rise(beside)
        });
        Column {
            height,
            biome,
            climate,
            rule,
            level: filled.unwrap_or(self.sea_level),
            course: filled.is_some(),
        }
    }

    /// The lowest cell of the block column `(x, z)` that may be terrain air, and its
    /// [`Column::level`], where no course comes near.
    pub(crate) fn beside(&self, x: i32, z: i32) -> Beside {
        Beside {
            open: self.sample(x, z).1.band_bottom(),
            level: self.sea_level,
        }
    }

    /// The land's biome in the climate of the block column `(x, z)`: neither its height nor its
    /// detail noise. What every feature candidate of the land asks first, most of them going no
    /// further. Under the sea the column's own may be another ([`Self::biome_of`]).
    pub(crate) fn land_biome(&self, x: i32, z: i32) -> Biome {
        let (_, [region]) = self.placed(&self.climate, &[x], &[z]);
        region
    }

    /// Which biomes [`Self::land_biome`] may give, by index, from `from` to `to`: never one too few, for the price of a
    /// few columns. What no climate of the square leaves room for is asked of none of its columns.
    pub(crate) fn land_biomes_in(&self, from: (i32, i32), to: (i32, i32)) -> Box<[bool]> {
        let mut may_be = self.biomes.within(self.climate.between(from, to));
        let regions = may_be.clone();
        for (region, _) in (0..).zip(&regions).filter(|&(_, &may_be)| may_be) {
            for place in self.places.within(Biome(region)) {
                if let Some(may_be) = may_be.get_mut(usize::from(place.0)) {
                    *may_be = true;
                }
            }
        }
        may_be
    }

    /// Whether [`Self::land_biome`] is one of `biomes`, by biome index. The fields of the places cost more than the
    /// climate: they are read only where the region leaves the answer open, and most candidates are not for it.
    pub(crate) fn land_is_of(&self, x: i32, z: i32, biomes: &[bool]) -> bool {
        let is_one = |biome: Biome| biomes.get(usize::from(biome.0)) == Some(&true);
        let (xs, zs) = ([x], [z]);
        let near = || self.near(&xs, &zs);
        self.climate.run_asking(&xs, &zs, &near, |axes, mask| {
            let mut biome = climates(axes).map(|climate| self.biomes.of_land(climate.axes()));
            let [region] = biome;
            if !is_one(region) && !self.places.within(region).any(is_one) {
                return false;
            }
            self.places.take_over(&mut biome, mask);
            biome.into_iter().all(is_one)
        })
    }

    /// The outputs of `program` in each of the block columns `(xs[i], zs[i])`, and the land's biome there: what their
    /// climate chooses, or the place that takes it over. `program` is [`Self::land`] or [`Self::climate`].
    fn placed<const OUT: usize, const N: usize>(
        &self,
        program: &Program<OUT>,
        xs: &[i32; N],
        zs: &[i32; N],
    ) -> ([[f32; N]; OUT], [Biome; N]) {
        program.run_asking(xs, zs, &|| self.near(xs, zs), |outputs, mask| {
            let climates = climates(outputs);
            let mut biomes = climates.map(|climate| self.biomes.of_land(climate.axes()));
            self.places.take_over(&mut biomes, mask);
            (*outputs, biomes)
        })
    }

    /// The biome of a column of that climate, `land` on the land, whose ground the 2D noises, courses
    /// included, put at `surface`. `course`: where a course over it stands; what it fills keeps the
    /// land's.
    fn biome_of(&self, land: Biome, climate: &Climate, surface: i32, course: Option<i32>) -> Biome {
        let depth = match self.filled(course) {
            Some(_) => 0,
            None => self.sea_level - surface,
        };
        self.biomes.at(land, climate.axes(), depth)
    }

    /// The level of a course that stands at `level`, if it holds fluid there.
    fn filled(&self, level: Option<i32>) -> Option<i32> {
        let held = self.held?;
        level.filter(|&level| held.fills(level))
    }

    /// The climate of the block column `(x, z)` alone.
    pub(crate) fn climate(&self, x: i32, z: i32) -> Climate {
        Climate::new(self.climate.at(x, z))
    }

    /// The climate, biome and W2 surface (the 2D height, before the 3D density moves it by at
    /// most its band) of the block column `(x, z)`: 2D noises only, no lattice.
    pub(crate) fn estimate(&self, x: i32, z: i32) -> ColumnEstimate {
        self.estimate_shown(x, z, 0.0)
    }

    /// [`Self::estimates`] of one block column.
    pub(crate) fn estimate_shown(&self, x: i32, z: i32, shown: f32) -> ColumnEstimate {
        let [estimate] = self.estimates(&[x], &[z], &mut NearestCourses::new(self, shown));
        estimate
    }

    /// [`Self::estimate`] of the `N` block columns `(xs[i], zs[i])`, bit for bit, in one go.
    /// `near` says how wide a course shows at least, and may have been asked before.
    pub(crate) fn estimates<const N: usize>(
        &self,
        xs: &[i32; N],
        zs: &[i32; N],
        near: &mut NearestCourses<'_>,
    ) -> [ColumnEstimate; N] {
        let (land, regions) = self.placed(&self.land, xs, zs);
        let shown = near.shown;
        std::array::from_fn(|i| {
            let mut own: [f32; 5] = std::array::from_fn(|output| land[output][i]);
            let mut course_level = None;
            if let Some(local) = near.around(xs[i], zs[i]) {
                let carved = local.land(xs[i], zs[i], own[HEIGHT], shown);
                own[HEIGHT] = carved.height;
                course_level = carved.level;
            }
            let level = self.filled(course_level);
            let (climate, shape) = shaped(own);
            ColumnEstimate {
                climate,
                biome: self.biome_of(regions[i], &climate, shape.surface, course_level),
                surface: shape.surface,
                level: level.unwrap_or(self.sea_level),
                course: level.is_some(),
                course_level,
            }
        })
    }

    /// The land's height in the columns around the chunk column whose first one is `(x0, z0)`,
    /// which `courses` may shape.
    fn margin(&self, x0: i32, z0: i32, courses: Option<&Local<'_>>) -> Margin {
        let along = |from: i32| -> [i32; ROW] { std::array::from_fn(|i| from + i as i32) };
        let side = |xs: [i32; ROW], zs: [i32; ROW]| {
            let [mut heights] = self.read(&self.height, &xs, &zs);
            carve(courses, &xs, &zs, &mut heights);
            heights
        };
        Margin {
            west: side([x0 - 1; ROW], along(z0)),
            east: side([x0 + CHUNK_SIZE; ROW], along(z0)),
            north: side(along(x0), [z0 - 1; ROW]),
            south: side(along(x0), [z0 + CHUNK_SIZE; ROW]),
        }
    }

    /// What the courses of `local` fill of each column of the chunk column whose first one is
    /// `(x0, z0)`, and the highest level near it. Gives `samples` the exact shape of what holds
    /// that fluid: beds, banks and rocks.
    fn fill_courses(
        &self,
        local: &Local<'_>,
        (x0, z0): (i32, i32),
        samples: &mut [(i32, i32, (Climate, Shape))],
    ) -> (i32, Option<Box<[Option<Wet>]>>) {
        // A dry bed is only a shape of the land.
        let Some(held) = &self.held else {
            return (self.sea_level, None);
        };
        let margin = MARGIN as i32;
        let levels: Vec<i32> = (0..WINDOW * WINDOW)
            .map(|i| {
                let (x, z) = ((i % WINDOW) as i32 - margin, (i / WINDOW) as i32 - margin);
                local
                    .course(x0 + x, z0 + z)
                    .map(|(level, _)| level)
                    .filter(|&level| held.fills(level))
                    .unwrap_or(DRY)
            })
            .collect();
        let settled = settle(&levels, WINDOW, &held.spread);
        let filled = samples
            .iter_mut()
            .enumerate()
            .map(|(i, (_, _, (_, shape)))| {
                let at = MARGIN + i % ROW + WINDOW * (MARGIN + i / ROW);
                match settled.get(at)? {
                    Settled::Land => None,
                    Settled::Bank(top) if held.sea.is_some_and(|sea| *top <= sea) => None,
                    Settled::Bank(top) => {
                        *shape = Shape::new(shape.surface.max(*top), 0.0);
                        None
                    }
                    Settled::Rock(top) => {
                        *shape = Shape::new(*top, 0.0);
                        None
                    }
                    Settled::Wet(wet) => {
                        let bed = if wet.lip {
                            wet.still - 1
                        } else {
                            shape.surface.min(wet.still - 1)
                        };
                        *shape = Shape::new(bed, 0.0);
                        Some(*wet)
                    }
                }
            })
            .collect();
        let highest = levels.into_iter().fold(self.sea_level, i32::max);
        (highest, Some(filled))
    }

    pub(crate) fn chunk_column(&self, cx: i32, cz: i32) -> ColumnData {
        let (x0, z0) = (cx * CHUNK_SIZE, cz * CHUNK_SIZE);
        let local = self.courses_near(cx, cz);
        let xs: [i32; ROW] = std::array::from_fn(|i| x0 + i as i32);
        // Row by row, x fastest: `LocalPos::index` in a layer.
        let mut heights = Vec::with_capacity(COLUMNS);
        let mut samples = Vec::with_capacity(COLUMNS);
        // How far each column is from a course, and where it stands over it, when one is near.
        let mut edges = Vec::new();
        let mut over = [None; ROW];
        // From the 2D height, as an estimate gives them: before what holds a course is written.
        let mut biomes = Vec::with_capacity(COLUMNS);
        for z in z0..z0 + CHUNK_SIZE {
            let (mut land, regions) = self.placed(&self.land, &xs, &[z; ROW]);
            if let Some(local) = &local {
                for (i, &x) in xs.iter().enumerate() {
                    let carved = local.land(x, z, land[HEIGHT][i], 0.0);
                    edges.push(carved.edge);
                    over[i] = carved.level;
                    land[HEIGHT][i] = carved.height;
                    land[AMPLITUDE][i] *= carved.relief;
                }
            }
            heights.extend_from_slice(&land[HEIGHT]);
            for (i, &x) in xs.iter().enumerate() {
                let (climate, shape) = shaped(std::array::from_fn(|output| land[output][i]));
                biomes.push(self.biome_of(regions[i], &climate, shape.surface, over[i]));
                samples.push((x, z, (climate, shape)));
            }
        }
        let (level, courses) = match &local {
            Some(local) => self.fill_courses(local, (x0, z0), &mut samples),
            None => (self.sea_level, None),
        };
        let mut margin = None;
        let shapes: Box<[Shape]> = samples.iter().map(|&(_, _, (_, shape))| shape).collect();
        let lo = shapes.iter().map(Shape::band_bottom).min().unwrap_or(0);
        let hi = shapes.iter().map(Shape::band_top).max().unwrap_or(0);
        let lattice = Lattice::new(&self.density, cx, cz, lo, hi);
        let mut solid_up_to = i32::MAX;
        let mut noise = LatticeColumn::default();
        let columns: Box<[Column]> = samples
            .iter()
            .zip(biomes)
            .enumerate()
            .map(|(i, (&(x, z, (climate, shape)), biome))| {
                lattice.column(x, z, shape.band_bottom(), shape.band_top(), &mut noise);
                // Lowest air block, so the all-solid early exit is as tight as in W2. The band
                // top + 1 is always air.
                let air = (shape.band_bottom()..=shape.band_top() + 1)
                    .find(|&y| !shape.is_solid(y, || noise.sample(y)))
                    .unwrap_or(shape.band_top() + 1);
                solid_up_to = solid_up_to.min(air - 1);
                let height = top_block(&shape, |y| noise.sample(y));
                let wet = courses.as_ref().and_then(|filled| *filled.get(i)?);
                let edge = edges.get(i).copied().unwrap_or(f32::INFINITY);
                let value = |field: &Program<1>| self.value(field, x, z);
                let rule = self.rules.pick(value, height, edge, biome, || {
                    // Around the chunk column: only once a rule asks a slope in it.
                    let margin = margin.get_or_insert_with(|| self.margin(x0, z0, local.as_ref()));
                    rise(margin.beside(&heights, (x - x0) as usize, (z - z0) as usize))
                });
                Column {
                    height,
                    biome,
                    climate,
                    rule,
                    level: wet.map_or(self.sea_level, |wet| wet.top),
                    course: wet.is_some(),
                }
            })
            .collect();
        let top = |column: &Column| {
            if column.course {
                column.height.max(column.level)
            } else {
                column.height
            }
        };
        ColumnData {
            solid_up_to,
            highest: columns.iter().map(top).max().unwrap_or(i32::MAX),
            columns,
            shapes,
            lattice,
            level,
            courses,
        }
    }
}

/// Puts the land at the columns `(xs[i], zs[i])` where `courses` leaves it.
fn carve<const N: usize>(
    courses: Option<&Local<'_>>,
    xs: &[i32; N],
    zs: &[i32; N],
    heights: &mut [f32; N],
) {
    let Some(courses) = courses else {
        return;
    };
    for ((height, &x), &z) in heights.iter_mut().zip(xs).zip(zs) {
        *height = courses.land(x, z, *height, 0.0).height;
    }
}

/// Squares side by side that [`NearestCourses`] keeps.
const KEPT: usize = 16;

/// The courses around columns asked one after the other, looked up once for those that are close.
pub(crate) struct NearestCourses<'a> {
    courses: Option<&'a CourseLand>,
    /// Half the width a course shows at least, for who reads one column in many: the most that will be asked to
    /// show of them ([`Local::land`]). Who asks for less is told the same as if it were less.
    shown: f32,
    /// The squares looked up last, each in the place its column of squares gives it: who goes row by row finds
    /// again those of the row before.
    squares: [Option<Square<'a>>; KEPT],
}

/// Where a square is, in squares, and the courses around it.
struct Square<'a>((i32, i32), Option<Local<'a>>);

impl<'a> NearestCourses<'a> {
    /// Side of the squares looked up at once.
    const SQUARE: i32 = 64;
    pub(crate) fn new(sampler: &'a ColumnSampler, shown: f32) -> Self {
        Self {
            courses: sampler.courses.as_deref(),
            shown,
            squares: [const { None }; KEPT],
        }
    }

    /// The courses that may shape block column `(x, z)` or one just beside it.
    pub(crate) fn around(&mut self, x: i32, z: i32) -> Option<&Local<'a>> {
        let courses = self.courses?;
        let square = (x.div_euclid(Self::SQUARE), z.div_euclid(Self::SQUARE));
        let kept = self
            .squares
            .get_mut(square.0.rem_euclid(KEPT as i32) as usize)?;
        if kept.as_ref().is_none_or(|kept| kept.0 != square) {
            // Columns far outside the world are read too: no course is there.
            let first = |square: i32| square.saturating_mul(Self::SQUARE).saturating_sub(1);
            let last = |square: i32| first(square).saturating_add(Self::SQUARE + 1);
            let local = courses.around(
                (first(square.0), first(square.1)),
                (last(square.0), last(square.1)),
                self.shown,
            );
            *kept = Some(Square(square, local));
        }
        kept.as_ref()?.1.as_ref()
    }
}

/// The top solid block of a column: the highest solid block of the band, or the block
/// under the band (always solid).
fn top_block(shape: &Shape, noise: impl Fn(i32) -> f32) -> i32 {
    (shape.band_bottom()..=shape.band_top())
        .rev()
        .find(|&y| shape.is_solid(y, || noise(y)))
        .unwrap_or(shape.band_bottom() - 1)
}

/// Bounded map `(cx, cz)` → `Arc<T>`, a pure function of a chunk column shared by every
/// generating thread: its `ColumnData`, and the features' anchors and merged view.
///
/// The lock is held only for a map lookup or insert, never while computing: two threads
/// may compute the same column at once, and both get the same value (pure function).
// ponytail: one global `Mutex` and FIFO eviction (not LRU). Upgrade to a sharded map or an
// LRU crate if a profile shows contention or recomputation.
pub(crate) struct ColumnCache<T = ColumnData> {
    inner: Mutex<CacheInner<T>>,
    /// Entries kept, at least 1.
    capacity: usize,
}

impl<T> Default for ColumnCache<T> {
    fn default() -> Self {
        Self::new(DEFAULT_COLUMN_CACHE)
    }
}

#[expect(
    clippy::disallowed_types,
    reason = "looked up, never iterated: its order never shows"
)]
type ByColumn<T> = std::collections::HashMap<(i32, i32), Arc<T>>;

struct CacheInner<T> {
    map: ByColumn<T>,
    /// Insertion order, for eviction. Never iterated to produce output.
    order: VecDeque<(i32, i32)>,
}

impl<T> Default for CacheInner<T> {
    fn default() -> Self {
        Self {
            map: ByColumn::new(),
            order: VecDeque::new(),
        }
    }
}

impl<T> ColumnCache<T> {
    /// Keeps at most `capacity` chunk columns (at least 1).
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            inner: Mutex::default(),
            capacity: capacity.max(1),
        }
    }

    /// The value of chunk column `(cx, cz)`, computed by `compute` (a pure function of the
    /// column) when the cache does not hold it.
    pub(crate) fn get(&self, cx: i32, cz: i32, compute: impl FnOnce() -> T) -> Arc<T> {
        let key = (cx, cz);
        if let Some(data) = self.lock().map.get(&key) {
            return Arc::clone(data);
        }
        let data = Arc::new(compute());
        let mut inner = self.lock();
        if let Some(existing) = inner.map.get(&key) {
            return Arc::clone(existing);
        }
        if inner.order.len() >= self.capacity
            && let Some(oldest) = inner.order.pop_front()
        {
            inner.map.remove(&oldest);
        }
        inner.order.push_back(key);
        inner.map.insert(key, Arc::clone(&data));
        data
    }

    /// A panic while holding the lock cannot leave a wrong entry (entries are inserted
    /// whole), so a poisoned cache is still usable.
    fn lock(&self) -> MutexGuard<'_, CacheInner<T>> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sampler(seed: u64) -> ColumnSampler {
        let settings = crate::tests::settings();
        ColumnSampler::new(seed, &settings, &settings.field_graph().unwrap(), None)
    }

    /// What [`DEFAULT_COLUMN_CACHE`] and the server's configuration say a chunk column
    /// weighs, lattice and features aside. Failed before: they said 32 KiB.
    #[test]
    fn a_cached_chunk_column_weighs_what_is_documented() {
        let own = size_of::<Column>() + size_of::<Shape>();
        // Tops twice in `tops`, four heights per column in `FeatureView`.
        let derived = size_of::<crate::sea::Seal>() + size_of::<Beside>() + 6 * size_of::<i32>();
        assert_eq!(own * COLUMNS, 36 * 1024);
        assert_eq!(derived * COLUMNS, 40 * 1024);
    }

    /// What the exits and the world's height count on (`WorldgenSettings::land_heights`).
    #[test]
    fn bands_stay_within_the_bounds() {
        let sampler = sampler(7);
        let settings = crate::tests::settings();
        let (lo, hi) = settings.land_heights(&settings.field_graph().unwrap());
        // W2's -120..=120 widened by the largest reach, ceil(72² × 0.005) = 26.
        assert_eq!((lo, hi), (-146, 146));
        for i in -200..200 {
            // Spread over a large area to meet many climates.
            let (_, shape) = sampler.sample(i * 331, i * -197);
            assert!(
                lo < shape.band_bottom() && shape.band_top() <= hi,
                "{shape:?}"
            );
        }
    }

    /// Top blocks stay in their band, and the lattice's solid/air choice matches the
    /// per-voxel evaluation almost everywhere: with the noise error bounded by
    /// `density::tests::TOLERANCE` (0.08), only voxels whose density is within
    /// `amplitude × 0.08` (at most 2.1 blocks) of 0 can flip. Measured: 0.47% of band voxels
    /// over 1600 chunk columns (seed 42); the bound below leaves headroom.
    #[test]
    fn lattice_matches_the_per_voxel_density_almost_everywhere() {
        let sampler = sampler(42);
        let cache = ColumnCache::default();
        let (mut moved, mut band, mut flipped) = (0, 0, 0);
        // Mountains (3, -9), plains and desert, a plains/mountains border (-4, 1).
        for (cx, cz) in [(0, 0), (3, -9), (3, -8), (-4, 1), (2, -2)] {
            let data = cache.get(cx, cz, || sampler.chunk_column(cx, cz));
            assert!(data.solid_up_to < data.highest);
            for (i, (column, shape)) in data.columns.iter().zip(&data.shapes).enumerate() {
                assert!(data.solid_up_to <= column.height, "{shape:?}");
                let (x, z) = (cx * 32 + (i % 32) as i32, cz * 32 + (i / 32) as i32);
                assert!(
                    (shape.band_bottom()..=data.solid_up_to).all(|y| data.is_solid(i, x, y, z))
                );
                assert!(shape.band_bottom() - 1 <= column.height, "{shape:?}");
                assert!(column.height <= shape.band_top(), "{shape:?}");
                moved += usize::from(column.height != shape.surface);
                for y in shape.band_bottom()..=shape.band_top() {
                    let full = shape.is_solid(y, || sampler.density.sample(x, y, z));
                    flipped += usize::from(data.is_solid(i, x, y, z) != full);
                    band += 1;
                }
            }
        }
        assert!(
            flipped * 100 <= band,
            "{flipped} of {band} band voxels differ"
        );
        assert!(
            moved > 500,
            "the density moves the surface of {moved} columns"
        );
    }

    #[test]
    fn cache_is_bounded_and_returns_the_computed_data() {
        let sampler = sampler(7);
        const CAPACITY: usize = 16;
        let cache = ColumnCache::new(CAPACITY);
        let first = cache.get(0, 0, || sampler.chunk_column(0, 0));
        assert!(Arc::ptr_eq(
            &first,
            &cache.get(0, 0, || sampler.chunk_column(0, 0))
        ));
        for cx in 1..=CAPACITY as i32 {
            cache.get(cx, 0, || sampler.chunk_column(cx, 0));
        }
        assert_eq!(cache.lock().map.len(), CAPACITY);
        let again = cache.get(0, 0, || sampler.chunk_column(0, 0));
        assert!(!Arc::ptr_eq(&first, &again), "evicted then recomputed");
        assert_eq!(first.columns, again.columns);
        assert_eq!(first.shapes, again.shapes);
    }
}

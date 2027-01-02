//! What generated water looks like, pinned: the sea, the courses with all they
//! are made of, the cave entrances and the cave pools, blocks and fluids, with the fourth frozen
//! file. What the courses make of the land is beside this, with the fifth (`rivers.rs`); the other
//! frozen files have none of them.
//!
//! No coordinates are written by hand: each place is asked of the generator (`Water::places`) and
//! kept only if its chunk holds what it stands for. A place that is found nowhere fails.

use std::collections::BTreeMap;

use game_content::{
    blocks::{FluidContact, FluidRenewal, FluidRule, FluidSpreadRule},
    worldgen::WorldgenSettings,
};
use game_voxel::{
    BlockFlags, BlockId, BlockPos, BlockRegistry, CHUNK_SIZE, ChunkPos, LocalPos,
    fluid::{FLUID_FALLING, FLUID_LEVEL, FluidMotion, FluidState, MAX_FLUID_LEVEL},
    registry::{BlockDef, BlockTypeDef, PropertyDef},
};
use game_worldgen::{
    Column, ColumnEstimate, Courses, Generated, LEVEL_PARTS, Pool, Reach, WorldGenerator,
};

use super::{SEED, fingerprint, fnv::fnv1a_64, rivers, rocks};

pub(super) const WATER: &str = "mossholm_survival:water";
pub(super) const LAVA: &str = "mossholm_survival:lava";
/// Chunks pinned for each kind of place.
const EACH: usize = 2;
/// Chunks generated at most while looking for them.
const TRIES: usize = 512;

/// What a place is, its chunk and its hash.
pub(super) type Pinned = (&'static str, (i32, i32, i32), u64);

/// GOLDEN: what a place is, its chunk, the FNV-1a 64 of its position, its blocks and its fluids.
/// Same rules as [`super::GOLDEN`]: update only on an intentional change of generation or chunk
/// format, with human review of the diff; [`super::moved_goldens_ask_for_a_new_generator_version`]
/// moves with it. The first line is the whole pass over the world, no chunk.
///
/// `cargo nextest run -p game_worldgen --test generate water` fails with the lines to write here and
/// the fingerprint to write there.
pub(super) const GOLDEN: &[Pinned] = &[
    (
        "every course of the world",
        (0, 0, 0),
        0x18AB_883E_61C7_2C48,
    ),
    (
        "the open sea, its floor and what is strewn on it",
        (-150, -1, -256),
        0xA908_E43B_32DF_92B0,
    ),
    (
        "the open sea, its floor and what is strewn on it",
        (-148, -1, -256),
        0x1A0B_0355_1F56_8273,
    ),
    ("a shore of the sea", (-232, 0, -240), 0x01CD_7158_6C47_5CF0),
    ("a shore of the sea", (-126, 0, -240), 0x1E52_2626_33CF_203B),
    ("a stream", (-521, 0, -37), 0xB7D2_CA6D_9750_9511),
    ("a stream", (-504, 0, -63), 0x5E0E_DB58_81C8_6F4E),
    (
        "a ramp: a step of one block drawn out",
        (684, 0, -837),
        0xF2A1_CA20_E884_A224,
    ),
    (
        "a ramp: a step of one block drawn out",
        (-286, 0, -882),
        0x8E26_5746_5A54_E2A0,
    ),
    ("a fall", (910, 0, 356), 0x81F6_07C1_5788_D978),
    ("a fall", (682, 0, -538), 0x8F4D_53F7_F78B_847D),
    ("a mouth", (-307, 0, -844), 0xF519_F73B_3A35_A52A),
    ("a mouth", (346, 0, -99), 0x94FD_FD6E_0601_125E),
    (
        "the shore of a flooded hollow",
        (-323, 0, 67),
        0xFD41_AEE1_1AD8_4049,
    ),
    (
        "the shore of a flooded hollow",
        (-715, 0, 108),
        0x022F_3E99_42F0_2974,
    ),
    ("the shore of a lake", (126, 0, 915), 0x8212_0120_EB8D_DB13),
    ("the shore of a lake", (76, 0, -1022), 0x2B8B_3160_9E56_9931),
    ("a spring", (-388, 0, -107), 0x2A98_4551_733C_AFF6),
    ("a spring", (-38, 0, -877), 0x838A_0857_323A_14CD),
    ("the mouth of a cave", (1, 0, -16), 0xD5D3_3A95_A589_06FB),
    ("the mouth of a cave", (2, 0, -16), 0x2092_C27A_C3ED_0580),
    (
        "a pool of water in a cave",
        (-8, -4, -8),
        0xA9A5_AA7B_F8BF_7E7A,
    ),
    (
        "a pool of water in a cave",
        (-8, -3, -8),
        0xAA11_9703_96DE_0F91,
    ),
    (
        "a pool of lava in a cave",
        (-7, -5, -8),
        0x711D_D3F8_AAFF_DBF6,
    ),
    (
        "a pool of lava in a cave",
        (-7, -6, -8),
        0x2555_9882_AF98_331F,
    ),
];

/// Fixed ids, as for the other goldens: air 0, seven blocks, then the sixteen states of each fluid, then `more` blocks.
#[expect(clippy::unwrap_used, reason = "test fixture: a panic fails the test")]
fn registry(more: &[&str]) -> BlockRegistry {
    let mut defs = Vec::new();
    let mut types = Vec::new();
    let cube = |name: &str, defs: &mut Vec<BlockDef>, types: &mut Vec<BlockTypeDef>| {
        defs.push(BlockDef {
            name: name.to_owned(),
            flags: if defs.is_empty() {
                BlockFlags::default()
            } else {
                BlockFlags::SOLID.union(BlockFlags::OPAQUE)
            },
            color: [0; 3],
        });
        types.push(BlockTypeDef {
            name: name.to_owned(),
            ..BlockTypeDef::default()
        });
    };
    for name in [
        "mossholm:air",
        "mossholm_survival:stone",
        "mossholm_survival:dirt",
        "mossholm_survival:grass_block",
        "mossholm_survival:sand",
        "mossholm_survival:bedrock",
        "mossholm_survival:gravel",
        "mossholm_survival:clay",
    ] {
        cube(name, &mut defs, &mut types);
    }
    for fluid in [WATER, LAVA] {
        for falling in [false, true] {
            for level in 0..=MAX_FLUID_LEVEL {
                defs.push(BlockDef {
                    name: format!("{fluid}[{FLUID_FALLING}={falling},{FLUID_LEVEL}={level}]"),
                    flags: BlockFlags::LIQUID,
                    color: [0; 3],
                });
            }
        }
        types.push(BlockTypeDef {
            name: fluid.to_owned(),
            properties: vec![
                PropertyDef {
                    name: FLUID_FALLING.to_owned(),
                    values: vec!["false".to_owned(), "true".to_owned()],
                },
                PropertyDef {
                    name: FLUID_LEVEL.to_owned(),
                    values: (0..=MAX_FLUID_LEVEL).map(|l| l.to_string()).collect(),
                },
            ],
            default: vec![0, 0],
            fluid: Some(FluidMotion {
                half_life_ms: 100,
                sprint_half_life_ms: 100,
                ..FluidMotion::default()
            }),
            ..BlockTypeDef::default()
        });
    }
    for name in more {
        cube(name, &mut defs, &mut types);
    }
    BlockRegistry::with_types(defs, types).unwrap()
}

/// How the two fluids spread: frozen too, since what a course writes depends on it.
fn fluids() -> BTreeMap<String, FluidRule> {
    let rule = |drop_off, renewable| FluidRule {
        spread: FluidSpreadRule {
            delay_ms: 250,
            drain_delay_ms: 250,
            drop_off,
            slope_search: 4,
            renewable,
        },
        contact: FluidContact {
            breathable: false,
            damage: 0,
            gives: None,
            ends: Vec::new(),
            resets_fall: false,
            harm: None,
            every_ms: 500,
        },
        reactions: Vec::new(),
    };
    let renewal = FluidRenewal {
        sources: 2,
        needs_support: true,
    };
    BTreeMap::from([
        (WATER.to_owned(), rule(1, Some(renewal))),
        (LAVA.to_owned(), rule(2, None)),
    ])
}

/// A generated chunk and where it is.
pub(super) struct Place {
    at: ChunkPos,
    chunk: Generated,
}

impl Place {
    pub(super) fn block(&self, local: LocalPos) -> BlockPos {
        self.at.block(local)
    }
}

pub(super) struct Water {
    registry: BlockRegistry,
    pub(super) generator: WorldGenerator,
    pub(super) courses: Courses,
}

/// The whole block fluid at `level` fills to.
pub(super) fn whole(level: i32) -> i32 {
    level.div_euclid(LEVEL_PARTS)
}

/// East of a place in the fluid, the last column of it.
pub(super) fn shore((x, z): (i32, i32), wet: impl Fn(i32, i32) -> bool) -> Option<i32> {
    (x..x + 512).find(|&x| wet(x, z) && !wet(x + 1, z))
}

/// The block columns from the beginning of `reach` to its end.
fn along(reach: &Reach) -> impl Iterator<Item = (i32, i32)> {
    let (from, to) = (reach.from, reach.to);
    let (by_x, by_z) = (to.x - from.x, to.z - from.z);
    let length = by_x.abs().max(by_z.abs()).max(1);
    (0..=length).map(move |i| (from.x + by_x * i / length, from.z + by_z * i / length))
}

impl Water {
    pub(super) fn of(settings: &WorldgenSettings) -> Self {
        Self::with(settings, &[])
    }

    /// Over a land that names the blocks `more` too.
    #[expect(
        clippy::unwrap_used,
        clippy::expect_used,
        reason = "test fixture: a panic fails the test"
    )]
    pub(super) fn with(settings: &WorldgenSettings, more: &[&str]) -> Self {
        let registry = registry(more);
        let generator = WorldGenerator::with_fluids(SEED, settings, &registry, &fluids()).unwrap();
        let courses = generator.courses().expect("the frozen file has courses");
        Self {
            registry,
            generator,
            courses,
        }
    }

    #[expect(clippy::unwrap_used, reason = "test fixture: a panic fails the test")]
    fn new() -> Self {
        let settings = include_str!("../data/worldgen_water.ron");
        Self::of(&game_content::worldgen::parse_worldgen(settings).unwrap())
    }

    /// The fluid of the cell `local` and its state.
    fn fluid(&self, place: &Place, local: LocalPos) -> Option<(&'static str, FluidState)> {
        let id = place.chunk.fluids.as_ref()?.get(local);
        let state = self.registry.fluid(id)?;
        let is = |name: &str| {
            let source = self.registry.resolve_name(name);
            let source = source.and_then(|key| self.registry.id_of(&key));
            source.is_some_and(|source| {
                self.registry.block_type(source) == self.registry.block_type(id)
            })
        };
        Some((if is(LAVA) { LAVA } else { WATER }, state))
    }

    /// Whether a source of `fluid` lies in the cell `local`.
    pub(super) fn source(&self, place: &Place, local: LocalPos, fluid: &str) -> bool {
        self.fluid(place, local)
            .is_some_and(|(name, state)| name == fluid && state.is_source())
    }

    pub(super) fn any_source(&self, place: &Place, fluid: &str) -> bool {
        LocalPos::all().any(|local| self.source(place, local, fluid))
    }

    pub(super) fn holds(&self, place: &Place, block: &str) -> bool {
        let id = self.registry.id_of(block);
        LocalPos::all().any(|local| Some(place.chunk.blocks.get(local)) == id)
    }

    /// Whether the cell `local` holds `block`.
    pub(super) fn is(&self, place: &Place, local: LocalPos, block: &str) -> bool {
        self.registry.id_of(block) == Some(place.chunk.blocks.get(local))
    }

    pub(super) fn column(&self, place: &Place, local: LocalPos) -> Column {
        let at = place.at.block(local);
        self.generator.column(at.x, at.z)
    }

    pub(super) fn estimate(&self, (x, z): (i32, i32)) -> ColumnEstimate {
        self.generator.estimate(x, z)
    }

    /// Whether the still fluid of the cell `local` has land beside it in its chunk.
    pub(super) fn is_edge(&self, place: &Place, local: LocalPos) -> bool {
        let mut layer = LocalPos::all().filter(|other| other.y() == local.y());
        self.source(place, local, WATER)
            && layer.any(|other| place.chunk.blocks.get(other) != BlockId::AIR)
    }

    /// The first [`EACH`] chunks of `cells` that hold what `what` stands for.
    #[expect(clippy::panic, reason = "test helper: a panic fails the test")]
    pub(super) fn first(
        &self,
        what: &'static str,
        cells: impl Iterator<Item = BlockPos>,
        holds: impl Fn(&Place, LocalPos) -> bool,
    ) -> Vec<(&'static str, Place)> {
        let mut found: Vec<(&'static str, Place)> = Vec::new();
        let mut last = None;
        let mut tried = 0;
        for cell in cells {
            let (at, local) = cell.split();
            // Neighbouring cells often share a chunk: the first one stands for them.
            if last == Some(at) || found.iter().any(|(_, place)| place.at == at) {
                continue;
            }
            last = Some(at);
            tried += 1;
            let chunk = self.generator.generate(at);
            let place = Place { at, chunk };
            if holds(&place, local) {
                found.push((what, place));
            }
            if found.len() == EACH || tried == TRIES {
                break;
            }
        }
        if found.len() < EACH {
            panic!(
                "{} of {EACH} chunks with {what} in {tried} looked at: the frozen settings no \
                 longer give any, or the queries that look for them are wrong",
                found.len()
            );
        }
        found
    }

    /// Every kind of place, in a fixed order.
    fn places(&self) -> Vec<(&'static str, Place)> {
        [
            self.sea(),
            self.courses_and_mouths(),
            self.still_fluid(),
            self.caves(),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    fn sea(&self) -> Vec<(&'static str, Place)> {
        // Lines from west to east, far enough apart to meet several seas.
        let line = |z: i32| (-8192..8192).map(move |x| (x, z));
        let open = (-8..8).flat_map(|z| line(z * 1024).step_by(64));
        let open = open.filter(|&at| {
            let estimate = self.estimate(at);
            !estimate.course && (-24..-8).contains(&estimate.surface)
        });
        let mut places = self.first(
            "the open sea, its floor and what is strewn on it",
            open.map(|(x, z)| BlockPos::new(x, -1, z)),
            |place, local| {
                let biome = self.column(place, local).biome;
                self.source(place, local, WATER)
                    && self.generator.biome_name(biome) == Some("core:sea")
                    && self.holds(place, "mossholm_survival:clay")
            },
        );
        let wet = |at| {
            let estimate = self.estimate(at);
            !estimate.course && estimate.surface < 0
        };
        let shore = (-8..8)
            .flat_map(|z| line(z * 1024 + 512).step_by(8))
            .filter(|&(x, z)| wet((x, z)) != wet((x + 8, z)));
        places.extend(self.first(
            "a shore of the sea",
            shore.map(|(x, z)| BlockPos::new(x, 0, z)),
            |place, _| {
                let layer = || LocalPos::all().filter(|local| local.y() == 0);
                let sea =
                    |local| !self.column(place, local).course && self.source(place, local, WATER);
                layer().any(sea)
                    && layer().any(|local| self.column(place, local).height > 1)
                    && self.holds(place, "mossholm_survival:sand")
            },
        ));
        places
    }

    fn courses_and_mouths(&self) -> Vec<(&'static str, Place)> {
        let reaches = || self.courses.reaches().iter();
        let level = reaches().filter(|r| {
            let level = whole(r.from.level);
            level > 1 && level == whole(r.to.level)
        });
        // The middle of a reach lies on its course.
        let middle = |r: &Reach| {
            let (x, z) = ((r.from.x + r.to.x) / 2, (r.from.z + r.to.z) / 2);
            BlockPos::new(x, whole(r.from.level), z)
        };
        let mut places = self.first("a stream", level.map(middle), |place, local| {
            self.column(place, local).course
                && self.source(place, local, WATER)
                && self.holds(place, "mossholm_survival:gravel")
        });

        // Where a course goes down, at the cell its higher side fills to.
        let steps = |least: i32, most: i32| {
            reaches()
                .filter(|r| whole(r.from.level) > whole(r.to.level))
                .flat_map(along)
                .filter_map(move |(x, z)| {
                    let here = self.estimate((x, z));
                    if !here.course {
                        return None;
                    }
                    let beside = [(1, 0), (-1, 0), (0, 1), (0, -1)]
                        .map(|(dx, dz)| self.estimate((x + dx, z + dz)));
                    let drops = beside.iter().any(|beside| {
                        beside.course && (least..=most).contains(&(here.level - beside.level))
                    });
                    drops.then(|| BlockPos::new(x, here.level, z))
                })
        };
        let states = |place: &Place| -> Vec<FluidState> {
            LocalPos::all()
                .filter_map(|local| self.fluid(place, local))
                .map(|(_, state)| state)
                .collect()
        };
        places.extend(self.first(
            "a ramp: a step of one block drawn out",
            steps(1, 1),
            |place, _| {
                let states = states(place);
                states.iter().any(|state| state.level > 1 && !state.falling)
                    && !states.iter().any(|state| state.falling)
            },
        ));
        places.extend(self.first("a fall", steps(3, i32::MAX), |place, _| {
            states(place).iter().any(|state| state.falling)
        }));

        // Down the last reach of a course, where the sea lies on one of its sides at last.
        let mouths = reaches().filter(|r| r.to.outlet).filter_map(|r| {
            let (x, z) = along(r).find(|&(x, z)| {
                self.estimate((x, z)).course
                    && [(24, 0), (-24, 0), (0, 24), (0, -24)]
                        .into_iter()
                        .any(|(dx, dz)| {
                            let beside = self.estimate((x + dx, z + dz));
                            !beside.course && beside.surface < -1
                        })
            })?;
            Some(BlockPos::new(x, 0, z))
        });
        places.extend(self.first("a mouth", mouths, |place, _| {
            // A cell of the course and one of the sea, side by side.
            let mut row = [(false, false); CHUNK_SIZE as usize];
            LocalPos::all().filter(|local| local.y() == 0).any(|local| {
                let wet = self.source(place, local, WATER);
                let here = (wet, self.column(place, local).course);
                let i = local.index() % CHUNK_SIZE as usize;
                let (north, west) = (row[i], if i > 0 { row[i - 1] } else { (false, false) });
                row[i] = here;
                let joins = |other: (bool, bool)| wet && other.0 && other.1 != here.1;
                joins(north) || joins(west)
            })
        }));
        places
    }

    /// The hollows the land closes, and what the courses spring from.
    fn still_fluid(&self) -> Vec<(&'static str, Place)> {
        let edge = |place: &Place, local: LocalPos| self.is_edge(place, local);
        let hollows = self.courses.hollows().iter().filter_map(|hollow| {
            let floods = |x, z| self.courses.floods(x, z);
            let x = shore((hollow.x, hollow.z), floods)?;
            Some(BlockPos::new(x, whole(hollow.level), hollow.z))
        });
        let mut places = self.first("the shore of a flooded hollow", hollows, edge);

        // The kinds in the order they are tried: lakes, then springs.
        let pools = |kind: usize| {
            let pools = self.courses.pools().iter();
            pools.filter(move |pool| pool.kind == kind)
        };
        let lakes = pools(0).filter_map(|pool| {
            let course = |x, z| self.estimate((x, z)).course;
            let x = shore((pool.x, pool.z), course)?;
            Some(BlockPos::new(x, whole(pool.level), pool.z))
        });
        places.extend(self.first("the shore of a lake", lakes, edge));
        let springs = pools(1).map(|pool| BlockPos::new(pool.x, whole(pool.level), pool.z));
        places.extend(self.first("a spring", springs, |place, local| {
            self.column(place, local).course && self.source(place, local, WATER)
        }));
        places
    }

    fn caves(&self) -> Vec<(&'static str, Place)> {
        let chunks = |half: i32| {
            (-half..half).flat_map(move |z| (-half..half).map(move |x| ChunkPos::new(x, 0, z)))
        };
        let mouths = chunks(16).filter_map(|chunk| {
            let breached = |at: &BlockPos| self.generator.breached(at.x, at.z);
            let columns = LocalPos::all().filter(|local| local.y() == 0);
            let at = columns.map(|local| chunk.block(local)).find(breached)?;
            let height = self.generator.column(at.x, at.z).height;
            Some(BlockPos::new(at.x, height, at.z))
        });
        let mut places = self.first("the mouth of a cave", mouths, |place, local| {
            place.chunk.blocks.get(local) == BlockId::AIR
        });
        for (what, fluid, surfaces) in [
            ("a pool of water in a cave", WATER, [-110, -86]),
            ("a pool of lava in a cave", LAVA, [-152, -176]),
        ] {
            let cells = chunks(8).flat_map(|chunk| {
                surfaces.map(|y| {
                    let corner = chunk.block(LocalPos::default());
                    BlockPos::new(corner.x, y, corner.z)
                })
            });
            places.extend(self.first(what, cells, |place, _| {
                self.any_source(place, fluid)
                    // Under the ground, never the bottom of a deep sea.
                    && LocalPos::all()
                        .filter(|local| self.fluid(place, *local).is_some())
                        .all(|local| place.at.block(local).y < self.column(place, local).height)
            }));
        }
        places
    }

    /// The whole pass over the world: a course far from every place above moves it too.
    pub(super) fn pass(&self) -> u64 {
        let mut bytes = Vec::new();
        for stop in self.courses.reaches().iter().flat_map(|r| [r.from, r.to]) {
            for value in [stop.x, stop.z, stop.level, stop.ground] {
                bytes.extend(value.to_le_bytes());
            }
            bytes.extend(stop.node.to_le_bytes());
            bytes.extend(stop.width.to_bits().to_le_bytes());
        }
        for hollow in self.courses.hollows() {
            for value in [hollow.x, hollow.z, hollow.level, hollow.ground] {
                bytes.extend(value.to_le_bytes());
            }
        }
        bytes.extend(pools(self.courses.pools()));
        fnv1a_64(&bytes)
    }
}

/// What the pass says of some pools.
pub(super) fn pools(pools: &[Pool]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for pool in pools {
        for value in [pool.x, pool.z, pool.level, pool.kind as i32] {
            bytes.extend(value.to_le_bytes());
        }
        bytes.extend(pool.radius.to_bits().to_le_bytes());
    }
    bytes
}

pub(super) fn hashes_of(golden: &[Pinned]) -> impl Iterator<Item = u64> {
    golden.iter().map(|&(.., hash)| hash)
}

/// The lines of a golden: the whole pass, then each place.
pub(super) fn pinned(pass: u64, places: &[(&'static str, Place)]) -> Vec<Pinned> {
    let places = places
        .iter()
        .map(|(what, place)| (*what, (place.at.x, place.at.y, place.at.z), hash(place)));
    std::iter::once(("every course of the world", (0, 0, 0), pass))
        .chain(places)
        .collect()
}

/// What a golden that moved has to say: its new lines, for `GOLDEN` of `file`.
pub(super) fn moved(actual: &[Pinned], golden: &[Pinned], file: &str, fingerprint: u64) -> String {
    let lines: String = actual
        .iter()
        .map(|(what, at, hash)| format!("    ({what:?}, {at:?}, {hash:#018X}),\n"))
        .collect();
    format!(
        "the generated land is not the recorded one ({} lines recorded). If that is intended, \
         after a human looked at it, write these lines in `GOLDEN` of tests/generate/{file}:\n\
         {lines}and {fingerprint:#018X} in `moved_goldens_ask_for_a_new_generator_version` \
         (tests/generate.rs), with a new GENERATOR_VERSION unless nothing was recorded before",
        golden.len()
    )
}

/// The same chunks from a generator that made others first: what a place holds does not depend on
/// the order the world is explored in.
pub(super) fn same_in_any_order(places: &[(&'static str, Place)], other: &WorldGenerator) {
    for (what, place) in places.iter().rev() {
        assert_eq!(other.generate(place.at), place.chunk, "{what}");
    }
}

/// FNV-1a 64 of a chunk, its position and both its layers included.
fn hash(place: &Place) -> u64 {
    let mut bytes = Vec::new();
    for value in [place.at.x, place.at.y, place.at.z] {
        bytes.extend(value.to_le_bytes());
    }
    bytes.extend(place.chunk.blocks.encode());
    // A layer that is not there is no layer of air.
    bytes.push(u8::from(place.chunk.fluids.is_some()));
    if let Some(fluids) = &place.chunk.fluids {
        bytes.extend(fluids.encode());
    }
    fnv1a_64(&bytes)
}

#[test]
fn water_golden_chunk_hashes() {
    let water = Water::new();
    let actual = pinned(water.pass(), &water.places());
    let hashes = actual.iter().map(|&(.., hash)| hash);
    let fingerprint = fingerprint(hashes, hashes_of(rivers::GOLDEN), hashes_of(rocks::GOLDEN));
    assert!(
        actual == GOLDEN,
        "{}",
        moved(&actual, GOLDEN, "water.rs", fingerprint)
    );
}

#[test]
fn water_does_not_depend_on_the_order_of_the_chunks() {
    same_in_any_order(&Water::new().places(), &Water::new().generator);
}

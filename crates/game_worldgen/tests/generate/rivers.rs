//! What the rivers make of the land, pinned with the fifth frozen file: valleys and dykes
//! (`course_relief`), the places beside them (`place`), their meanders, the arms they part in at the
//! sea, and the pools that none of them feeds. The rest of the water is in `water.rs`, whose ways
//! are used here: each place is asked of the generator, none is written by hand.

use game_content::worldgen::{CourseMeander, WorldgenSettings};
use game_voxel::{BlockPos, LocalPos};
use game_worldgen::Reach;

use super::{
    fingerprint,
    fnv::fnv1a_64,
    rocks,
    water::{
        self, Pinned, Place, WATER, Water, hashes_of, moved, pinned, pools, same_in_any_order,
        shore, whole,
    },
};

/// How far from the middle of a river its valley and its dykes are looked for, in blocks.
const ASIDE: i32 = 55;

/// GOLDEN: as [`water::GOLDEN`], and under the same rules.
///
/// `cargo nextest run -p game_worldgen --test generate rivers` fails with the lines to write here and
/// the fingerprint to write in [`super::moved_goldens_ask_for_a_new_generator_version`].
pub(super) const GOLDEN: &[Pinned] = &[
    ("every course of the world", (0, 0, 0), 0xEB132A790ADF3855),
    (
        "the side of a valley, cut in a hill",
        (429, 0, -56),
        0x175658B44EA927F0,
    ),
    (
        "the side of a valley, cut in a hill",
        (908, 0, -360),
        0xF4A639B95BBB28FF,
    ),
    (
        "a dyke, raised along a river",
        (429, 0, 22),
        0x617A7B54EE398A80,
    ),
    (
        "a dyke, raised along a river",
        (425, 0, 23),
        0x544BBA7F3DEA2A91,
    ),
    ("a place beside a river", (429, 0, 22), 0x617A7B54EE398A80),
    ("a place beside a river", (425, 0, 23), 0x544BBA7F3DEA2A91),
    (
        "a place along the end of a river",
        (357, 0, -669),
        0x302434C3BC5C2C69,
    ),
    (
        "a place along the end of a river",
        (946, 0, 207),
        0x297F7879799E04FF,
    ),
    ("a meander", (-394, 0, -815), 0xA3ABFB7FA807E9B6),
    ("a meander", (567, 0, 699), 0x9CE81AB6D2AF0A7D),
    (
        "an arm of a river, and the land it lays in the sea",
        (747, 0, 77),
        0xF0D99944583FDCAF,
    ),
    (
        "an arm of a river, and the land it lays in the sea",
        (940, 0, 384),
        0x359309F25307AE73,
    ),
    (
        "the shore of a pool without a river",
        (-692, 0, -1016),
        0xFFA65717FA6BB1D0,
    ),
    (
        "the shore of a pool without a river",
        (-336, 0, -1018),
        0xFBEE5CCE79699DA7,
    ),
];

struct Rivers {
    made: Water,
    /// The same land, had its rivers made nothing of it nor wound: what they did is the difference.
    plain: Water,
}

#[expect(clippy::unwrap_used, reason = "test fixture: a panic fails the test")]
fn settings() -> WorldgenSettings {
    game_content::worldgen::parse_worldgen(include_str!("../data/worldgen_rivers.ron")).unwrap()
}

/// The block column `aside` blocks to the left of the place `part` thirds down a reach.
fn beside(reach: &Reach, part: i32, aside: i32) -> (i32, i32) {
    let (from, to) = (&reach.from, &reach.to);
    let (by_x, by_z) = (to.x - from.x, to.z - from.z);
    let length = ((by_x * by_x + by_z * by_z) as f32).sqrt().max(1.0) as i32;
    (
        from.x + by_x * part / 3 - by_z * aside / length,
        from.z + by_z * part / 3 + by_x * aside / length,
    )
}

impl Rivers {
    fn new() -> Self {
        let mut settings = settings();
        let made = Water::of(&settings);
        settings.course_relief.clear();
        if let Some(courses) = &mut settings.courses {
            courses.meander = CourseMeander::default();
        }
        Self {
            made,
            plain: Water::of(&settings),
        }
    }

    fn reaches(&self) -> impl Iterator<Item = &Reach> {
        self.made.courses.reaches().iter()
    }

    /// The top of the land there, and the one it would have without the rivers' work.
    fn tops(&self, place: &Place, local: LocalPos) -> (i32, i32) {
        (
            self.made.column(place, local).height,
            self.plain.column(place, local).height,
        )
    }

    /// Every kind of place, in a fixed order.
    fn places(&self) -> Vec<(&'static str, Place)> {
        [self.land(), self.courses(), self.still_fluid()]
            .into_iter()
            .flatten()
            .collect()
    }

    /// What lies beside the rivers.
    fn land(&self) -> Vec<(&'static str, Place)> {
        // The top of the ground to both sides of every river.
        let banks = || {
            self.reaches().flat_map(move |reach| {
                [-ASIDE, ASIDE].map(|aside| {
                    let (x, z) = beside(reach, 1, aside);
                    let (made, plain) = (
                        self.made.estimate((x, z)).surface,
                        self.plain.estimate((x, z)).surface,
                    );
                    (BlockPos::new(x, made, z), made - plain)
                })
            })
        };
        let lowered = banks().filter(|&(_, by)| by <= -4).map(|(at, _)| at);
        let mut places = self.made.first(
            "the side of a valley, cut in a hill",
            lowered,
            |place, local| {
                let (made, plain) = self.tops(place, local);
                made <= plain - 4
            },
        );
        let raised = banks().filter(|&(_, by)| by >= 3).map(|(at, _)| at);
        places.extend(
            self.made
                .first("a dyke, raised along a river", raised, |place, local| {
                    let (made, plain) = self.tops(place, local);
                    made >= plain + 3
                }),
        );
        for (what, name, block) in [
            (
                "a place beside a river",
                "core:waterside",
                "mossholm_survival:clay",
            ),
            (
                "a place along the end of a river",
                "core:river_mouth",
                "mossholm_survival:dirt",
            ),
        ] {
            let there = banks().map(|(at, _)| at);
            places.extend(self.made.first(what, there, |place, local| {
                let column = self.made.column(place, local);
                self.made.generator.biome_name(column.biome) == Some(name)
                    && !column.course
                    && self.made.holds(place, block)
            }));
        }
        places
    }

    fn courses(&self) -> Vec<(&'static str, Place)> {
        // Where a river runs and would not, had it not wound.
        let bends = self.reaches().filter_map(|reach| {
            let level = whole(reach.from.level);
            let strays =
                |&at: &(i32, i32)| self.made.estimate(at).course && !self.plain.estimate(at).course;
            let mut aside =
                (6..24).flat_map(|aside| [beside(reach, 1, aside), beside(reach, 1, -aside)]);
            let (x, z) = aside.find(strays)?;
            (level == whole(reach.to.level)).then(|| BlockPos::new(x, level, z))
        });
        let mut places = self.made.first("a meander", bends, |place, local| {
            self.made.source(place, local, WATER) && !self.plain.column(place, local).course
        });
        // The middle of an arm, between two tongues of land.
        let arms = self.made.courses.fans().iter().filter_map(|fan| {
            let (x, z) = fan.arms.first()?.points[2];
            Some(BlockPos::new(x, 0, z))
        });
        places.extend(self.made.first(
            "an arm of a river, and the land it lays in the sea",
            arms,
            |place, local| {
                let mut layer = LocalPos::all().filter(|local| local.y() == 0);
                self.made.source(place, local, WATER)
                    && self.made.column(place, local).course
                    && layer.any(|local| self.made.column(place, local).height > 0)
            },
        ));
        places
    }

    fn still_fluid(&self) -> Vec<(&'static str, Place)> {
        let alone = self.made.courses.lone_pools().iter().filter_map(|pool| {
            let wet = |x, z| self.made.estimate((x, z)).course;
            let x = shore((pool.x, pool.z), wet)?;
            Some(BlockPos::new(x, whole(pool.level), pool.z))
        });
        self.made.first(
            "the shore of a pool without a river",
            alone,
            |place, local| self.made.is_edge(place, local),
        )
    }

    /// The whole pass over the world, with what only these rivers have.
    fn pass(&self) -> u64 {
        let mut bytes = self.made.pass().to_le_bytes().to_vec();
        for fan in self.made.courses.fans() {
            let own = [fan.node as i32, fan.kind as i32, fan.x, fan.z];
            let arms = fan.arms.iter().flat_map(|arm| arm.points);
            let arms = arms.flat_map(|(x, z)| [x, z]);
            bytes.extend(own.into_iter().chain(arms).flat_map(i32::to_le_bytes));
            let sizes = fan.arms.iter().flat_map(|arm| [arm.width, arm.depth]);
            let sizes = std::iter::once(fan.width).chain(sizes);
            bytes.extend(sizes.flat_map(|size| size.to_bits().to_le_bytes()));
        }
        bytes.extend(pools(self.made.courses.lone_pools()));
        fnv1a_64(&bytes)
    }
}

#[test]
fn rivers_golden_chunk_hashes() {
    let rivers = Rivers::new();
    let actual = pinned(rivers.pass(), &rivers.places());
    let hashes = actual.iter().map(|&(.., hash)| hash);
    let fingerprint = fingerprint(hashes_of(water::GOLDEN), hashes, hashes_of(rocks::GOLDEN));
    assert!(
        actual == GOLDEN,
        "{}",
        moved(&actual, GOLDEN, "rivers.rs", fingerprint)
    );
}

#[test]
fn rivers_do_not_depend_on_the_order_of_the_chunks() {
    let places = Rivers::new().places();
    same_in_any_order(&places, &Water::of(&settings()).generator);
}

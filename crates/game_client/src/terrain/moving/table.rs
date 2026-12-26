//! The two tables the terrain's vertex shader puts the moving parts in place with (ADR 0059):
//! every moving box ([`BOXES_BINDING`]) and how each pose is held now ([`POSES_BINDING`]).
//! Neither ever changes size (a new size makes Bevy build every bind group again).

use std::collections::BTreeMap;

use bevy::math::Affine3A;
use game_voxel::appearance::{
    MAX_MOVING_BOXES, MAX_POSES, MOVING_PHASES, MOVING_UNITS, MovingLooks, Pose,
};

use super::passages::MAX_LIVE;
use super::pose::{chain, place, rows};

/// The bindings of `TerrainExtension::moving_boxes` and `moving_poses`, mirrored by
/// `terrain.wesl` (checked by a test).
#[cfg(test)]
pub const BOXES_BINDING: u32 = 115;
#[cfg(test)]
pub const POSES_BINDING: u32 = 116;

/// Entries of the box table.
pub const BOX_ENTRIES: usize = MAX_MOVING_BOXES;
/// The first rows of the pose table, for the looks' own: a row each, and one more for each other
/// phase of the scattered ones while some are left.
pub const LOOK_ROWS: usize = 2 * MAX_POSES;
/// All its rows: then one for each part on its way from a state to another.
pub const POSE_ENTRIES: usize = LOOK_ROWS + MAX_LIVE;

/// An entry of either table, `terrain.wesl`'s `MovingBox` and `MovingPose`.
pub type Entry = [[f32; 4]; 3];

/// Where the poses of the looks are in their table, and which of them move.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct PoseRows {
    /// By pose: its first row, and how many it has.
    of: Vec<(u16, u8)>,
    /// The rows that change with time: which, of which pose and phase.
    playing: Vec<(u16, u16, u8)>,
}

impl PoseRows {
    pub fn new(poses: &[Pose]) -> Self {
        // At most `MAX_POSES`, which `LOOK_ROWS` holds twice.
        let numbers = || (0_u16..).take(poses.len().min(MAX_POSES));
        // The outermost scattered pose that carries it, itself maybe: all those it carries have a
        // row for each phase or none of them has, for they would come apart.
        let leader = |number: u16| {
            chain(poses, number)
                .filter(|(_, pose)| pose.clips.iter().any(|clip| clip.scattered))
                .last()
                .map(|(number, _)| number)
        };
        let mut scattered: BTreeMap<u16, usize> = BTreeMap::new();
        for leader in numbers().filter_map(leader) {
            *scattered.entry(leader).or_default() += usize::from(MOVING_PHASES) - 1;
        }
        let mut spare = LOOK_ROWS.saturating_sub(poses.len());
        scattered.retain(|_, rows| {
            let fits = *rows <= spare;
            if fits {
                spare -= *rows;
            }
            fits
        });

        let mut table = Self::default();
        let mut next = 0;
        for number in numbers() {
            let count = if leader(number).is_some_and(|leader| scattered.contains_key(&leader)) {
                MOVING_PHASES
            } else {
                1
            };
            if chain(poses, number).any(|(_, pose)| !pose.clips.is_empty()) {
                let rows = (0..count).map(|phase| (next + u16::from(phase), number, phase));
                table.playing.extend(rows);
            }
            table.of.push((next, count));
            next += u16::from(count);
        }
        table
    }

    fn row(&self, pose: u16) -> (u16, u8) {
        self.of.get(usize::from(pose)).copied().unwrap_or((0, 1))
    }

    /// The phase of `pose` that a block whose own is `phase` shows.
    pub fn phase(&self, pose: u16, phase: u8) -> u8 {
        phase % self.row(pose).1
    }

    /// Whether any changes with time.
    pub fn plays(&self) -> bool {
        !self.playing.is_empty()
    }

    /// Writes every row of `poses` into `table`, as they are after `ms`.
    pub fn write_all(&self, poses: &[Pose], ms: f64, table: &mut [Entry]) {
        for (number, &(first, count)) in (0..).zip(&self.of) {
            for phase in 0..count {
                let row = usize::from(first) + usize::from(phase);
                if let Some(entry) = table.get_mut(row) {
                    *entry = rows(place(poses, number, ms, phase));
                }
            }
        }
    }

    /// Writes the rows that change with time.
    pub fn write_playing(&self, poses: &[Pose], ms: f64, table: &mut [Entry]) {
        for &(row, pose, phase) in &self.playing {
            if let Some(entry) = table.get_mut(usize::from(row)) {
                *entry = rows(place(poses, pose, ms, phase));
            }
        }
    }
}

/// `matrix` as the pose of live slot `slot`.
pub fn write_live(slot: u16, matrix: Affine3A, table: &mut [Entry]) {
    if let Some(entry) = table.get_mut(LOOK_ROWS + usize::from(slot)) {
        *entry = rows(matrix);
    }
}

/// Every moving box of `looks`, by number: its lowest corner and its pose's first row, its
/// highest corner and how many rows that pose has, and how far its textures are taken from and
/// whether its faces are all as bright; in blocks. Padded to [`BOX_ENTRIES`].
pub fn box_table(looks: &MovingLooks, poses: &PoseRows) -> Vec<Entry> {
    let blocks = |of: [i16; 3], last: f32| {
        let [x, y, z] = of.map(|c| f32::from(c) / f32::from(MOVING_UNITS));
        [x, y, z, last]
    };
    let boxes = looks.boxes().iter().map(|one| {
        let (first, count) = poses.row(one.pose);
        [
            blocks(one.min, f32::from(first)),
            blocks(one.max, f32::from(count)),
            blocks(one.painted, f32::from(u8::from(!one.shaded))),
        ]
    });
    boxes
        .chain(std::iter::repeat([[0.0; 4]; 3]))
        .take(BOX_ENTRIES)
        .collect()
}

#[cfg(test)]
mod tests {
    use game_voxel::{
        BlockId,
        appearance::{
            Ease, EaseCurve, FaceTexture, MovingBox, MovingRender, MovingState, PoseClip, PoseKey,
            Stance,
        },
        shape::CellTurn,
    };

    use super::*;

    fn pose(clip: Option<bool>, carried_by: Option<u16>) -> Pose {
        Pose {
            carried_by,
            pivot: [128; 3],
            stance: Stance {
                slide: [0, 256, 0],
                ..Stance::STILL
            },
            clips: clip
                .map(|scattered| PoseClip {
                    ms: 1600,
                    keys: [(0, 0), (1600, 1600)]
                        .map(|(at, x)| PoseKey {
                            at,
                            stance: Stance {
                                slide: [x, 0, 0],
                                ..Stance::STILL
                            },
                            curve: EaseCurve::Linear,
                        })
                        .to_vec(),
                    ahead_ms: 0,
                    scattered,
                })
                .into_iter()
                .collect(),
            ease: Ease::default(),
            turn: CellTurn::IDENTITY,
            sixteenths: 0,
        }
    }

    #[test]
    fn a_scattered_pose_has_a_row_for_each_phase() {
        let poses = [
            pose(None, None),
            pose(Some(true), None),
            pose(Some(false), None),
            // Carried by the scattered one: as many, whatever its own clips.
            pose(None, Some(1)),
        ];
        let rows = PoseRows::new(&poses);
        assert_eq!(rows.of, [(0, 1), (1, 16), (17, 1), (18, 16)]);
        assert_eq!(rows.playing.len(), 16 + 1 + 16);
        assert_eq!((rows.phase(1, 5), rows.phase(2, 5)), (5, 0));
        assert!(rows.plays() && !PoseRows::new(&poses[..1]).plays());

        let mut table = vec![[[9.0; 4]; 3]; POSE_ENTRIES];
        rows.write_all(&poses, 0.0, &mut table);
        assert_eq!(
            table[0],
            [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 1.0],
                [0.0, 0.0, 1.0, 0.0]
            ]
        );
        // A sixteenth of 6.25 blocks farther each.
        assert_eq!(table[1 + 8][0][3], 3.125);
        assert_eq!(table[18 + 8][1][3], 2.0, "over its carrier");
        assert_eq!(table[34], [[9.0; 4]; 3], "past the last");
        rows.write_playing(&poses, 800.0, &mut table);
        assert_eq!(table[17][0][3], 3.125);
        assert_eq!(table[1 + 8][0][3], 0.0, "round");
        write_live(2, Affine3A::IDENTITY, &mut table);
        assert_eq!(table[LOOK_ROWS + 2][0], [1.0, 0.0, 0.0, 0.0]);
    }

    /// Every pose has a row however many are scattered; those there is no room for move as one.
    #[test]
    fn scattered_poses_give_way_past_the_rows() {
        let rows = PoseRows::new(&vec![pose(Some(true), None); MAX_POSES]);
        assert_eq!(rows.of.len(), MAX_POSES);
        assert_eq!(rows.of[0].1, 16);
        let last = rows.of[MAX_POSES - 1];
        assert_eq!(last.1, 1);
        assert!(usize::from(last.0) < LOOK_ROWS);
        assert_eq!(rows.phase(MAX_POSES as u16 - 1, 5), 0);
    }

    /// Those that move together have rows for every phase, or none of them has.
    #[test]
    fn what_carries_and_what_is_carried_keep_together() {
        let mut poses = vec![pose(Some(true), None); 126];
        // 29 rows are left: too few for these two, enough for the one after them.
        poses.extend([
            pose(Some(true), None),
            pose(None, Some(126)),
            pose(Some(true), None),
        ]);
        let rows = PoseRows::new(&poses);
        let counts = [125, 126, 127, 128].map(|pose: usize| rows.of[pose].1);
        assert_eq!(counts, [16, 1, 1, 16]);
    }

    #[test]
    fn a_box_names_its_poses_rows() {
        let one = |pose| MovingBox {
            min: [-128, 0, 64],
            max: [256, 512, 64],
            painted: [128, 0, -64],
            faces: [FaceTexture::default(); 6],
            tint: [255; 3],
            shown: 63,
            render: MovingRender::Opaque,
            part: 0,
            on: None,
            pose,
            shaded: pose == 0,
            reach: 20,
        };
        let poses = vec![pose(None, None), pose(Some(true), None)];
        let state = |pose| {
            Some(MovingState {
                boxes: vec![one(pose)],
                alone: false,
            })
        };
        let looks = MovingLooks::new(poses, vec![None, state(0), state(1)]);
        let table = box_table(&looks, &PoseRows::new(looks.poses()));
        assert_eq!(table.len(), BOX_ENTRIES);
        let number = usize::from(looks.of(BlockId(2))[0]);
        assert_eq!(
            table[number],
            [
                [-0.5, 0.0, 0.25, 1.0],
                [1.0, 2.0, 0.25, 16.0],
                [0.5, 0.0, -0.25, 1.0]
            ]
        );
        let shaded = usize::from(looks.of(BlockId(1))[0]);
        assert_eq!(table[shaded][2][3], 0.0);
        assert_eq!(table[2], [[0.0; 4]; 3]);
    }
}

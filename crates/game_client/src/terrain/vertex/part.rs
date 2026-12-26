//! A vertex of a moving part (ADR 0059): a corner of a box that the vertex shader puts in place.
//! It is written as a [`MOVED`] vertex with [`PART`] along x, and in place of its position:
//!
//! - word 0: its cell in the chunk (5 bits an axis), its box' number (12 bits, in the table of
//!   `terrain::moving::table`) and which corner of it, a bit an axis: on its far side;
//! - word 2: over its light, in the two fields after [`PART`], how it is held: below
//!   [`MOVING_PHASES`], the phase of its box' own pose, else the slot of a part on its way
//!   (`terrain::moving::passages`) past them.

use game_voxel::{
    Face, LocalPos,
    appearance::{FaceTexture, MAX_MOVING_BOXES, MOVING_PHASES},
};

use super::{
    AO_SHIFT, FLAG_BITS, FLAGS_SHIFT, LAYER_SHIFT, MOVED, MOVED_BIAS, MOVED_BITS, MOVED_FACE_SHIFT,
    MOVED_SHIFT, NUMBER_MASK, TINT_SHIFT, TURNED,
};
use crate::terrain::moving::passages::MAX_LIVE;

/// What a vertex of a moving part holds in place of its distance along x.
pub const PART: u32 = 1;
/// Bits of a cell's place along an axis, and where the box' number and the corner are in word 0.
pub const CELL_BITS: u32 = 5;
pub const BOX_SHIFT: u32 = 3 * CELL_BITS;
pub const CORNER_SHIFT: u32 = 27;
/// Where how it is held is in word 2, and its bits.
pub const HELD_SHIFT: u32 = MOVED_SHIFT + MOVED_BITS;
pub const HELD_BITS: u32 = 2 * MOVED_BITS;

// No distance is `PART`, and every number fits.
const _: () = assert!(PART != TURNED);
const _: () =
    assert!(MOVED_BIAS - (game_voxel::appearance::MAX_OFFSET as i32) > PART.cast_signed());
const _: () = assert!(MAX_MOVING_BOXES <= 1 << (CORNER_SHIFT - BOX_SHIFT));
const _: () = assert!(CORNER_SHIFT + 3 <= AO_SHIFT);
const _: () = assert!(MOVING_PHASES as usize + MAX_LIVE == 1 << HELD_BITS);
const _: () = assert!(HELD_SHIFT + HELD_BITS == MOVED_FACE_SHIFT);

/// How a moving part is held.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HeldBy {
    /// As every block in its state, those of this phase.
    Pose { phase: u8 },
    /// By a slot of its own.
    Slot(u16),
}

/// One face of a moving box in a cell: what its four corners share.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PartFace {
    pub cell: LocalPos,
    pub number: u16,
    pub face: Face,
    pub texture: FaceTexture,
    /// The number of the box' tint.
    pub tint: u16,
    /// As a vertex's: each a whole number of 15ths.
    pub light: [u8; 4],
    pub held: HeldBy,
}

impl PartFace {
    /// The three words of its corner on the far side of the axes `far` says.
    #[must_use]
    pub fn pack(&self, far: [bool; 3]) -> [u32; 3] {
        let [x, y, z] = [self.cell.x(), self.cell.y(), self.cell.z()].map(u32::from);
        let corner = (0_u32..)
            .zip(far)
            .fold(0, |bits, (axis, far)| bits | u32::from(far) << axis);
        let face = self.face as u32;
        let light = (0_u32..).zip(self.light).fold(0, |bits, (channel, light)| {
            bits | u32::from(light >> 4) << (4 * channel)
        });
        let held = match self.held {
            HeldBy::Pose { phase } => u32::from(phase % MOVING_PHASES),
            HeldBy::Slot(slot) => u32::from(MOVING_PHASES) + u32::from(slot),
        };
        [
            x | y << CELL_BITS
                | z << (2 * CELL_BITS)
                | u32::from(self.number) << BOX_SHIFT
                | corner << CORNER_SHIFT
                | (face & 3) << AO_SHIFT,
            MOVED
                | u32::from(self.texture.flags.0 & FLAG_BITS) << FLAGS_SHIFT
                | (u32::from(self.texture.layer) & NUMBER_MASK) << LAYER_SHIFT
                | (u32::from(self.tint) & NUMBER_MASK) << TINT_SHIFT,
            light
                | PART << MOVED_SHIFT
                | (held & ((1 << HELD_BITS) - 1)) << HELD_SHIFT
                | (face >> 2) << MOVED_FACE_SHIFT,
        ]
    }

    /// Back from three words, as `vertex.wesl` reads them, with the sides its corner is on;
    /// `None` for a vertex of anything else.
    #[cfg(test)]
    #[must_use]
    pub fn unpack(words: [u32; 3]) -> Option<(Self, [bool; 3])> {
        let bits = |word: u32, shift: u32, count: u32| word >> shift & ((1 << count) - 1);
        if bits(words[1], 0, 3) != MOVED || bits(words[2], MOVED_SHIFT, MOVED_BITS) != PART {
            return None;
        }
        let at = |axis: u32| bits(words[0], CELL_BITS * axis, CELL_BITS) as u16;
        let held = bits(words[2], HELD_SHIFT, HELD_BITS) as u16;
        let phases = u16::from(MOVING_PHASES);
        let face = bits(words[0], AO_SHIFT, 2) | bits(words[2], MOVED_FACE_SHIFT, 1) << 2;
        let part = Self {
            cell: LocalPos::new(at(0), at(1), at(2))?,
            number: bits(words[0], BOX_SHIFT, CORNER_SHIFT - BOX_SHIFT) as u16,
            face: *Face::ALL.get(face as usize)?,
            texture: FaceTexture {
                layer: bits(words[1], LAYER_SHIFT, super::NUMBER_BITS) as u16,
                flags: game_voxel::appearance::FaceFlags(bits(words[1], FLAGS_SHIFT, 5) as u8),
            },
            tint: (words[1] >> TINT_SHIFT) as u16,
            light: [0, 4, 8, 12].map(|shift| bits(words[2], shift, 4) as u8 * 17),
            held: held.checked_sub(phases).map_or(
                // Below the phases.
                HeldBy::Pose { phase: held as u8 },
                HeldBy::Slot,
            ),
        };
        let far = [0, 1, 2].map(|axis| bits(words[0], CORNER_SHIFT + axis, 1) == 1);
        Some((part, far))
    }
}

#[cfg(test)]
mod tests {
    use game_voxel::appearance::FaceFlags;

    use super::*;

    #[test]
    fn a_corner_of_a_part_round_trips_through_its_three_words() {
        let held = [
            HeldBy::Pose { phase: 0 },
            HeldBy::Pose { phase: 15 },
            HeldBy::Slot(0),
            HeldBy::Slot(MAX_LIVE as u16 - 1),
        ];
        let mut count = 0;
        for (n, face) in Face::ALL.into_iter().enumerate() {
            for (k, held) in held.into_iter().enumerate() {
                for corner in 0..8 {
                    let part = PartFace {
                        cell: LocalPos::new([0, 31, 7][n % 3], [31, 0][k % 2], 17).unwrap(),
                        number: [0, 1, 0x800, 0xfff][(n + k) % 4],
                        face,
                        texture: FaceTexture {
                            layer: [0, 0xfff, 0x555][(n + corner) % 3],
                            flags: FaceFlags((n * 7 + k) as u8 % 32),
                        },
                        tint: [0xfff, 0, 0xabc][k % 3],
                        light: [0, 17, 170, 255],
                        held,
                    };
                    let far = [0, 1, 2].map(|axis| corner >> axis & 1 == 1);
                    assert_eq!(PartFace::unpack(part.pack(far)), Some((part, far)));
                    count += 1;
                }
            }
        }
        assert_eq!(count, 6 * 4 * 8);
    }

    /// Neither a face moved by an `offset` nor a turned or still one reads as a part's.
    #[test]
    fn only_a_part_reads_as_one() {
        let vertex = super::super::TerrainVertex {
            sixteenths: [16, 32, 48],
            face: Face::PosZ,
            ao: 3,
            flags: 0,
            layer: 3,
            tint: 0,
            light: [255; 4],
        };
        assert_eq!(PartFace::unpack(vertex.pack()), None);
        let far = game_voxel::appearance::MAX_OFFSET.cast_signed();
        for away in [
            game_voxel::appearance::Away::By([-far, 0, far]),
            game_voxel::appearance::Away::Turned {
                column: [0, 2],
                sixteenths: 1,
            },
        ] {
            let words = super::super::moved(vertex.pack(), away);
            assert_eq!(PartFace::unpack(words), None, "{away:?}");
        }
    }

    #[test]
    fn the_shader_reads_a_part_where_it_is_written() {
        let shader = include_str!("../vertex.wesl");
        for line in [
            format!("const PART: u32 = {PART}u;"),
            format!("const PART_CELL_BITS: u32 = {CELL_BITS}u;"),
            format!("const PART_BOX_SHIFT: u32 = {BOX_SHIFT}u;"),
            format!("const PART_CORNER_SHIFT: u32 = {CORNER_SHIFT}u;"),
            format!("const PART_HELD_SHIFT: u32 = {HELD_SHIFT}u;"),
            format!("const PART_HELD_BITS: u32 = {HELD_BITS}u;"),
        ] {
            assert!(shader.contains(&line), "vertex.wesl lost `{line}`");
        }
    }
}

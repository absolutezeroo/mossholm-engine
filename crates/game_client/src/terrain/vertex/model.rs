//! A vertex of a free model (ADR 0076): a corner of the table of `terrain::models::table`, that
//! the vertex shader puts in its cell. It is written as a [`MOVED`] vertex with [`MODEL`] along x,
//! and in place of its position:
//!
//! - word 0: its cell in the chunk (5 bits an axis) and its corner's number (15 bits);
//! - word 1: in the place of its texture's quarter turns, which it has none of, those of the whole
//!   look about the middle of its cell (an `offset`'s `rotate`);
//! - over its light in word 2 and at the top of word 0, how far the look is moved: one number of
//!   13 bits, since the three distances take more bits apart than are left.

use game_voxel::{
    LocalPos,
    appearance::{FaceFlags, FaceTexture, MAX_MODEL_QUADS, MAX_OFFSET, Moved},
};

use super::part::{CELL_BITS, PART};
use super::{
    AO_SHIFT, FLAGS_SHIFT, LAYER_SHIFT, MOVED, MOVED_BIAS, MOVED_BITS, MOVED_SHIFT, NUMBER_MASK,
    TINT_SHIFT, TURNED,
};

/// What a vertex of a model holds in place of its distance along x.
pub const MODEL: u32 = 2;
/// Where the corner's number is in word 0, and its bits.
pub const CORNER_SHIFT: u32 = 3 * CELL_BITS;
pub const CORNER_BITS: u32 = 15;
/// Where the low bits of how far it is moved are in word 2, and how many: the others are the two
/// top bits of word 0.
pub const BY_SHIFT: u32 = MOVED_SHIFT + MOVED_BITS;
pub const BY_LOW_BITS: u32 = u32::BITS - BY_SHIFT;
/// The places a look may take along an axis.
pub const BY_PLACES: u32 = 2 * MAX_OFFSET as u32 + 1;

// No distance is `MODEL`, and every number fits.
const _: () = assert!(MODEL != TURNED && MODEL != PART);
const _: () = assert!(MOVED_BIAS - (MAX_OFFSET as i32) > MODEL.cast_signed());
const _: () = assert!(4 * MAX_MODEL_QUADS <= 1 << CORNER_BITS);
const _: () = assert!(CORNER_SHIFT + CORNER_BITS == AO_SHIFT);
const _: () = assert!(BY_PLACES.pow(3) <= 1 << (BY_LOW_BITS + u32::BITS - AO_SHIFT));

/// The flags a face of a model may have.
const FLAGS: u8 = FaceFlags::TINTED.0 | FaceFlags::OVERLAY.0;

/// A vertex of a model, unpacked.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ModelVertex {
    pub cell: LocalPos,
    /// Its place in the table of corners.
    pub corner: u16,
    pub texture: FaceTexture,
    /// The number of its block's tint.
    pub tint: u16,
    /// As a vertex's: each a whole number of 15ths.
    pub light: [u8; 4],
    /// Without a turn finer than a quarter's.
    pub moved: Moved,
}

impl ModelVertex {
    /// Its three words.
    #[must_use]
    pub fn pack(&self) -> [u32; 3] {
        let [x, y, z] = [self.cell.x(), self.cell.y(), self.cell.z()].map(u32::from);
        let light = (0_u32..).zip(self.light).fold(0, |bits, (channel, light)| {
            bits | u32::from(light >> 4) << (4 * channel)
        });
        let farthest = MAX_OFFSET.cast_signed();
        let by = self.moved.by.iter().rev().fold(0, |code, &by| {
            let place = by.clamp(-farthest, farthest) + farthest;
            code * BY_PLACES + u32::from(place.unsigned_abs())
        });
        let flags = u32::from(self.texture.flags.0 & FLAGS)
            | u32::from(self.moved.quarter_turns & 3) << FaceFlags::QUARTER_TURNS_SHIFT;
        [
            x | y << CELL_BITS
                | z << (2 * CELL_BITS)
                | (u32::from(self.corner) & ((1 << CORNER_BITS) - 1)) << CORNER_SHIFT
                | (by >> BY_LOW_BITS) << AO_SHIFT,
            MOVED
                | flags << FLAGS_SHIFT
                | (u32::from(self.texture.layer) & NUMBER_MASK) << LAYER_SHIFT
                | (u32::from(self.tint) & NUMBER_MASK) << TINT_SHIFT,
            // What does not fit is above: the shift leaves it out.
            light | MODEL << MOVED_SHIFT | by << BY_SHIFT,
        ]
    }

    /// Back from three words, as `vertex.wesl` reads them; `None` for a vertex of anything else.
    #[cfg(test)]
    #[must_use]
    pub fn unpack(words: [u32; 3]) -> Option<Self> {
        let bits = |word: u32, shift: u32, count: u32| word >> shift & ((1 << count) - 1);
        if bits(words[1], 0, 3) != MOVED || bits(words[2], MOVED_SHIFT, MOVED_BITS) != MODEL {
            return None;
        }
        let at = |axis: u32| bits(words[0], CELL_BITS * axis, CELL_BITS) as u16;
        let code = words[2] >> BY_SHIFT | (words[0] >> AO_SHIFT) << BY_LOW_BITS;
        let place = |of: u32| (of % BY_PLACES) as i8 - MAX_OFFSET.cast_signed();
        let flags = bits(words[1], FLAGS_SHIFT, 5) as u8;
        Some(Self {
            cell: LocalPos::new(at(0), at(1), at(2))?,
            corner: bits(words[0], CORNER_SHIFT, CORNER_BITS) as u16,
            texture: FaceTexture {
                layer: bits(words[1], LAYER_SHIFT, super::NUMBER_BITS) as u16,
                flags: FaceFlags(flags & FLAGS),
            },
            tint: (words[1] >> TINT_SHIFT) as u16,
            light: [0, 4, 8, 12].map(|shift| bits(words[2], shift, 4) as u8 * 17),
            moved: Moved {
                by: [
                    place(code),
                    place(code / BY_PLACES),
                    place(code / BY_PLACES / BY_PLACES),
                ],
                quarter_turns: flags >> FaceFlags::QUARTER_TURNS_SHIFT,
                sixteenths: 0,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use game_voxel::{Face, appearance::Away};

    use super::super::part::{HeldBy, PartFace};
    use super::super::{TerrainVertex, moved};
    use super::*;

    fn vertex() -> ModelVertex {
        ModelVertex {
            cell: LocalPos::new(31, 0, 17).unwrap(),
            corner: 0x5555,
            texture: FaceTexture {
                layer: 0xabc,
                flags: FaceFlags::TINTED,
            },
            tint: 0x123,
            light: [0, 17, 170, 255],
            moved: Moved::default(),
        }
    }

    #[test]
    fn a_vertex_of_a_model_round_trips_through_its_three_words() {
        let far = MAX_OFFSET.cast_signed();
        for x in -far..=far {
            for y in -far..=far {
                for z in -far..=far {
                    let one = ModelVertex {
                        moved: Moved {
                            by: [x, y, z],
                            quarter_turns: (x ^ z).cast_unsigned() & 3,
                            sixteenths: 0,
                        },
                        ..vertex()
                    };
                    assert_eq!(ModelVertex::unpack(one.pack()), Some(one));
                }
            }
        }
        for (corner, layer, flags) in [
            (0, 0, FaceFlags::default()),
            (0x7fff, 0xfff, FaceFlags::OVERLAY),
            (0x4000, 1, FaceFlags::TINTED.union(FaceFlags::OVERLAY)),
        ] {
            let one = ModelVertex {
                corner,
                texture: FaceTexture { layer, flags },
                ..vertex()
            };
            assert_eq!(ModelVertex::unpack(one.pack()), Some(one));
        }
    }

    /// Neither a still or moved face nor a moving part's reads as a model's, nor the other way.
    #[test]
    fn only_a_model_reads_as_one() {
        let still = TerrainVertex {
            sixteenths: [16, 32, 48],
            face: Face::PosZ,
            ao: 3,
            flags: 0,
            layer: 3,
            tint: 0,
            light: [255; 4],
        }
        .pack();
        let far = MAX_OFFSET.cast_signed();
        let turned = Away::Turned {
            column: [0, 2],
            sixteenths: 1,
        };
        let part = PartFace {
            cell: vertex().cell,
            number: 7,
            face: Face::PosY,
            texture: vertex().texture,
            tint: 0,
            light: [255; 4],
            held: HeldBy::Slot(3),
        };
        for words in [
            still,
            moved(still, Away::By([-far, 0, far])),
            moved(still, turned),
            part.pack([true; 3]),
        ] {
            assert_eq!(ModelVertex::unpack(words), None);
        }
        assert_eq!(PartFace::unpack(vertex().pack()), None);
    }

    #[test]
    fn the_shader_reads_a_model_where_it_is_written() {
        let shader = include_str!("../vertex.wesl");
        for line in [
            format!("const MODEL: u32 = {MODEL}u;"),
            format!("const MODEL_CORNER_SHIFT: u32 = {CORNER_SHIFT}u;"),
            format!("const MODEL_CORNER_BITS: u32 = {CORNER_BITS}u;"),
            format!("const MODEL_BY_SHIFT: u32 = {BY_SHIFT}u;"),
            format!("const MODEL_BY_LOW_BITS: u32 = {BY_LOW_BITS}u;"),
            format!("const MODEL_BY_PLACES: u32 = {BY_PLACES}u;"),
            format!("const MODEL_FARTHEST: f32 = {MAX_OFFSET}.0;"),
        ] {
            assert!(shader.contains(&line), "vertex.wesl lost `{line}`");
        }
    }
}

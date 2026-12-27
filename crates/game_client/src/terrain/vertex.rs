//! The packed terrain vertex (ADR 0022 amendment of 2026-12-21, the performance baseline's
//! first step: video memory at a view distance of 32 chunks): **12 bytes** in one `Uint32x3`
//! attribute, where the P6 layout took 28 in six attributes. `vertex.wesl` unpacks it for the
//! terrain's own vertex shader (`terrain.wesl`).
//!
//! - word 0: the position in sixteenths of a block, chunk-local `0..=512` per axis (10 bits
//!   each: corners and box models' sixteenths, exact), then the ambient occlusion `0..=3`
//!   (2 bits);
//! - word 1: the face (3 bits, `Face`'s index: the normal and the texture's axes follow from
//!   it), the face flags (5 bits: tinted, random rotation, overlay, two quarter turns), the
//!   texture's layer number (12 bits), the number of the block's tint (12 bits, in
//!   [`BlockTints`]);
//!   A texture that runs along a flow (ADR 0047, `FaceFlags::FLOWING`: only ever on a top
//!   face, of a fluid, which takes no occlusion) is written as face 6: a top, whose occlusion
//!   bits hold the flow's sixteenths of a turn on top of its quarter turns;
//! - word 2: the smooth light, red, green, blue block light and sky light, a byte each
//!   (`unpack4x8unorm`, as the `Unorm8x4` it was).
//!
//! A vertex drawn away from its position (a look with an `offset`, or turned by less than a
//! quarter turn, amendments of 2026-12-23, [`moved`]) is written as face 7. Only boxes are, which
//! take no occlusion and one light a cell: the occlusion bits hold the low two bits of its face,
//! and word 2 the four light levels (4 bits each), how far it is drawn along x, y and z
//! ([`MOVED_BITS`] each, over [`MOVED_BIAS`]), then its face's third bit. A turned one has
//! [`TURNED`] along x, which no distance is, and along y the turn and on which side of its cell
//! it is where it lies between two: enough to find the middle it turns about. Its position stays
//! the one in its place, where its UVs come from. A corner of a moving part (ADR 0059) is face 7
//! too, with another mark along x: [`part`]. So is a corner of a free model (ADR 0076): [`model`].
//!
//! The tiling UVs are not stored: the mesher's are the position along the face's texture
//! axes (`game_voxel::mesher::texture_axes`) plus a whole number constant over each quad, so the shader
//! takes the position along those axes, which a `Repeat` sampler draws the same (same
//! fractions, same derivatives, so the same mip). The tints come from one table (`BlockTints`,
//! 4 bytes per different tint, written when the appearances change).

use bevy::mesh::{MeshVertexAttribute, VertexFormat};
use bevy::prelude::*;
use bevy::render::storage::ShaderBuffer;
use game_voxel::{
    Face,
    appearance::{Away, BlockAppearances, FINE_TURNS, FaceFlags, MAX_TINTS},
};

pub mod model;
pub mod part;

/// The one attribute of a chunk mesh: `Uint32x3`, 12 bytes.
pub const TERRAIN_VERTEX: MeshVertexAttribute = MeshVertexAttribute::new(
    "Mossholm_TerrainVertex",
    0x4d4f_5353_5456_5458,
    VertexFormat::Uint32x3,
);

/// Its shader location in both terrain vertex shaders.
pub const TERRAIN_VERTEX_LOCATION: u32 = 0;

/// Bits of each word, mirrored by `vertex.wesl` (checked by a test).
pub const POSITION_BITS: u32 = 10;
pub const AO_SHIFT: u32 = 30;
pub const FLAGS_SHIFT: u32 = 3;
pub const LAYER_SHIFT: u32 = 8;
pub const TINT_SHIFT: u32 = 20;
/// Bits of a layer number, and of a tint number.
pub const NUMBER_BITS: u32 = 12;
const NUMBER_MASK: u32 = (1 << NUMBER_BITS) - 1;
// Every number the content and the appearances give fits.
const _: () = assert!(game_content::appearance::MAX_LAYER_NUMBERS <= 1 << NUMBER_BITS);
const _: () = assert!(MAX_TINTS <= 1 << NUMBER_BITS);
/// What the content report says a face costs at most: its vertices, then its indices (4 bytes
/// each in a mesh of more than 65,535 vertices, else 2).
const _: () = assert!(
    game_content::report::MESH_FACE_BYTES == 4 * size_of::<[u32; 3]>() + 6 * size_of::<u32>()
);
/// The face value of a top whose texture runs along a flow.
pub const FLOWING_TOP: u32 = 6;

/// The face value of a vertex drawn away from its position ([`moved`]).
pub const MOVED: u32 = 7;
/// Bits of each axis' distance, in sixteenths of a block, and what is added to it.
pub const MOVED_BITS: u32 = 5;
pub const MOVED_BIAS: i32 = 16;
/// Where the distances start in word 2, and where the face's third bit is.
pub const MOVED_SHIFT: u32 = 16;
pub const MOVED_FACE_SHIFT: u32 = 31;
/// What a turned vertex holds in place of its distance along x.
pub const TURNED: u32 = 0;
/// Where its distance along y holds, over the turn's two bits, whether it is on its cell's far
/// side along x, and along z.
pub const TURNED_FAR_X_SHIFT: u32 = 2;
pub const TURNED_FAR_Z_SHIFT: u32 = 3;
// Every distance the content gives fits, and none is `TURNED`.
const _: () = assert!((game_voxel::appearance::MAX_OFFSET as i32) < MOVED_BIAS);
const _: () = assert!(2 * MOVED_BIAS == 1 << MOVED_BITS);
// So does every turn.
const _: () = assert!(*FINE_TURNS.end() - *FINE_TURNS.start() < 1 << TURNED_FAR_X_SHIFT);

/// The face flags that fit the 5 bits they get.
const FLAG_BITS: u8 = 0b1_1111;
// Every flag `game_voxel` defines fits (tinted, random rotation, overlay, two turn bits), but a
// flow's three, which take the face and the occlusion.
const _: () = assert!(
    (FaceFlags::TINTED.0
        | FaceFlags::RANDOM_ROTATION.0
        | FaceFlags::OVERLAY.0
        | FaceFlags::QUARTER_TURNS_MASK)
        & !FLAG_BITS
        == 0
);

/// One vertex, unpacked: what the mesher gives a vertex, as integers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerrainVertex {
    /// Chunk-local position in sixteenths, `0..=512` per axis.
    pub sixteenths: [u16; 3],
    pub face: Face,
    /// `0..=3`.
    pub ao: u8,
    /// `FaceFlags`' bits: `0..=31`, or a top's `FaceFlags::with_flow`.
    pub flags: u8,
    /// The texture's layer number, on [`NUMBER_BITS`].
    pub layer: u16,
    /// The number of the block's tint (`BlockAppearances::tint_number`), on [`NUMBER_BITS`].
    pub tint: u16,
    /// Red, green, blue block light and sky light, `0..=255`.
    pub light: [u8; 4],
}

impl TerrainVertex {
    /// Its three words.
    #[must_use]
    pub fn pack(self) -> [u32; 3] {
        let [x, y, z] = self.sixteenths.map(u32::from);
        let mask = (1 << POSITION_BITS) - 1;
        let flows = FaceFlags(self.flags).contains(FaceFlags::FLOWING);
        debug_assert!(!flows || self.face == Face::PosY, "only a top runs");
        let (face, ao) = if flows {
            (FLOWING_TOP, self.flags >> FaceFlags::FLOW_FINE_SHIFT)
        } else {
            (self.face as u32, self.ao)
        };
        [
            (x & mask)
                | (y & mask) << POSITION_BITS
                | (z & mask) << (2 * POSITION_BITS)
                | u32::from(ao & 3) << AO_SHIFT,
            face | u32::from(self.flags & FLAG_BITS) << FLAGS_SHIFT
                | (u32::from(self.layer) & NUMBER_MASK) << LAYER_SHIFT
                | (u32::from(self.tint) & NUMBER_MASK) << TINT_SHIFT,
            u32::from_le_bytes(self.light),
        ]
    }

    /// Back from three words, as `vertex.wesl` reads them (`None` for a face past the seven):
    /// the shader's mirror, for the tests.
    #[cfg(test)]
    #[must_use]
    pub fn unpack(words: [u32; 3]) -> Option<Self> {
        let mask = (1 << POSITION_BITS) - 1;
        let position = |shift: u32| ((words[0] >> shift) & mask) as u16;
        let (face, ao) = (words[1] & 7, (words[0] >> AO_SHIFT) as u8);
        let flags = ((words[1] >> FLAGS_SHIFT) & u32::from(FLAG_BITS)) as u8;
        let (face, ao, flags) = if face == FLOWING_TOP {
            let flow = FaceFlags::FLOWING.0 | ao << FaceFlags::FLOW_FINE_SHIFT;
            (Face::PosY, 3, flags | flow)
        } else {
            (*Face::ALL.get(face as usize)?, ao, flags)
        };
        Some(Self {
            sixteenths: [
                position(0),
                position(POSITION_BITS),
                position(2 * POSITION_BITS),
            ],
            face,
            ao,
            flags,
            layer: ((words[1] >> LAYER_SHIFT) & NUMBER_MASK) as u16,
            tint: (words[1] >> TINT_SHIFT) as u16,
            light: words[2].to_le_bytes(),
        })
    }

    /// [`Self::unpack`] of any vertex, with how it is drawn away from its position ([`moved`]).
    #[cfg(test)]
    #[must_use]
    pub fn unpack_moved(words: [u32; 3]) -> Option<(Self, Option<Away>)> {
        if words[1] & 7 != MOVED {
            return Some((Self::unpack(words)?, None));
        }
        let face = words[0] >> AO_SHIFT | (words[2] >> MOVED_FACE_SHIFT) << 2;
        let fields = [0, 1, 2]
            .map(|axis| words[2] >> (MOVED_SHIFT + MOVED_BITS * axis) & ((1 << MOVED_BITS) - 1));
        let light = [0, 4, 8, 12].map(|shift| (words[2] >> shift & 15) as u8 * 17);
        let still = [
            words[0] | 3 << AO_SHIFT,
            words[1] & !7 | face,
            u32::from_le_bytes(light),
        ];
        if face >= FLOWING_TOP {
            return None;
        }
        let vertex = Self::unpack(still)?;
        let away = if fields[0] == TURNED {
            let far = |shift: u32| (fields[1] >> shift & 1) as u16;
            let cell = |at: u16, far: u16| (at / 16 - far) as u8;
            let turn = fields[1] & ((1 << TURNED_FAR_X_SHIFT) - 1);
            Away::Turned {
                column: [
                    cell(vertex.sixteenths[0], far(TURNED_FAR_X_SHIFT)),
                    cell(vertex.sixteenths[2], far(TURNED_FAR_Z_SHIFT)),
                ],
                sixteenths: turn as i8 + *FINE_TURNS.start(),
            }
        } else {
            Away::By(fields.map(|biased| (biased.cast_signed() - MOVED_BIAS) as i8))
        };
        Some((vertex, Some(away)))
    }
}

/// `words`, a packed vertex of a box, drawn `away` from its position.
#[must_use]
pub fn moved(words: [u32; 3], away: Away) -> [u32; 3] {
    let face = words[1] & 7;
    debug_assert!(face < FLOWING_TOP, "only a box is moved");
    // 17 times the level, in each byte.
    let levels = words[2].to_le_bytes().map(|light| u32::from(light >> 4));
    let light = (0_u32..)
        .zip(levels)
        .fold(0, |bits, (channel, level)| bits | level << (4 * channel));
    let fields = match away {
        Away::By(by) => by.map(|by| (i32::from(by) + MOVED_BIAS).cast_unsigned()),
        Away::Turned { column, sixteenths } => {
            let turn = (i32::from(sixteenths) - i32::from(*FINE_TURNS.start())).cast_unsigned();
            // On the side its cell shares with the next: its position is the next one's first.
            let far = |cell: u8, shift: u32| {
                let at = words[0] >> shift & ((1 << POSITION_BITS) - 1);
                u32::from(at / 16 > u32::from(cell))
            };
            let far_x = far(column[0], 0) << TURNED_FAR_X_SHIFT;
            let far_z = far(column[1], 2 * POSITION_BITS) << TURNED_FAR_Z_SHIFT;
            [TURNED, turn | far_x | far_z, 0]
        }
    };
    let fields = (0_u32..).zip(fields).fold(0, |bits, (axis, field)| {
        bits | (field & ((1 << MOVED_BITS) - 1)) << (MOVED_SHIFT + MOVED_BITS * axis)
    });
    [
        words[0] & !(3 << AO_SHIFT) | (face & 3) << AO_SHIFT,
        words[1] & !7 | MOVED,
        light | fields | (face >> 2) << MOVED_FACE_SHIFT,
    ]
}

/// How many of the packed `vertices`, four a face, are of faces that lie on the grid of the
/// blocks, drawn in their place and whose texture runs along no flow: those a lighter vertex would
/// hold (ADR 0090).
#[must_use]
pub fn on_the_grid(vertices: &[[u32; 3]]) -> usize {
    // A whole block is sixteen sixteenths: the low bits of each coordinate are then none.
    const WITHIN: u32 = 15 | 15 << POSITION_BITS | 15 << (2 * POSITION_BITS);
    let (faces, _) = vertices.as_chunks::<4>();
    let whole = |[at, look, _]: &[u32; 3]| at & WITHIN == 0 && look & 7 < FLOWING_TOP;
    4 * faces.iter().filter(|face| face.iter().all(whole)).count()
}

/// The face whose outward normal is the mesher's axis-aligned unit `normal`.
#[must_use]
pub fn face_of(normal: [f32; 3]) -> Face {
    let offset = normal.map(|c| c.round() as i32);
    Face::ALL
        .into_iter()
        .find(|face| face.offset() == offset)
        .unwrap_or(Face::PosY)
}

/// A chunk-local coordinate in sixteenths: the mesher's corners are multiples of 1/16 in
/// `0..=32` (whole blocks, and box models' sixteenths).
#[must_use]
pub fn sixteenths(position: [f32; 3]) -> [u16; 3] {
    position.map(|c| {
        let sixteenths = (c * 16.0).round();
        debug_assert!(
            (0.0..=512.0).contains(&sixteenths) && sixteenths / 16.0 == c,
            "{c} is not a multiple of 1/16 in 0..=32: the packed terrain vertex cannot hold it"
        );
        sixteenths.clamp(0.0, 512.0) as u16
    })
}

/// Every tint number's colour, as the shader reads it (`vertex.wesl`): the sRGB bytes in the low
/// three bytes. One entry per possible number, so the buffer never changes size (a new size makes
/// Bevy build a new GPU buffer and every bind group again).
pub const TINT_ENTRIES: usize = MAX_TINTS;

/// The tint table's buffer, shared by both terrain materials at binding 112.
#[derive(Resource, Debug, Clone)]
pub struct BlockTints(pub Handle<ShaderBuffer>);

/// The table of `appearances`' tints, by number; white past the last.
#[must_use]
pub fn tint_table(appearances: &BlockAppearances) -> Vec<u32> {
    let tints = appearances.tints().iter().copied();
    tints
        .chain(std::iter::repeat([255; 3]))
        .take(TINT_ENTRIES)
        .map(|[r, g, b]| u32::from_le_bytes([r, g, b, 0]))
        .collect()
}

#[cfg(test)]
mod tests;

//! What each `BlockId` *looks like* to the mesher: one texture array layer and shading flags
//! per face (ADR 0022). Client-only data, resolved by `game_content` from the pack's
//! `assets/blocks/` files; this crate only knows plain layer numbers, never images.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::BlockId;
use crate::chunk::storage::ChunkStorage;
use crate::emission::MAX_LIGHT_LEVEL;
use crate::shape::{CONNECTION_VARIANTS, CellTurn, ShapeVariant};
use crate::spatial::coords::BlockPos;
use crate::spatial::face::Face;
use crate::tiles::{JoinedSides, Joins, Tiled};

pub use axes::texture_axes;
pub(crate) use axes::{FACES, FaceAxes, direction_face};
pub use model::{
    MAX_CHUNK_MODEL_QUADS, MAX_MODEL_QUADS, MODEL_NORMAL_UNITS, MODEL_UNITS, ModelCorner,
    ModelFace, ModelLooks, ModelQuad, ModelState, NumberedFace,
};
pub use moving::{
    Ease, EaseCurve, MAX_MOVING_BOXES, MAX_MOVING_PARTS, MAX_POSES, MOVING_PHASES, MOVING_UNITS,
    MovingBox, MovingLooks, MovingRender, MovingState, Pose, PoseClip, PoseKey, Stance,
};
pub use offset::{Away, FINE_TURN_COS_SIN, FINE_TURNS, MAX_OFFSET, Moved, Offset};

mod axes;
mod model;
mod moving;
mod offset;

/// Layer of the engine's "missing texture" pattern, drawn for any id without appearance
/// (removed pack, unknown id). Pack textures start at layer 1.
pub const MISSING_TEXTURE_LAYER: u16 = 0;

/// How the shader shades one face. A bit set: it travels to the GPU as a small integer.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub struct FaceFlags(pub u8);

impl FaceFlags {
    /// The texture is multiplied by the block's tint (`COLOR.rgb`, ADR 0019 amended by 0022).
    pub const TINTED: Self = Self(1 << 0);
    /// The terrain fragment shader turns the texture by [`random_quarter_turns`] of the block
    /// the fragment belongs to (ADR 0022, amendment of 2026-12-09). The mesher sets it from
    /// [`BlockAppearance::random_rotation`] and leaves the UVs unrotated, so faces that only
    /// differ by their quarter turns carry identical vertex data (a greedy mesher can merge
    /// them).
    pub const RANDOM_ROTATION: Self = Self(1 << 1);
    /// The face's layer is an overlaid layer (ADR 0022 stage B, amendment of 2026-12-12): a
    /// base texture with an overlay drawn over it, the overlay's coverage kept in the alpha
    /// channel. The shader multiplies only the covered texels by the block's tint (a tinted
    /// fringe along the top of a side over its untinted base) and draws the face opaque.
    pub const OVERLAY: Self = Self(1 << 2);
    /// Bits 3 and 4: fixed quarter turns of the face's texture (`0..4`, ADR 0033):
    /// an oriented block's faces turned to follow its orientation (the sides of a block
    /// lying along x or z). The shader adds them to the random turns of a
    /// [`FaceFlags::RANDOM_ROTATION`] face.
    pub const QUARTER_TURNS_SHIFT: u8 = 3;
    /// The two bits of [`FaceFlags::QUARTER_TURNS_SHIFT`].
    pub const QUARTER_TURNS_MASK: u8 = 0b11 << Self::QUARTER_TURNS_SHIFT;

    /// The texture runs along a flow (ADR 0047): turned by the sixteenths of a turn of
    /// [`FaceFlags::flow`], over the whole chunk rather than inside each block.
    pub const FLOWING: Self = Self(1 << 5);
    /// On a mesh of the far view (ADR 0046) only, whose faces are never turned at random: a look
    /// drawn blended near, opaque there over the bottom its light tells (`SeenBottom`).
    pub const SEEN_THROUGH: Self = Self::RANDOM_ROTATION;
    /// Bits 6 and 7: the sixteenths of a turn a flow adds to the quarter turns.
    pub const FLOW_FINE_SHIFT: u8 = 6;

    /// These flags for a texture that flows `direction` sixteenths of a turn (modulo 16) from
    /// the bottom of the texture, turning as the quarter turns do: on a top face 0 flows
    /// towards +Z, 4 towards -X. Replaces the fixed quarter turns and the random ones.
    #[must_use]
    pub const fn with_flow(self, direction: u8) -> Self {
        let turned = self.with_quarter_turns(direction >> 2);
        let kept = turned.0 & 0b1_1111 & !Self::RANDOM_ROTATION.0;
        Self(kept | Self::FLOWING.0 | (direction & 3) << Self::FLOW_FINE_SHIFT)
    }

    /// The direction these flags flow in (`0..16`), `None` for a texture that does not.
    #[must_use]
    pub const fn flow(self) -> Option<u8> {
        if self.contains(Self::FLOWING) {
            Some(self.quarter_turns() << 2 | self.0 >> Self::FLOW_FINE_SHIFT)
        } else {
            None
        }
    }

    /// These flags with `turns` (modulo 4) fixed quarter turns in place of any earlier.
    #[must_use]
    pub const fn with_quarter_turns(self, turns: u8) -> Self {
        Self((self.0 & !Self::QUARTER_TURNS_MASK) | ((turns & 0b11) << Self::QUARTER_TURNS_SHIFT))
    }

    /// The fixed quarter turns these flags hold (`0..4`).
    #[must_use]
    pub const fn quarter_turns(self) -> u8 {
        (self.0 & Self::QUARTER_TURNS_MASK) >> Self::QUARTER_TURNS_SHIFT
    }

    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

/// One face of a block: its texture array layer and its flags.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub struct FaceTexture {
    pub layer: u16,
    pub flags: FaceFlags,
}

/// How one block is drawn.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct BlockAppearance {
    /// Indexed by `Face as usize` (`NegX`, `PosX`, `NegY`, `PosY`, `NegZ`, `PosZ`).
    pub faces: [FaceTexture; 6],
    /// sRGB tint of the faces flagged [`FaceFlags::TINTED`]: the block's default tint until
    /// biome tint exists (ADR 0019), white when nothing is tinted.
    pub tint: [u8; 3],
    /// Indexed by `Face as usize`: faces whose texture turns by [`random_quarter_turns`] of
    /// the block's position, to break the grid look of a large flat surface. Only for textures
    /// with no up direction (no baked light from above). The mesher marks these faces
    /// [`FaceFlags::RANDOM_ROTATION`]; the shader does the turning.
    pub random_rotation: [bool; 6],
}

impl BlockAppearance {
    /// The missing-texture pattern on every face, untinted.
    pub const MISSING: Self = Self {
        faces: [FaceTexture {
            layer: MISSING_TEXTURE_LAYER,
            flags: FaceFlags(0),
        }; 6],
        tint: [255; 3],
        random_rotation: [false; 6],
    };

    pub fn face(&self, face: Face) -> FaceTexture {
        self.faces[face as usize]
    }

    /// This look with each world face showing the face that `turn` brings there, its image
    /// turned by the quarter turns that carry it as `rotation` (`turn` without its flip: an image
    /// is never mirrored) carries the face.
    #[must_use]
    pub fn turned(self, turn: CellTurn, rotation: CellTurn) -> Self {
        if turn == CellTurn::IDENTITY {
            return self;
        }
        let mut turned = self;
        for world in Face::ALL {
            // The face shown there, and the face the rotation alone brings there (the same
            // unless flipped).
            let brought =
                |by: CellTurn| Face::ALL.into_iter().find(|&local| by.face(local) == world);
            let (Some(source), Some(rotated)) = (brought(turn), brought(rotation)) else {
                continue;
            };
            let texture = self.face(source);
            let turns = image_turns(rotation, rotated, world);
            turned.faces[world as usize] = FaceTexture {
                layer: texture.layer,
                flags: texture
                    .flags
                    .with_quarter_turns(texture.flags.quarter_turns() + turns),
            };
            turned.random_rotation[world as usize] = self.random_rotation[source as usize];
        }
        turned
    }
}

/// The quarter turns that draw the image of local face `local`, turned by `rotation` onto
/// world face `world`, as the turn carries it: the world face's own image axes (the mesher's,
/// [`texture_axes`]), turned a quarter at a time as the shader does ((right, down) becomes
/// (down, -right)), until they are the local image's axes carried by `rotation`. A rotation
/// always finds one; 0 otherwise.
fn image_turns(rotation: CellTurn, local: Face, world: Face) -> u8 {
    let (right, down) = texture_axes(local);
    let wanted = (rotation.face(right), rotation.face(down));
    let mut axes = texture_axes(world);
    for turns in 0..4 {
        if axes == wanted {
            return turns;
        }
        axes = (axes.1, axes.0.opposite());
    }
    0
}

/// What a fluid (ADR 0047) looks like beside its textures. The default, for a fluid whose pack
/// says nothing (and for any block): opaque, with a thick black fog.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FluidLook {
    /// Drawn blended, by its texture's alpha, instead of opaque.
    pub translucent: bool,
    /// sRGB colour of the fog around an eye in the fluid.
    pub fog_color: [u8; 3],
    /// How far an eye in the fluid sees, in blocks: the fog is full there.
    pub fog_distance: u16,
    /// The texture layer of its sides and of a surface that flows, running along the flow; `None`:
    /// its still textures everywhere.
    pub flow: Option<u16>,
    /// The sky light its bottom gets (`BlockRegistry::sky_cap`).
    pub sky_light: u8,
}

impl Default for FluidLook {
    fn default() -> Self {
        Self {
            translucent: false,
            fog_color: [0; 3],
            fog_distance: 4,
            flow: None,
            sky_light: MAX_LIGHT_LEVEL,
        }
    }
}

/// One appearance per connected variant of a state, indexed by its mask (ADR 0022 amendment
/// of 2026-12-21: a tapered stack's base, middle and tip each drawn with their own textures).
/// Their tint is the state's own: the terrain shader reads tints by block id.
pub type VariantAppearances = [BlockAppearance; CONNECTION_VARIANTS];

/// A branching state's look lying along x, then along z (ADR 0022 amendment
/// of 2026-12-21): its own look turned as a block's `axis` turns it, so each box of a branch
/// shows its look (a side texture's grain) along the box's long axis.
pub type LyingAppearances = [BlockAppearance; 2];

/// Appearances indexed by `BlockId`, built once at load like the `BlockRegistry`.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct BlockAppearances {
    blocks: Vec<BlockAppearance>,
    /// Indexed by `BlockId` like `blocks`, and empty when no state has variants: the states
    /// whose connected variants each have their own look.
    variants: Vec<Option<Box<VariantAppearances>>>,
    /// Indexed by `BlockId` like `blocks`, and empty when no state has them: the branching
    /// states' looks lying along x and z.
    lying: Vec<Option<Box<LyingAppearances>>>,
    /// Indexed by `BlockId` like `blocks`, and empty when no state has one: the fluids' looks.
    fluids: Vec<Option<FluidLook>>,
    /// Indexed by `BlockId` like `blocks`, and empty when no state is: the blocks drawn blended.
    translucent: Vec<bool>,
    /// Indexed by `BlockId` like `blocks`, and empty when no state is: the blocks with holes
    /// drawn without them from afar. Shared with the samples meshed so.
    filled_afar: Arc<[bool]>,
    /// Indexed by layer number, and empty when no texture is tiled.
    tiled: Vec<Option<Tiled>>,
    /// Indexed by `BlockId` like `blocks`, and empty when no state joins others: a type's
    /// states share theirs.
    joins: Vec<Option<Arc<Joins>>>,
    /// Indexed by `BlockId` like `blocks`, and empty when no state has one.
    offsets: Vec<Option<Offset>>,
    /// Indexed by `BlockId` like `blocks`, and empty when no state has one: the sixteenths of a
    /// turn its look makes past its shapes' quarter turns ([`FINE_TURNS`]).
    turns: Vec<i8>,
    moving: MovingLooks,
    models: ModelLooks,
    /// The tints of `blocks` and of the moving boxes, each once, white first; at most
    /// [`MAX_TINTS`].
    tints: Vec<[u8; 3]>,
    /// Each block's place in `tints`.
    tint_of: Vec<u16>,
    /// Each moving box's.
    moving_tint_of: Vec<u16>,
    /// The blocks whose tint found no place in `tints`.
    untinted: usize,
}

/// Most different tints of one registry's blocks: what a terrain vertex can number (ADR 0022
/// stage C). Past it a block is drawn untinted ([`BlockAppearances::untinted`]).
pub const MAX_TINTS: usize = 1 << 12;

impl BlockAppearances {
    /// `appearances[i]` is the look of `BlockId(i)`.
    pub fn new(appearances: Vec<BlockAppearance>) -> Self {
        let mut tints = vec![BlockAppearance::MISSING.tint];
        let mut untinted = 0;
        let wanted = appearances.iter().map(|look| look.tint);
        let tint_of = number_tints(&mut tints, wanted, &mut untinted);
        Self {
            blocks: appearances,
            tints,
            tint_of,
            untinted,
            ..Self::default()
        }
    }

    /// How many blocks are drawn white because the registry has more than [`MAX_TINTS`] tints.
    #[must_use]
    pub const fn untinted(&self) -> usize {
        self.untinted
    }

    /// The different tints of the blocks and of their moving parts, white first
    /// ([`Self::tint_number`], [`Self::moving_tint_number`]).
    pub fn tints(&self) -> &[[u8; 3]] {
        &self.tints
    }

    /// The place of `id`'s tint in [`Self::tints`]: 0, white, for an unknown block.
    pub fn tint_number(&self, id: BlockId) -> u16 {
        self.tint_of
            .get(usize::from(id.0))
            .copied()
            .unwrap_or_default()
    }

    /// These appearances with `tiled[l]`, when given, the tiles of layer number `l`, and
    /// `joins[i]` who `BlockId(i)` joins (ADR 0022 stage C). A tiled texture on a block that
    /// joins nobody shows its lone tile.
    #[must_use]
    pub fn with_joins(mut self, tiled: Vec<Option<Tiled>>, joins: Vec<Option<Arc<Joins>>>) -> Self {
        self.tiled = if tiled.iter().any(Option::is_some) {
            tiled
        } else {
            Vec::new()
        };
        self.joins = if joins.iter().any(Option::is_some) {
            joins
        } else {
            Vec::new()
        };
        self
    }

    /// Who `id` joins.
    #[inline]
    pub fn joins(&self, id: BlockId) -> Option<&Joins> {
        self.joins.get(usize::from(id.0))?.as_deref()
    }

    /// The tiles of layer number `layer`.
    #[inline]
    pub fn tiled(&self, layer: u16) -> Option<Tiled> {
        self.tiled.get(usize::from(layer)).copied().flatten()
    }

    /// `texture`, a face of `id`, joined on every side: how a surface seen from far shows it.
    #[must_use]
    pub fn joined_everywhere(&self, id: BlockId, mut texture: FaceTexture) -> FaceTexture {
        if let (Some(tiled), Some(_)) = (self.tiled(texture.layer), self.joins(id)) {
            texture.layer = tiled.first + tiled.method.tile(JoinedSides(u8::MAX));
        }
        texture
    }

    /// These appearances with `fluids[i]`, when given, the fluid look of `BlockId(i)`.
    #[must_use]
    pub fn with_fluids(mut self, fluids: Vec<Option<FluidLook>>) -> Self {
        self.fluids = if fluids.iter().any(Option::is_some) {
            fluids
        } else {
            Vec::new()
        };
        self
    }

    /// These appearances with the look of `BlockId(i)` blended with what lies behind it, by its
    /// textures' alpha, where `translucent[i]`: never of a block that hides its neighbours' faces.
    /// A fluid says it in its [look](FluidLook::translucent).
    #[must_use]
    pub fn with_translucent(mut self, translucent: Vec<bool>) -> Self {
        self.translucent = if translucent.contains(&true) {
            translucent
        } else {
            Vec::new()
        };
        self
    }

    /// Whether the block `id` is drawn blended ([`Self::with_translucent`]).
    #[inline]
    pub fn is_translucent(&self, id: BlockId) -> bool {
        self.translucent
            .get(usize::from(id.0))
            .copied()
            .unwrap_or_default()
    }

    /// These appearances with the holes of `BlockId(i)` closed when its chunk is seen from afar
    /// (`PaddedChunk::from_afar`), where `filled[i]`: only of a cutout block drawn as a cube.
    #[must_use]
    pub fn with_filled_afar(mut self, filled: Vec<bool>) -> Self {
        self.filled_afar = if filled.contains(&true) {
            filled.into()
        } else {
            Arc::default()
        };
        self
    }

    /// Whether the holes of `id` are closed from afar ([`Self::with_filled_afar`]).
    #[inline]
    pub fn is_filled_afar(&self, id: BlockId) -> bool {
        self.filled_afar
            .get(usize::from(id.0))
            .copied()
            .unwrap_or_default()
    }

    /// [`Self::is_filled_afar`] of every block, by id; empty when none is.
    pub(crate) const fn filled_afar(&self) -> &Arc<[bool]> {
        &self.filled_afar
    }

    /// Whether `blocks`, a chunk's, may hold one whose holes are closed from afar: its mesh then
    /// depends on how far it is seen from. Reads its palette alone; `true` for a chunk of so many
    /// blocks that it has none.
    pub fn changes_afar(&self, blocks: &ChunkStorage) -> bool {
        !self.filled_afar.is_empty()
            && blocks
                .palette()
                .is_none_or(|palette| palette.iter().any(|&id| self.is_filled_afar(id)))
    }

    /// These appearances with `offsets[i]`, when given, how the look of `BlockId(i)` stands in
    /// its cell: only for a state it [suits](Offset::suits).
    #[must_use]
    pub fn with_offsets(mut self, offsets: Vec<Option<Offset>>) -> Self {
        self.offsets = if offsets.iter().any(Option::is_some) {
            offsets
        } else {
            Vec::new()
        };
        self
    }

    /// These appearances with `turns[i]`, the sixteenths of a turn (one of [`FINE_TURNS`]) the
    /// look of `BlockId(i)` makes about the middle of its cell, past the quarter turns its
    /// shapes made: only for a state it [suits](Offset::suits). Such a look has no offset.
    #[must_use]
    pub fn with_turns(mut self, turns: Vec<i8>) -> Self {
        self.turns = if turns.iter().any(|&turn| turn != 0) {
            turns
        } else {
            Vec::new()
        };
        self
    }

    /// These appearances with the parts of the blocks' looks that move (ADR 0059).
    #[must_use]
    pub fn with_moving(mut self, moving: MovingLooks) -> Self {
        let tints = moving.boxes().iter().map(|one| one.tint);
        self.moving_tint_of = number_tints(&mut self.tints, tints, &mut self.untinted);
        self.moving = moving;
        self
    }

    /// The place in [`Self::tints`] of the tint of moving box `number`.
    pub fn moving_tint_number(&self, number: u16) -> u16 {
        self.moving_tint_of
            .get(usize::from(number))
            .copied()
            .unwrap_or_default()
    }

    /// What moves of the blocks' looks.
    #[inline]
    pub fn moving(&self) -> &MovingLooks {
        &self.moving
    }

    /// These appearances with the blocks' free models (ADR 0076).
    #[must_use]
    pub fn with_models(mut self, models: ModelLooks) -> Self {
        self.models = models;
        self
    }

    /// The free models of the blocks' looks.
    #[inline]
    pub fn models(&self) -> &ModelLooks {
        &self.models
    }

    /// Whether the shape of `id` is not drawn: its moving parts or its model are the whole of its
    /// look. A look that lost its model has its shape instead.
    #[inline]
    pub fn hides_shape(&self, id: BlockId) -> bool {
        (self.moving.is_alone(id) || self.models.is_alone(id)) && !self.models.is_lost(id)
    }

    /// Where the look of `id` at `pos` stands: straight in its place without an [`Offset`] nor a
    /// turn of its own. A cell of two parts keeps both in theirs, whatever this says.
    #[inline]
    pub fn moved(&self, id: BlockId, pos: BlockPos) -> Moved {
        let index = usize::from(id.0);
        let sixteenths = self.turns.get(index).copied().unwrap_or_default();
        if sixteenths != 0 {
            return Moved {
                sixteenths,
                ..Moved::default()
            };
        }
        self.offsets
            .get(index)
            .copied()
            .flatten()
            .map(|offset| offset.at(pos))
            .unwrap_or_default()
    }

    /// Whether `id` is a fluid with a look of its own.
    pub fn is_fluid(&self, id: BlockId) -> bool {
        matches!(self.fluids.get(usize::from(id.0)), Some(Some(_)))
    }

    /// The fluid look of `id`, the default without one.
    pub fn fluid(&self, id: BlockId) -> FluidLook {
        self.fluids
            .get(usize::from(id.0))
            .copied()
            .flatten()
            .unwrap_or_default()
    }

    /// These appearances with `variants[i]`, when given, the look of each connected variant of
    /// `BlockId(i)` in place of its own (`None` everywhere is the same as [`Self::new`]).
    #[must_use]
    pub fn with_variants(mut self, variants: Vec<Option<Box<VariantAppearances>>>) -> Self {
        self.variants = if variants.iter().any(Option::is_some) {
            variants
        } else {
            Vec::new()
        };
        self
    }

    /// These appearances with `lying[i]`, when given, the looks of `BlockId(i)` lying along x
    /// and z (a branching state's), read by [`Self::get_along`].
    #[must_use]
    pub fn with_lying(mut self, lying: Vec<Option<Box<LyingAppearances>>>) -> Self {
        self.lying = if lying.iter().any(Option::is_some) {
            lying
        } else {
            Vec::new()
        };
        self
    }

    /// Appearance of `id` lying along `axis` (0 x, 1 y, 2 z): its lying look along x or z when
    /// it has them, else [`Self::get`] (upright).
    pub fn get_along(&self, id: BlockId, axis: usize) -> BlockAppearance {
        let slot = match axis {
            0 => Some(0),
            2 => Some(1),
            _ => None,
        };
        slot.and_then(|slot| {
            self.lying
                .get(usize::from(id.0))
                .and_then(Option::as_deref)
                .and_then(|looks| looks.get(slot))
                .copied()
        })
        .unwrap_or_else(|| self.get(id))
    }

    /// Appearance of `id`; [`BlockAppearance::MISSING`] past the end, so an unknown id is
    /// visibly wrong instead of invisible.
    pub fn get(&self, id: BlockId) -> BlockAppearance {
        self.blocks
            .get(usize::from(id.0))
            .copied()
            .unwrap_or(BlockAppearance::MISSING)
    }

    /// Appearance of `id` drawn as `variant`: its connected variant's own look when it has
    /// variants, else [`Self::get`] (a corner, a connected block's arms, no variant).
    pub fn get_variant(&self, id: BlockId, variant: Option<ShapeVariant>) -> BlockAppearance {
        let own = match variant {
            Some(ShapeVariant::Connected(mask)) => self
                .variants
                .get(usize::from(id.0))
                .and_then(Option::as_deref)
                .and_then(|looks| looks.get(usize::from(mask)))
                .copied(),
            Some(ShapeVariant::Corner(_) | ShapeVariant::Branch { .. }) | None => None,
        };
        own.unwrap_or_else(|| self.get(id))
    }

    pub fn len(&self) -> usize {
        self.blocks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }
}

/// The place in `tints` of each tint of `wanted`, added there when new; white, the first, past
/// [`MAX_TINTS`].
fn number_tints(
    tints: &mut Vec<[u8; 3]>,
    wanted: impl Iterator<Item = [u8; 3]>,
    untinted: &mut usize,
) -> Vec<u16> {
    // Below `MAX_TINTS`.
    let mut numbers: BTreeMap<[u8; 3], u16> = (0..).zip(&*tints).map(|(n, &t)| (t, n)).collect();
    wanted
        .map(|tint| {
            if let Some(&number) = numbers.get(&tint) {
                return number;
            }
            if tints.len() >= MAX_TINTS {
                *untinted += 1;
                return 0;
            }
            let number = tints.len() as u16;
            tints.push(tint);
            numbers.insert(tint, number);
            number
        })
        .collect()
}

/// The share of a scattered clip the block at `pos` is ahead by: 0 to [`MOVING_PHASES`], left
/// out. Other bits of the hash than the quarter turns' and the offsets'.
#[must_use]
pub fn moving_phase(pos: BlockPos) -> u8 {
    // Four bits.
    (block_hash(pos) >> 26 & u32::from(MOVING_PHASES - 1)) as u8
}

/// Quarter turns (`0..4`) of the randomly rotated faces of the block at `pos`.
///
/// The reference implementation: the terrain fragment shader (`game_client`'s
/// `terrain.wesl`, function of the same name) computes the same value bit for bit from the
/// fragment's block, and both are pinned by the same table of positions.
///
/// A fixed integer hash of the world position (Minecraft's random block rotation, ADR 0022
/// stage C): the same block always looks the same, whatever the chunk, session or platform,
/// and the mesher stays a pure function. No world seed: the look is purely visual, and
/// sending the seed to clients would let them predict where generation hid blocks.
/// Changing the constants reshuffles every rotated face of every world (pinned by a test).
#[must_use]
pub fn random_quarter_turns(pos: BlockPos) -> u8 {
    // The top two bits: 0..=3, fits in u8.
    (block_hash(pos) >> 30) as u8
}

/// The hash of a block's position: 32 well mixed bits. The terrain shader's function of the same
/// name gives the same ones.
fn block_hash(pos: BlockPos) -> u32 {
    // Each axis times an odd constant (distinct per axis, so mirrored positions differ), then
    // murmur3's 32-bit finalizer to spread the bits. `cast_unsigned` keeps the bits of
    // negative coordinates.
    let mut h = pos.x.cast_unsigned().wrapping_mul(0x9e37_79b1)
        ^ pos.y.cast_unsigned().wrapping_mul(0x85eb_ca77)
        ^ pos.z.cast_unsigned().wrapping_mul(0xc2b2_ae3d);
    h ^= h >> 16;
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 13;
    h = h.wrapping_mul(0xc2b2_ae35);
    h ^ (h >> 16)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quarter_turns_live_in_two_bits_beside_the_other_flags() {
        let flags = FaceFlags::TINTED.union(FaceFlags::OVERLAY);
        for turns in 0..8u8 {
            let turned = flags.with_quarter_turns(turns);
            assert_eq!(turned.quarter_turns(), turns % 4);
            assert!(turned.contains(flags));
            assert_eq!(turned.with_quarter_turns(0), flags);
        }
        assert_eq!(FaceFlags::QUARTER_TURNS_MASK, 0b1_1000);
    }

    /// `(x, y, z, quarter turns)`. Stable across runs and platforms: changing the hash
    /// changes how every world looks. `game_client`'s `terrain.wesl` lists the same table for
    /// its port of the hash (checked against this function by a `game_client` test).
    /// Negative coordinates and the `i32` extremes cover the shader's `bitcast<u32>`, which
    /// must keep the bits as `cast_unsigned` does.
    const PINNED_QUARTER_TURNS: [(i32, i32, i32, u8); 14] = [
        (0, 0, 0, 0),
        (1, 0, 0, 0),
        (0, 1, 0, 2),
        (0, 0, 1, 2),
        (-1, 64, -1, 2),
        (1_000_000, -64, -1_000_000, 1),
        (-1, -1, -1, 3),
        (-2, 5, 3, 2),
        (7, -3, -9, 2),
        (-32_768, -64, 32_767, 3),
        (32_767, 319, -32_768, 1),
        (-17, 70, -250, 0),
        (123, -45, 678, 0),
        (i32::MIN, 0, i32::MAX, 1),
    ];

    #[test]
    fn quarter_turns_are_pinned_per_position() {
        for (x, y, z, turns) in PINNED_QUARTER_TURNS {
            assert_eq!(
                random_quarter_turns(BlockPos::new(x, y, z)),
                turns,
                "({x}, {y}, {z})"
            );
        }
        // Every value occurs, so a port stuck on one value cannot match the table.
        for value in 0..4 {
            assert!(PINNED_QUARTER_TURNS.iter().any(|p| p.3 == value), "{value}");
        }
    }

    #[test]
    fn quarter_turns_are_roughly_uniform_on_a_grid() {
        // Horizontal 64 x 64 planes at a few heights, across negative coordinates, plus a
        // vertical wall: each of the 4 values within 10 % of a quarter.
        let planes = [-64, -1, 0, 63].map(|y| {
            let mut counts = [0u32; 4];
            for x in -32..32 {
                for z in -32..32 {
                    counts[usize::from(random_quarter_turns(BlockPos::new(x, y, z)))] += 1;
                }
            }
            counts
        });
        let mut wall = [0u32; 4];
        for x in -32..32 {
            for y in -32..32 {
                wall[usize::from(random_quarter_turns(BlockPos::new(x, y, 7)))] += 1;
            }
        }
        for counts in planes.iter().chain([&wall]) {
            for &n in counts {
                assert!((922..=1126).contains(&n), "{counts:?}");
            }
        }
        // Neighbours along each axis differ often: no stripes.
        let changes = |step: [i32; 3]| {
            (0..1000)
                .filter(|&i| {
                    let a = BlockPos::new(i, 5, i * 3);
                    let b = BlockPos::new(a.x + step[0], a.y + step[1], a.z + step[2]);
                    random_quarter_turns(a) != random_quarter_turns(b)
                })
                .count()
        };
        for step in [[1, 0, 0], [0, 1, 0], [0, 0, 1]] {
            assert!(changes(step) > 650, "{step:?}: {}", changes(step));
        }
    }

    /// White is number 0, a tint has one number however many blocks have it, and past the
    /// most a vertex can number a block is untinted.
    #[test]
    fn tints_are_numbered_once_each() {
        let tinted = |tint| BlockAppearance {
            tint,
            ..BlockAppearance::MISSING
        };
        let looks = BlockAppearances::new(
            [[255; 3], [1, 2, 3], [9; 3], [1, 2, 3]]
                .map(tinted)
                .to_vec(),
        );
        assert_eq!(looks.tints(), [[255; 3], [1, 2, 3], [9; 3]]);
        assert_eq!(
            [0, 1, 2, 3, 99].map(|id| looks.tint_number(BlockId(id))),
            [0, 1, 2, 1, 0]
        );
        let many = BlockAppearances::new(
            (0..=u16::MAX)
                .map(|i| tinted([(i >> 8) as u8, i as u8, 0]))
                .collect(),
        );
        assert_eq!(many.tints().len(), MAX_TINTS);
        assert_eq!(usize::from(many.tint_number(BlockId(4094))), MAX_TINTS - 1);
        assert_eq!(many.tint_number(BlockId(4095)), 0);
        // Every block from there on; those before all found a place.
        assert_eq!(many.untinted(), 65_536 - (MAX_TINTS - 1));
        assert_eq!(looks.untinted(), 0);
    }

    /// A look on every face with `layer`.
    fn layered(layer: u16) -> BlockAppearance {
        BlockAppearance {
            faces: [FaceTexture {
                layer,
                flags: FaceFlags::default(),
            }; 6],
            ..BlockAppearance::MISSING
        }
    }

    #[test]
    fn a_connected_variant_takes_its_own_look_and_others_the_states() {
        let mut looks = [layered(1); CONNECTION_VARIANTS];
        looks[2] = layered(7);
        let table = BlockAppearances::new(vec![BlockAppearance::MISSING, layered(4), layered(5)])
            .with_variants(vec![None, Some(Box::new(looks)), None]);
        let spike = BlockId(1);
        assert_eq!(
            table.get_variant(spike, Some(ShapeVariant::Connected(2))),
            layered(7)
        );
        assert_eq!(
            table.get_variant(spike, Some(ShapeVariant::Connected(0))),
            layered(1)
        );
        // No variant, or a corner: the state's own look.
        assert_eq!(table.get_variant(spike, None), layered(4));
        let corner = crate::shape::Corner::OuterLeft;
        assert_eq!(
            table.get_variant(spike, Some(ShapeVariant::Corner(corner))),
            layered(4)
        );
        // A state without variants, connected or not.
        assert_eq!(
            table.get_variant(BlockId(2), Some(ShapeVariant::Connected(2))),
            layered(5)
        );
        // No variants at all is the plain table.
        assert_eq!(
            BlockAppearances::new(vec![layered(4)]).with_variants(vec![None]),
            BlockAppearances::new(vec![layered(4)])
        );
    }

    #[test]
    fn unknown_ids_get_the_missing_texture() {
        let stone = BlockAppearance {
            faces: [FaceTexture {
                layer: 3,
                flags: FaceFlags::TINTED,
            }; 6],
            tint: [1, 2, 3],
            random_rotation: [true; 6],
        };
        let table = BlockAppearances::new(vec![BlockAppearance::MISSING, stone]);
        assert_eq!(table.get(BlockId(1)), stone);
        assert_eq!(
            table.get_variant(BlockId(9), Some(ShapeVariant::Connected(3))),
            BlockAppearance::MISSING
        );
        assert_eq!(table.get(BlockId(1)).face(Face::PosY).layer, 3);
        assert_eq!(table.get(BlockId(9)), BlockAppearance::MISSING);
        assert_eq!(
            BlockAppearances::default().get(BlockId::AIR),
            BlockAppearance::MISSING
        );
    }
}

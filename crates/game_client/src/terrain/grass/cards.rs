//! Grass card generation: which block tops grow grass, and the cards standing on them.
//!
//! A pure function of the chunk, the chunk above it (whose bottom layer covers the chunk's top
//! layer) and the looks, run in a grass build task off the main thread (`super::field`). A
//! **site** is the top face of a block that grows grass ([`CoverLooks`]) with **air** right
//! above it (not water, not a plant, not any other block). Each site gets
//! [`CardParams`]'s number of cards, crossed at spread yaws, each with its own root offset,
//! height and mirroring drawn from an integer hash of the block's world position and the
//! card's index: no RNG and no world seed (ADR 0022's rule for looks), so a block's cards are
//! the same in every build, session and client, and an edit never moves the cards of other
//! blocks.

use std::f32::consts::PI;

use bevy::{
    asset::RenderAssetUsages,
    camera::primitives::Aabb,
    mesh::{Indices, MeshVertexAttribute},
    prelude::*,
    render::render_resource::{PrimitiveTopology, VertexFormat},
};
use game_voxel::{
    BlockId, BlockPos, CHUNK_SIZE, ChunkPos, ChunkStorage, Face, FaceFlags, LocalPos,
};

use super::{GrassSettings, MAX_BEND};
use crate::terrain::chunks::BlockLooks;

/// The root of the card a vertex belongs to (the middle of its bottom edge), in the same space
/// as `POSITION` (relative to the chunk): the shader shrinks, leans and bends each card around
/// it, and samples the wind there once per card, so a card moves as one piece. Bound at
/// `material::GRASS_DATA_LOCATION` in both the main pass and the prepass. A high arbitrary id,
/// as Bevy's custom attributes use (attribute order and collisions).
pub const ATTRIBUTE_CARD_ROOT: MeshVertexAttribute =
    MeshVertexAttribute::new("GrassCardRoot", 2_614_970_013, VertexFormat::Float32x3);

/// Most cards per block. A hard bound, not a tunable. Every cell of a chunk can be a site
/// (stacked grass layers: terraces, builds), so a chunk can reach 16 layers × 1024 sites × 8
/// cards × 4 vertices = 524288 vertices: indices are `u32`, never `u16`.
pub const MAX_CARDS_PER_BLOCK: u8 = 8;

/// Sanity bounds of the card sizes, in blocks (a bad setting is clamped, never a panic).
const MIN_CARD_SIZE: f32 = 0.05;
const MAX_CARD_SIZE: f32 = 2.0;
/// Roots stay within the block's top face.
const MAX_JITTER: f32 = 0.5;

/// Where the sprite's opaque texels are in its layer of the block texture array, so a card
/// spans only them: the `short_grass` tuft fills rows 20 to 31 of 32, and a full-height card
/// would spend most of its pixels on discarded texels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sprite {
    /// Layer of the block texture array.
    pub layer: u16,
    /// Top-left and bottom-right corners of the opaque texels' box, in UV (0 to 1, image down).
    pub uv_min: [f32; 2],
    pub uv_max: [f32; 2],
}

impl Sprite {
    /// The box of the texels the cutout keeps (alpha ≥ 128, `AlphaMode::Mask(0.5)`) in a
    /// `size`² RGBA8 image; `None` if it keeps none.
    pub fn from_rgba(layer: u16, rgba: &[u8], size: u32) -> Option<Self> {
        let size = usize::try_from(size).ok().filter(|&size| size > 0)?;
        let (mut min, mut max) = ([usize::MAX; 2], [0; 2]);
        for (i, texel) in rgba.as_chunks::<4>().0.iter().take(size * size).enumerate() {
            if texel[3] >= 128 {
                let (x, y) = (i % size, i / size);
                min = [min[0].min(x), min[1].min(y)];
                max = [max[0].max(x + 1), max[1].max(y + 1)];
            }
        }
        if min[0] == usize::MAX {
            return None;
        }
        let uv = |texel: usize| texel as f32 / size as f32;
        Some(Self {
            layer,
            uv_min: [uv(min[0]), uv(min[1])],
            uv_max: [uv(max[0]), uv(max[1])],
        })
    }
}

/// Which blocks grow grass and how its cards look, prepared once from the block appearances
/// and shared with the build tasks.
#[derive(Clone, Debug, PartialEq)]
pub struct CoverLooks {
    /// `tints[i]`: linear tint of the cards on `BlockId(i)`, `None` if it grows no grass.
    tints: Vec<Option<[f32; 3]>>,
    /// The cards' sprite; without it the cards style grows nothing (blades need none).
    sprite: Option<Sprite>,
}

impl CoverLooks {
    pub fn new(tints: Vec<Option<[f32; 3]>>, sprite: impl Into<Option<Sprite>>) -> Self {
        Self {
            tints,
            sprite: sprite.into(),
        }
    }

    /// Every block whose top face shows texture layer `top_layer` grows grass, tinted like
    /// that face (the block's tint if the face is tinted, white otherwise), so the root of a
    /// card has the colour of the ground under it.
    pub fn from_top_layer(looks: &BlockLooks, top_layer: u16, sprite: Option<Sprite>) -> Self {
        let appearances = looks.appearances();
        let tints = (0..=u16::MAX)
            .take(appearances.len())
            .map(BlockId)
            .map(|block| {
                let top = appearances.get(block).face(Face::PosY);
                (top.layer == top_layer).then(|| {
                    if top.flags.contains(FaceFlags::TINTED) {
                        looks.linear_tint(block)
                    } else {
                        [1.0; 3]
                    }
                })
            })
            .collect();
        Self::new(tints, sprite)
    }

    /// Tint of the cards on `block`, `None` if it grows no grass.
    pub fn tint(&self, block: BlockId) -> Option<[f32; 3]> {
        self.tints.get(usize::from(block.0)).copied().flatten()
    }

    pub fn sprite(&self) -> Option<Sprite> {
        self.sprite
    }

    /// Whether `chunk` may hold a site: false for a chunk made of one block that grows no
    /// grass (all air, buried stone), known without reading its blocks.
    pub fn may_grow(&self, chunk: &ChunkStorage) -> bool {
        match chunk {
            ChunkStorage::Uniform(block) => self.tint(*block).is_some(),
            ChunkStorage::Paletted(_) | ChunkStorage::Direct(_) => true,
        }
    }
}

/// Card shape, from [`GrassSettings`] with every value clamped to a sane range.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardParams {
    cards: u8,
    half_width: f32,
    min_height: f32,
    max_height: f32,
    jitter: f32,
}

impl CardParams {
    /// How far a card can reach out of the box of its vertices once bent by the wind, the
    /// view lean and the characters: [`MAX_BEND`] per block of its height.
    pub fn bend_margin(&self) -> f32 {
        MAX_BEND * self.max_height
    }

    pub fn new(settings: &GrassSettings) -> Self {
        let size = |value: f32| clamp_or_min(value, MIN_CARD_SIZE, MAX_CARD_SIZE);
        let (a, b) = (size(settings.min_height), size(settings.max_height));
        Self {
            cards: settings.cards_per_block.clamp(1, MAX_CARDS_PER_BLOCK),
            half_width: size(settings.card_width) / 2.0,
            min_height: a.min(b),
            max_height: a.max(b),
            jitter: clamp_or_min(settings.jitter, 0.0, MAX_JITTER),
        }
    }
}

/// `value` clamped to `min..=max`, `min` for a NaN (`f32::clamp` keeps a NaN).
pub(super) fn clamp_or_min(value: f32, min: f32, max: f32) -> f32 {
    if value.is_nan() {
        min
    } else {
        value.clamp(min, max)
    }
}

/// What lies above the chunk's top layer.
#[derive(Clone, Copy, Debug)]
pub enum Above<'a> {
    /// The chunk above, loaded.
    Loaded(&'a ChunkStorage),
    /// Above the world's top: air.
    OutsideWorld,
    /// In the world but not loaded: the top layer grows nothing until it loads (the field
    /// then rebuilds the chunk, `super::field`).
    Unknown,
}

impl Above<'_> {
    /// Whether the block over column (`x`, `z`) of the chunk's top layer is air.
    fn is_air(self, x: u16, z: u16) -> bool {
        match self {
            Self::Loaded(chunk) => {
                LocalPos::new(x, 0, z).is_some_and(|bottom| chunk.get(bottom) == BlockId::AIR)
            }
            Self::OutsideWorld => true,
            Self::Unknown => false,
        }
    }
}

/// Whether two snapshots of a chunk open the same columns of the top layer of the chunk
/// below (air in the same cells of their bottom layer): if they do, the chunk below grows
/// the same grass under both, and an edit of the chunk above need not rebuild it.
pub fn same_openings_below(a: &ChunkStorage, b: &ChunkStorage) -> bool {
    let (a, b) = (Above::Loaded(a), Above::Loaded(b));
    let size = CHUNK_SIZE as u16;
    (0..size).all(|z| (0..size).all(|x| a.is_air(x, z) == b.is_air(x, z)))
}

/// The cards of one chunk, positions relative to the chunk's minimum corner. Every card is 4
/// vertices and 6 indices.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cards {
    pub positions: Vec<[f32; 3]>,
    /// The card's root, the same for its 4 vertices ([`ATTRIBUTE_CARD_ROOT`]).
    pub roots: Vec<[f32; 3]>,
    /// Sprite UV (image down), spanning the sprite's opaque box.
    pub uvs: Vec<[f32; 2]>,
    /// (height on the card: 0 at the root, 1 at the tip; texture array layer of the sprite).
    pub tips: Vec<[f32; 2]>,
    /// rgb: linear tint of the block under the card; a: 1.
    pub colors: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
}

impl Cards {
    #[cfg(test)]
    pub fn card_count(&self) -> usize {
        self.positions.len() / 4
    }

    pub fn vertex_count(&self) -> usize {
        self.positions.len()
    }

    /// The box that holds every card however the shader moves it, relative to the chunk:
    /// the box of the vertices widened by `margin` horizontally ([`CardParams::bend_margin`]);
    /// the shader never raises a point (a bent card keeps its length) nor moves a root.
    /// Bevy's automatic box would only hold the still cards, and a chunk could be culled
    /// while its bent tips are on screen. `None` without cards.
    pub fn aabb(&self, margin: f32) -> Option<Aabb> {
        let mut points = self.positions.iter().copied().map(Vec3::from);
        let first = points.next()?;
        let (min, max) = points.fold((first, first), |(min, max), p| (min.min(p), max.max(p)));
        let widen = Vec3::new(margin, 0.0, margin);
        Some(Aabb::from_min_max(min - widen, max + widen))
    }

    /// The vertex layout of `grass.wesl`, `None` without cards: `POSITION`, `NORMAL` (always
    /// up: cards are lit like the ground they stand on), `UV_0` sprite UV, `UV_1` (tip,
    /// layer), `COLOR` tint, [`ATTRIBUTE_CARD_ROOT`], `u32` indices. `RENDER_WORLD` only,
    /// like the terrain chunks.
    pub fn into_mesh(self) -> Option<Mesh> {
        if self.indices.is_empty() {
            return None;
        }
        let normals = vec![[0.0, 1.0, 0.0]; self.positions.len()];
        Some(
            Mesh::new(
                PrimitiveTopology::TriangleList,
                RenderAssetUsages::RENDER_WORLD,
            )
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.uvs)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, self.tips)
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.colors)
            .with_inserted_attribute(ATTRIBUTE_CARD_ROOT, self.roots)
            .with_inserted_indices(Indices::U32(self.indices)),
        )
    }
}

/// The cards of chunk `pos` (`chunk`), `above` being what lies over its top layer. None
/// without a sprite.
pub fn build_cards(
    pos: ChunkPos,
    chunk: &ChunkStorage,
    above: Above<'_>,
    looks: &CoverLooks,
    params: &CardParams,
) -> Cards {
    let mut cards = Cards::default();
    let Some(sprite) = looks.sprite else {
        return cards;
    };
    for_each_site(pos, chunk, above, looks, |block, local, tint| {
        push_site(&mut cards, block, local, tint, sprite, params);
    });
    cards
}

/// Calls `site` with the world position, the position in the chunk and the tint of every
/// site of chunk `pos` (`chunk`, `above` being what lies over its top layer), in [`LocalPos`]
/// order: the top face of a block that grows grass with air right above it. Shared by the
/// cards and the blades ([`super::blades`]).
pub(super) fn for_each_site(
    pos: ChunkPos,
    chunk: &ChunkStorage,
    above: Above<'_>,
    looks: &CoverLooks,
    mut site: impl FnMut(BlockPos, LocalPos, [f32; 3]),
) {
    if !looks.may_grow(chunk) {
        return;
    }
    for local in LocalPos::all() {
        if let Some(tint) = site_tint(chunk, above, looks, local) {
            site(pos.block(local), local, tint);
        }
    }
}

/// The tint of the block at `local` if its top is a site (a block that grows grass with air
/// right above it), `None` otherwise.
pub(super) fn site_tint(
    chunk: &ChunkStorage,
    above: Above<'_>,
    looks: &CoverLooks,
    local: LocalPos,
) -> Option<[f32; 3]> {
    let tint = looks.tint(chunk.get(local))?;
    // `LocalPos::new` is `None` on the top layer: the block above is in `above`.
    let open = match LocalPos::new(local.x(), local.y() + 1, local.z()) {
        Some(up) => chunk.get(up) == BlockId::AIR,
        None => above.is_air(local.x(), local.z()),
    };
    open.then_some(tint)
}

/// The cards of the site on top of block `block` (`local` in its chunk).
fn push_site(
    cards: &mut Cards,
    block: BlockPos,
    local: LocalPos,
    tint: [f32; 3],
    sprite: Sprite,
    params: &CardParams,
) {
    let center = Vec3::new(
        f32::from(local.x()) + 0.5,
        f32::from(local.y()) + 1.0,
        f32::from(local.z()) + 0.5,
    );
    let layer = f32::from(sprite.layer);
    let color = [tint[0], tint[1], tint[2], 1.0];
    for card in 0..params.cards {
        let seed = grass_seed(block, u32::from(card));
        let random = |salt: u32| unit(seed, salt);
        let root = center
            + Vec3::new(
                (random(1) * 2.0 - 1.0) * params.jitter,
                0.0,
                (random(2) * 2.0 - 1.0) * params.jitter,
            );
        // Yaws spread over half a turn (cards are two-sided), each jittered within its share:
        // a block's cards never all line up, so no view sees only their edges.
        let yaw = (f32::from(card) + random(3)) * PI / f32::from(params.cards);
        let half = Vec3::new(yaw.cos(), 0.0, yaw.sin()) * params.half_width;
        let height = params.min_height + (params.max_height - params.min_height) * random(4);
        let (u_left, u_right) = if random(5) < 0.5 {
            (sprite.uv_min[0], sprite.uv_max[0])
        } else {
            (sprite.uv_max[0], sprite.uv_min[0])
        };
        // At most 524288 vertices per chunk (see `MAX_CARDS_PER_BLOCK`): far below `u32::MAX`;
        // checked anyway, a card that could not be indexed is dropped, never wrapped.
        let Ok(first) = u32::try_from(cards.positions.len()) else {
            return;
        };
        // (side: -1 left, 1 right; tip: 0 root, 1 top) around the quad; the winding does not
        // matter, both faces are drawn.
        for (side, tip) in [(-1.0_f32, 0.0_f32), (1.0, 0.0), (1.0, 1.0), (-1.0, 1.0)] {
            let corner = root + half * side + Vec3::Y * (height * tip);
            cards.positions.push(corner.to_array());
            cards.roots.push(root.to_array());
            let u = if side < 0.0 { u_left } else { u_right };
            // The sprite's bottom row at the root, its top row at the tip.
            let v = sprite.uv_max[1] + (sprite.uv_min[1] - sprite.uv_max[1]) * tip;
            cards.uvs.push([u, v]);
            cards.tips.push([tip, layer]);
            cards.colors.push(color);
        }
        cards
            .indices
            .extend([first, first + 1, first + 2, first, first + 2, first + 3]);
    }
}

/// Integer hash of element `index` (a card, a blade) of the block at `block`: each axis times
/// a distinct odd constant, then a 32-bit finalizer (the shape of
/// `game_voxel::random_quarter_turns`, other constants). `cast_unsigned` keeps the bits of
/// negative coordinates.
pub(super) fn grass_seed(block: BlockPos, index: u32) -> u32 {
    finalize(
        block.x.cast_unsigned().wrapping_mul(0x27d4_eb2f)
            ^ block.y.cast_unsigned().wrapping_mul(0x1656_67b1)
            ^ block.z.cast_unsigned().wrapping_mul(0x9e37_79b9)
            ^ index.wrapping_mul(0x85eb_ca77),
    )
}

/// A value in `[0, 1)` drawn from `seed`, one `salt` per property.
pub(super) fn unit(seed: u32, salt: u32) -> f32 {
    // 24 bits: exact in an f32.
    (finalize(seed ^ salt.wrapping_mul(0xc2b2_ae3d)) >> 8) as f32 / 16_777_216.0
}

/// A 32-bit integer finalizer (lowbias32): every input bit changes about half the output bits.
fn finalize(mut h: u32) -> u32 {
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb_352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846c_a68b);
    h ^= h >> 16;
    h
}

#[cfg(test)]
mod tests {
    use game_voxel::{BlockAppearance, BlockAppearances, FaceTexture};

    use super::*;

    const GRASS: BlockId = BlockId(1);
    const STONE: BlockId = BlockId(2);
    /// Any block that is not air (water, a plant): no grass under it.
    const WATER: BlockId = BlockId(3);
    const TINT: [f32; 3] = [0.3, 0.5, 0.1];
    const SPRITE: Sprite = Sprite {
        layer: 9,
        uv_min: [0.0, 0.625],
        uv_max: [1.0, 1.0],
    };

    fn looks() -> CoverLooks {
        CoverLooks::new(vec![None, Some(TINT), None, None], SPRITE)
    }

    fn params() -> CardParams {
        CardParams::new(&GrassSettings::default())
    }

    fn cards_per_block() -> usize {
        usize::from(GrassSettings::default().cards_per_block)
    }

    fn at(x: u16, y: u16, z: u16) -> LocalPos {
        LocalPos::new(x, y, z).unwrap()
    }

    fn build(pos: ChunkPos, chunk: &ChunkStorage, above: Above<'_>) -> Cards {
        build_cards(pos, chunk, above, &looks(), &params())
    }

    /// Grass blocks covering the whole layer `y`, air elsewhere.
    fn meadow(y: u16) -> ChunkStorage {
        let mut chunk = ChunkStorage::default();
        for x in 0..32 {
            for z in 0..32 {
                chunk.set(at(x, y, z), GRASS);
            }
        }
        chunk
    }

    /// The roots' centre of the cards (bottom vertices) of a card list, per card.
    fn roots(cards: &Cards) -> Vec<Vec3> {
        cards
            .positions
            .as_chunks::<4>()
            .0
            .iter()
            .map(|card| (Vec3::from(card[0]) + Vec3::from(card[1])) / 2.0)
            .collect()
    }

    /// Regression (security review of G0): sites are every open grass top of the chunk, not
    /// one layer. Stacked layers (every other layer grass) at the most cards per block give
    /// far more than `u16::MAX` vertices: every index must still point at its own card.
    #[test]
    fn stacked_layers_index_past_u16() {
        let mut chunk = ChunkStorage::default();
        for y in (0..32).step_by(2) {
            for x in 0..32 {
                for z in 0..32 {
                    chunk.set(at(x, y, z), GRASS);
                }
            }
        }
        let most = CardParams::new(&GrassSettings {
            cards_per_block: MAX_CARDS_PER_BLOCK,
            ..GrassSettings::default()
        });
        let cards = build_cards(
            ChunkPos::new(0, 0, 0),
            &chunk,
            Above::OutsideWorld,
            &looks(),
            &most,
        );
        let sites = 16 * 1024;
        let per_block = usize::from(MAX_CARDS_PER_BLOCK);
        assert_eq!(cards.card_count(), sites * per_block);
        assert!(cards.vertex_count() > usize::from(u16::MAX));
        for (card, quad) in cards.indices.as_chunks::<6>().0.iter().enumerate() {
            let first = u32::try_from(card * 4).unwrap();
            assert_eq!(
                quad,
                &[first, first + 1, first + 2, first, first + 2, first + 3]
            );
        }
    }

    #[test]
    fn only_open_grass_tops_grow_cards() {
        let mut chunk = ChunkStorage::default();
        chunk.set(at(1, 5, 1), GRASS); // open: grows
        chunk.set(at(3, 5, 3), GRASS);
        chunk.set(at(3, 6, 3), STONE); // under stone: nothing
        chunk.set(at(5, 5, 5), STONE); // stone: nothing
        chunk.set(at(7, 5, 7), GRASS);
        chunk.set(at(7, 6, 7), WATER); // under water: nothing
        let cards = build(ChunkPos::new(0, 0, 0), &chunk, Above::OutsideWorld);
        assert_eq!(cards.card_count(), cards_per_block());
        for root in roots(&cards) {
            assert!((root.y - 6.0).abs() < 1e-6, "{root}: on the block's top");
            assert!(
                root.x > 1.0 && root.x < 2.0 && root.z > 1.0 && root.z < 2.0,
                "{root}"
            );
        }
        assert!(
            cards
                .colors
                .iter()
                .all(|&c| c == [TINT[0], TINT[1], TINT[2], 1.0])
        );
        assert!(cards.tips.iter().all(|&[_, layer]| layer == 9.0));
    }

    /// The top layer's blocks look into the chunk above: grass under its air grows, grass
    /// under its blocks does not, nothing grows while it is unknown, air above the world.
    #[test]
    fn the_top_layer_looks_into_the_chunk_above() {
        let mut chunk = ChunkStorage::default();
        chunk.set(at(0, 31, 0), GRASS);
        chunk.set(at(1, 31, 0), GRASS);
        let mut above = ChunkStorage::default();
        above.set(at(1, 0, 0), STONE);
        let pos = ChunkPos::new(0, 0, 0);
        let count = |above| build(pos, &chunk, above).card_count();
        assert_eq!(count(Above::Loaded(&above)), cards_per_block());
        assert_eq!(count(Above::Unknown), 0);
        assert_eq!(count(Above::OutsideWorld), 2 * cards_per_block());
        assert_eq!(
            count(Above::Loaded(&ChunkStorage::default())),
            2 * cards_per_block()
        );
    }

    #[test]
    fn chunks_without_grass_blocks_grow_nothing() {
        let pos = ChunkPos::new(0, 0, 0);
        assert!(!looks().may_grow(&ChunkStorage::default()));
        assert!(!looks().may_grow(&ChunkStorage::Uniform(STONE)));
        assert_eq!(
            build(pos, &ChunkStorage::Uniform(STONE), Above::OutsideWorld),
            Cards::default()
        );
        assert!(Cards::default().into_mesh().is_none());
        // A chunk of grass only: its top layer grows, under air above.
        let solid = ChunkStorage::Uniform(GRASS);
        assert!(looks().may_grow(&solid));
        assert_eq!(
            build(pos, &solid, Above::OutsideWorld).card_count(),
            1024 * cards_per_block()
        );
    }

    /// Same input, same cards; the same blocks elsewhere in the world get other cards (the
    /// hash takes the world position, not the position in the chunk).
    #[test]
    fn cards_are_deterministic_and_depend_on_the_world_position() {
        let chunk = meadow(10);
        let here = build(ChunkPos::new(0, 0, 0), &chunk, Above::OutsideWorld);
        assert_eq!(
            here,
            build(ChunkPos::new(0, 0, 0), &chunk, Above::OutsideWorld)
        );
        let there = build(ChunkPos::new(-3, 2, 7), &chunk, Above::OutsideWorld);
        assert_eq!(here.card_count(), there.card_count());
        assert_ne!(here.positions, there.positions);
    }

    /// A full meadow: exactly one site per column, every card within its bounds.
    #[test]
    fn a_meadow_has_bounded_cards() {
        let settings = GrassSettings::default();
        let cards = build(ChunkPos::new(-1, 0, 4), &meadow(10), Above::OutsideWorld);
        let k = cards_per_block();
        assert_eq!(cards.card_count(), 1024 * k);
        assert_eq!(cards.vertex_count(), 4 * 1024 * k);
        assert_eq!(cards.indices.len(), 6 * 1024 * k);
        for list in [
            cards.roots.len(),
            cards.uvs.len(),
            cards.tips.len(),
            cards.colors.len(),
        ] {
            assert_eq!(list, cards.vertex_count());
        }
        assert!(
            cards
                .indices
                .iter()
                .all(|&i| usize::try_from(i).is_ok_and(|i| i < cards.vertex_count()))
        );
        let reach = settings.jitter + settings.card_width / 2.0 + 1e-4;
        for p in &cards.positions {
            assert!(p[0] > 0.5 - reach && p[0] < 31.5 + reach, "{p:?}");
            assert!(p[2] > 0.5 - reach && p[2] < 31.5 + reach, "{p:?}");
            assert!(
                (11.0..=11.0 + settings.max_height + 1e-4).contains(&p[1]),
                "{p:?}"
            );
        }
        let heights = settings.min_height - 1e-4..=settings.max_height + 1e-4;
        for card in cards.positions.as_chunks::<4>().0 {
            let height = card[3][1] - card[0][1];
            assert!(heights.contains(&height), "{height}");
        }
        for &[u, v] in &cards.uvs {
            assert!(
                (0.0..=1.0).contains(&u) && (0.625..=1.0).contains(&v),
                "{u} {v}"
            );
        }
        assert!(cards.tips.iter().all(|&[tip, _]| tip == 0.0 || tip == 1.0));
        // A full top layer at the most cards per block.
        let most = CardParams::new(&GrassSettings {
            cards_per_block: MAX_CARDS_PER_BLOCK,
            ..settings
        });
        let full = build_cards(
            ChunkPos::new(0, 0, 0),
            &ChunkStorage::Uniform(GRASS),
            Above::OutsideWorld,
            &looks(),
            &most,
        );
        assert_eq!(full.vertex_count(), 32768);
        assert_eq!(full.indices.iter().max(), Some(&32767));
        assert!(full.into_mesh().is_some());
    }

    /// A block placed on one grass block removes that block's cards and moves no other card.
    #[test]
    fn an_edit_never_moves_other_cards() {
        let pos = ChunkPos::new(2, -1, -5);
        let mut chunk = meadow(10);
        let before = build(pos, &chunk, Above::OutsideWorld);
        chunk.set(at(5, 11, 7), STONE);
        let after = build(pos, &chunk, Above::OutsideWorld);
        // Sites come in `LocalPos` order: x, then z, at a fixed y.
        let k = cards_per_block();
        let site = 7 * 32 + 5;
        let mut expected = before.positions.clone();
        expected.drain(4 * k * site..4 * k * (site + 1));
        assert_eq!(after.positions, expected);
    }

    /// Every vertex carries its card's root: the middle of the card's bottom edge.
    #[test]
    fn every_vertex_carries_its_card_root() {
        let cards = build(ChunkPos::new(3, 0, -2), &meadow(10), Above::OutsideWorld);
        let expected = roots(&cards);
        for (card, quad) in cards.roots.as_chunks::<4>().0.iter().enumerate() {
            for root in quad {
                assert!(
                    Vec3::from(*root).distance(expected[card]) < 1e-5,
                    "{root:?}"
                );
            }
        }
    }

    /// The box holds every vertex, widened by the bend margin horizontally only.
    #[test]
    fn the_box_holds_the_bent_cards() {
        let settings = GrassSettings::default();
        let margin = params().bend_margin();
        assert!((margin - MAX_BEND * settings.max_height).abs() < 1e-6);
        assert_eq!(Cards::default().aabb(margin), None);
        let cards = build(ChunkPos::new(0, 0, 0), &meadow(10), Above::OutsideWorld);
        let aabb = cards.aabb(margin).unwrap();
        let (min, max) = (Vec3::from(aabb.min()), Vec3::from(aabb.max()));
        let widen = Vec3::new(margin, 0.0, margin);
        for p in &cards.positions {
            let p = Vec3::from(*p);
            assert!(p.cmpge(min + widen - 1e-4).all(), "{p}");
            assert!(p.cmple(max - widen + 1e-4).all(), "{p}");
        }
        // Roots on the grass top (y = 11), tips at most `max_height` above.
        assert!((min.y - 11.0).abs() < 1e-5);
        assert!(max.y <= 11.0 + settings.max_height + 1e-5);
    }

    /// Only the air of the bottom layer matters to the chunk below.
    #[test]
    fn openings_below_compare_the_bottom_layer_air() {
        let empty = ChunkStorage::default();
        let mut high = ChunkStorage::default();
        high.set(at(4, 1, 4), STONE);
        assert!(same_openings_below(&empty, &high), "above the bottom layer");
        let mut low = ChunkStorage::default();
        low.set(at(4, 0, 4), STONE);
        assert!(!same_openings_below(&empty, &low));
        let mut water = ChunkStorage::default();
        water.set(at(4, 0, 4), WATER);
        assert!(same_openings_below(&low, &water), "any block closes it");
    }

    #[test]
    fn card_values_are_spread_over_the_unit_interval() {
        let mut low = 0;
        for i in 0..4096 {
            let value = unit(grass_seed(BlockPos::new(i, 64, -i), 0), 4);
            assert!((0.0..1.0).contains(&value));
            low += usize::from(value < 0.5);
        }
        assert!((1843..=2253).contains(&low), "{low} of 4096 below 0.5");
    }

    #[test]
    fn the_sprite_box_is_its_opaque_texels() {
        // Opaque rows 20 to 31, columns 2 to 29, one faint texel (alpha 100) outside.
        let mut rgba = vec![0_u8; 32 * 32 * 4];
        for y in 20..32 {
            for x in 2..30 {
                rgba[(y * 32 + x) * 4 + 3] = 255;
            }
        }
        rgba[(5 * 32) * 4 + 3] = 100;
        let sprite = Sprite::from_rgba(4, &rgba, 32).unwrap();
        assert_eq!(sprite.layer, 4);
        assert_eq!(sprite.uv_min, [2.0 / 32.0, 20.0 / 32.0]);
        assert_eq!(sprite.uv_max, [30.0 / 32.0, 1.0]);
        assert_eq!(Sprite::from_rgba(4, &[0; 32 * 32 * 4], 32), None);
        assert_eq!(Sprite::from_rgba(4, &rgba, 0), None);
    }

    /// Blocks whose top shows the cover layer grow grass, with the top's tint if it is tinted.
    #[test]
    fn cover_follows_the_top_texture_and_its_tint() {
        let face = |layer, flags| FaceTexture { layer, flags };
        let block = |top: FaceTexture, tint| {
            let mut faces = [face(1, FaceFlags::default()); 6];
            faces[Face::PosY as usize] = top;
            BlockAppearance {
                faces,
                tint,
                random_rotation: [false; 6],
            }
        };
        let looks = BlockLooks::new(BlockAppearances::new(vec![
            BlockAppearance::MISSING,
            block(face(5, FaceFlags::TINTED), [255, 0, 0]),
            block(face(5, FaceFlags::default()), [255, 0, 0]),
            block(face(6, FaceFlags::TINTED), [255, 0, 0]),
        ]));
        let cover = CoverLooks::from_top_layer(&looks, 5, Some(SPRITE));
        assert_eq!(cover.tint(BlockId::AIR), None);
        assert_eq!(cover.tint(BlockId(1)), Some([1.0, 0.0, 0.0]));
        assert_eq!(
            cover.tint(BlockId(2)),
            Some([1.0; 3]),
            "untinted top: white"
        );
        assert_eq!(cover.tint(BlockId(3)), None);
        assert_eq!(cover.tint(BlockId(99)), None, "unknown id");
        assert_eq!(cover.sprite(), Some(SPRITE));
        // Without a sprite: the same sites, no cards (blades need no sprite).
        let bare = CoverLooks::from_top_layer(&looks, 5, None);
        assert_eq!(bare.tint(BlockId(1)), Some([1.0, 0.0, 0.0]));
        assert_eq!(bare.sprite(), None);
        let mut chunk = ChunkStorage::default();
        chunk.set(at(1, 1, 1), BlockId(1));
        let cards = build_cards(
            ChunkPos::new(0, 0, 0),
            &chunk,
            Above::OutsideWorld,
            &bare,
            &params(),
        );
        assert_eq!(cards, Cards::default());
    }

    #[test]
    fn card_params_are_clamped() {
        let params = CardParams::new(&GrassSettings {
            cards_per_block: 0,
            card_width: f32::NAN,
            min_height: 9.0,
            max_height: 0.1,
            jitter: -1.0,
            ..GrassSettings::default()
        });
        assert_eq!(params.cards, 1);
        assert_eq!(params.half_width, MIN_CARD_SIZE / 2.0);
        assert_eq!((params.min_height, params.max_height), (0.1, MAX_CARD_SIZE));
        assert_eq!(params.jitter, 0.0);
        let many = CardParams::new(&GrassSettings {
            cards_per_block: 200,
            ..GrassSettings::default()
        });
        assert_eq!(many.cards, MAX_CARDS_PER_BLOCK);
    }
}

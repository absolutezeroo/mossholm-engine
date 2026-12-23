//! The block texture array (ADR 0022): every block texture of the packs as one layer of a
//! `texture_2d_array`, 32×32 sRGB, with a mip chain built here on the CPU (Bevy 0.20's GPU
//! mip generator rejects `Rgba8UnormSrgb`).
//!
//! Sampling: nearest magnification and minification inside a mip level (crisp texels, the
//! pixel look), linear between mip levels (no shimmer when the ground recedes: the
//! research note's default, "Minecraft-like" `NEAREST_MIPMAP_LINEAR`). Anisotropy would need
//! all-linear filters (wgpu), so it waits for the `fwidth` texel-snap shader variant.
// ponytail: fixed sampler; expose nearest / linear + anisotropy as a setting of the client's
// client.ron (`crate::settings`) with the texel-snap shader variant.

use std::collections::BTreeMap;

use bevy::asset::RenderAssetUsages;
use bevy::color::Srgba;
use bevy::ecs::resource::Resource;
use bevy::image::{Image, ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::render::render_resource::{
    Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
};
use game_content::{
    AnimationError, GlowTexture, MAX_ANIMATION_FRAMES, MAX_TEXTURE_LAYERS, PackAppearances, Replay,
    TextureAnimation, TiledTexture, Tiling, Timeline,
};
use game_voxel::{FULL_TILES, JoinedSides};

use super::animation::{FrameTable, PlacedAnimation, with_glow};

/// Width and height of every block texture, in pixels: one texel per 1/32 block, the grid of
/// the characters (ADR 0022).
pub const TEXTURE_SIZE: u32 = 32;
/// 32, 16, 8, 4, 2, 1.
const MIP_LEVELS: u32 = TEXTURE_SIZE.ilog2() + 1;

/// A decoded texture file, before checks.
pub struct DecodedTexture {
    /// The texture's name in the pack (its file stem), as appearance files and
    /// [`BlockTextures::layer_of`] use it.
    pub name: String,
    /// The path shown in errors.
    pub file: String,
    pub width: u32,
    pub height: u32,
    /// RGBA8, sRGB, rows top to bottom.
    pub rgba: Vec<u8>,
}

/// The two decoded textures of an overlaid layer (ADR 0022 stage B, amendment of
/// 2026-12-12): `overlay` drawn over `base`, in the order of
/// [`PackAppearances::overlaid`].
pub struct OverlaidTexture {
    pub base: DecodedTexture,
    pub overlay: DecodedTexture,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum TextureError {
    #[error(
        "{file}: a block texture must be {TEXTURE_SIZE}×{TEXTURE_SIZE} pixels, found \
         {width}×{height}"
    )]
    WrongSize {
        file: String,
        width: u32,
        height: u32,
    },
    #[error("{file}: the block texture array is full ({MAX_TEXTURE_LAYERS} layers)")]
    TooManyLayers { file: String },
    #[error(
        "{file}: an animated block texture is a column of 1 to {MAX_ANIMATION_FRAMES} frames of \
         {TEXTURE_SIZE}×{TEXTURE_SIZE} pixels, found {width}×{height}"
    )]
    NotAStrip {
        file: String,
        width: u32,
        height: u32,
    },
    #[error(
        "{file}: a block texture with {tiles} tiles is a column of as many images of \
         {TEXTURE_SIZE}×{TEXTURE_SIZE} pixels, found {width}×{height}"
    )]
    NotTiles {
        file: String,
        tiles: u32,
        width: u32,
        height: u32,
    },
    #[error("{file}: its animation: {error}")]
    Animation { file: String, error: AnimationError },
}

/// The block textures of the loaded packs: each file's appearance by block name (texture
/// layer per face) and the pixels of each layer, layer 0 being the engine's missing-texture
/// pattern. Inserted by [`build_app`](crate::build_app), turned into the GPU array at startup
/// ([`super::material`]). No registry: the appearances are resolved against the server's
/// when the pre-game handshake installs it (step N8-6).
#[derive(Resource)]
pub struct BlockTextures {
    /// Each appearance file's look, by block name: `build_app` moves it into the
    /// `PackLooks` resource (empty here afterwards).
    pub pack: PackAppearances,
    /// Mip 0 of each layer, RGBA8 sRGB, `TEXTURE_SIZE`² pixels.
    layers: Vec<Layer>,
    /// `names[i]` is the name of layer `i + 1` (layer 0, the missing texture, has none); an
    /// overlaid layer is called `base+overlay`.
    names: Vec<String>,
    animations: Vec<Animation>,
    /// The pack's replays, kept here: `pack` is moved out before the materials are made.
    replays: Vec<Replay>,
    /// The pack's textures with tiles, each with the mip 0 of its tiles after the first (which
    /// is its layer in `layers`).
    tiled: Vec<(TiledTexture, Vec<Vec<u8>>)>,
    glows: Vec<GlowImages>,
}

/// The glow of a texture (`<name>_glow.png`), its strength already in its alpha.
struct GlowImages {
    /// The texture's layer.
    layer: u16,
    /// Mip 0 of each: one for each image of the texture, or a single one for them all.
    images: Vec<Vec<u8>>,
    /// Its own animation, over a still texture.
    timeline: Option<Timeline>,
    tinted: bool,
}

/// An animated texture: its first frame is its layer in `BlockTextures::layers`.
struct Animation {
    layer: u16,
    timeline: Timeline,
    /// Mip 0 of the frames after the first.
    frames: Vec<Vec<u8>>,
}

/// One layer's mip 0 and what its alpha channel means.
struct Layer {
    rgba: Vec<u8>,
    alpha: Alpha,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Alpha {
    /// Coverage: a transparent texel shows what is behind the face (cutout, stage D).
    Coverage,
    /// Opacity: every texel lets what is behind it show through in that proportion (a
    /// translucent fluid, ADR 0047).
    Opacity,
    /// An overlaid layer's overlay mask: every texel is opaque, alpha says which ones are the
    /// overlay (the shader tints them, `FLAG_OVERLAY`).
    OverlayMask,
}

impl Alpha {
    /// `level0` followed by its smaller mips, averaged as this alpha asks.
    fn mips(self, level0: &[u8]) -> Vec<u8> {
        match self {
            Self::Coverage => mip_chain(level0, TEXTURE_SIZE),
            Self::Opacity => value_mip_chain(level0, TEXTURE_SIZE),
            Self::OverlayMask => mask_mip_chain(level0, TEXTURE_SIZE),
        }
    }
}

impl BlockTextures {
    /// `textures` are the pack's texture layers in order, starting at layer 1, then `overlaid`
    /// its overlaid layers, composed here ([`overlaid_layer`]). Every texture with a wrong
    /// size is reported, each naming its file.
    pub fn new(
        pack: PackAppearances,
        textures: Vec<DecodedTexture>,
        overlaid: Vec<OverlaidTexture>,
    ) -> Result<Self, Vec<TextureError>> {
        let mut errors = Vec::new();
        let mut layers = vec![Layer {
            rgba: missing_texture(),
            alpha: Alpha::Coverage,
        }];
        let mut names = Vec::new();
        let mut animations = Vec::new();
        let mut tiled = Vec::new();
        // At most 256 layers (`game_content::MAX_TEXTURE_LAYERS`), the first the missing one's.
        for (layer, texture) in (1_u16..).zip(textures) {
            let alpha = if pack.blended.contains(&layer) {
                Alpha::Opacity
            } else {
                Alpha::Coverage
            };
            if let Some(tiles) = pack.tiled.iter().find(|tiled| tiled.layer == layer) {
                match tiles_of(texture, &tiles.tiling) {
                    Ok((name, first, others)) => {
                        tiled.push((tiles.clone(), others));
                        layers.push(Layer { rgba: first, alpha });
                        names.push(name);
                    }
                    Err(error) => errors.push(error),
                }
                continue;
            }
            if let Some(animation) = pack.animations.get(&texture.name) {
                match strip(texture, animation) {
                    Ok((name, first, timeline, frames)) => {
                        animations.push(Animation {
                            layer,
                            timeline,
                            frames,
                        });
                        layers.push(Layer { rgba: first, alpha });
                        names.push(name);
                    }
                    Err(error) => errors.push(error),
                }
                continue;
            }
            match check_size(texture) {
                Ok((name, rgba)) => {
                    layers.push(Layer { rgba, alpha });
                    names.push(name);
                }
                Err(error) => errors.push(error),
            }
        }
        for OverlaidTexture { base, overlay } in overlaid {
            match (check_size(base), check_size(overlay)) {
                (Ok((base_name, base)), Ok((overlay_name, overlay))) => {
                    layers.push(Layer {
                        rgba: overlaid_layer(&base, &overlay),
                        alpha: Alpha::OverlayMask,
                    });
                    names.push(format!("{base_name}+{overlay_name}"));
                }
                (base, overlay) => errors.extend(base.err().into_iter().chain(overlay.err())),
            }
        }
        if errors.is_empty() {
            Ok(Self {
                replays: pack.replays.clone(),
                pack,
                layers,
                names,
                animations,
                tiled,
                glows: Vec::new(),
            })
        } else {
            Err(errors)
        }
    }

    /// Adds the glows of the pack's textures (`PackAppearances::glows`), each found in
    /// `textures` by its name.
    pub fn with_glows(mut self, textures: Vec<DecodedTexture>) -> Result<Self, Vec<TextureError>> {
        let mut errors = Vec::new();
        for texture in textures {
            let of = self
                .pack
                .glows
                .iter()
                .find(|(_, glow)| glow.texture == texture.name);
            let Some((layer, glow)) =
                of.and_then(|(base, glow)| Some((self.layer_of(base)?, glow)))
            else {
                continue;
            };
            match self.glow_images(layer, glow, texture) {
                Ok(images) => self.glows.push(images),
                Err(error) => errors.push(error),
            }
        }
        if errors.is_empty() {
            Ok(self)
        } else {
            Err(errors)
        }
    }

    /// The images of the glow of `layer`'s texture, as many as the texture's.
    fn glow_images(
        &self,
        layer: u16,
        glow: &GlowTexture,
        texture: DecodedTexture,
    ) -> Result<GlowImages, TextureError> {
        let single = texture.height == TEXTURE_SIZE;
        let tiling = self.tiled.iter().find(|(tiled, _)| tiled.layer == layer);
        let frames = self.animations.iter().find(|one| one.layer == layer);
        let (mut images, timeline) = if let Some((tiled, _)) = tiling {
            let (_, first, others) = tiles_of(texture, &tiled.tiling)?;
            (std::iter::once(first).chain(others).collect(), None)
        } else if let Some(animation) = frames.filter(|_| !single) {
            let frames = animation.frames.len() + 1;
            (
                cut(texture, u32::try_from(frames).unwrap_or(u32::MAX))?.1,
                None,
            )
        } else if let Some(animation) = &glow.animation {
            let (_, first, timeline, frames) = strip(texture, animation)?;
            let images: Vec<Vec<u8>> = std::iter::once(first).chain(frames).collect();
            (images, Some(timeline))
        } else {
            (vec![check_size(texture)?.1], None)
        };
        for texel in images.iter_mut().flat_map(|i| i.as_chunks_mut::<4>().0) {
            let alpha = u16::from(texel[3]) * u16::from(glow.glow.strength.min(100)) / 100;
            texel[3] = u8::try_from(alpha).unwrap_or(u8::MAX);
        }
        Ok(GlowImages {
            layer,
            images,
            timeline,
            tinted: glow.glow.tinted,
        })
    }

    /// The layer of the texture called `name`, if the array holds it.
    pub fn layer_of(&self, name: &str) -> Option<u16> {
        let index = self.names.iter().position(|n| n == name)?;
        u16::try_from(index + 1).ok()
    }

    /// Mip 0 of `layer` (RGBA8 sRGB, `TEXTURE_SIZE`² pixels, rows top to bottom).
    pub fn layer_rgba(&self, layer: u16) -> Option<&[u8]> {
        self.layers
            .get(usize::from(layer))
            .map(|layer| layer.rgba.as_slice())
    }

    /// Layers of the array, the missing texture included.
    pub fn layer_count(&self) -> u32 {
        // At most 256 (`game_content::MAX_TEXTURE_LAYERS`).
        u32::try_from(self.layers.len()).unwrap_or(u32::MAX)
    }

    /// Images of the array with every animation's frames, every tile and every glow, the
    /// missing texture included.
    pub fn image_count(&self) -> u32 {
        let glows: usize = self.glows.iter().map(|glow| glow.images.len()).sum();
        let frames = self.extra_images().count() + glows;
        self.layer_count()
            .saturating_add(u32::try_from(frames).unwrap_or(u32::MAX))
    }

    /// Gives images up until the array has at most `limit`, starting with what is missed least:
    /// the movements, then the glows, then the tiles (a texture that has some shows its first
    /// everywhere). The layers themselves always stay. Says what was given up, if anything.
    pub fn fit(&mut self, limit: u32) -> Option<&'static str> {
        if self.image_count() <= limit {
            return None;
        }
        self.animations.clear();
        for glow in &mut self.glows {
            glow.timeline = None;
            // A glow has an image per tile, or one per frame.
            if !self
                .tiled
                .iter()
                .any(|(tiled, _)| tiled.layer == glow.layer)
            {
                glow.images.truncate(1);
            }
        }
        if self.image_count() <= limit {
            return Some("animated textures stay still");
        }
        self.glows.clear();
        if self.image_count() <= limit {
            return Some("animated textures stay still and nothing glows");
        }
        for (_, others) in &mut self.tiled {
            others.clear();
        }
        Some(
            "animated textures stay still, nothing glows, and connected or varied textures show \
             one tile",
        )
    }

    /// The images after the layers' and before the glows', in the array's order: the
    /// animations' frames, then the tiles, each with what its layer's alpha means.
    fn extra_images(&self) -> impl Iterator<Item = (Alpha, &Vec<u8>)> {
        let frames = self.animations.iter().map(|a| (a.layer, &a.frames));
        let tiles = self
            .tiled
            .iter()
            .map(|(tiled, others)| (tiled.layer, others));
        frames.chain(tiles).flat_map(|(layer, images)| {
            let alpha = self
                .layers
                .get(usize::from(layer))
                .map_or(Alpha::Coverage, |layer| layer.alpha);
            images.iter().map(move |image| (alpha, image))
        })
    }

    /// What each layer number shows: itself or its animation, with its glow; a replay (ADR
    /// 0022 stage C, [`game_content::Replay`]) plays its texture's at its own speed, or without
    /// its glow. What [`fit`](Self::fit) gave up is not there: a texture stays on its first
    /// image, a tile shows its texture's first.
    pub fn frame_table(&self) -> FrameTable {
        let mut table = FrameTable::still();
        let first_replay = self.layers.len();
        let replays = || {
            self.replays
                .iter()
                .enumerate()
                .filter_map(|(i, replay)| Some((u16::try_from(first_replay + i).ok()?, replay)))
        };
        for (layer, replay) in replays() {
            table.show(layer, u32::from(replay.layer));
        }
        for (tiled, _) in &self.tiled {
            for number in tiled.numbers() {
                table.show(number, u32::from(tiled.layer));
            }
        }
        // The others show their first tile, as any still texture.
        let tiled = || self.tiled.iter().filter(|(_, others)| !others.is_empty());
        // Where each glow's images start: after every frame and tile.
        let mut first_glow = self
            .layer_count()
            .saturating_add(u32::try_from(self.extra_images().count()).unwrap_or(u32::MAX));
        let mut glows = BTreeMap::new();
        for glow in &self.glows {
            glows.insert(glow.layer, (first_glow, glow));
            first_glow += u32::try_from(glow.images.len()).unwrap_or(0);
        }
        // `image`, the texture's `frame`th, with its glow.
        let glowing = |layer: u16, frame: usize, image: u32| {
            let glow = glows.get(&layer).map(|&(first, glow)| {
                // A single glow is every frame's.
                let own = if glow.images.len() > 1 { frame } else { 0 };
                (first + u32::try_from(own).unwrap_or(0), glow.tinted)
            });
            with_glow(image, glow)
        };
        // Every number of a layer's texture, itself first, drawn with its glow or without.
        let numbers = |layer: u16, lit: bool| -> Vec<(u16, i32)> {
            let replays = replays().filter(|(_, r)| r.layer == layer && r.glows == lit);
            lit.then_some((layer, 1000))
                .into_iter()
                .chain(replays.map(|(number, replay)| (number, replay.speed)))
                .collect()
        };
        let mut play = |numbers: &[(u16, i32)], timeline: &Timeline, images: Vec<u32>| {
            if numbers.is_empty() {
                return;
            }
            let still = images.first().copied().unwrap_or_default();
            let first = table.add(&PlacedAnimation { timeline, images });
            for &(number, speed) in numbers {
                table.show(number, still);
                table.play(number, timeline, first, speed);
            }
        };
        let mut next_image = self.layer_count();
        for animation in &self.animations {
            let images: Vec<u32> = std::iter::once(u32::from(animation.layer))
                .chain(animation.frames.iter().map(|_| {
                    let image = next_image;
                    next_image += 1;
                    image
                }))
                .collect();
            let layer = animation.layer;
            let lit = images.iter().enumerate();
            let lit = lit
                .map(|(frame, &image)| glowing(layer, frame, image))
                .collect();
            play(&numbers(layer, true), &animation.timeline, lit);
            play(&numbers(layer, false), &animation.timeline, images);
        }
        // Still textures whose glow plays.
        for (&layer, (_, glow)) in &glows {
            if let Some(timeline) = &glow.timeline {
                let lit = (0..glow.images.len()).map(|frame| glowing(layer, frame, layer.into()));
                play(&numbers(layer, true), timeline, lit.collect());
            }
        }
        // Still textures with a still glow (its numbers without it already show the image).
        for (&layer, (_, glow)) in &glows {
            let plays = glow.timeline.is_some()
                || self.animations.iter().any(|one| one.layer == layer)
                || tiled().any(|(tiled, _)| tiled.layer == layer);
            if !plays {
                for (number, _) in numbers(layer, true) {
                    table.show(number, glowing(layer, 0, layer.into()));
                }
            }
        }
        for (tiled, others) in tiled() {
            let images = std::iter::once(u32::from(tiled.layer)).chain(others.iter().map(|_| {
                let image = next_image;
                next_image += 1;
                image
            }));
            let images = images
                .enumerate()
                .map(|(tile, image)| glowing(tiled.layer, tile, image));
            match &tiled.tiling {
                Tiling::Repeat { width, .. } => table.tile(tiled.layer, images, Some(*width)),
                Tiling::Random { weights } => {
                    let drawn = images.zip(weights).flat_map(|(image, &weight)| {
                        std::iter::repeat_n(image, usize::from(weight))
                    });
                    table.tile(tiled.layer, drawn, None);
                }
                Tiling::Full
                | Tiling::Compact
                | Tiling::Horizontal
                | Tiling::Vertical
                | Tiling::Top => {
                    for (number, image) in tiled.numbers().zip(images) {
                        table.show(number, image);
                    }
                }
            }
        }
        table
    }

    /// The `texture_2d_array` image: every layer with its mip chain, then the animations' other
    /// frames, the other tiles and the glows; sampler included.
    pub fn to_image(&self) -> Image {
        let mut data = Vec::new();
        for layer in &self.layers {
            // `TextureDataOrder::LayerMajor` (the default): layer 0 mips 0..n, layer 1...
            data.extend(layer.alpha.mips(&layer.rgba));
        }
        for (alpha, image) in self.extra_images() {
            data.extend(alpha.mips(image));
        }
        for image in self.glows.iter().flat_map(|glow| &glow.images) {
            data.extend(value_mip_chain(image, TEXTURE_SIZE));
        }
        let size = Extent3d {
            width: TEXTURE_SIZE,
            height: TEXTURE_SIZE,
            depth_or_array_layers: self.image_count(),
        };
        // `Image::new` asserts that the data holds one level only: set it after.
        let mut image = Image::new_uninit(
            size,
            TextureDimension::D2,
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::RENDER_WORLD,
        );
        image.data = Some(data);
        image.texture_descriptor.mip_level_count = MIP_LEVELS;
        // Explicit: with a single layer the default view would be a plain 2D texture, which
        // the shader's `texture_2d_array` binding refuses.
        image.texture_view_descriptor = Some(TextureViewDescriptor {
            dimension: Some(TextureViewDimension::D2Array),
            ..Default::default()
        });
        image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
            label: Some("block_textures".into()),
            // Greedy quads (stage E) carry UVs past 1 and tile.
            address_mode_u: ImageAddressMode::Repeat,
            address_mode_v: ImageAddressMode::Repeat,
            mag_filter: ImageFilterMode::Nearest,
            min_filter: ImageFilterMode::Nearest,
            mipmap_filter: ImageFilterMode::Linear,
            ..Default::default()
        });
        image
    }
}

/// The name and pixels of `texture`, or the error naming its file if it is not
/// `TEXTURE_SIZE`².
fn check_size(texture: DecodedTexture) -> Result<(String, Vec<u8>), TextureError> {
    if (texture.width, texture.height) == (TEXTURE_SIZE, TEXTURE_SIZE) {
        Ok((texture.name, texture.rgba))
    } else {
        Err(TextureError::WrongSize {
            file: texture.file,
            width: texture.width,
            height: texture.height,
        })
    }
}

/// A texture's name, its first tile and the others, from its strip; a [`Tiling::Compact`] one's
/// 47 made here.
fn tiles_of(
    texture: DecodedTexture,
    tiling: &Tiling,
) -> Result<(String, Vec<u8>, Vec<Vec<u8>>), TextureError> {
    let (name, images) = cut(texture, tiling.images())?;
    let parts: Vec<&[u8]> = images.iter().map(Vec::as_slice).collect();
    let mut images: Vec<Vec<u8>> = match (tiling, parts.as_slice()) {
        (Tiling::Compact, &[alone, whole, column, row, corners]) => FULL_TILES
            .iter()
            .map(|&sides| compose_tile(sides, [alone, whole, column, row, corners]))
            .collect(),
        _ => images,
    };
    let first = images.remove(0);
    Ok((name, first, images))
}

/// A texture's name and the `count` images of its strip.
fn cut(texture: DecodedTexture, count: u32) -> Result<(String, Vec<Vec<u8>>), TextureError> {
    if texture.width != TEXTURE_SIZE
        || Some(texture.height) != TEXTURE_SIZE.checked_mul(count)
        || texture.rgba.len() != TILE_BYTES * count as usize
    {
        return Err(TextureError::NotTiles {
            file: texture.file,
            tiles: count,
            width: texture.width,
            height: texture.height,
        });
    }
    let images = texture.rgba.as_chunks::<TILE_BYTES>().0;
    Ok((
        texture.name,
        images.iter().map(|image| image.to_vec()).collect(),
    ))
}

/// Bytes of one image's mip 0.
const TILE_BYTES: usize = (TEXTURE_SIZE * TEXTURE_SIZE * 4) as usize;

/// The full tile joined on `sides`, each quarter from the [`Tiling::Compact`] tile whose quarter
/// joins the same way.
fn compose_tile(sides: JoinedSides, [alone, whole, column, row, corners]: [&[u8]; 5]) -> Vec<u8> {
    let joined = |bit: u8| sides.0 & bit != 0;
    let half = TEXTURE_SIZE as usize / 2;
    let mut tile = vec![0; TILE_BYTES];
    for (at, texel) in tile.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (at % (2 * half), at / (2 * half));
        let (vertical, horizontal, corner) = match (x < half, y < half) {
            (false, true) => (JoinedSides::UP, JoinedSides::RIGHT, JoinedSides::UP_RIGHT),
            (false, false) => (
                JoinedSides::DOWN,
                JoinedSides::RIGHT,
                JoinedSides::DOWN_RIGHT,
            ),
            (true, false) => (JoinedSides::DOWN, JoinedSides::LEFT, JoinedSides::DOWN_LEFT),
            (true, true) => (JoinedSides::UP, JoinedSides::LEFT, JoinedSides::UP_LEFT),
        };
        let source = match (joined(vertical), joined(horizontal)) {
            (false, false) => alone,
            (true, false) => column,
            (false, true) => row,
            (true, true) if joined(corner) => whole,
            (true, true) => corners,
        };
        if let Some(from) = source.get(at * 4..at * 4 + 4) {
            texel.copy_from_slice(from);
        }
    }
    tile
}

/// The name, first frame, timeline and other frames of `texture`, a vertical strip of
/// `TEXTURE_SIZE`² frames played as `animation` says.
#[expect(clippy::type_complexity, reason = "the parts of one strip, used once")]
fn strip(
    texture: DecodedTexture,
    animation: &TextureAnimation,
) -> Result<(String, Vec<u8>, Timeline, Vec<Vec<u8>>), TextureError> {
    let count = texture.height / TEXTURE_SIZE;
    let frames = u16::try_from(count)
        .ok()
        .filter(|frames| (1..=MAX_ANIMATION_FRAMES).contains(frames))
        .filter(|_| texture.width == TEXTURE_SIZE && texture.height.is_multiple_of(TEXTURE_SIZE));
    let Some(frames) = frames else {
        return Err(TextureError::NotAStrip {
            file: texture.file,
            width: texture.width,
            height: texture.height,
        });
    };
    let timeline = animation
        .compile(frames)
        .map_err(|error| TextureError::Animation {
            file: texture.file,
            error,
        })?;
    let frame_bytes = (TEXTURE_SIZE * TEXTURE_SIZE * 4) as usize;
    let mut images = texture.rgba.chunks_exact(frame_bytes).map(<[u8]>::to_vec);
    let first = images.next().unwrap_or_default();
    Ok((texture.name, first, timeline, images.collect()))
}

/// Magenta and black 8-pixel checks: shown by an id without appearance, impossible to miss.
fn missing_texture() -> Vec<u8> {
    let mut rgba = Vec::new();
    for y in 0..TEXTURE_SIZE {
        for x in 0..TEXTURE_SIZE {
            let magenta = (x / 8 + y / 8) % 2 == 0;
            rgba.extend(if magenta {
                [255, 0, 255, 255]
            } else {
                [0, 0, 0, 255]
            });
        }
    }
    rgba
}

/// An overlaid layer's mip 0 (ADR 0022 stage B): each texel of `overlay` with alpha of at least
/// one half (the pack's pixel-art cutout), else the texel of `base`; its alpha 255 where the
/// overlay is, 0 where the base shows. Both are `TEXTURE_SIZE`² RGBA8 sRGB.
pub fn overlaid_layer(base: &[u8], overlay: &[u8]) -> Vec<u8> {
    // `as_chunks`: whole RGBA texels as `[u8; 4]` (a trailing partial texel, impossible for
    // checked 32×32 images, is ignored).
    let (base, _) = base.as_chunks::<4>();
    let (overlay, _) = overlay.as_chunks::<4>();
    base.iter()
        .zip(overlay)
        .flat_map(|(&[r, g, b, _], &[or, og, ob, oa])| {
            if oa >= 128 {
                [or, og, ob, 255]
            } else {
                [r, g, b, 0]
            }
        })
        .collect()
}

/// `level0` (`size`² RGBA8 sRGB pixels, `size` a power of two) followed by every smaller mip
/// level down to 1×1, alpha being coverage.
pub fn mip_chain(level0: &[u8], size: u32) -> Vec<u8> {
    chain(level0, size, Averages::Coverage)
}

/// The same for a glow or a translucent texture: alpha is how much of it covers the texel, a
/// value averaged like any other. Keeping a coverage would scale it: a uniform opacity would
/// come down to the cutoff at the first smaller level, and to nothing from under it.
fn value_mip_chain(level0: &[u8], size: u32) -> Vec<u8> {
    chain(level0, size, Averages::Weighted)
}

/// The same for an overlaid layer: alpha is the overlay mask, every texel opaque, so colours
/// are averaged without weighting (the base's colour must not vanish where the mask is 0) and
/// the mask is averaged like a value (the tint fades in proportion at distance).
fn mask_mip_chain(level0: &[u8], size: u32) -> Vec<u8> {
    chain(level0, size, Averages::Plain)
}

/// How a mip's texels are made from the level above.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Averages {
    /// Colours weighted by alpha, and as many texels past the cutoff as in mip 0.
    Coverage,
    /// Colours weighted by alpha.
    Weighted,
    /// Colours and alpha each on their own.
    Plain,
}

fn chain(level0: &[u8], size: u32, averages: Averages) -> Vec<u8> {
    let mut chain = level0.to_vec();
    // A texture with holes (ADR 0022 stage D: a cutout block's leaves): each mip keeps the
    // share of texels past the cutoff that mip 0 has, or the holes would close at distance.
    let coverage = (averages == Averages::Coverage
        && level0
            .as_chunks::<4>()
            .0
            .iter()
            .any(|texel| texel[3] < u8::MAX))
    .then(|| coverage_of(level0));
    let (mut level, mut size) = (level0.to_vec(), size);
    while size > 1 {
        level = downsample(&level, size, averages != Averages::Plain);
        size /= 2;
        if let Some(target) = coverage {
            keep_coverage(&mut level, target);
        }
        chain.extend_from_slice(&level);
    }
    chain
}

/// The share of `rgba`'s texels the cutout material keeps (alpha at least its cutoff).
fn coverage_of(rgba: &[u8]) -> f32 {
    let texels = rgba.len() / 4;
    if texels == 0 {
        return 0.0;
    }
    let kept = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|texel| f32::from(texel[3]) / 255.0 >= super::material::CUTOUT_ALPHA_CUTOFF)
        .count();
    kept as f32 / texels as f32
}

/// Scales `level`'s alpha so its coverage comes as near `target` as one scale can bring it
/// (Castaño's coverage-preserving mipmaps, "Computing Alpha Mipmaps", 2010: a bisection on the
/// scale; alpha clamped to 0..=255).
fn keep_coverage(level: &mut [u8], target: f32) {
    let scaled = |level: &[u8], scale: f32| -> Vec<u8> {
        level
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|texel| {
                let alpha = (f32::from(texel[3]) * scale).round().clamp(0.0, 255.0) as u8;
                [texel[0], texel[1], texel[2], alpha]
            })
            .collect()
    };
    let (mut low, mut high) = (0.0_f32, 4.0_f32);
    for _ in 0..16 {
        let middle = (low + high) / 2.0;
        if coverage_of(&scaled(level, middle)) < target {
            low = middle;
        } else {
            high = middle;
        }
    }
    let best = [low, high]
        .into_iter()
        .min_by(|a, b| {
            let error = |scale: f32| (coverage_of(&scaled(level, scale)) - target).abs();
            error(*a).total_cmp(&error(*b))
        })
        .unwrap_or(1.0);
    level.copy_from_slice(&scaled(level, best));
}

/// Halves a `size`² RGBA8 sRGB image with a 2×2 box filter, averaged in **linear** light
/// (averaging sRGB bytes darkens every mip) and, if `alpha_weighted`, weighted by alpha, so
/// the colour of a fully transparent texel never bleeds into its neighbours.
fn downsample(src: &[u8], size: u32, alpha_weighted: bool) -> Vec<u8> {
    let half = size / 2;
    let mut out = Vec::with_capacity((half * half * 4) as usize);
    let to_linear = |byte: u8| Srgba::gamma_function(f32::from(byte) / 255.0);
    let to_byte = |value: f32| (value * 255.0).round().clamp(0.0, 255.0) as u8;
    for y in 0..half {
        for x in 0..half {
            let (mut rgb, mut alpha) = ([0.0_f32; 3], 0.0_f32);
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let i = (((2 * y + dy) * size + 2 * x + dx) * 4) as usize;
                let a = f32::from(src[i + 3]) / 255.0;
                let weight = if alpha_weighted { a } else { 1.0 };
                for (c, sum) in rgb.iter_mut().enumerate() {
                    *sum += to_linear(src[i + c]) * weight;
                }
                alpha += a;
            }
            let total = if alpha_weighted { alpha } else { 4.0 };
            let rgb = if total > 0.0 {
                rgb.map(|c| c / total)
            } else {
                [0.0; 3]
            };
            out.extend(rgb.map(|c| to_byte(Srgba::gamma_function_inverse(c))));
            out.push(to_byte(alpha / 4.0));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use game_content::MAX_LAYER_NUMBERS;

    use super::*;

    fn texture(file: &str, size: u32) -> DecodedTexture {
        let stem = file.rsplit('/').next().unwrap_or(file);
        DecodedTexture {
            name: stem.trim_end_matches(".png").into(),
            file: file.into(),
            width: size,
            height: size,
            rgba: vec![200; (size * size * 4) as usize],
        }
    }

    /// A tile of one shade, a strip of them.
    fn strip_of(shades: &[u8]) -> DecodedTexture {
        DecodedTexture {
            name: "ns:tiles".into(),
            file: "tiles.png".into(),
            width: 32,
            height: 32 * shades.len() as u32,
            rgba: shades
                .iter()
                .flat_map(|&shade| [shade, shade, shade, 255].repeat(32 * 32))
                .collect(),
        }
    }

    /// A pack whose one texture has tiles, as the content gives it.
    fn tiled_pack(tiling: Tiling) -> PackAppearances {
        let mut pack = PackAppearances::default();
        pack.textures = vec!["ns:tiles".into()];
        pack.tiled = vec![TiledTexture {
            layer: 1,
            first: tiling.method().map(|_| 2),
            tiling,
        }];
        pack
    }

    /// Each tile's number shows its image, after the layers'; where the array cannot hold them,
    /// every number shows the first.
    #[test]
    fn a_tile_number_shows_its_image() {
        let mut textures = BlockTextures::new(
            tiled_pack(Tiling::Horizontal),
            vec![strip_of(&[10, 20, 30, 40])],
            Vec::new(),
        )
        .unwrap();
        assert_eq!((textures.layer_count(), textures.image_count()), (2, 5));
        let shown =
            |table: &FrameTable| [1, 2, 3, 4, 5].map(|number: usize| table.rows()[number][0]);
        assert_eq!(shown(&textures.frame_table()), [1, 1, 2, 3, 4]);
        let image = textures.to_image();
        let size = image.data.as_ref().unwrap().len() / 5;
        let shade = |layer: usize| image.data.as_ref().unwrap()[layer * size];
        assert_eq!([1, 2, 3, 4].map(shade), [10, 20, 30, 40]);
        assert!(textures.fit(2).is_some());
        assert_eq!(shown(&textures.frame_table()), [1, 1, 1, 1, 1]);
    }

    /// A card with too few array layers loses the movements first, then the glows, and the tiles
    /// last. Failed before (audit A68): all went at once, and the log named the animations only.
    #[test]
    fn a_small_array_keeps_the_tiles_longest() {
        let mut belt = strip_of(&[10, 11]);
        belt.name = "ns:belt".into();
        let mut glow = strip_of(&[200]);
        glow.name = "ns:glow".into();
        let mut pack = glowing_pack(100, None);
        for one in pack.glows.values_mut() {
            one.texture = "ns:glow".into();
        }
        pack.animations
            .insert("ns:belt".into(), TextureAnimation::default());
        pack.tiled = tiled_pack(Tiling::Horizontal).tiled;
        pack.tiled[0].layer = 2;
        pack.tiled[0].first = Some(4);
        let mut textures = BlockTextures::new(
            pack,
            vec![belt, strip_of(&[20, 21, 22, 23]), lamp(&[30])],
            Vec::new(),
        )
        .unwrap()
        .with_glows(vec![glow])
        .unwrap();
        // Four layers, a frame, three tiles and a glow.
        assert_eq!((textures.layer_count(), textures.image_count()), (4, 9));
        assert_eq!(textures.fit(9), None);
        let seen = |textures: &BlockTextures| {
            let table = textures.frame_table();
            let plays = table.rows()[1][2] != 0;
            let glows = table.rows()[3][0] >> 16 != 0;
            let last_tile = table.rows()[7][0];
            let layers = textures.to_image().texture_descriptor.size;
            (plays, glows, last_tile, layers.depth_or_array_layers)
        };
        assert_eq!(seen(&textures), (true, true, 7, 9));

        assert_eq!(textures.fit(8), Some("animated textures stay still"));
        assert_eq!(seen(&textures), (false, true, 6, 8));

        let said = textures.fit(7).unwrap();
        assert!(said.contains("nothing glows"), "{said}");
        assert_eq!(seen(&textures), (false, false, 6, 7));

        let said = textures.fit(6).unwrap();
        assert!(said.contains("one tile"), "{said}");
        assert_eq!(seen(&textures), (false, false, 2, 4));
    }

    /// A pack of one texture, `ns:lamp`, whose glow is `ns:tiles`.
    fn glowing_pack(strength: u8, animation: Option<TextureAnimation>) -> PackAppearances {
        let mut pack = PackAppearances::default();
        pack.textures = vec!["ns:lamp".into()];
        pack.glows.insert(
            "ns:lamp".into(),
            GlowTexture {
                texture: "ns:tiles".into(),
                glow: game_content::Glow {
                    strength,
                    tinted: true,
                },
                animation,
            },
        );
        pack
    }

    /// `strip_of(shades)` as the image of `ns:lamp`.
    fn lamp(shades: &[u8]) -> DecodedTexture {
        DecodedTexture {
            name: "ns:lamp".into(),
            ..strip_of(shades)
        }
    }

    /// The images and glows, tinted ones only, in rows of the table.
    fn words(rows: &[[u32; 4]]) -> Vec<(u32, u32)> {
        let word = |row: &[u32; 4]| {
            assert_eq!(row[0] >> 31, u32::from(row[0] >> 16 != 0), "tinted");
            (row[0] & 0xffff, row[0] >> 16 & 0x7fff)
        };
        rows.iter().map(word).collect()
    }

    /// A glow is an image after every other, its strength in its alpha, shown beside its
    /// texture's; a number without it shows the texture alone.
    #[test]
    fn a_glow_is_drawn_with_its_texture() {
        let mut pack = glowing_pack(50, None);
        pack.replays = vec![Replay {
            layer: 1,
            speed: 1000,
            glows: false,
        }];
        let mut textures = BlockTextures::new(pack, vec![lamp(&[10])], Vec::new())
            .unwrap()
            .with_glows(vec![strip_of(&[200])])
            .unwrap();
        assert_eq!((textures.layer_count(), textures.image_count()), (2, 3));
        let table = textures.frame_table();
        assert_eq!(words(&table.rows()[..3]), [(0, 0), (1, 2), (1, 0)]);
        let data = textures.to_image().data.unwrap();
        assert_eq!(data[2 * data.len() / 3..][..4], [200, 200, 200, 127]);
        assert!(textures.fit(2).is_some());
        let still = textures.frame_table();
        assert_eq!(words(&still.rows()[..3]), [(0, 0), (1, 0), (1, 0)]);
    }

    /// The frames of a glow play over a still texture; those of an animated texture follow its
    /// own, and a single one serves them all.
    #[test]
    fn a_glow_plays_with_its_texture_or_over_it() {
        let slots = |textures: &BlockTextures| {
            let table = textures.frame_table();
            let [_, first, count, _] = table.rows()[1];
            words(&table.rows()[first as usize..][..count as usize])
        };
        let own = glowing_pack(100, Some(TextureAnimation::default()));
        let over = BlockTextures::new(own, vec![lamp(&[10])], Vec::new())
            .unwrap()
            .with_glows(vec![strip_of(&[1, 2, 3])])
            .unwrap();
        assert_eq!(slots(&over), [(1, 2), (1, 3), (1, 4)]);

        let played = |glow: &[u8]| {
            let mut pack = glowing_pack(100, None);
            pack.animations
                .insert("ns:lamp".into(), TextureAnimation::default());
            BlockTextures::new(pack, vec![lamp(&[10, 20])], Vec::new())
                .unwrap()
                .with_glows(vec![strip_of(glow)])
        };
        assert_eq!(slots(&played(&[1, 2]).unwrap()), [(1, 3), (2, 4)]);
        assert_eq!(slots(&played(&[1]).unwrap()), [(1, 3), (2, 3)]);
        let errors = played(&[1, 2, 3]).err().unwrap();
        assert!(errors[0].to_string().contains("tiles.png"), "{errors:?}");
    }

    /// Each tile has the glow of its own number.
    #[test]
    fn a_glow_has_the_tiles_of_its_texture() {
        let mut pack = glowing_pack(100, None);
        pack.tiled = tiled_pack(Tiling::Top).tiled;
        let textures = BlockTextures::new(pack, vec![lamp(&[10, 20])], Vec::new())
            .unwrap()
            .with_glows(vec![strip_of(&[1, 2])])
            .unwrap();
        let table = textures.frame_table();
        assert_eq!(words(&table.rows()[2..4]), [(1, 3), (2, 4)]);
    }

    /// A tile drawn at random has as many slots as its weight.
    #[test]
    fn weights_repeat_their_tile() {
        let tiling = Tiling::Random {
            weights: vec![2, 0, 1],
        };
        let textures =
            BlockTextures::new(tiled_pack(tiling), vec![strip_of(&[1, 2, 3])], Vec::new()).unwrap();
        let table = textures.frame_table();
        let first = table.rows()[1][1] as usize;
        let slots: Vec<u32> = table.rows()[first..].iter().map(|row| row[0]).collect();
        assert_eq!(slots, [1, 1, 3]);
    }

    /// Every quarter of a composed tile comes from the image whose quarter joins alike.
    #[test]
    fn a_compact_texture_makes_the_47_tiles() {
        let shades = [10, 20, 30, 40, 50];
        let (_, first, others) = tiles_of(strip_of(&shades), &Tiling::Compact).unwrap();
        assert_eq!(others.len(), 46);
        // Upper left, upper right, lower left, lower right.
        let quarters =
            |tile: &[u8]| [(8, 8), (24, 8), (8, 24), (24, 24)].map(|(x, y)| tile[(y * 32 + x) * 4]);
        assert_eq!(quarters(&first), [10; 4], "alone");
        let tile = |sides: u8| {
            let number = game_voxel::TileMethod::Full.tile(JoinedSides(sides));
            quarters(&others[usize::from(number) - 1])
        };
        let (up, right) = (JoinedSides::UP, JoinedSides::RIGHT);
        assert_eq!(tile(u8::MAX), [20; 4], "joined everywhere");
        assert_eq!(tile(up), [30, 30, 10, 10]);
        assert_eq!(tile(right), [10, 40, 10, 40]);
        assert_eq!(tile(up | right), [30, 50, 10, 40], "a corner's mark");
        assert_eq!(tile(up | right | JoinedSides::UP_RIGHT), [30, 20, 10, 40]);
    }

    #[test]
    fn a_strip_holds_as_many_images_as_tiles() {
        let error = tiles_of(strip_of(&[1, 2, 3]), &Tiling::Vertical).unwrap_err();
        assert_eq!(
            error.to_string(),
            "tiles.png: a block texture with 4 tiles is a column of as many images of 32×32 \
             pixels, found 32×96"
        );
    }

    #[test]
    fn mips_average_in_linear_light() {
        // Black and white: the linear midpoint is sRGB 188, not the naive 128.
        let checker = [
            0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255, 255, 0, 0, 0, 255,
        ];
        let chain = mip_chain(&checker, 2);
        assert_eq!(chain.len(), 4 * 4 + 4);
        assert_eq!(chain[16..], [188, 188, 188, 255]);
        // A uniform colour stays the same at every level.
        let grey = [90, 120, 150, 255].repeat(4);
        assert_eq!(mip_chain(&grey, 2)[16..], [90, 120, 150, 255]);
    }

    #[test]
    fn transparent_texels_do_not_bleed_their_colour() {
        // Two invisible red texels and two opaque blue ones: blue at half coverage.
        let rgba = [255, 0, 0, 0, 0, 0, 255, 255, 255, 0, 0, 0, 0, 0, 255, 255];
        // The colour only: the alpha is the coverage rule's (stage D) to choose.
        assert_eq!(mip_chain(&rgba, 2)[16..19], [0, 0, 255]);
        // Fully transparent stays transparent black.
        assert_eq!(mip_chain(&[9, 9, 9, 0].repeat(4), 2)[16..], [0, 0, 0, 0]);
    }

    /// ADR 0022 stage D: a texture with holes keeps, in each mip, about the share of kept
    /// texels its mip 0 has; a plain average would close them (here 70 % kept, which the
    /// plain average turns into far more).
    #[test]
    fn a_cutout_textures_mips_keep_their_coverage() {
        // Holes in clumps, from a position hash: 30 % of the texels.
        let level0: Vec<u8> = (0..32_u32 * 32)
            .flat_map(|i| {
                let (x, y) = (i % 32 / 3, i / 32 / 3);
                let h = (x.wrapping_mul(0x9e37_79b1) ^ y.wrapping_mul(0x85eb_ca77)) >> 7;
                let alpha = if h % 10 < 3 { 0 } else { 255 };
                [40, 140, 40, alpha]
            })
            .collect();
        let target = coverage_of(&level0);
        assert!((0.6..0.8).contains(&target), "{target}");
        let chain = mip_chain(&level0, 32);
        let mut at = 32 * 32 * 4;
        let mut plain = level0.clone();
        for size in [16_usize, 8, 4] {
            let level = &chain[at..at + size * size * 4];
            assert!(
                (coverage_of(level) - target).abs() < 0.12,
                "mip {size}: {} for {target}",
                coverage_of(level)
            );
            plain = downsample(&plain, (size * 2) as u32, true);
            at += size * size * 4;
        }
        // The plain average of the last level kept: holes closed.
        assert!(
            coverage_of(&plain) > target + 0.15,
            "{}",
            coverage_of(&plain)
        );
        // A texture without holes is unchanged by the rule.
        let opaque = [7, 7, 7, 255].repeat(32 * 32);
        assert_eq!(mip_chain(&opaque, 32)[32 * 32 * 4..][..4], [7, 7, 7, 255]);
    }

    /// A translucent texture is as opaque at every distance, on both sides of the cutoff (a
    /// cutout's coverage rule brought 180 down to 128, and 100 to 0), its other frames and tiles
    /// too; the same image drawn cutout keeps the coverage rule.
    #[test]
    fn a_blended_textures_mips_keep_its_opacity() {
        let strip = |opacity: u8, images: u32| DecodedTexture {
            name: "ns:tiles".into(),
            file: "tiles.png".into(),
            width: 32,
            height: 32 * images,
            rgba: [90, 120, 150, opacity].repeat((32 * 32 * images) as usize),
        };
        let mut animated = PackAppearances::default();
        animated
            .animations
            .insert("ns:tiles".to_owned(), TextureAnimation::default());
        for opacity in [100, 180] {
            for mut pack in [animated.clone(), tiled_pack(Tiling::Horizontal)] {
                let images = if pack.tiled.is_empty() { 3 } else { 4 };
                pack.blended.insert(1);
                let textures =
                    BlockTextures::new(pack, vec![strip(opacity, images)], Vec::new()).unwrap();
                let data = textures.to_image().data.unwrap();
                // After the missing texture's six levels.
                let texels = data[4 * 1365..].as_chunks::<4>().0;
                assert_eq!(texels.len(), images as usize * 1365);
                assert!(
                    texels.iter().all(|texel| *texel == [90, 120, 150, opacity]),
                    "opacity {opacity}, {images} images"
                );
            }
        }
        let cutout =
            BlockTextures::new(PackAppearances::default(), vec![strip(180, 1)], Vec::new())
                .unwrap();
        assert_eq!(cutout.layers[1].alpha, Alpha::Coverage);
    }

    #[test]
    fn a_32_pixel_texture_has_six_levels() {
        let chain = mip_chain(&[7; 32 * 32 * 4], 32);
        assert_eq!(chain.len(), 4 * (1024 + 256 + 64 + 16 + 4 + 1));
        assert_eq!(MIP_LEVELS, 6);
    }

    #[test]
    fn wrong_sizes_are_all_reported_with_their_file() {
        let mut tall = texture("content/mossholm/assets/textures/blocks/tall.png", 32);
        tall.height = 64;
        let errors = BlockTextures::new(
            PackAppearances::default(),
            vec![
                texture("content/mossholm/assets/textures/blocks/stone.png", 32),
                texture("content/mossholm/assets/textures/blocks/big.png", 64),
                tall,
            ],
            Vec::new(),
        )
        .err()
        .unwrap();
        let shown: Vec<String> = errors.iter().map(ToString::to_string).collect();
        assert_eq!(
            shown,
            [
                "content/mossholm/assets/textures/blocks/big.png: a block texture must be 32×32 \
                 pixels, found 64×64",
                "content/mossholm/assets/textures/blocks/tall.png: a block texture must be 32×32 \
                 pixels, found 32×64",
            ]
        );
    }

    #[test]
    fn the_image_is_an_array_with_the_missing_texture_first() {
        let textures = BlockTextures::new(
            PackAppearances::default(),
            vec![texture("stone.png", 32)],
            Vec::new(),
        )
        .unwrap();
        assert_eq!(textures.layer_count(), 2);
        let image = textures.to_image();
        let descriptor = &image.texture_descriptor;
        assert_eq!(descriptor.size.depth_or_array_layers, 2);
        assert_eq!(descriptor.mip_level_count, 6);
        assert_eq!(descriptor.format, TextureFormat::Rgba8UnormSrgb);
        let data = image.data.as_ref().unwrap();
        assert_eq!(data.len(), 2 * 4 * 1365);
        assert_eq!(
            data[..4],
            [255, 0, 255, 255],
            "layer 0 is the magenta check"
        );
        assert_eq!(
            data[4 * 1365..4 * 1365 + 4],
            [200; 4],
            "layer 1 is the texture"
        );
        // Even a lone layer is viewed as an array.
        let alone = BlockTextures::new(PackAppearances::default(), Vec::new(), Vec::new()).unwrap();
        let view = alone.to_image().texture_view_descriptor.unwrap();
        assert_eq!(view.dimension, Some(TextureViewDimension::D2Array));
    }

    /// Layers are found by texture name, from layer 1 (layer 0 is the missing texture).
    #[test]
    fn layers_are_found_by_name() {
        let textures = BlockTextures::new(
            PackAppearances::default(),
            vec![texture("stone.png", 32), texture("dirt.png", 32)],
            Vec::new(),
        )
        .unwrap();
        assert_eq!(textures.layer_of("stone"), Some(1));
        assert_eq!(textures.layer_of("dirt"), Some(2));
        assert_eq!(textures.layer_of("short_grass"), None);
        assert_eq!(textures.layer_count(), 3);
        assert_eq!(textures.layer_rgba(3), None);
    }

    /// A strip of three frames: the first is the texture's own layer, the others come after
    /// every layer, and a replay number (after the layers too) shows the same images. A GPU
    /// without room for them keeps the first frames.
    #[test]
    fn an_animated_textures_frames_follow_the_layers() {
        let mut belt = texture("belt.png", 32);
        belt.height = 96;
        belt.rgba = [10_u8, 20, 30]
            .iter()
            .flat_map(|&grey| [grey, grey, grey, 255].repeat(32 * 32))
            .collect();
        let mut pack = PackAppearances::default();
        pack.animations
            .insert("belt".to_owned(), TextureAnimation::default());
        pack.replays = [0, -1000]
            .map(|speed| Replay {
                layer: 1,
                speed,
                glows: true,
            })
            .into();
        let mut textures =
            BlockTextures::new(pack, vec![belt, texture("dirt.png", 32)], Vec::new()).unwrap();
        // As `assemble` does before the materials are made.
        let _ = std::mem::take(&mut textures.pack);
        assert_eq!(textures.layer_of("belt"), Some(1));
        assert_eq!(textures.layer_count(), 3);
        assert_eq!(textures.image_count(), 5);
        assert_eq!(textures.layer_rgba(1).unwrap()[..4], [10, 10, 10, 255]);

        let image = textures.to_image();
        assert_eq!(image.texture_descriptor.size.depth_or_array_layers, 5);
        let data = image.data.unwrap();
        let texel = |layer: usize| data[layer * 4 * 1365];
        assert_eq!([1, 3, 4].map(texel), [10, 20, 30]);
        assert_eq!(data.len(), 5 * 4 * 1365);

        let table = textures.frame_table();
        let slots = u32::try_from(MAX_LAYER_NUMBERS).unwrap();
        assert_eq!(table.rows()[1], [1, slots, 3, 0]);
        assert_eq!(table.rows()[2], [2, 0, 0, 0]);
        assert_eq!(table.rows()[3], [1, 0, 0, 0], "a stopped replay");
        assert_eq!(table.rows()[4], [1, slots, 3, 0], "a backwards replay");
        let images: Vec<u32> = table.rows()[MAX_LAYER_NUMBERS..]
            .iter()
            .map(|slot| slot[0])
            .collect();
        assert_eq!(images, [1, 3, 4]);

        assert_eq!(textures.fit(4), Some("animated textures stay still"));
        let still = textures.to_image();
        assert_eq!(still.texture_descriptor.size.depth_or_array_layers, 3);
        assert_eq!(still.data.unwrap().len(), 3 * 4 * 1365);
        let table = textures.frame_table();
        assert_eq!(table.rows().len(), MAX_LAYER_NUMBERS);
        assert_eq!(table.rows()[1], [1, 0, 0, 0]);
        assert_eq!(table.rows()[4], [1, 0, 0, 0]);
    }

    #[test]
    fn a_bad_strip_names_its_file() {
        let load = |width: u32, height: u32, animation: TextureAnimation| {
            let belt = DecodedTexture {
                name: "belt".into(),
                file: "belt.png".into(),
                width,
                height,
                rgba: vec![0; (width * height * 4) as usize],
            };
            let mut pack = PackAppearances::default();
            pack.animations.insert("belt".to_owned(), animation);
            BlockTextures::new(pack, vec![belt], Vec::new())
                .err()
                .unwrap()
        };
        for (width, height) in [(32, 48), (64, 64), (32, 0), (32, 32 * 257)] {
            assert_eq!(
                load(width, height, TextureAnimation::default()),
                [TextureError::NotAStrip {
                    file: "belt.png".into(),
                    width,
                    height
                }]
            );
        }
        let order = game_content::FrameOrder::List(vec![2]);
        let errors = load(
            32,
            64,
            TextureAnimation {
                order,
                ..TextureAnimation::default()
            },
        );
        assert_eq!(
            errors[0].to_string(),
            "belt.png: its animation: the order names frame 2, and the image has 2 (numbered \
             from 0)"
        );
    }

    /// An overlaid layer takes the overlay's texels where it is opaque (alpha at least one
    /// half), marked 255, and the base's elsewhere, marked 0.
    #[test]
    fn an_overlaid_layer_keeps_the_mask_in_alpha() {
        let base = [[100, 70, 40, 255]; 4].concat();
        let overlay = [
            [200, 200, 200, 255],
            [9, 9, 9, 0],
            [180, 180, 180, 128],
            [7, 7, 7, 127],
        ]
        .concat();
        assert_eq!(
            overlaid_layer(&base, &overlay),
            [
                [200, 200, 200, 255],
                [100, 70, 40, 0],
                [180, 180, 180, 255],
                [100, 70, 40, 0],
            ]
            .concat()
        );
    }

    /// The base colour does not vanish from the mips where the mask is 0 (the coverage rule
    /// would drop it), and the mask is averaged like a value.
    #[test]
    fn overlaid_mips_average_colours_and_mask_unweighted() {
        // Two grey overlay texels over two dirt texels (mask 0): grey 200 and dirt 100, 70, 40.
        let rgba = [
            [200, 200, 200, 255],
            [100, 70, 40, 0],
            [200, 200, 200, 255],
            [100, 70, 40, 0],
        ]
        .concat();
        let mips = mask_mip_chain(&rgba, 2);
        let linear = |byte: u8| Srgba::gamma_function(f32::from(byte) / 255.0);
        let expected = |a: u8, b: u8| {
            let mean = f32::midpoint(linear(a), linear(b));
            (Srgba::gamma_function_inverse(mean) * 255.0).round() as u8
        };
        assert_eq!(
            mips[16..],
            [
                expected(200, 100),
                expected(200, 70),
                expected(200, 40),
                128
            ]
        );
        // The coverage chain of the same texels would have lost the dirt entirely.
        assert_eq!(mip_chain(&rgba, 2)[16..19], [200, 200, 200]);
    }

    /// Overlaid layers come after the textures, named `base+overlay`; a wrong size in either
    /// of their textures is reported.
    #[test]
    fn overlaid_layers_follow_the_textures() {
        let overlaid = |base: &str, overlay: &str, size: u32| OverlaidTexture {
            base: texture(base, 32),
            overlay: texture(overlay, size),
        };
        let textures = BlockTextures::new(
            PackAppearances::default(),
            vec![texture("dirt.png", 32), texture("stone.png", 32)],
            vec![overlaid("dirt.png", "grass_side_overlay.png", 32)],
        )
        .unwrap();
        assert_eq!(textures.layer_of("dirt+grass_side_overlay"), Some(3));
        assert_eq!(textures.layer_count(), 4);
        let errors = BlockTextures::new(
            PackAppearances::default(),
            Vec::new(),
            vec![overlaid("dirt.png", "moss_overlay.png", 16)],
        )
        .err()
        .unwrap();
        assert_eq!(
            errors,
            [TextureError::WrongSize {
                file: "moss_overlay.png".into(),
                width: 16,
                height: 16,
            }]
        );
    }
}

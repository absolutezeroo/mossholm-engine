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

pub mod animation;
mod array;
pub mod look_files;
mod mips;
mod strips;

use std::collections::{BTreeMap, BTreeSet};

use bevy::prelude::{Handle, Image, Resource, SystemSet};
use game_content::{
    appearance::{GlowTexture, MAX_TEXTURE_LAYERS, PackAppearances, Replay, TiledTexture},
    texture_meta::{AnimationError, MAX_ANIMATION_FRAMES, Timeline},
};
use mips::{mask_mip_chain, value_mip_chain};
use strips::{check_size, cut, strip, tiles_of};

use crate::block_textures::look_files::LookFiles;

pub use mips::mip_chain;

/// Width and height of every block texture, in pixels: one texel per 1/32 block, the grid of
/// the characters (ADR 0022).
pub const TEXTURE_SIZE: u32 = 32;

/// The array of the blocks' textures, for what else shows them; made in [`UploadsBlocks`].
#[derive(Resource, Clone, Debug)]
pub struct BlockArray(pub Handle<Image>);

/// Gives the card the array of the blocks' textures, as the app starts: what binds [`BlockArray`] is made
/// after it.
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct UploadsBlocks;

/// The alpha below which a cutout texel is a hole (`AlphaMode::Mask`).
pub const CUTOUT_ALPHA_CUTOFF: f32 = 0.5;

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
/// (`terrain::material`). No registry: the appearances are resolved against the server's
/// when the pre-game handshake installs it.
#[derive(Resource)]
pub struct BlockTextures {
    /// Each appearance file's look, by block name: `build_app` moves it into the
    /// `PackLooks` resource (empty here afterwards).
    pub pack: PackAppearances,
    /// The files they were read from, moved out by `build_app` with it.
    pub files: LookFiles,
    /// Mip 0 of each layer, RGBA8 sRGB, `TEXTURE_SIZE`² pixels.
    layers: Vec<Layer>,
    /// `names[i]` is the name of layer `i + 1` (layer 0, the missing texture, has none); an
    /// overlaid layer is called `base+overlay`.
    names: Vec<String>,
    animations: Vec<Animation>,
    /// The pack's replays, kept here: `pack` is moved out before the materials are made.
    replays: Vec<Replay>,
    /// The layers whose holes are closed from afar, likewise.
    filled: BTreeSet<u16>,
    /// The pack's textures with tiles, each with the mip 0 of its tiles after the first (which
    /// is its layer in `layers`).
    tiled: Vec<(TiledTexture, Vec<Vec<u8>>)>,
    glows: Vec<GlowImages>,
}

/// The images of the block textures, by layer ([`BlockTextures::pixels`]): each `TEXTURE_SIZE`²
/// RGBA8 sRGB pixels, rows top to bottom.
#[derive(Resource, Default, Debug)]
pub struct BlockPixels {
    layers: Vec<Vec<u8>>,
    /// The image of the array each number past the textures' own shows first.
    others: BTreeMap<u16, u16>,
}

impl BlockPixels {
    pub fn of(layers: Vec<Vec<u8>>) -> Self {
        Self {
            layers,
            others: BTreeMap::new(),
        }
    }

    pub fn layer(&self, layer: u16) -> Option<&[u8]> {
        self.layers.get(usize::from(layer)).map(Vec::as_slice)
    }

    /// The image of the texture array that the number `layer` of a look shows, at its start.
    #[must_use]
    pub fn image(&self, layer: u16) -> u16 {
        self.others.get(&layer).copied().unwrap_or(layer)
    }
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
        // At most 256 layers (`game_content::appearance::MAX_TEXTURE_LAYERS`), the first the missing one's.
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
                filled: pack.filled.clone(),
                pack,
                files: LookFiles::default(),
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

    /// The mip 0 of every layer, kept past the upload for what is drawn from them outside the
    /// terrain: a megabyte at most (`MAX_TEXTURE_LAYERS`).
    #[must_use]
    pub fn pixels(&self) -> BlockPixels {
        // A replay's number, after the layers', shows its texture's images.
        let replays = self.replays.iter().map(|replay| replay.layer);
        let shown = (0..).take(self.layers.len()).chain(replays);
        let mut pixels = BlockPixels::of(
            shown
                .map(|layer| self.layer_rgba(layer).unwrap_or_default().to_vec())
                .collect(),
        );
        let first = self.layers.len();
        for (i, replay) in self.replays.iter().enumerate() {
            if let Ok(number) = u16::try_from(first + i) {
                pixels.others.insert(number, replay.layer);
            }
        }
        for (tiled, _) in &self.tiled {
            let numbers = tiled.numbers().map(|number| (number, tiled.layer));
            pixels.others.extend(numbers);
        }
        pixels
    }

    /// Layers of the array, the missing texture included.
    pub fn layer_count(&self) -> u32 {
        // At most 256 (`game_content::appearance::MAX_TEXTURE_LAYERS`).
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

#[cfg(test)]
mod tests;

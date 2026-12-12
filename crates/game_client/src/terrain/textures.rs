//! The block texture array (ADR 0022): every block texture of the packs as one layer of a
//! `texture_2d_array`, 32×32 sRGB, with a mip chain built here on the CPU (Bevy 0.20's GPU
//! mip generator rejects `Rgba8UnormSrgb`).
//!
//! Sampling: nearest magnification and minification inside a mip level (crisp texels, the
//! cartoon pixel look), linear between mip levels (no shimmer when the ground recedes: the
//! research note's default, "Minecraft-like" `NEAREST_MIPMAP_LINEAR`). Anisotropy would need
//! all-linear filters (wgpu), so it waits for the `fwidth` texel-snap shader variant.
// ponytail: fixed sampler; expose nearest / linear + anisotropy as a setting of the client's
// client.ron (`crate::settings`) with the texel-snap shader variant.

use bevy::asset::RenderAssetUsages;
use bevy::color::Srgba;
use bevy::ecs::resource::Resource;
use bevy::image::{Image, ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::render::render_resource::{
    Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
};
use game_content::MAX_TEXTURE_LAYERS;
use game_voxel::BlockAppearances;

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
}

/// The block textures of the loaded packs: what the mesher needs (layer per face) and the
/// pixels of each layer, layer 0 being the engine's missing-texture pattern. Inserted by
/// [`build_app`](crate::build_app), turned into the GPU array at startup
/// ([`super::material`]).
#[derive(Resource)]
pub struct BlockTextures {
    /// Texture layer and flags per face, and tint, of every block: `build_app` moves them
    /// into the `Appearances` resource the mesher reads (empty here afterwards).
    pub appearances: BlockAppearances,
    /// Mip 0 of each layer, RGBA8 sRGB, `TEXTURE_SIZE`² pixels.
    layers: Vec<Vec<u8>>,
    /// `names[i]` is the name of layer `i + 1` (layer 0, the missing texture, has none).
    names: Vec<String>,
    /// The blocks of the registry drawn with the missing texture for want of a local
    /// appearance file (step N8-5): `build_app` logs each once.
    pub missing: Vec<String>,
}

impl BlockTextures {
    /// `textures` are the pack layers in order, starting at layer 1. Every texture with a
    /// wrong size is reported, each naming its file.
    pub fn new(
        appearances: BlockAppearances,
        textures: Vec<DecodedTexture>,
    ) -> Result<Self, Vec<TextureError>> {
        let mut errors = Vec::new();
        let mut layers = vec![missing_texture()];
        let mut names = Vec::new();
        for texture in textures {
            match check_size(texture) {
                Ok((name, rgba)) => {
                    layers.push(rgba);
                    names.push(name);
                }
                Err(error) => errors.push(error),
            }
        }
        if errors.is_empty() {
            Ok(Self {
                appearances,
                layers,
                names,
                missing: Vec::new(),
            })
        } else {
            Err(errors)
        }
    }

    /// The same, naming the blocks without a local appearance ([`Self::missing`]).
    pub fn with_missing(mut self, missing: Vec<String>) -> Self {
        self.missing = missing;
        self
    }

    /// The layer of the texture called `name`, if the array holds it.
    pub fn layer_of(&self, name: &str) -> Option<u16> {
        let index = self.names.iter().position(|n| n == name)?;
        u16::try_from(index + 1).ok()
    }

    /// Mip 0 of `layer` (RGBA8 sRGB, `TEXTURE_SIZE`² pixels, rows top to bottom).
    pub fn layer_rgba(&self, layer: u16) -> Option<&[u8]> {
        self.layers.get(usize::from(layer)).map(Vec::as_slice)
    }

    /// Layers of the array, the missing texture included.
    pub fn layer_count(&self) -> u32 {
        // At most 256 (`game_content::MAX_TEXTURE_LAYERS`).
        u32::try_from(self.layers.len()).unwrap_or(u32::MAX)
    }

    /// The `texture_2d_array` image: every layer with its mip chain, sampler included.
    pub fn to_image(&self) -> Image {
        let mut data = Vec::new();
        for layer in &self.layers {
            // `TextureDataOrder::LayerMajor` (the default): layer 0 mips 0..n, layer 1...
            data.extend(mip_chain(layer, TEXTURE_SIZE));
        }
        let size = Extent3d {
            width: TEXTURE_SIZE,
            height: TEXTURE_SIZE,
            depth_or_array_layers: self.layer_count(),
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

/// `level0` (`size`² RGBA8 sRGB pixels, `size` a power of two) followed by every smaller mip
/// level down to 1×1.
pub fn mip_chain(level0: &[u8], size: u32) -> Vec<u8> {
    let mut chain = level0.to_vec();
    let (mut level, mut size) = (level0.to_vec(), size);
    while size > 1 {
        level = downsample(&level, size);
        size /= 2;
        chain.extend_from_slice(&level);
    }
    chain
}

/// Halves a `size`² RGBA8 sRGB image with a 2×2 box filter, averaged in **linear** light
/// (averaging sRGB bytes darkens every mip) and weighted by alpha, so the colour of a fully
/// transparent texel never bleeds into its neighbours.
// ponytail: plain alpha average; cutout textures (leaves, stage D) need a coverage-preserving
// alpha rule, or their holes close at distance.
fn downsample(src: &[u8], size: u32) -> Vec<u8> {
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
                for (c, sum) in rgb.iter_mut().enumerate() {
                    *sum += to_linear(src[i + c]) * a;
                }
                alpha += a;
            }
            let rgb = if alpha > 0.0 {
                rgb.map(|c| c / alpha)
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
        assert_eq!(mip_chain(&rgba, 2)[16..], [0, 0, 255, 128]);
        // Fully transparent stays transparent black.
        assert_eq!(mip_chain(&[9, 9, 9, 0].repeat(4), 2)[16..], [0, 0, 0, 0]);
    }

    #[test]
    fn a_32_pixel_texture_has_six_levels() {
        let chain = mip_chain(&[7; 32 * 32 * 4], 32);
        assert_eq!(chain.len(), 4 * (1024 + 256 + 64 + 16 + 4 + 1));
        assert_eq!(MIP_LEVELS, 6);
    }

    #[test]
    fn wrong_sizes_are_all_reported_with_their_file() {
        let mut tall = texture("content/core/assets/textures/blocks/tall.png", 32);
        tall.height = 64;
        let errors = BlockTextures::new(
            BlockAppearances::default(),
            vec![
                texture("content/core/assets/textures/blocks/stone.png", 32),
                texture("content/core/assets/textures/blocks/big.png", 64),
                tall,
            ],
        )
        .err()
        .unwrap();
        let shown: Vec<String> = errors.iter().map(ToString::to_string).collect();
        assert_eq!(
            shown,
            [
                "content/core/assets/textures/blocks/big.png: a block texture must be 32×32 \
                 pixels, found 64×64",
                "content/core/assets/textures/blocks/tall.png: a block texture must be 32×32 \
                 pixels, found 32×64",
            ]
        );
    }

    #[test]
    fn the_image_is_an_array_with_the_missing_texture_first() {
        let textures =
            BlockTextures::new(BlockAppearances::default(), vec![texture("stone.png", 32)])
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
        let alone = BlockTextures::new(BlockAppearances::default(), Vec::new()).unwrap();
        let view = alone.to_image().texture_view_descriptor.unwrap();
        assert_eq!(view.dimension, Some(TextureViewDimension::D2Array));
    }

    /// Layers are found by texture name, from layer 1 (layer 0 is the missing texture).
    #[test]
    fn layers_are_found_by_name() {
        let textures = BlockTextures::new(
            BlockAppearances::default(),
            vec![texture("stone.png", 32), texture("dirt.png", 32)],
        )
        .unwrap();
        assert_eq!(textures.layer_of("stone"), Some(1));
        assert_eq!(textures.layer_of("dirt"), Some(2));
        assert_eq!(textures.layer_of("short_grass"), None);
        assert_eq!(textures.layer_count(), 3);
        assert_eq!(textures.layer_rgba(3), None);
    }
}

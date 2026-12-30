//! What the graphics card gets: the `texture_2d_array` with every image and its mips, and the
//! table of what each layer number shows (animations, tiles, glows, replays).

use std::collections::BTreeMap;

use bevy::asset::RenderAssetUsages;
use bevy::image::{Image, ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::render::render_resource::{
    Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
};
use game_content::texture_meta::{Tiling, Timeline};

use super::mips::value_mip_chain;
use super::{Alpha, BlockTextures, MIP_LEVELS, TEXTURE_SIZE};
use crate::block_textures::animation::{FrameTable, PlacedAnimation, with_glow};

impl BlockTextures {
    /// The images after the layers' and before the glows', in the array's order: the
    /// animations' frames, then the tiles, each with what its layer's alpha means.
    pub(super) fn extra_images(&self) -> impl Iterator<Item = (Alpha, &Vec<u8>)> {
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
    /// 0022 stage C, [`game_content::appearance::Replay`]) plays its texture's at its own speed, or without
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
        // Every number of a texture whose holes are closed from afar: its own, its replays', its
        // tiles'.
        for &layer in &self.filled {
            let replays = replays().filter(|(_, replay)| replay.layer == layer);
            let tiles = self
                .tiled
                .iter()
                .filter(|(tiled, _)| tiled.layer == layer)
                .flat_map(|(tiled, _)| tiled.numbers());
            for number in std::iter::once(layer)
                .chain(replays.map(|(number, _)| number))
                .chain(tiles)
            {
                table.close_holes(number);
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

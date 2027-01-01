//! What lies under a column's top block: one filler, as deep as the settings' `surface_depth`, or
//! layers, each with its own block and thickness.

use game_content::worldgen::{GroundLayer, SurfaceRule};
use game_voxel::{BlockId, BlockRegistry};

use crate::{WorldGenError, block_id};

/// Layers from the top down, each with the last depth it reaches: the top block is at
/// depth 1. Empty: a filler lies there.
pub(crate) type LayerStack = Box<[(BlockId, i32)]>;

/// `layers` resolved in the registry.
pub(crate) fn resolve(
    layers: &[GroundLayer],
    registry: &BlockRegistry,
) -> Result<LayerStack, WorldGenError> {
    let mut last = 1;
    layers
        .iter()
        .map(|layer| {
            last += layer.thick;
            Ok((block_id(registry, &layer.block)?, last))
        })
        .collect()
}

/// What a surface rule covers its columns with.
pub(crate) struct Cover {
    pub(crate) top: BlockId,
    /// `None` keeps what the column's biome or shore has under its top.
    pub(crate) filler: Option<BlockId>,
    pub(crate) layers: LayerStack,
}

impl Cover {
    pub(crate) fn new(rule: &SurfaceRule, registry: &BlockRegistry) -> Result<Self, WorldGenError> {
        let filler = rule.filler.as_ref();
        Ok(Self {
            top: block_id(registry, &rule.top)?,
            filler: filler.map(|name| block_id(registry, name)).transpose()?,
            layers: resolve(&rule.layers, registry)?,
        })
    }
}

/// The blocks of one column from its top down to the rock.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Ground<'a> {
    pub(crate) top: BlockId,
    /// The block right under the top one.
    pub(crate) filler: BlockId,
    layers: &'a [(BlockId, i32)],
    /// How many solid blocks under air are not rock, the top one included.
    pub(crate) depth: i32,
}

impl<'a> Ground<'a> {
    /// `top` over `filler`, `depth` blocks in all.
    pub(crate) fn filled(top: BlockId, filler: BlockId, depth: i32) -> Self {
        Self {
            top,
            filler,
            layers: &[],
            depth,
        }
    }

    /// `top` over `layers`, `None` without any.
    pub(crate) fn layered(top: BlockId, layers: &'a [(BlockId, i32)]) -> Option<Self> {
        Some(Self {
            top,
            filler: layers.first()?.0,
            layers,
            depth: layers.last()?.1,
        })
    }

    /// The same under another top block.
    pub(crate) fn under(self, top: BlockId) -> Self {
        Self { top, ..self }
    }

    /// The solid block that is the `depth`th under air, 1 being the top one; `None` past them: rock.
    pub(crate) fn at(&self, depth: i32) -> Option<BlockId> {
        if depth <= 1 {
            Some(self.top)
        } else if depth > self.depth {
            None
        } else if self.layers.is_empty() {
            Some(self.filler)
        } else {
            let layer = self.layers.iter().find(|&&(_, last)| depth <= last);
            layer.map(|&(block, _)| block)
        }
    }
}

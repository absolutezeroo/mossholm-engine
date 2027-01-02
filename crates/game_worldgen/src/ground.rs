//! What lies under a column's top block: one filler, as deep as the settings' `surface_depth`, or
//! layers, each with its own block and thickness.

use game_content::worldgen::{GroundLayer, ROCK, SurfaceRule};
use game_voxel::{BlockId, BlockRegistry};

use crate::{WorldGenError, block_id};

/// What the ground is made of.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Matter {
    Block(BlockId),
    /// The rock of the place, at its own height (`crate::rocks`).
    Rock,
}

impl Matter {
    /// What `name` says: a block's, or [`ROCK`].
    pub(crate) fn of(name: &str, registry: &BlockRegistry) -> Result<Self, WorldGenError> {
        Ok(match name {
            ROCK => Self::Rock,
            name => Self::Block(block_id(registry, name)?),
        })
    }

    pub(crate) fn block(self) -> Option<BlockId> {
        match self {
            Self::Block(block) => Some(block),
            Self::Rock => None,
        }
    }
}

/// The blocks a list of grounds names, [`ROCK`] for all of `rocks`.
pub(crate) fn blocks_of(
    names: &[String],
    rocks: &[BlockId],
    registry: &BlockRegistry,
) -> Result<Box<[BlockId]>, WorldGenError> {
    let mut blocks = Vec::with_capacity(names.len());
    for name in names {
        match Matter::of(name, registry)? {
            Matter::Block(block) => blocks.push(block),
            Matter::Rock => blocks.extend_from_slice(rocks),
        }
    }
    Ok(blocks.into())
}

/// Layers from the top down, each with the last depth it reaches: the top block is at
/// depth 1. Empty: a filler lies there.
pub(crate) type LayerStack = Box<[(Matter, i32)]>;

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
            Ok((Matter::of(&layer.block, registry)?, last))
        })
        .collect()
}

/// What a surface rule covers its columns with.
pub(crate) struct Cover {
    pub(crate) top: Matter,
    /// `None` keeps what the column's biome or shore has under its top.
    pub(crate) filler: Option<Matter>,
    pub(crate) layers: LayerStack,
}

impl Cover {
    pub(crate) fn new(rule: &SurfaceRule, registry: &BlockRegistry) -> Result<Self, WorldGenError> {
        let filler = rule.filler.as_ref();
        Ok(Self {
            top: Matter::of(&rule.top, registry)?,
            filler: filler.map(|name| Matter::of(name, registry)).transpose()?,
            layers: resolve(&rule.layers, registry)?,
        })
    }
}

/// The blocks of one column from its top down to the rock.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Ground<'a> {
    pub(crate) top: Matter,
    /// What is right under the top one.
    pub(crate) filler: Matter,
    layers: &'a [(Matter, i32)],
    /// How many solid blocks under air are said by it, the top one included: under them is rock.
    pub(crate) depth: i32,
}

impl<'a> Ground<'a> {
    /// `top` over `filler`, `depth` blocks in all.
    pub(crate) fn filled(top: Matter, filler: Matter, depth: i32) -> Self {
        Self {
            top,
            filler,
            layers: &[],
            depth,
        }
    }

    /// `top` over `layers`, `None` without any.
    pub(crate) fn layered(top: Matter, layers: &'a [(Matter, i32)]) -> Option<Self> {
        Some(Self {
            top,
            filler: layers.first()?.0,
            layers,
            depth: layers.last()?.1,
        })
    }

    /// The same under another top block.
    pub(crate) fn under(self, top: Matter) -> Self {
        Self { top, ..self }
    }

    /// The solid block that is the `depth`th under air, 1 being the top one; `None` where it is rock, past
    /// them or among them.
    pub(crate) fn at(&self, depth: i32) -> Option<BlockId> {
        let matter = if depth <= 1 {
            self.top
        } else if depth > self.depth {
            Matter::Rock
        } else if self.layers.is_empty() {
            self.filler
        } else {
            let layer = self.layers.iter().find(|&&(_, last)| depth <= last);
            layer.map_or(Matter::Rock, |&(matter, _)| matter)
        };
        matter.block()
    }
}

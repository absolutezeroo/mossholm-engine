//! The particles of a set of packs (ADR 0083): what each effect gives off
//! (`assets/particles/<name>.ron`, [`Effect`]), and which effects a block gives, in its appearance
//! file ([`BlockParticles`]). Read by the client alone, checked by [`load_particles`]: neither in the
//! content hash nor sent. A server that asks for an effect says its name.

mod bodies;
mod file;
mod load;
mod notes;
mod resolve;

use std::collections::BTreeMap;
use std::sync::Arc;

pub use crate::appearance::particles::{
    BlockEvent, BlockParticles, GivenOff, GivenOffFile, MAX_GIVEN_OFF, MAX_STARTED, Neighbour,
    ParticlesOfBlock, Side,
};
pub use crate::between::Between;
pub use bodies::{ClipParticles, PartParticles};
pub(crate) use bodies::{clip_problems, part_problems};
pub(crate) use file::AppearsFile;
pub use file::{
    Apart, AtBlocks, AtFluids, Blending, ColoredBy, EffectPlace, Facing, FramesPlayed, Matters,
    ParticleLook, SkyOver, Sway,
};
pub use load::{ParticlePack, load_particles};
pub use resolve::{Given, Kinds, Need};

pub use crate::blocks::MAX_EFFECT_NAME_BYTES;

/// The folder of the pictures of a pack's particles, from the pack's own.
pub const PICTURES: &str = "assets/textures/particles";
/// The most pixels a side of an image of a picture has.
pub const MAX_PICTURE_SIDE: u32 = 64;
/// The most images all the pictures of a set of packs hold: the layers of a texture array that every
/// card has.
pub const MAX_PICTURE_IMAGES: usize = 256;
/// The most effects a set of packs has.
pub const MAX_EFFECTS: usize = 4096;
/// The most emitters of an effect.
pub const MAX_EMITTERS: usize = 8;
/// The most places an effect appears by itself.
pub const MAX_APPEARS: usize = 8;
/// The most points of a list over a life.
pub const MAX_LIFE_KEYS: usize = 8;
/// The most bytes one file may have, checked before it is parsed.
pub const MAX_PARTICLE_FILE_BYTES: usize = 64 * 1024;

/// Red, green and blue as a file writes them (sRGB).
pub type Rgb = [u8; 3];

/// Values over a life: 0 is its start and 1 its end. Between two points, evenly from one to the next.
#[derive(Clone, PartialEq, Debug)]
pub struct OverLife<T>(Vec<(f32, T)>);

impl<T: Copy> OverLife<T> {
    /// `keys` later and later, one at least.
    pub(crate) fn new(keys: Vec<(f32, T)>) -> Option<Self> {
        (!keys.is_empty()).then_some(Self(keys))
    }

    /// The two values around `life` and how far it is from the first to the second.
    #[must_use]
    pub fn around(&self, life: f32) -> Option<(T, T, f32)> {
        let next = self.0.iter().position(|(at, _)| *at > life);
        match next {
            Some(0) => self.0.first().map(|(_, value)| (*value, *value, 0.0)),
            Some(next) => {
                let ((from, a), (to, b)) = (self.0.get(next - 1)?, self.0.get(next)?);
                Some((*a, *b, (life - from) / (to - from)))
            }
            None => self.0.last().map(|(_, value)| (*value, *value, 0.0)),
        }
    }
}

impl OverLife<f32> {
    /// The value at `life`.
    #[must_use]
    pub fn at(&self, life: f32) -> f32 {
        self.around(life)
            .map_or(1.0, |(from, to, share)| from + (to - from) * share)
    }
}

/// What an effect gives off, checked.
#[derive(Clone, PartialEq, Debug)]
pub struct Effect {
    /// `pack:name`, its own when it takes the place of another.
    pub name: String,
    pub matters: Matters,
    pub apart: Option<Apart>,
    /// From how far it is seen, in blocks.
    pub seen_from: f32,
    pub emitters: Vec<Emitter>,
    /// Where it appears by itself around the player.
    pub appears: Vec<Appears>,
}

/// One kind of particle of an effect: how many, from where, and what becomes of each.
#[derive(Clone, PartialEq, Debug)]
pub struct Emitter {
    pub look: ParticleLook,
    pub colored_by: ColoredBy,
    /// One is chosen for each particle; empty: white.
    pub colors: Vec<Rgb>,
    pub color_over_life: Option<OverLife<Rgb>>,
    pub opacity_over_life: Option<OverLife<f32>>,
    /// The part of its light that is its own, 0 to 1: the rest is what lights its place.
    pub glow: f32,
    pub drawn: Blending,
    pub facing: Facing,
    pub delay_s: Between,
    /// How many at once, at its start.
    pub count: Between,
    /// How many a second from then on, for `lasts_s`.
    pub per_s: f32,
    pub lasts_s: Between,
    pub from: EffectPlace,
    pub offset: [f32; 3],
    /// A unit vector, or nothing for every way.
    pub toward: Option<[f32; 3]>,
    pub spread_degrees: f32,
    pub speed: Between,
    pub outward: Between,
    pub keeps: f32,
    pub gravity: f32,
    pub drag: f32,
    pub sway: Option<Sway>,
    pub life_s: Between,
    pub size: Between,
    pub size_over_life: Option<OverLife<f32>>,
    pub turn_degrees: Between,
    pub spin_degrees: Between,
    pub at_blocks: AtBlocks,
    pub at_fluids: AtFluids,
    /// Effects by name.
    pub at_contact: Vec<String>,
    pub at_end: Vec<String>,
}

/// Where an effect appears by itself, around the player.
#[derive(Clone, PartialEq, Debug)]
pub struct Appears {
    /// How often it starts, over all the places looked at.
    pub per_s: f32,
    pub within: f32,
    /// Those it appears in, by name; every one when empty.
    pub biomes: Vec<String>,
    pub weathers: Vec<String>,
    /// From an hour to another, past midnight if the second is before the first.
    pub hours: Option<(f32, f32)>,
    pub sky: SkyOver,
    /// The levels of light it appears in, the least and the most.
    pub light: (u8, u8),
    /// The blocks right under it; any when empty.
    pub over: Vec<String>,
    /// The blocks right over it; any when empty.
    pub under: Vec<String>,
    /// The fluid it appears in; none: in the air.
    pub in_fluid: Option<String>,
}

impl Appears {
    /// Whether it appears at `hour`, 0 to 24.
    #[must_use]
    pub fn at_hour(&self, hour: f32) -> bool {
        self.hours.is_none_or(|(from, to)| {
            if from <= to {
                (from..to).contains(&hour)
            } else {
                hour >= from || hour < to
            }
        })
    }
}

/// The effects of a set of packs, and what each block says of its own.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Particles {
    /// By name, `pack:name`; one that another pack replaces is the other's.
    pub effects: BTreeMap<String, Arc<Effect>>,
    /// By the block's name.
    pub blocks: BTreeMap<String, BlockParticles>,
    /// Each effect that another takes the place of, with that other: for who checks the packs ([`Self::notes`]).
    pub replaced: Vec<(Arc<Effect>, Arc<Effect>)>,
}

impl Particles {
    /// What `event` of the block `block` starts: what its file says, else the engine pack's effect of
    /// the event's name.
    #[must_use]
    pub fn at(&self, block: &str, event: BlockEvent) -> Vec<&Arc<Effect>> {
        match self.blocks.get(block).and_then(|own| own.at(event)) {
            Some(own) => own
                .iter()
                .filter_map(|name| self.effects.get(name))
                .collect(),
            None => self.effects.get(&event.usual()).into_iter().collect(),
        }
    }

    /// The pictures the effects show, each with how many images it holds, sorted.
    #[must_use]
    pub fn pictures(&self) -> BTreeMap<&str, u16> {
        let emitters = self.effects.values().flat_map(|effect| &effect.emitters);
        let mut pictures = BTreeMap::new();
        for emitter in emitters {
            if let ParticleLook::Picture {
                texture, frames, ..
            } = &emitter.look
            {
                let most = pictures.entry(texture.as_str()).or_insert(*frames);
                *most = (*most).max(*frames);
            }
        }
        pictures
    }
}

/// Why a picture of `width` by `height` pixels does not hold `images` squares side by side, if it does
/// not.
#[must_use]
pub fn picture_problem(width: u32, height: u32, images: u16) -> Option<String> {
    let whole = (1..=MAX_PICTURE_SIDE).contains(&height)
        && Some(width) == height.checked_mul(u32::from(images));
    (!whole).then(|| {
        format!(
            "{width} x {height} pixels, expected {images} squares side by side of at most \
             {MAX_PICTURE_SIDE} a side"
        )
    })
}

#[cfg(test)]
mod tests;

//! The lighter vertex (ADR 0090): **8 bytes** where [`TERRAIN_VERTEX`](super::TERRAIN_VERTEX) takes
//! 12, for the meshes no block light reaches.
//!
//! - word 0: as the full vertex' (position and ambient occlusion);
//! - word 1: the number of its look (16 bits), then its sky light (8 bits, as it is). The top 8 bits
//!   are free.
//!
//! A look is the full vertex' whole word 1: face, flags, layer and tint. [`LookNumbers`] gives each a
//! number the first time a mesh shows it, and the shader finds it again in the table of the tints'
//! buffer ([`BlockTints`](super::BlockTints), from [`LOOKS_FIRST`]): not one pixel differs.
//!
//! A mesh is of one kind, whole ([`LookNumbers::lighten`]): one block light, one vertex the shader
//! moves (a part, a model, an offset) or a full table, and all of it keeps 12 bytes. So no chunk has
//! a mesh more, and what a mesh holds never depends on what another does.
//!
//! In Rust terms: the numbers are given on the mesh threads, one at a time (a `Mutex`), but the main
//! thread, which sends new looks to the card, never waits for that lock. It reads the looks from
//! atomic slots, each written once and before the count that announces it: `Release` on the count,
//! then `Acquire` where it is read, makes what was written before the one seen after the other.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use bevy::mesh::{MeshVertexAttribute, VertexFormat};
use bevy::platform::collections::HashMap;
use bevy::prelude::*;

use super::{MOVED, TINT_ENTRIES};

/// The one attribute of a mesh of lighter vertices: `Uint32x2`, 8 bytes, at the full one's shader
/// location.
pub const LIGHT_VERTEX: MeshVertexAttribute = MeshVertexAttribute::new(
    "Mossholm_LightVertex",
    0x4d4f_5353_4c49_5458,
    VertexFormat::Uint32x2,
);

/// Bits of a look's number, mirrored by `vertex.wesl` (checked by a test).
pub const LOOK_BITS: u32 = 16;
/// Where word 1 holds the sky light, and where the full vertex' word 2 does: above its block light.
pub const LIGHT_SKY_SHIFT: u32 = 16;
pub const FULL_SKY_SHIFT: u32 = 24;
/// Every number there is.
pub const LOOK_ENTRIES: usize = 1 << LOOK_BITS;
/// The first look's place in the tints' buffer.
pub const LOOKS_FIRST: usize = TINT_ENTRIES;

/// The number of each look shown so far, shared with the mesh threads. A look says all of itself
/// (its layer and its tint are numbers of other tables), so a number stays good whatever the world:
/// none is ever given back.
#[derive(Resource, Clone, Debug)]
pub struct LookNumbers(Arc<Numbers>);

#[derive(Debug)]
struct Numbers {
    of: Mutex<HashMap<u32, u16>>,
    /// The looks, by number: the first `count` are written, and never change.
    looks: Box<[AtomicU32]>,
    count: AtomicUsize,
}

impl Default for LookNumbers {
    fn default() -> Self {
        Self::with_room(LOOK_ENTRIES)
    }
}

impl LookNumbers {
    /// With room for `entries` looks, [`LOOK_ENTRIES`] at most.
    fn with_room(entries: usize) -> Self {
        let entries = entries.min(LOOK_ENTRIES);
        Self(Arc::new(Numbers {
            of: Mutex::default(),
            looks: (0..entries).map(|_| AtomicU32::new(0)).collect(),
            count: AtomicUsize::new(0),
        }))
    }

    /// The packed `vertices` in 8 bytes each, `None` if one of them needs its 12.
    #[must_use]
    pub fn lighten(&self, vertices: &[[u32; 3]]) -> Option<Vec<[u32; 2]>> {
        let fits = |&[_, look, light]: &[u32; 3]| {
            look & 7 != MOVED && light & ((1 << FULL_SKY_SHIFT) - 1) == 0
        };
        if !vertices.iter().all(fits) {
            return None;
        }
        // The vertices of a face have one look, and often those of many faces in a row: a look is
        // searched for only where it changes.
        let mut numbers: HashMap<u32, u16> = HashMap::default();
        let mut last = None;
        for &[_, look, _] in vertices {
            if last.replace(look) != Some(look) {
                numbers.insert(look, 0);
            }
        }
        if !self.number(&mut numbers) {
            return None;
        }
        let mut last = None;
        vertices
            .iter()
            .map(|&[at, look, light]| {
                let number = match last {
                    Some((same, number)) if same == look => number,
                    _ => *numbers.get(&look)?,
                };
                last = Some((look, number));
                let sky = light >> FULL_SKY_SHIFT;
                Some([at, u32::from(number) | sky << LIGHT_SKY_SHIFT])
            })
            .collect()
    }

    /// Gives each of `looks` its number; `false`, and none given, if there is not room for all.
    fn number(&self, looks: &mut HashMap<u32, u16>) -> bool {
        let mut of = self.0.of.lock().unwrap_or_else(PoisonError::into_inner);
        let new = looks.keys().filter(|look| !of.contains_key(*look)).count();
        if of.len() + new > self.0.looks.len() {
            bevy::log::warn_once!(
                "the terrain shows more looks than the lighter vertices can number: the chunks with \
                 the last ones take more of the graphics card's memory (told once)"
            );
            return false;
        }
        for (&look, number) in looks {
            let next = of.len();
            *number = *of.entry(look).or_insert_with(|| {
                if let Some(slot) = self.0.looks.get(next) {
                    slot.store(look, Ordering::Relaxed);
                }
                // Under `LOOK_ENTRIES`.
                next as u16
            });
        }
        self.0.count.store(of.len(), Ordering::Release);
        true
    }

    /// How many looks have a number.
    #[must_use]
    pub fn count(&self) -> usize {
        self.0.count.load(Ordering::Acquire)
    }

    /// Writes into `table`, the shader's, the looks numbered since there were `written`; how many
    /// are written now.
    pub fn write_since(&self, written: usize, table: &mut [u32]) -> usize {
        let count = self.count();
        let new = self.0.looks.iter().zip(table).take(count).skip(written);
        for (look, entry) in new {
            *entry = look.load(Ordering::Relaxed);
        }
        count
    }

    /// The three words a lighter vertex stands for, as `vertex.wesl` finds them again: the shader's
    /// mirror, for the tests.
    #[cfg(test)]
    #[must_use]
    pub fn full(&self, [at, rest]: [u32; 2]) -> Option<[u32; 3]> {
        let number = (rest & ((1 << LOOK_BITS) - 1)) as usize;
        let look = self.0.looks.get(..self.count())?.get(number)?;
        let sky = rest >> LIGHT_SKY_SHIFT & 0xff;
        Some([at, look.load(Ordering::Relaxed), sky << FULL_SKY_SHIFT])
    }
}

#[cfg(test)]
mod tests;

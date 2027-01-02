//! The layers of the texture array: which textures, overlaid textures and replays the files use, in
//! order, against the caps.

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::appearance::{BlockAppearance, MAX_TINTS};

use super::entry::AppearanceEntry;
use super::files::PackTextures;
use super::playing::{BlockGlow, OWN_SPEED, replay_of};
use super::states::Drawing;
use super::{MAX_LAYER_NUMBERS, MAX_TEXTURE_LAYERS, PackLooks};
use crate::texture_meta::Tiling;
use crate::{ContentError, parse_hex_color};

/// A texture with tiles among the layers ([`PackAppearances::tiled`](super::PackAppearances::tiled)).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TiledTexture {
    /// The layer of its texture: its look where nothing chooses a tile.
    pub layer: u16,
    /// The layer number of its first tile, the others following; `None` when the shader
    /// chooses among the images of `layer` itself.
    pub first: Option<u16>,
    pub tiling: Tiling,
}

impl TiledTexture {
    /// The layer numbers of its tiles, in order; none when the shader chooses.
    pub fn numbers(&self) -> impl Iterator<Item = u16> {
        let tiles = self.tiling.method().map_or(0, |method| method.tiles());
        self.first
            .into_iter()
            .flat_map(move |first| (0..tiles).map(move |tile| first.saturating_add(tile)))
    }
}

/// One overlaid layer of the texture array: `overlay` drawn over `base`, both texture names.
/// The client composes it once at load (the overlay's coverage kept in the alpha channel), so
/// an overlaid face still needs a single layer per vertex and the vertex layout is unchanged.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct OverlaidLayer {
    pub base: String,
    pub overlay: String,
}

/// The packs' texture folders, as the layer cap's message names them.
pub(super) fn layer_folders<S>(packs: &[PackLooks<'_, S>]) -> String {
    let folders: Vec<String> = packs
        .iter()
        .map(|pack| format!("{}/assets/textures/blocks", pack.dir))
        .collect();
    folders.join(", ")
}

/// The texture array's layers the entries use, by name, sorted.
pub(super) struct UsedLayers<'a> {
    pub(super) textures: Vec<&'a str>,
    /// `(base, overlay)` texture names.
    pub(super) overlaid: Vec<(&'a str, &'a str)>,
    /// `(texture, speed in thousandths, with its glow)`.
    pub(super) replays: Vec<(&'a str, i32, bool)>,
}

/// Layer numbers by name, for [`resolve`](super::pack::resolve).
pub(super) struct Layers<'a> {
    pub(super) textures: BTreeMap<&'a str, u16>,
    pub(super) overlaid: BTreeMap<(&'a str, &'a str), u16>,
}

/// The layers the entries use (only they become layers: the packs ship some textures for
/// later stages): the textures, sorted, then each (face texture, overlay) pair, sorted, then
/// each texture played at another speed or without its glow; checked against the layer cap, as
/// the entries' tints are against theirs. Unknown names are left out (`check_entry` reports them).
pub(super) fn used_layers<'a>(
    folders: &str,
    entries: &'a BTreeMap<String, AppearanceEntry>,
    known: &PackTextures,
    errors: &mut Vec<ContentError>,
) -> UsedLayers<'a> {
    let (textures, tilings) = (&known.names, &known.tilings);
    let used: BTreeSet<&str> = entries
        .values()
        .flat_map(AppearanceEntry::played_textures)
        .filter(|&name| textures.contains(name))
        .collect();
    let overlaid: BTreeSet<(&str, &str)> = entries
        .values()
        .flat_map(AppearanceEntry::drawings)
        .flat_map(Drawing::overlaid)
        .filter(|&(base, overlay)| textures.contains(base) && textures.contains(overlay))
        .collect();
    let mut replays: BTreeSet<(&str, i32, bool)> = BTreeSet::new();
    for entry in entries.values() {
        let speeds: BTreeSet<i32> = match &entry.animation {
            Some(animation) => animation.speeds().collect(),
            None => BTreeSet::from([OWN_SPEED]),
        };
        let off = entry.glow.as_ref().is_some_and(BlockGlow::goes_off);
        for name in entry
            .played_textures()
            .filter(|&name| textures.contains(name))
        {
            let animated = known.animations.contains_key(name);
            let glow = known.glows.get(name);
            for &speed in &speeds {
                let ways = [true, false].into_iter().filter(|&glows| glows || off);
                replays.extend(
                    ways.filter_map(|glows| replay_of(animated, glow, speed, glows))
                        .map(|(speed, glows)| (name, speed, glows)),
                );
            }
        }
    }
    if used.len() + overlaid.len() + replays.len() >= MAX_TEXTURE_LAYERS {
        errors.push(ContentError::OutOfRange {
            at: folders.to_owned(),
            expected: "at most 2047 textures, overlaid textures and textures played at another \
                       speed or without their glow used by blocks, in all the packs together \
                       (2048 array layers with the missing texture)",
        });
    }
    let tiles: usize = used
        .iter()
        .filter_map(|&name| tilings.get(name)?.method())
        .map(|method| usize::from(method.tiles()))
        .sum();
    if used.len() + overlaid.len() + replays.len() + tiles >= MAX_LAYER_NUMBERS {
        errors.push(ContentError::OutOfRange {
            at: folders.to_owned(),
            expected: "at most 4095 layer numbers: a texture, overlaid texture or texture at \
                       another speed takes one, a texture joining its neighbours one more a tile \
                       (47 for `full` and `compact`)",
        });
    }
    // White is the first of them (`BlockAppearances::tints`).
    let tints: BTreeSet<[u8; 3]> = entries
        .values()
        .filter_map(|entry| parse_hex_color(&entry.tint.as_ref()?.color))
        .filter(|color| *color != BlockAppearance::MISSING.tint)
        .collect();
    if tints.len() >= MAX_TINTS {
        errors.push(ContentError::OutOfRange {
            at: folders.to_owned(),
            expected: "at most 4095 different tint colours besides white: what a vertex can \
                       number",
        });
    }
    UsedLayers {
        textures: used.into_iter().collect(),
        overlaid: overlaid.into_iter().collect(),
        replays: replays.into_iter().collect(),
    }
}

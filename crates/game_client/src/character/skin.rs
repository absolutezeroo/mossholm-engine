//! What the character shader reads to draw a look (ADR 0043 of
//! `docs/specs/characters.md`): every skin layer of a body shape as one layer of an array, every
//! ramp as one row of a ramp table, and each look as one row of words (its layers in draw order,
//! then the ramp row of each player channel).
//!
//! [`SkinData::texel`] computes a texel from exactly that data, the way the shader does; the
//! tests hold it equal to `game_content::skins::composite_texel`, the reference, for the shipped looks.

use std::collections::BTreeMap;

pub use crate::content::DecodedLayer;
use game_content::skins::{
    LookError, MAX_CHARACTER_CHANNELS, MAX_DRAWN_LAYERS, RAMP_LEN, Ramp, SkinsDef,
};

/// Words (`u32`) in a look's row: the layer count, [`MAX_DRAWN_LAYERS`] layer indices, the ramp
/// row of each of up to [`MAX_CHARACTER_CHANNELS`] channels, padding to a power of two.
pub const LOOK_WORDS: usize = 64;
/// Where the layer indices start in a look's row.
pub const LAYERS_AT: usize = 1;
/// Where the channels' ramp rows start in a look's row.
pub const ROWS_AT: usize = LAYERS_AT + MAX_DRAWN_LAYERS;
const _: () = assert!(ROWS_AT + MAX_CHARACTER_CHANNELS <= LOOK_WORDS);

/// One look's row of words, as the shader's storage buffer holds it.
pub type LookRow = [u32; LOOK_WORDS];

/// The GPU data of one body shape.
#[derive(Clone, Debug)]
pub struct SkinData {
    /// The shape's skin layout, in texels.
    pub layout: (u16, u16),
    /// The shape's layers, by id, in array order.
    pub layer_ids: Vec<String>,
    /// The array's texels: each layer's RGBA8 image, one after the other.
    pub array: Vec<u8>,
    /// The ramp table, one row per ramp: every channel's palette in channel order, then those packs
    /// add to a channel of the character's, then the fixed ramps in name order.
    pub ramps: Vec<Ramp>,
    /// First row of each palette in [`Self::ramps`].
    palette_base: BTreeMap<String, u32>,
    /// First row of the fixed ramps: a texel code `c` past the channels reads row
    /// `fixed_base + c - channels`.
    pub fixed_base: u32,
    /// Player channels: texel codes below it are channels, the others fixed ramps.
    pub channels: u32,
}

/// Why a shape's data cannot be built from the files.
#[derive(Debug, thiserror::Error)]
pub enum SkinError {
    #[error("unknown body shape `{0}`")]
    UnknownShape(String),
    #[error("layer `{0}` has no image")]
    MissingImage(String),
    #[error("layer `{0}` is not of its shape's layout size")]
    WrongSize(String),
    #[error("a ramp of the character file is not {RAMP_LEN} `#rrggbb` colours")]
    BadRamp,
}

impl SkinData {
    /// The data of `shape`: its layers (decoded and already validated by
    /// `game_content::skins::validate_layer_pixels`), and the file's ramps.
    pub fn build(
        def: &SkinsDef,
        shape: &str,
        images: &BTreeMap<String, DecodedLayer>,
    ) -> Result<Self, SkinError> {
        let layout = def
            .shapes
            .get(shape)
            .ok_or_else(|| SkinError::UnknownShape(shape.to_owned()))?
            .layout;
        let mut layer_ids = Vec::new();
        let mut array = Vec::new();
        for (id, _) in def.layers.iter().filter(|(_, layer)| layer.shape == shape) {
            let image = images
                .get(id)
                .ok_or_else(|| SkinError::MissingImage(id.clone()))?;
            if (image.width, image.height) != layout {
                return Err(SkinError::WrongSize(id.clone()));
            }
            layer_ids.push(id.clone());
            array.extend_from_slice(&image.rgba);
        }

        let mut ramps = Vec::new();
        let mut palette_base = BTreeMap::new();
        let added = (def.palettes.keys()).filter(|id| def.recolored_by(id).is_some());
        for id in def.channels.iter().chain(added) {
            let base = u32::try_from(ramps.len()).map_err(|_| SkinError::BadRamp)?;
            palette_base.insert(id.clone(), base);
            for entry in def.palettes.get(id).into_iter().flatten() {
                ramps.push(parse_ramp(entry)?);
            }
        }
        let fixed_base = u32::try_from(ramps.len()).map_err(|_| SkinError::BadRamp)?;
        for ramp in def.fixed.values() {
            ramps.push(parse_ramp(ramp)?);
        }
        Ok(Self {
            layout,
            layer_ids,
            array,
            ramps,
            palette_base,
            fixed_base,
            channels: u32::try_from(def.channels.len()).map_err(|_| SkinError::BadRamp)?,
        })
    }

    /// The row of `look` (validated here), drawn with this shape's data.
    pub fn look_row(
        &self,
        def: &SkinsDef,
        look: &game_content::skins::Look,
    ) -> Result<LookRow, LookError> {
        game_content::skins::validate_look(def, look)?;
        self.drawn_row(def, look)
    }

    /// The row of `look`, one that was resolved and that what is worn was put over (`SkinsDef::dressed`): it may
    /// have more layers than a player declares, [`MAX_DRAWN_LAYERS`] at most.
    pub fn drawn_row(
        &self,
        def: &SkinsDef,
        look: &game_content::skins::Look,
    ) -> Result<LookRow, LookError> {
        let mut row = [0; LOOK_WORDS];
        let mut count = 0;
        for id in def.look_layers(look).take(MAX_DRAWN_LAYERS) {
            let index = self
                .layer_ids
                .iter()
                .position(|known| known == id)
                .ok_or_else(|| LookError::UnknownLayer(id.to_owned()))?;
            row[LAYERS_AT + count] = index as u32;
            count += 1;
        }
        row[0] = count as u32;
        for (i, channel) in def.channels.iter().enumerate() {
            let (palette, entry) = (def.color_of(look, channel))
                .ok_or_else(|| LookError::MissingColor(channel.clone()))?;
            let base = (self.palette_base.get(palette))
                .ok_or_else(|| LookError::UnknownChannel(palette.to_owned()))?;
            let place = (row.get_mut(ROWS_AT + i))
                .ok_or_else(|| LookError::UnknownChannel(channel.clone()))?;
            *place = base + u32::from(entry);
        }
        Ok(row)
    }

    /// The colour of texel `(x, y)` for the look `row`, read from this data exactly as the
    /// shader reads it: the first covered texel from the top layer down, its shade on the
    /// ramp its code names. `None` where no layer covers it (cut out).
    #[must_use]
    pub fn texel(&self, row: &LookRow, x: u16, y: u16) -> Option<[u8; 3]> {
        let (w, h) = (usize::from(self.layout.0), usize::from(self.layout.1));
        if usize::from(x) >= w || usize::from(y) >= h {
            return None;
        }
        let count = (row[0] as usize).min(MAX_DRAWN_LAYERS);
        for slot in (0..count).rev() {
            let layer = row[LAYERS_AT + slot] as usize;
            let start = ((layer * h + usize::from(y)) * w + usize::from(x)) * 4;
            let Some(&[shade, code, _, alpha]) = self
                .array
                .get(start..start + 4)
                .and_then(|t| <&[u8; 4]>::try_from(t).ok())
            else {
                continue;
            };
            if alpha == 0 {
                continue;
            }
            let code = u32::from(code);
            let ramp_row = if code < self.channels {
                row[ROWS_AT + code as usize]
            } else {
                self.fixed_base + code - self.channels
            };
            return self
                .ramps
                .get(ramp_row as usize)
                .and_then(|ramp| ramp.get(shade_index(shade)))
                .copied();
        }
        None
    }
}

/// The ramp entry a shade byte picks: `round(shade / 255 × (RAMP_LEN - 1))`, as
/// `game_content`'s reference and the shader compute it.
#[must_use]
pub fn shade_index(shade: u8) -> usize {
    let last = RAMP_LEN as u32 - 1;
    ((u32::from(shade) * last + 127) / 255) as usize
}

fn parse_ramp(colors: &[String]) -> Result<Ramp, SkinError> {
    let mut ramp = [[0; 3]; RAMP_LEN];
    if colors.len() != RAMP_LEN {
        return Err(SkinError::BadRamp);
    }
    for (slot, color) in ramp.iter_mut().zip(colors) {
        let hex = color.strip_prefix('#').ok_or(SkinError::BadRamp)?;
        for (byte, i) in slot.iter_mut().zip([0, 2, 4]) {
            *byte = hex
                .get(i..i + 2)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
                .ok_or(SkinError::BadRamp)?;
        }
    }
    Ok(ramp)
}

#[cfg(test)]
mod tests;

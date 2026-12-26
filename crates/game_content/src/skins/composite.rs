//! The reference compositing of skin layers: what the character shader computes per pixel, written
//! once in plain Rust for tests, bots and previews.

use super::RAMP_LEN;

/// A ramp's colours as sRGB bytes, dark to light.
pub type Ramp = [[u8; 3]; RAMP_LEN];

/// One decoded layer image: RGBA8 texels, row by row, `width` texels per row.
#[derive(Clone, Copy, Debug)]
pub struct LayerPixels<'a> {
    pub width: u16,
    pub height: u16,
    pub rgba: &'a [u8],
}

impl LayerPixels<'_> {
    /// The texel at `(x, y)`, or `None` outside the image or the buffer.
    #[must_use]
    pub fn texel(&self, x: u16, y: u16) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let start = (usize::from(y) * usize::from(self.width) + usize::from(x)) * 4;
        self.rgba.get(start..start + 4)?.try_into().ok()
    }
}

/// Rewrites the channel codes of a layer's image, `rgba`, as the character's: code `i` of the image is
/// `codes[i]` ([`super::SkinsDef::layer_codes`]). Codes past them stay; a validated image has none.
pub fn recode(codes: &[u8], rgba: &mut [u8]) {
    for [_shade, code, _, _alpha] in rgba.as_chunks_mut::<4>().0 {
        if let Some(&named) = codes.get(usize::from(*code)) {
            *code = named;
        }
    }
}

/// The ramp entry a shade byte picks: `round(shade / 255 × (RAMP_LEN - 1))`.
#[must_use]
pub fn shade_index(shade: u8) -> usize {
    let last = RAMP_LEN as u32 - 1;
    ((u32::from(shade) * last + 127) / 255) as usize
}

/// The colour of texel `(x, y)` of a look whose `layers` are given in draw order (bottom
/// first) and whose texel codes resolve to `ramps` ([`super::SkinsDef::look_ramps`]): the
/// first covered texel from the top layer down, its shade looked up on its channel's ramp.
/// `None` when no layer covers it (the texel is cut out). A covered texel whose channel has
/// no ramp is skipped, like an uncovered one; validated layers have none.
#[must_use]
pub fn composite_texel(
    layers: &[LayerPixels<'_>],
    ramps: &[Ramp],
    x: u16,
    y: u16,
) -> Option<[u8; 3]> {
    layers.iter().rev().find_map(|layer| {
        let [shade, channel, _, alpha] = layer.texel(x, y)?;
        if alpha == 0 {
            return None;
        }
        ramps
            .get(usize::from(channel))
            .and_then(|ramp| ramp.get(shade_index(shade)))
            .copied()
    })
}

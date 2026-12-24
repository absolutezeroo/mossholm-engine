//! The smaller mips of a layer, made on the CPU in linear light: averaged as the layer's alpha
//! asks (coverage, opacity or an overlay mask).

use bevy::color::Srgba;

/// `level0` (`size`² RGBA8 sRGB pixels, `size` a power of two) followed by every smaller mip
/// level down to 1×1, alpha being coverage.
pub fn mip_chain(level0: &[u8], size: u32) -> Vec<u8> {
    chain(level0, size, Averages::Coverage)
}

/// The same for a glow or a translucent texture: alpha is how much of it covers the texel, a
/// value averaged like any other. Keeping a coverage would scale it: a uniform opacity would
/// come down to the cutoff at the first smaller level, and to nothing from under it.
pub(super) fn value_mip_chain(level0: &[u8], size: u32) -> Vec<u8> {
    chain(level0, size, Averages::Weighted)
}

/// The same for an overlaid layer: alpha is the overlay mask, every texel opaque, so colours
/// are averaged without weighting (the base's colour must not vanish where the mask is 0) and
/// the mask is averaged like a value (the tint fades in proportion at distance).
pub(super) fn mask_mip_chain(level0: &[u8], size: u32) -> Vec<u8> {
    chain(level0, size, Averages::Plain)
}

/// How a mip's texels are made from the level above.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Averages {
    /// Colours weighted by alpha, and as many texels past the cutoff as in mip 0.
    Coverage,
    /// Colours weighted by alpha.
    Weighted,
    /// Colours and alpha each on their own.
    Plain,
}

fn chain(level0: &[u8], size: u32, averages: Averages) -> Vec<u8> {
    let mut chain = level0.to_vec();
    // A texture with holes (ADR 0022 stage D: a cutout block's leaves): each mip keeps the
    // share of texels past the cutoff that mip 0 has, or the holes would close at distance.
    let coverage = (averages == Averages::Coverage
        && level0
            .as_chunks::<4>()
            .0
            .iter()
            .any(|texel| texel[3] < u8::MAX))
    .then(|| coverage_of(level0));
    let (mut level, mut size) = (level0.to_vec(), size);
    while size > 1 {
        level = downsample(&level, size, averages != Averages::Plain);
        size /= 2;
        if let Some(target) = coverage {
            keep_coverage(&mut level, target);
        }
        chain.extend_from_slice(&level);
    }
    chain
}

/// The share of `rgba`'s texels the cutout material keeps (alpha at least its cutoff).
pub(super) fn coverage_of(rgba: &[u8]) -> f32 {
    let texels = rgba.len() / 4;
    if texels == 0 {
        return 0.0;
    }
    let kept = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|texel| {
            f32::from(texel[3]) / 255.0 >= crate::terrain::material::CUTOUT_ALPHA_CUTOFF
        })
        .count();
    kept as f32 / texels as f32
}

/// Scales `level`'s alpha so its coverage comes as near `target` as one scale can bring it
/// (Castaño's coverage-preserving mipmaps, "Computing Alpha Mipmaps", 2010: a bisection on the
/// scale; alpha clamped to 0..=255).
fn keep_coverage(level: &mut [u8], target: f32) {
    let scaled = |level: &[u8], scale: f32| -> Vec<u8> {
        level
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|texel| {
                let alpha = (f32::from(texel[3]) * scale).round().clamp(0.0, 255.0) as u8;
                [texel[0], texel[1], texel[2], alpha]
            })
            .collect()
    };
    let (mut low, mut high) = (0.0_f32, 4.0_f32);
    for _ in 0..16 {
        let middle = (low + high) / 2.0;
        if coverage_of(&scaled(level, middle)) < target {
            low = middle;
        } else {
            high = middle;
        }
    }
    let best = [low, high]
        .into_iter()
        .min_by(|a, b| {
            let error = |scale: f32| (coverage_of(&scaled(level, scale)) - target).abs();
            error(*a).total_cmp(&error(*b))
        })
        .unwrap_or(1.0);
    level.copy_from_slice(&scaled(level, best));
}

/// Halves a `size`² RGBA8 sRGB image with a 2×2 box filter, averaged in **linear** light
/// (averaging sRGB bytes darkens every mip) and, if `alpha_weighted`, weighted by alpha, so
/// the colour of a fully transparent texel never bleeds into its neighbours.
pub(super) fn downsample(src: &[u8], size: u32, alpha_weighted: bool) -> Vec<u8> {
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
                let weight = if alpha_weighted { a } else { 1.0 };
                for (c, sum) in rgb.iter_mut().enumerate() {
                    *sum += to_linear(src[i + c]) * weight;
                }
                alpha += a;
            }
            let total = if alpha_weighted { alpha } else { 4.0 };
            let rgb = if total > 0.0 {
                rgb.map(|c| c / total)
            } else {
                [0.0; 3]
            };
            out.extend(rgb.map(|c| to_byte(Srgba::gamma_function_inverse(c))));
            out.push(to_byte(alpha / 4.0));
        }
    }
    out
}

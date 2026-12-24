//! Which graphics API draws the game (`video.renderer`), chosen once at start-up.
//!
//! Bevy panics when the API asked for has no graphics card on this machine, and the setting to
//! undo would then be out of reach: a chosen one is looked for first ([`has_card`]), and gives
//! way to the automatic choice. The one in use is in the F3 overlay.
//!
//! DirectX 12 runs without `MULTI_DRAW_INDIRECT_COUNT`: Bevy 0.20.1 disagrees with itself there.
//! Its compute shader (`bevy_pbr` `gpu_preprocess.rs`) looks at the feature alone, packs the
//! draws in view at the front of each batch set and leaves the rest as earlier frames wrote it;
//! its render phase (`bevy_render` `render_phase/mod.rs`) never draws by count on DirectX 12
//! (wgpu issue 7974), so it draws the leftovers too: pieces of chunks in the wrong places.
//! Without the feature the shader writes every slot, with no instance for what is out of view.
//! To check again at each Bevy upgrade.

use bevy::prelude::*;
use bevy::render::renderer::RenderAdapterInfo;
use bevy::render::settings::{Backends, InstanceFlags, MemoryHints, WgpuFeatures, WgpuSettings};
use bevy::tasks::block_on;

use super::VideoSettings;
use crate::settings::fields::choices;

choices! {
    /// The graphics API.
    pub enum Renderer {
        #[default]
        Auto = "auto", "Automatic";
        Vulkan = "vulkan", "Vulkan";
        Dx12 = "dx12", "DirectX 12";
    }
}

impl Renderer {
    /// `None`: whichever suits the machine best.
    fn backends(self) -> Option<Backends> {
        match self {
            Self::Auto => None,
            Self::Vulkan => Some(Backends::VULKAN),
            Self::Dx12 => Some(Backends::DX12),
        }
    }
}

/// Whether a real card answers through `backends`: DirectX 12 always offers a software one, far
/// too slow to play.
fn has_card(backends: Backends) -> bool {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    block_on(instance.enumerate_adapters(backends))
        .iter()
        .any(|adapter| adapter.get_info().device_type != wgpu::DeviceType::Cpu)
}

/// The API the automatic choice falls on: the same request as Bevy's, without its window.
/// Asked only on Windows, the only system with DirectX 12.
fn automatic_backend(settings: &WgpuSettings) -> Option<wgpu::Backend> {
    if cfg!(not(windows)) {
        return None;
    }
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: settings.backends?,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: settings.power_preference,
        ..default()
    }))
    .ok()
    .map(|adapter| adapter.get_info().backend)
}

/// Bevy's settings for `renderer`; `has_card` is asked only about a chosen one, `automatic`
/// only when the choice is left to wgpu.
fn settings_with(
    renderer: Renderer,
    has_card: impl FnOnce(Backends) -> bool,
    automatic: impl FnOnce(&WgpuSettings) -> Option<wgpu::Backend>,
) -> WgpuSettings {
    let mut settings = WgpuSettings::default();
    // One without a card is said by `warn_of_another`: the log is not open yet.
    let chosen = renderer.backends().filter(|&backends| has_card(backends));
    let dx12 = if let Some(backends) = chosen {
        settings.backends = Some(backends);
        backends.contains(Backends::DX12)
    } else {
        automatic(&settings) == Some(wgpu::Backend::Dx12)
    };
    if dx12 {
        settings.disabled_features = Some(WgpuFeatures::MULTI_DRAW_INDIRECT_COUNT);
    }
    // As Bevy does in release builds when DirectX 12, which needs it, is ruled out.
    if cfg!(not(debug_assertions)) && chosen.is_some() && !dx12 {
        settings
            .instance_flags
            .remove(InstanceFlags::VALIDATION_INDIRECT_CALL);
    }
    settings
}

/// Bevy's settings for `renderer`, on a card whose memory is taken `block_mib` MiB at a time
/// (`terrain::slabs`).
pub fn settings(renderer: Renderer, block_mib: u64) -> WgpuSettings {
    WgpuSettings {
        memory_hints: blocks_of(block_mib),
        ..settings_with(renderer, has_card, automatic_backend)
    }
}

/// Every block of memory of one size: a larger one leaves more of it unused, a smaller one
/// takes from the card more often.
fn blocks_of(mib: u64) -> MemoryHints {
    let bytes = mib * 1024 * 1024;
    MemoryHints::Manual {
        suballocated_device_memory_block_size: bytes..bytes,
    }
}

/// At start-up: the log says when the renderer chosen is not the one in use.
pub(super) fn warn_of_another(
    video: Res<'_, VideoSettings>,
    adapter: Option<Res<'_, RenderAdapterInfo>>,
) {
    let Some((wanted, adapter)) = video.renderer.backends().zip(adapter) else {
        return;
    };
    if !wanted.contains(Backends::from(adapter.backend)) {
        warn!(
            "no graphics card answers through {} (`video.renderer` of client.ron): {} is used",
            video.renderer.name(),
            adapter.backend
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_renderer_without_a_card_gives_way_to_the_automatic_choice() {
        let automatic = WgpuSettings::default().backends;
        let asked = |_| panic!("the automatic choice needs no look");
        assert_eq!(
            settings_with(Renderer::Auto, asked, |_| None).backends,
            automatic
        );
        for (renderer, backends) in [
            (Renderer::Vulkan, Backends::VULKAN),
            (Renderer::Dx12, Backends::DX12),
        ] {
            let chosen = settings_with(
                renderer,
                |looked| looked == backends,
                |_| panic!("a chosen renderer is known"),
            );
            assert_eq!(chosen.backends, Some(backends));
            assert_eq!(
                settings_with(renderer, |_| false, |_| None).backends,
                automatic
            );
        }
    }

    /// Bevy would draw the leftovers of earlier frames (the module's doc), however DirectX 12
    /// came to be the one in use; the others keep drawing by count.
    #[test]
    fn directx_12_never_draws_by_count() {
        use wgpu::Backend;
        for (renderer, card, automatic, by_count) in [
            (Renderer::Dx12, true, None, false),
            (Renderer::Vulkan, true, None, true),
            (Renderer::Auto, true, Some(Backend::Dx12), false),
            (Renderer::Auto, true, Some(Backend::Vulkan), true),
            (Renderer::Vulkan, false, Some(Backend::Dx12), false),
            (Renderer::Dx12, false, Some(Backend::Vulkan), true),
        ] {
            let disabled = settings_with(renderer, |_| card, |_| automatic)
                .disabled_features
                .unwrap_or_default();
            assert_eq!(
                !disabled.contains(WgpuFeatures::MULTI_DRAW_INDIRECT_COUNT),
                by_count,
                "{renderer:?}, card {card}, automatic {automatic:?}"
            );
        }
    }
}

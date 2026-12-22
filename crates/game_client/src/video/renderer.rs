//! Which graphics API draws the game (`video.renderer`), chosen once at start-up.
//!
//! Bevy panics when the API asked for has no graphics card on this machine, and the setting to
//! undo would then be out of reach: a chosen one is looked for first ([`has_card`]), and gives
//! way to the automatic choice. The one in use is in the F3 overlay.

use bevy::prelude::*;
use bevy::render::renderer::RenderAdapterInfo;
use bevy::render::settings::{Backends, InstanceFlags, WgpuSettings};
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

/// Bevy's settings for `renderer`; `has_card` is asked only about a chosen one.
fn settings_with(renderer: Renderer, has_card: impl FnOnce(Backends) -> bool) -> WgpuSettings {
    let mut settings = WgpuSettings::default();
    let Some(backends) = renderer.backends() else {
        return settings;
    };
    if !has_card(backends) {
        // Said by `warn_of_another`: the log is not open yet.
        return settings;
    }
    settings.backends = Some(backends);
    // As Bevy does in release builds when DirectX 12, which needs it, is ruled out.
    if cfg!(not(debug_assertions)) && !backends.contains(Backends::DX12) {
        settings
            .instance_flags
            .remove(InstanceFlags::VALIDATION_INDIRECT_CALL);
    }
    settings
}

pub fn settings(renderer: Renderer) -> WgpuSettings {
    settings_with(renderer, has_card)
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
        assert_eq!(settings_with(Renderer::Auto, asked).backends, automatic);
        for (renderer, backends) in [
            (Renderer::Vulkan, Backends::VULKAN),
            (Renderer::Dx12, Backends::DX12),
        ] {
            let chosen = settings_with(renderer, |looked| looked == backends);
            assert_eq!(chosen.backends, Some(backends));
            assert_eq!(settings_with(renderer, |_| false).backends, automatic);
        }
    }
}

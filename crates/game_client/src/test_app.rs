//! The whole client assembled as `build_app` does, without a window nor a graphics card: for the
//! tests that need every system, plugin or shader at once.

use bevy::log::LogPlugin;
use bevy::prelude::*;
use bevy::render::RenderPlugin;
use bevy::render::pipelined_rendering::PipelinedRenderingPlugin;
use bevy::render::renderer::{
    RenderAdapter, RenderAdapterInfo, RenderDevice, RenderInstance, RenderQueue,
};
use bevy::render::settings::{RenderCreation, WgpuFeatures, WgpuLimits, WgpuSettings};
use bevy::tasks::block_on;
use bevy::winit::WinitPlugin;

use crate::content;
use crate::settings::{self, ClientSettings};

/// No renderer: the app has no render sub-app.
pub(crate) fn no_renderer() -> RenderCreation {
    RenderCreation::Automatic(Box::new(WgpuSettings {
        backends: None,
        ..default()
    }))
}

/// A renderer on `wgpu`'s noop backend: a device offering `features` within `limits` that checks
/// every shader and pipeline it is given as a real one does, then draws nothing. The backend's own
/// limits are no card's (nothing aligned, billions of vertex buffers, for which Bevy reserves
/// memory).
pub(crate) fn noop_renderer(features: WgpuFeatures, limits: WgpuLimits) -> RenderCreation {
    let mut options = wgpu::BackendOptions::default();
    options.noop.enable = true;
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::NOOP,
        backend_options: options,
        // Its shaders ask for a card's alignments of the backend itself; nothing is drawn.
        flags: wgpu::InstanceFlags::default() - wgpu::InstanceFlags::VALIDATION_INDIRECT_CALL,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
        .expect("the noop backend always has an adapter");
    let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features: features,
        required_limits: limits,
        ..default()
    }))
    .expect("the noop backend always gives a device");
    RenderCreation::manual(
        RenderDevice::from(device),
        RenderQueue::new(queue),
        RenderAdapterInfo::new(adapter.get_info()),
        RenderAdapter::new(adapter),
        RenderInstance::new(instance),
    )
}

/// The client with the shipped content and the default settings, its plugins finished, not run
/// yet.
pub(crate) fn whole_client(render_creation: RenderCreation) -> App {
    let content_dir = content::default_content_dir();
    let platform = DefaultPlugins
        .set(crate::asset_plugin(&content_dir))
        .set(RenderPlugin {
            render_creation,
            synchronous_pipeline_compilation: true,
            ..default()
        })
        // Its event loop must be made on the main thread; a test runs on another.
        .disable::<WinitPlugin>()
        // An update draws its own frame, not the one before.
        .disable::<PipelinedRenderingPlugin>()
        // One logger per process.
        .disable::<LogPlugin>();
    let mut app = crate::assemble(
        ClientSettings::from_env(&|_| None).unwrap(),
        content::load_block_textures(&content_dir).unwrap(),
        content::load_player_characters(&content_dir).unwrap(),
        settings::load_pack_options(&content_dir).unwrap(),
        platform,
        // The `game` binary's way, which adds a system of ours.
        crate::stop::StopRequests::Flag(std::sync::Arc::default()),
    );
    app.finish();
    app.cleanup();
    app
}

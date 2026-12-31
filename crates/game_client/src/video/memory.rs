//! The game's share of the graphics card's memory: past
//! `VideoSettings::memory_limit_mib`, the client asks the server for a smaller view distance and
//! the player is told, where the game went on until the card was full and closed.
//!
//! What is measured is what wgpu took from the card, in blocks it gives back once empty; the
//! meshes of the terrain fill most of them. No card says through wgpu how much memory it
//! has, so the limit is a setting; its device's own thresholds
//! (`WgpuSettings::instance_memory_budget_thresholds`) only bring the full card's error forward.
//!
//! The view never comes back up by itself in a session, or the game would load and unload the
//! same land for ever. A block with one mesh left in it is kept, so the memory taken may stay
//! past the limit after the view got smaller: it is lowered further only if that gave memory
//! back, or once the game takes a whole block more ([`Watch`]).

use std::time::Duration;

use bevy::prelude::*;
use bevy::render::renderer::RenderDevice;
use bevy::time::common_conditions::on_timer;

use crate::app_state::AppState;
use crate::net::view_distance::{
    GrantedViewDistance, ViewLimit, columns_held, effective_view_distance,
};
use crate::terrain::chunks::ChunkEntities;
use crate::terrain::meshing::MeshingSettings;
use crate::video_options::VideoSettings;
use crate::video_options::view_distance::ViewDistance;

const MIB: u64 = 1024 * 1024;

/// Between two measures: wgpu lists every allocation for one.
const MEASURE_EVERY: Duration = Duration::from_secs(1);

pub fn plugin(app: &mut App) {
    app.add_systems(
        Update,
        watch_memory
            .run_if(in_state(AppState::Session))
            .run_if(resource_exists::<RenderDevice>)
            .run_if(on_timer(MEASURE_EVERY))
            // With the measures: what it reads is written before.
            .in_set(crate::schedule::ClientSet::Debug),
    );
}

/// What was tried, and what the memory did.
#[derive(Debug, Default)]
struct Watch {
    /// The limit judged against, in bytes.
    limit: u64,
    /// The most memory seen since the view was last lowered; 0 while under the limit.
    level: u64,
    /// The view last asked for, until the chunks past it are gone and their memory with them.
    awaited: Option<u8>,
    /// The chunks past it were gone at the last measure: the renderer frees their memory a few
    /// frames later.
    gone: bool,
}

/// One measure.
#[derive(Clone, Copy, Debug)]
struct Measure {
    /// Bytes taken from the card.
    taken: u64,
    /// Chunk columns with a mesh.
    columns: usize,
    /// The view distance asked for now.
    asked: u8,
    /// The view distance the server grants now.
    view: u8,
    /// Bytes of a block of the terrain's.
    block: u64,
}

impl Watch {
    /// The smaller view distance this measure calls for, if any.
    fn judge(&mut self, now: Measure) -> Option<u8> {
        // Asked for something else since: a setting changed, or another session.
        self.awaited = self.awaited.filter(|&awaited| awaited == now.asked);
        let mut gave_back = false;
        if let Some(awaited) = self.awaited {
            self.level = self.level.max(now.taken);
            if !self.gone {
                self.gone = now.columns <= columns_held(awaited);
                return None;
            }
            self.awaited = None;
            gave_back = now.taken + now.block <= self.level;
        }
        if now.taken <= self.limit {
            self.level = 0;
            return None;
        }
        let smallest = ViewDistance::from_clamped(0).clamped();
        let grown = self.level == 0 || now.taken >= self.level + now.block;
        if !(grown || gave_back) || now.columns == 0 || now.view <= smallest {
            return None;
        }
        self.level = now.taken;
        // A fifth fewer columns than there are now, wherever the loading of the land was.
        let lowered = (smallest..now.view)
            .rev()
            .find(|&view| columns_held(view) * 5 <= now.columns * 4)
            .unwrap_or(smallest);
        self.awaited = Some(lowered);
        self.gone = false;
        Some(lowered)
    }
}

fn watch_memory(
    device: Res<'_, RenderDevice>,
    time: Res<'_, Time>,
    video: Res<'_, VideoSettings>,
    meshing: Res<'_, MeshingSettings>,
    setting: Res<'_, ViewDistance>,
    granted: Res<'_, GrantedViewDistance>,
    chunks: Res<'_, ChunkEntities>,
    mut view_limit: ResMut<'_, ViewLimit>,
    mut watch: Local<'_, Watch>,
) {
    let limit = u64::from(video.memory_limit_mib) * MIB;
    if watch.limit != limit {
        // The player chose another limit: the view they asked for gets its chance again.
        *watch = Watch { limit, ..default() };
        view_limit.set_if_neq(ViewLimit::default());
    }
    // `None` where the graphics API does not account for it.
    let Some(report) = device.wgpu_device().generate_allocator_report() else {
        return;
    };
    let asked = view_limit.asked(*setting);
    let lowered = watch.judge(Measure {
        taken: report.total_reserved_bytes,
        columns: chunks.column_count(),
        asked,
        view: asked.min(effective_view_distance(*setting, *granted)),
        block: meshing.gpu_block_mib() * MIB,
    });
    if let Some(lowered) = lowered {
        warn!(
            taken_mib = report.total_reserved_bytes / MIB,
            in_use_mib = report.total_allocated_bytes / MIB,
            limit_mib = video.memory_limit_mib,
            columns = chunks.column_count(),
            from = asked,
            to = lowered,
            "the game takes more of the graphics card's memory than video.memory_limit_mib: \
             lowering the view distance"
        );
        view_limit.lower(*setting, lowered, time.elapsed());
    }
}

#[cfg(test)]
mod tests;

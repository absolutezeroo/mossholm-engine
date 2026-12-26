//! One job for all that is blended, where Bevy makes one a mesh.
//!
//! The table of draws of each pass is written by the card (`build_indirect_params.wesl`), a job per
//! range of the table. What is opaque is one range. What is blended (a fluid, a see-through block) is drawn from
//! the farthest to the nearest, so two neighbours rarely share their buffers, and Bevy 0.20.1 gives
//! each its own range: hundreds of jobs of one row, and the card waits for each to end before the
//! next, since they write the same table. Seen on 2026-12-26 in two flights over the sea: about
//! 1.2 ms a frame in no pass's time, and four times that once `covered` has the tables written
//! again.
//!
//! The ranges follow each other, so one that covers them all writes the same rows at once. Bevy
//! keeps the ranges and their jobs to itself, but takes a range from anyone
//! ([`ask_for_one`], which adds the whole one) and shows the list of what it will run
//! ([`keep_one`], which leaves the others out). The rows are the same ones, so is the picture.

use std::any::TypeId;

use bevy::core_pipeline::core_3d::Transparent3d;
use bevy::prelude::*;
use bevy::render::batching::gpu_preprocessing::{
    BuildIndirectParametersMetadata, IndirectParametersBuffers,
    UntypedPhaseIndirectParametersBuffers, prepare_indirect_parameters_build_jobs,
    write_indirect_parameters_buffers,
};
use bevy::render::render_phase::ViewSortedRenderPhases;
use bevy::render::{Render, RenderApp, RenderSystems};

/// Windowed app only: needs the render sub-app.
pub fn plugin(app: &mut App) {
    let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    render_app.add_systems(
        Render,
        (
            ask_for_one
                .before(prepare_indirect_parameters_build_jobs)
                .before(write_indirect_parameters_buffers),
            keep_one.after(prepare_indirect_parameters_build_jobs),
        )
            .in_set(RenderSystems::PrepareResourcesFlush),
    );
}

/// The rows of the table of meshes with indices, or of those without.
fn rows(buffers: &UntypedPhaseIndirectParametersBuffers, indexed: bool) -> usize {
    if indexed {
        buffers.indexed.batch_count()
    } else {
        buffers.non_indexed.batch_count()
    }
}

/// Adds the range of the whole table, the last of the list. With one view alone: the table holds
/// the rows of every view, and a job is to write those of its own.
fn ask_for_one(
    buffers: Option<ResMut<'_, IndirectParametersBuffers>>,
    phases: Option<Res<'_, ViewSortedRenderPhases<Transparent3d>>>,
) {
    let (Some(mut buffers), Some(phases)) = (buffers, phases) else {
        return;
    };
    let mut views = phases.keys();
    let (Some(view), None) = (views.next(), views.next()) else {
        return;
    };
    let Some(blended) = buffers.get_mut(&TypeId::of::<Transparent3d>()) else {
        return;
    };
    for indexed in [true, false] {
        if blended.batch_set_count(indexed) > 1 {
            // Bevy numbers the rows in 32 bits.
            let whole = 0..rows(blended, indexed) as u32;
            blended.add_batch_set(indexed, view, whole);
        }
    }
}

/// Leaves the job of the whole table alone, where there is one: no other has as many rows, unless
/// it is the only one.
fn keep_one(
    jobs: Option<ResMut<'_, BuildIndirectParametersMetadata>>,
    buffers: Option<Res<'_, IndirectParametersBuffers>>,
) {
    let (Some(mut jobs), Some(buffers)) = (jobs, buffers) else {
        return;
    };
    let phase = TypeId::of::<Transparent3d>();
    let Some(table) = buffers.get(&phase) else {
        return;
    };
    for blended in jobs.values_mut().filter_map(|view| view.get_mut(&phase)) {
        for (jobs, indexed) in [
            (&mut blended.indexed, true),
            (&mut blended.non_indexed, false),
        ] {
            if let Some(&last) = jobs.last()
                && last.batch_count as usize == rows(table, indexed)
            {
                jobs.clear();
                jobs.push(last);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use bevy::render::batching::gpu_preprocessing::IndirectParametersBuildJobs;
    use bevy::render::render_phase::SortedRenderPhase;
    use bevy::render::settings::{RenderCreation, WgpuFeatures, WgpuLimits};
    use bevy::render::sync_world::MainEntity;
    use bevy::render::view::RetainedViewEntity;

    use super::*;
    use crate::test_app::noop_renderer;

    /// The jobs that write the tables of blended meshes with indices, by view: the rows of each,
    /// and where its range is in the list of ranges. `views`: the meshes of each view, each drawn
    /// apart.
    fn jobs(views: &[u32]) -> Vec<Vec<(u32, u32)>> {
        let mut world = World::new();
        let renderer = noop_renderer(WgpuFeatures::empty(), WgpuLimits::default());
        let RenderCreation::Manual(renderer) = renderer else {
            panic!("the noop renderer is made by hand");
        };
        world.insert_resource(renderer.0.clone());
        world.init_resource::<IndirectParametersBuildJobs>();
        world.init_resource::<BuildIndirectParametersMetadata>();
        let mut phases = ViewSortedRenderPhases::<Transparent3d>::default();
        let mut table = UntypedPhaseIndirectParametersBuffers::new(false);
        let mut names = Vec::new();
        for &meshes in views {
            let camera = MainEntity::from(world.spawn_empty().id());
            let view = RetainedViewEntity::new(camera, None, 0);
            phases.insert(view, SortedRenderPhase::default());
            names.push(view);
            for _ in 0..meshes {
                let row = table.allocate(true, 1);
                table.add_batch_set(true, &view, row..row + 1);
            }
        }
        let phase = TypeId::of::<Transparent3d>();
        let mut buffers = IndirectParametersBuffers::default();
        buffers.insert(phase, table);
        world.insert_resource(buffers);
        world.insert_resource(phases);

        world.run_system_once(ask_for_one).unwrap();
        world
            .run_system_once(prepare_indirect_parameters_build_jobs)
            .unwrap();
        world.run_system_once(keep_one).unwrap();

        let found = world.resource::<BuildIndirectParametersMetadata>();
        let of = |view| {
            let blended = found.get(view).and_then(|view| view.get(&phase));
            let jobs = blended.map_or(&[][..], |blended| &blended.indexed);
            // A job is 256 bytes, what the strictest cards align a uniform to.
            jobs.iter()
                .map(|job| (job.batch_count, job.uniform_offset / 256))
                .collect()
        };
        names.iter().map(of).collect()
    }

    /// The whole range is the one added after all the others.
    #[test]
    fn what_is_blended_is_one_job() {
        assert_eq!(jobs(&[500]), [[(500, 500)]]);
        assert_eq!(jobs(&[2]), [[(2, 2)]]);
    }

    #[test]
    fn a_job_alone_or_none_stays_as_it_is() {
        assert_eq!(jobs(&[1]), [[(1, 0)]]);
        assert!(jobs(&[0])[0].is_empty());
    }

    /// Two cameras: each keeps its own jobs, those of the other are not its to write.
    #[test]
    fn two_views_keep_their_jobs() {
        let found = jobs(&[3, 1]);
        assert_eq!(found[0].len(), 3);
        assert_eq!(found[1].len(), 1);
        assert!(found.iter().flatten().all(|(rows, _)| *rows == 1));
    }
}

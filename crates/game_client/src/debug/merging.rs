//! What merging the faces of blocks does and what it cannot (`game_voxel`'s `merged_faces`), around the camera:
//! the outline of every face drawn, each side coloured by what stops it there, and a panel that counts it for the
//! chunk looked at and says it of the face aimed at. Each is there when the player wants it ([`Seen`]).
//!
//! It is worked out on background threads, a few chunks at a time and the nearest first, for the chunks a few
//! around the camera alone (`DebugSettings::merged_radius`), again when one of their meshes is made again. The
//! lines are kept by the graphics card ([`GizmoAsset`]): standing still, they are not built again.

pub mod lines;
pub mod report;

use std::collections::HashMap;

use bevy::prelude::*;
use bevy::tasks::{Task, futures::check_ready};
use bevy::time::Real;
use game_sim::Blocks;
use game_voxel::ChunkPos;
use game_voxel::mesher::MergedFaces;

use super::refresh::Refresh;
use super::seen::{Seen, visibility};
use crate::coords::{block_at, chunk_origin};
use crate::debug_options::shown::Entry;
use crate::debug_options::{DebugSettings, MergeColors};
use crate::player::aim::TargetedBlock;
use crate::terrain::chunks::{ChunkCounter, ChunkEntities};

use lines::report_lines;
use report::{ChunkMerging, FaceMerging};

/// The numbers of a chunk's meshes (`ChunkEntities::versions_of`).
type Version = [u64; 4];

/// Toward the camera, so that a line is not cut by the face it goes along.
const DEPTH_BIAS: f32 = -0.001;

/// What is known of the chunks around the camera.
#[derive(Resource, Default)]
pub struct MergingView {
    known: HashMap<ChunkPos, (Version, MergedFaces)>,
    asked: Vec<(ChunkPos, Version, Task<MergedFaces>)>,
    /// Changes with `known`.
    revision: u64,
}

impl MergingView {
    fn is_empty(&self) -> bool {
        self.known.is_empty() && self.asked.is_empty()
    }

    /// Takes in what the threads found.
    fn collect(&mut self) {
        let Self {
            known,
            asked,
            revision,
        } = self;
        asked.retain_mut(|(chunk, version, task)| {
            let Some(faces) = check_ready(task) else {
                return true;
            };
            known.insert(*chunk, (*version, faces));
            *revision += 1;
            false
        });
    }
}

/// The outlines of a chunk, made from its meshes of this version.
#[derive(Component)]
pub(super) struct Outlines(ChunkPos, Version);

#[derive(Component)]
pub(super) struct Panel;

pub fn plugin(app: &mut App) {
    app.init_resource::<MergingView>()
        .add_systems(Startup, spawn_panel)
        .add_systems(
            Update,
            (
                look_around,
                outline,
                show_panel,
                tell.run_if(|seen: Seen<'_>| seen.has(Entry::Merging)),
            )
                .chain()
                .in_set(crate::schedule::ClientSet::Debug)
                .after(crate::sounds::subtitles::follow)
                // The particles' panel, then the others, show and write texts of their own.
                .before(super::particles::follow),
        );
    // The outlines go with what they are made from.
    crate::session::reset_on_leave::<MergingView>(app);
}

fn spawn_panel(mut commands: Commands<'_, '_>, settings: Res<'_, DebugSettings>) {
    commands.spawn((
        Panel,
        // The default font (`ui::font`) is monospace.
        Text::new(""),
        TextFont {
            font_size: FontSize::Px(settings.graph_font_size),
            ..default()
        },
        TextColor(Color::WHITE),
        BackgroundColor(settings.overlay_background),
        Node {
            position_type: PositionType::Absolute,
            // Between the graphs and the panels of the corner.
            top: percent(40),
            right: px(4),
            padding: UiRect::all(px(6)),
            ..default()
        },
        Visibility::Hidden,
    ));
}

/// The chunks within `radius` of `center`, the nearest first.
fn around(center: ChunkPos, radius: u32) -> Vec<ChunkPos> {
    // A setting of a few chunks.
    let radius = i32::try_from(radius).unwrap_or(0);
    let side = || -radius..=radius;
    let mut all: Vec<[i32; 3]> = side()
        .flat_map(|x| side().flat_map(move |y| side().map(move |z| [x, y, z])))
        .collect();
    all.sort_by_key(|away| away.iter().map(|one| one * one).sum::<i32>());
    all.into_iter()
        .map(|[x, y, z]| center.offset(x, y, z))
        .collect()
}

fn eye_of(cameras: &Query<'_, '_, (&Camera, &GlobalTransform), With<Camera3d>>) -> Option<Vec3> {
    let active = cameras.iter().find(|(camera, _)| camera.is_active);
    active.map(|(_, place)| place.translation())
}

/// Keeps what is known of the chunks around the camera, and asks for what is not or no longer.
pub(super) fn look_around(
    seen: Seen<'_>,
    settings: Res<'_, DebugSettings>,
    mut view: ResMut<'_, MergingView>,
    entities: Res<'_, ChunkEntities>,
    mut counter: ChunkCounter<'_, '_>,
    cameras: Query<'_, '_, (&Camera, &GlobalTransform), With<Camera3d>>,
) {
    if !seen.has(Entry::Merging) && !seen.has(Entry::MergedFaces) {
        if !view.is_empty() {
            *view = MergingView::default();
        }
        return;
    }
    let Some(eye) = eye_of(&cameras) else {
        return;
    };
    let view = &mut *view;
    view.collect();
    let near = around(block_at(eye).chunk(), settings.merged_radius);
    let is_drawn = |chunk: &ChunkPos| entities.versions_of(*chunk) != Version::default();
    let before = view.known.len();
    view.known
        .retain(|chunk, _| near.contains(chunk) && is_drawn(chunk));
    if view.known.len() != before {
        view.revision += 1;
    }
    // A task dropped is cancelled.
    view.asked.retain(|(chunk, ..)| near.contains(chunk));
    for chunk in near.into_iter().filter(is_drawn) {
        if view.asked.len() >= settings.merged_counts {
            break;
        }
        let version = entities.versions_of(chunk);
        let is_known = view.known.get(&chunk).is_some_and(|(of, _)| *of == version);
        if is_known || view.asked.iter().any(|(asked, ..)| *asked == chunk) {
            continue;
        }
        if let Some(task) = counter.faces(chunk) {
            view.asked.push((chunk, version, task));
        }
    }
}

/// Gives each chunk known its lines, and takes them back from the others.
pub(super) fn outline(
    seen: Seen<'_>,
    settings: Res<'_, DebugSettings>,
    view: Res<'_, MergingView>,
    drawn: Query<'_, '_, (Entity, &Outlines)>,
    assets: Option<ResMut<'_, Assets<GizmoAsset>>>,
    mut commands: Commands<'_, '_>,
) {
    let is_seen = seen.has(Entry::MergedFaces);
    let mut there = Vec::new();
    for (entity, &Outlines(chunk, version)) in &drawn {
        let known = view.known.get(&chunk).filter(|_| is_seen);
        if known.is_some_and(|(of, _)| *of == version) {
            there.push(chunk);
        } else {
            commands.entity(entity).despawn();
        }
    }
    let Some(mut assets) = assets.filter(|_| is_seen && there.len() < view.known.len()) else {
        return;
    };
    for (&chunk, (version, faces)) in &view.known {
        if there.contains(&chunk) {
            continue;
        }
        let gizmo = Gizmo {
            handle: assets.add(outlines(faces, &settings.merge_colors)),
            line_config: GizmoLineConfig {
                width: settings.merged_line,
                ..default()
            },
            depth_bias: DEPTH_BIAS,
        };
        let place = Transform::from_translation(chunk_origin(chunk));
        commands.spawn((Outlines(chunk, *version), gizmo, place));
    }
}

/// The lines of a chunk, from its lowest corner.
fn outlines(faces: &MergedFaces, colors: &MergeColors) -> GizmoAsset {
    let mut lines = GizmoAsset::default();
    let point = |at: [i32; 3]| Vec3::from_array(at.map(|along| along as f32));
    let sides = faces.cubes.iter().flat_map(|face| &face.sides);
    // One between two faces is drawn once.
    for side in sides.filter(|side| !side.is_again) {
        let [from, to] = side.ends.map(point);
        lines.line(from, to, colors.of(side.stop));
    }
    for corners in &faces.others {
        lines.lineloop(corners.map(Vec3::from_array), colors.unexplained);
    }
    lines
}

fn show_panel(seen: Seen<'_>, mut panels: Query<'_, '_, &mut Visibility, With<Panel>>) {
    for mut panel in &mut panels {
        panel.set_if_neq(visibility(seen.has(Entry::Merging)));
    }
}

/// Of the chunk of the block aimed at, else of the one the camera is in.
fn tell(
    (time, seen, settings): (Res<'_, Time<Real>>, Seen<'_>, Res<'_, DebugSettings>),
    view: Res<'_, MergingView>,
    (targeted, blocks): (Option<Res<'_, TargetedBlock>>, Option<Res<'_, Blocks>>),
    cameras: Query<'_, '_, (&Camera, &GlobalTransform), With<Camera3d>>,
    mut panels: Query<'_, '_, &mut Text, With<Panel>>,
    (mut refresh, mut told): (Local<'_, Refresh>, Local<'_, u64>),
) {
    let is_new = *told != view.revision || seen.has_changed();
    if !refresh.is_due(time.elapsed(), is_new) {
        return;
    }
    *told = view.revision;
    let target = targeted.and_then(|target| target.0);
    let Some(chunk) = target
        .map(|hit| hit.block.chunk())
        .or_else(|| eye_of(&cameras).map(|eye| block_at(eye).chunk()))
    else {
        return;
    };
    let registry = blocks.as_ref().map(|blocks| &blocks.0);
    let known = view.known.get(&chunk).map(|(_, faces)| faces);
    let whole = known.map(|faces| ChunkMerging::of(chunk, faces));
    let aimed = known.zip(target).and_then(|(faces, hit)| {
        let of_it = FaceMerging::at(hit.block, faces, registry);
        of_it.into_iter().find(|face| Some(face.face) == hit.face)
    });
    let text = report_lines(whole.as_ref(), aimed.as_ref(), &settings.merge_colors).join("\n");
    for mut panel in &mut panels {
        panel.0.clone_from(&text);
    }
}

#[cfg(test)]
mod tests;

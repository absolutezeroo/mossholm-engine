//! `game/memory`: what fills the graphics card. `graphics` is wgpu's own account of the
//! memory it took from the card: `allocated_mib` (in use), `reserved_mib` (taken, in blocks
//! that are given back only once empty) and its largest users, buffers and textures of one
//! label together, numbers left out (the terrain's are the mesh buffers of `terrain::slabs`);
//! null where the backend does not account for it. `terrain` is the chunk meshes by bucket and by height,
//! and how much of each cave culling hides (`terrain::sight`): meshed and kept, never drawn.
//! No parameter. It walks every allocation and every chunk mesh: call it now and then, never
//! each frame.

use std::collections::BTreeMap;

use bevy::prelude::*;
use bevy::render::renderer::RenderDevice;
use bevy_remote::BrpResult;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{add_method, parse_params, to_result};
use crate::terrain::chunks::{ChunkEntities, MeshSize};

pub const METHOD: &str = "game/memory";

/// The labels listed at most, the largest first.
const LARGEST: usize = 24;

pub fn plugin(app: &mut App) {
    add_method(app, METHOD, memory);
}

#[derive(Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(deny_unknown_fields)]
struct Params {}

#[derive(Serialize, Debug)]
struct Answer {
    graphics: Option<Graphics>,
    terrain: Option<Terrain>,
}

#[derive(Serialize, Debug)]
struct Graphics {
    allocated_mib: f64,
    reserved_mib: f64,
    blocks: usize,
    largest: Vec<Users>,
}

/// The allocations of one label.
#[derive(Serialize, Debug, PartialEq)]
struct Users {
    label: String,
    count: usize,
    mib: f64,
}

#[derive(Serialize, Debug, Default, PartialEq)]
struct Terrain {
    buckets: BTreeMap<String, Meshes>,
    /// By the height of the chunk, in chunks.
    heights: BTreeMap<i32, Meshes>,
}

#[derive(Serialize, Debug, Default, Clone, Copy, PartialEq)]
struct Meshes {
    meshes: u32,
    vertices: u64,
    hidden_meshes: u32,
    hidden_vertices: u64,
}

impl Meshes {
    fn add(&mut self, size: MeshSize, hidden: bool) {
        self.meshes += 1;
        self.vertices += size.vertices;
        if hidden {
            self.hidden_meshes += 1;
            self.hidden_vertices += size.vertices;
        }
    }
}

fn mib(bytes: u64) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

/// `label` with each run of digits as `#`: numbered buffers count together.
fn unnumbered(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    for c in label.chars() {
        if !c.is_ascii_digit() {
            out.push(c);
        } else if !out.ends_with('#') {
            out.push('#');
        }
    }
    out
}

/// The `LARGEST` labels of `allocations` (label, bytes), the largest first.
fn largest<'a>(allocations: impl Iterator<Item = (&'a str, u64)>) -> Vec<Users> {
    let mut labels: BTreeMap<String, (usize, u64)> = BTreeMap::new();
    for (label, bytes) in allocations {
        let users = labels.entry(unnumbered(label)).or_default();
        users.0 += 1;
        users.1 += bytes;
    }
    let mut labels: Vec<_> = labels.into_iter().collect();
    labels.sort_by_key(|(_, (_, bytes))| std::cmp::Reverse(*bytes));
    labels.truncate(LARGEST);
    labels
        .into_iter()
        .map(|(label, (count, bytes))| Users {
            label,
            count,
            mib: mib(bytes),
        })
        .collect()
}

fn memory(
    In(params): In<Option<Value>>,
    device: Option<Res<'_, RenderDevice>>,
    chunks: Option<Res<'_, ChunkEntities>>,
    visibility: Query<'_, '_, &Visibility>,
) -> BrpResult {
    let Params {} = parse_params(params)?;
    let report = device.and_then(|device| device.wgpu_device().generate_allocator_report());
    let graphics = report.map(|report| Graphics {
        allocated_mib: mib(report.total_allocated_bytes),
        reserved_mib: mib(report.total_reserved_bytes),
        blocks: report.blocks.len(),
        largest: largest(report.allocations.iter().map(|a| (a.name.as_str(), a.size))),
    });
    let terrain = chunks.map(|chunks| {
        let mut terrain = Terrain::default();
        for (pos, bucket, entity, size) in chunks.meshes() {
            let hidden = visibility.get(entity) == Ok(&Visibility::Hidden);
            let bucket = format!("{bucket:?}").to_lowercase();
            terrain.buckets.entry(bucket).or_default().add(size, hidden);
            terrain.heights.entry(pos.y).or_default().add(size, hidden);
        }
        terrain
    });
    to_result(&Answer { graphics, terrain })
}

#[cfg(test)]
mod tests {
    use game_voxel::ChunkPos;
    use serde_json::json;

    use super::*;
    use crate::terrain::chunks::Bucket;

    #[test]
    fn numbered_buffers_count_together_the_largest_first() {
        let allocations = [
            ("mesh slab 3 (vertex)", 1 << 20),
            ("atlas", 5 << 20),
            ("mesh slab 12 (vertex)", 7 << 20),
        ];
        let users = largest(allocations.into_iter());
        let summary: Vec<_> = users
            .iter()
            .map(|u| (u.label.as_str(), u.count, u.mib))
            .collect();
        assert_eq!(
            summary,
            [("mesh slab # (vertex)", 2, 8.0), ("atlas", 1, 5.0)]
        );
    }

    #[test]
    fn hidden_meshes_are_counted_apart_and_a_headless_app_has_no_graphics() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, super::super::methods_plugin))
            .init_resource::<ChunkEntities>();
        for (y, bucket, seen) in [
            (0, Bucket::Opaque, Visibility::Inherited),
            (0, Bucket::Cutout, Visibility::Inherited),
            (-3, Bucket::Opaque, Visibility::Hidden),
        ] {
            let entity = app.world_mut().spawn(seen).id();
            let size = MeshSize {
                vertices: 8,
                triangles: 4,
            };
            app.world_mut().resource_mut::<ChunkEntities>().insert(
                (ChunkPos::new(1, y, 2), bucket),
                entity,
                Handle::default(),
                size,
            );
        }
        let id = app.world_mut().register_system(memory);
        let answer = app.world_mut().run_system_with(id, None).unwrap().unwrap();
        assert_eq!(answer["graphics"], Value::Null);
        let meshes = |meshes: u32, hidden: u32| {
            json!({"meshes": meshes, "vertices": 8 * meshes, "hidden_meshes": hidden,
                   "hidden_vertices": 8 * hidden})
        };
        assert_eq!(answer["terrain"]["buckets"]["opaque"], meshes(2, 1));
        assert_eq!(answer["terrain"]["buckets"]["cutout"], meshes(1, 0));
        assert_eq!(answer["terrain"]["heights"]["0"], meshes(2, 0));
        assert_eq!(answer["terrain"]["heights"]["-3"], meshes(1, 1));
    }
}

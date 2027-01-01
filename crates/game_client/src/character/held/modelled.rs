//! The picture of an item that has a model of its own (`model` in its look), for its slots: drawn once from the
//! `.glb`, on the CPU like that of a block, then kept as any picture. A model may be heavy: what is drawn of it is copied,
//! up to a bound, and drawn by a task. The model is let go of once it is.

use std::sync::Arc;

use bevy::ecs::system::SystemParam;
use bevy::gltf::{Gltf, GltfMaterial, GltfMesh, GltfNode};
use bevy::image::ImageSampler;
use bevy::math::Affine3A;
use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
use bevy::render::render_resource::Face;
use bevy::tasks::{AsyncComputeTaskPool, Task, futures::check_ready};
use game_content::item_looks::IconPlace;

use super::shape::image;
use crate::character::assets::never_loads;
use crate::character::pieces::{Paint, Piece, Triangles, View, count, paint_all, triangles};
use crate::character::raster::{Canvas, POINTS};
use crate::shading::ShadingLook;
use crate::terrain::places::WorkPlaces;

/// The side of the picture, in pixels, as a block's.
const SIDE: usize = 96;
/// How a model is turned when its file does not say. In a hand its head is towards +Y and its edge towards -Z:
/// drawn as a picture of an item is, its head at the upper right and its edge at the upper left, seen a little
/// from the side.
const TURN: [f32; 3] = [15.0, 60.0, -45.0];
/// How deep the nodes of a file are followed.
const DEEPEST: usize = 32;
/// What is copied of a file at most: nodes may share their meshes and be shared, so that a small file says a lot.
const MOST_NODES: usize = 4096;
const MOST_TRIANGLES: usize = 20_000;
/// The bytes of its pictures.
const MOST_PIXELS: usize = 64 << 20;

/// The models of the items while their pictures are made.
#[derive(SystemParam)]
pub(super) struct ItemModels<'w, 's> {
    server: Option<Res<'w, AssetServer>>,
    gltfs: Option<Res<'w, Assets<Gltf>>>,
    held: HeldAssets<'w>,
    places: Option<Res<'w, WorkPlaces>>,
    making: Local<'s, HashMap<String, Stage>>,
    /// Frames before a file is asked for: until the server has let go of the one before, it gives it again. Also from one
    /// model copied to the next.
    waits: Local<'s, u8>,
}

enum Stage {
    Loading(Handle<Gltf>),
    Drawing(Task<Option<Image>>),
}

/// What a file holds, once loaded.
#[derive(SystemParam)]
struct HeldAssets<'w> {
    nodes: Option<Res<'w, Assets<GltfNode>>>,
    parts: Option<Res<'w, Assets<GltfMesh>>>,
    meshes: Option<Res<'w, Assets<Mesh>>>,
    materials: Option<Res<'w, Assets<GltfMaterial>>>,
}

impl ItemModels<'_, '_> {
    /// The files may have changed: they are read again, after `frames`.
    pub(super) fn forget(&mut self, frames: u8) {
        self.making.clear();
        *self.waits = frames;
    }

    /// A frame goes by.
    pub(super) fn step(&mut self) {
        *self.waits = self.waits.saturating_sub(1);
    }

    /// The picture of the model at `path`, turned as `place` says; `None` while it loads and is drawn, `Some(None)` when
    /// there is none to draw.
    pub(super) fn picture(
        &mut self,
        path: &str,
        place: IconPlace,
        look: &ShadingLook,
        images: &Assets<Image>,
    ) -> Option<Option<Image>> {
        let Some(server) = &self.server else {
            return Some(None);
        };
        if *self.waits > 0 {
            return None;
        }
        let stage = (self.making.entry(path.to_owned()))
            .or_insert_with(|| Stage::Loading(server.load(path.to_owned())));
        let model = match stage {
            Stage::Loading(model) => model.clone(),
            Stage::Drawing(task) => {
                let drawn = check_ready(task)?;
                self.making.remove(path);
                return Some(drawn);
            }
        };
        if let Some(problem) = never_loads(server, &model) {
            warn!("the model {path} has no picture: {problem}");
            self.making.remove(path);
            return Some(None);
        }
        if !server.is_loaded_with_dependencies(&model) {
            return None;
        }
        let gltf = self.gltfs.as_ref()?.get(&model)?;
        let Some(model) = self.held.model(&gltf.nodes, images) else {
            warn!(
                "the model {path} has no picture: more than {MOST_NODES} nodes, {MOST_TRIANGLES} triangles or \
                 {MOST_PIXELS} bytes of pictures"
            );
            self.making.remove(path);
            return Some(None);
        };
        let places = self.places.as_deref().cloned().unwrap_or_default();
        let look = *look;
        let task = AsyncComputeTaskPool::get().spawn(async move {
            // Once an item: counted, never waiting for a turn.
            let _place = places.0.take();
            model.draw(place, &look)
        });
        self.making.insert(path.to_owned(), Stage::Drawing(task));
        *self.waits = 1;
        None
    }
}

/// What is drawn of a file, copied out of it.
#[derive(Default)]
struct Model {
    parts: Vec<Part>,
    pictures: HashMap<AssetId<Image>, Arc<Image>>,
}

struct Part {
    triangles: Triangles,
    culled: Option<Face>,
    colour: Vec4,
    texture: Option<AssetId<Image>>,
    alpha: AlphaMode,
}

impl Model {
    fn draw(self, place: IconPlace, look: &ShadingLook) -> Option<Image> {
        let pictures = self.pictures;
        let pieces: Vec<_> = (self.parts.into_iter())
            .map(|part| Piece {
                triangles: part.triangles,
                culled: part.culled,
                paint: Paint::Texture {
                    colour: part.colour,
                    texture: (part.texture)
                        .and_then(|texture| pictures.get(&texture))
                        .cloned(),
                    alpha: part.alpha,
                },
            })
            .collect();
        draw(&pieces, place, look)
    }
}

impl HeldAssets<'_> {
    /// Every mesh of `all`, the nodes of a file, in its place, as the file stands at rest. `None` for more than is copied.
    fn model(&self, all: &[Handle<GltfNode>], images: &Assets<Image>) -> Option<Model> {
        let mut model = Model::default();
        let Some(nodes) = &self.nodes else {
            return Some(model);
        };
        let children: HashSet<_> = (all.iter())
            .filter_map(|node| nodes.get(node))
            .flat_map(|node| node.children.iter().map(Handle::id))
            .collect();
        let roots = (all.iter()).filter(|node| !children.contains(&node.id()));
        let mut left: Vec<_> = roots
            .map(|node| (node.id(), Affine3A::IDENTITY, 0))
            .collect();
        let (mut seen, mut copied, mut pixels) = (0, 0, 0);
        while let Some((node, above, depth)) = left.pop() {
            seen += 1;
            if seen > MOST_NODES {
                return None;
            }
            let Some(node) = nodes.get(node).filter(|_| depth < DEEPEST) else {
                continue;
            };
            let place = above * node.transform.compute_affine();
            let below = node.children.iter();
            left.extend(below.map(|child| (child.id(), place, depth + 1)));
            let mesh = (node.mesh.as_ref())
                .zip(self.parts.as_ref())
                .and_then(|(mesh, parts)| parts.get(mesh));
            for primitive in mesh.into_iter().flat_map(|mesh| &mesh.primitives) {
                let meshes = self.meshes.as_ref();
                let Some(mesh) = meshes.and_then(|meshes| meshes.get(&primitive.mesh)) else {
                    continue;
                };
                copied += count(mesh);
                if copied > MOST_TRIANGLES {
                    return None;
                }
                let material = (primitive.material.as_ref())
                    .zip(self.materials.as_ref())
                    .and_then(|(material, materials)| materials.get(material));
                let texture = material.and_then(|made| made.base_color_texture.as_ref());
                if let Some(texture) = texture
                    && !model.pictures.contains_key(&texture.id())
                {
                    // Without its picture a mesh is not drawn.
                    let Some(picture) = images.get(texture) else {
                        continue;
                    };
                    pixels += picture.data.as_ref().map_or(0, Vec::len);
                    if pixels > MOST_PIXELS {
                        return None;
                    }
                    model
                        .pictures
                        .insert(texture.id(), Arc::new(picture.clone()));
                }
                let Some(triangles) = triangles(mesh, place, None) else {
                    continue;
                };
                model.parts.push(Part {
                    triangles,
                    culled: material.map_or(Some(Face::Back), |made| made.cull_mode),
                    colour: material
                        .map_or(Vec4::ONE, |made| made.base_color.to_linear().to_vec4()),
                    texture: texture.map(Handle::id),
                    alpha: material.map_or(AlphaMode::Opaque, |made| made.alpha_mode),
                });
            }
        }
        Some(model)
    }
}

/// `pieces` in a picture, as large as it holds them, each side as bright as in the world. `None` for nothing.
fn draw(pieces: &[Piece], place: IconPlace, look: &ShadingLook) -> Option<Image> {
    let [x, y, z] = place.turn.unwrap_or(TURN).map(f32::to_radians);
    let turn = Quat::from_rotation_z(z) * Quat::from_rotation_x(x) * Quat::from_rotation_y(y);
    let corners = || {
        let triangles = pieces.iter().flat_map(|piece| &piece.triangles);
        triangles.flatten().map(|(at, _)| turn * *at)
    };
    let (low, high) = (corners().reduce(Vec3::min)?, corners().reduce(Vec3::max)?);
    let extent = (high - low).truncate().max_element();
    if !extent.is_finite() || extent <= 0.0 {
        return None;
    }
    let across = (SIDE * POINTS) as f32;
    let scale = across / extent * place.size.unwrap_or(1.0);
    let middle = (low + high) / 2.0;
    let on_canvas = |at: Vec3| {
        let seen = turn * at;
        let from_middle = (seen - middle) * scale;
        Vec3::new(
            across / 2.0 + from_middle.x,
            across / 2.0 - from_middle.y,
            seen.z,
        )
    };
    let mut canvas = Canvas::new(SIDE, SIDE);
    let view = View {
        seen: turn,
        lit: Quat::IDENTITY,
    };
    paint_all(&mut canvas, pieces, view, on_canvas, look);
    let mut drawn = image(SIDE as u32, SIDE as u32, canvas.pixels());
    drawn.sampler = ImageSampler::linear();
    Some(drawn)
}

#[cfg(test)]
mod tests;

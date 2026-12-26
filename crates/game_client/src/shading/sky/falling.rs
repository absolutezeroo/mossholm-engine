//! How what falls from the sky is drawn ([`FallingMaterial`], ADR 0081): upright strips around the
//! camera, each showing a part of a picture that goes down, and the rings of what lands. Nothing of
//! them moves but in the shader: how far the pictures went is in the frame's buffer, and [`mesh`] is
//! built again only when the strips change. Which there are is `skies::falling`'s part.

use bevy::asset::{RenderAssetUsages, embedded_asset};
use bevy::mesh::{Indices, MeshVertexBufferLayoutRef, PrimitiveTopology};
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, RenderPipelineDescriptor, SpecializedMeshPipelineError,
};
use bevy::render::storage::ShaderBuffer;
use bevy::shader::ShaderRef;

use super::objects::{FALLING, SkyObjectsBuffer, Square, array_of};
use crate::shading::frame_light::FrameLightBuffer;

const SHADER: &str = "embedded://game_client/shading/sky/falling.wesl";

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct FallingMaterial {
    #[storage(0, read_only)]
    frame_light: Handle<ShaderBuffer>,
    #[storage(1, read_only)]
    objects: Handle<ShaderBuffer>,
    /// One layer a picture.
    #[texture(2, dimension = "2d_array")]
    images: Handle<Image>,
}

impl Material for FallingMaterial {
    fn fragment_shader() -> ShaderRef {
        SHADER.into()
    }

    /// Over the land and the fluids behind it; hides nothing.
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Premultiplied
    }

    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }

    /// A strip is seen from both sides: it is turned to the camera, but not each frame.
    fn specialize(
        _: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _: &MeshVertexBufferLayoutRef,
        _: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = None;
        Ok(())
    }
}

/// The material of all that falls, made when the app renders.
#[derive(Resource, Clone, Debug)]
pub struct FallsMaterial(pub Handle<FallingMaterial>);

impl FallsMaterial {
    /// Gives it its `pictures`, in the order the sky's objects count them. A new image each time: a
    /// material keeps the texture it was made with, whatever becomes of its image.
    pub fn show(
        &self,
        pictures: &[Square],
        materials: &mut Assets<FallingMaterial>,
        images: &mut Assets<Image>,
    ) {
        if let Some(mut material) = materials.get_mut(&self.0) {
            material.images = images.add(array_of(pictures));
        }
    }
}

/// After `triangle::plugin`, which makes the buffers.
pub fn plugin(app: &mut App) {
    embedded_asset!(app, "falling.wesl");
    app.add_plugins(MaterialPlugin::<FallingMaterial>::default());
    let world = app.world_mut();
    let buffers = (
        world.get_resource::<FrameLightBuffer>().cloned(),
        world.get_resource::<SkyObjectsBuffer>().cloned(),
    );
    let (Some(frame_light), Some(objects)) = buffers else {
        return;
    };
    let images = world.resource_mut::<Assets<Image>>().add(array_of(&[]));
    let material = world
        .resource_mut::<Assets<FallingMaterial>>()
        .add(FallingMaterial {
            frame_light: frame_light.0,
            objects: objects.0,
            images,
        });
    app.insert_resource(FallsMaterial(material));
}

/// A strip in which something falls, a block wide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strip {
    /// The middle of its foot.
    pub foot: Vec3,
    pub height: f32,
    /// From its middle to a side, on X and Z.
    pub across: Vec2,
    /// How far its top is from above its foot, on X and Z.
    pub lean: Vec2,
    /// Which thing falls, by its place in `AllFalling::kinds`.
    pub kind: u8,
    /// Which part of the picture its foot shows, in pictures.
    pub picture: Vec2,
    /// How far it is from the others in the time it sways, 0 to 1.
    pub phase: f32,
}

/// A cell on which something is seen to land: the middle of its top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Landing {
    pub at: Vec3,
    pub kind: u8,
    pub phase: f32,
}

/// The mesh of `strips`, a picture being `blocks` a side, and of `landings`; `None` without any. Drawn
/// in this order: the farthest first.
#[must_use]
pub fn mesh(strips: &[Strip], landings: &[Landing], blocks: f32) -> Option<Mesh> {
    let count = strips.len() + landings.len();
    if count == 0 {
        return None;
    }
    let mut positions: Vec<[f32; 3]> = Vec::with_capacity(count * 4);
    let mut pictures: Vec<[f32; 2]> = Vec::with_capacity(count * 4);
    let mut kinds: Vec<[f32; 2]> = Vec::with_capacity(count * 4);
    for landing in landings {
        // `falling.wesl` knows a landing by its number.
        let kind = f32::from(landing.kind) + FALLING as f32;
        for (x, z) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
            let corner = landing.at + Vec3::new(x - 0.5, 0.0, z - 0.5);
            positions.push(corner.to_array());
            pictures.push([x, z]);
            kinds.push([kind, landing.phase]);
        }
    }
    for strip in strips {
        let across = Vec3::new(strip.across.x, 0.0, strip.across.y);
        let up = Vec3::new(strip.lean.x, strip.height, strip.lean.y);
        for (side, high) in [(-1.0, 0.0), (1.0, 0.0), (1.0, 1.0), (-1.0, 1.0)] {
            positions.push((strip.foot + across * side + up * high).to_array());
            let along = (side + 1.0) / 2.0 / blocks;
            let down = strip.height * high / blocks;
            pictures.push([strip.picture.x + along, strip.picture.y - down]);
            kinds.push([f32::from(strip.kind), strip.phase]);
        }
    }
    let quads = 0..count as u32;
    let indices = quads.flat_map(|quad| [0, 1, 2, 0, 2, 3].map(|corner| quad * 4 + corner));
    let mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_indices(Indices::U32(indices.collect()))
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, pictures)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, kinds);
    Some(mesh)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = include_str!("falling.wesl");

    #[test]
    fn a_strip_shows_as_much_of_the_picture_as_it_is_high() {
        let strip = Strip {
            foot: Vec3::new(1.0, 2.0, 3.0),
            height: 8.0,
            across: Vec2::new(0.5, 0.0),
            lean: Vec2::new(0.0, 1.0),
            kind: 3,
            picture: Vec2::new(0.25, 0.5),
            phase: 0.75,
        };
        let landing = Landing {
            at: Vec3::ZERO,
            kind: 3,
            phase: 0.5,
        };
        let mesh = mesh(&[strip], &[landing], 4.0).unwrap();
        assert_eq!(mesh.count_vertices(), 8);
        let positions = mesh.attribute(Mesh::ATTRIBUTE_POSITION).unwrap();
        let positions = positions.as_float3().unwrap();
        assert_eq!(
            positions[4..],
            [
                [0.5, 2.0, 3.0],
                [1.5, 2.0, 3.0],
                [1.5, 10.0, 4.0],
                [0.5, 10.0, 4.0],
            ]
        );
        let of = |attribute| match mesh.attribute(attribute) {
            Some(bevy::mesh::VertexAttributeValues::Float32x2(values)) => values.clone(),
            other => panic!("{other:?}"),
        };
        // A block of the four across, two pictures high.
        let pictures = of(Mesh::ATTRIBUTE_UV_0);
        assert_eq!(
            pictures[4..],
            [[0.25, 0.5], [0.5, 0.5], [0.5, -1.5], [0.25, -1.5]]
        );
        let kinds = of(Mesh::ATTRIBUTE_UV_1);
        assert_eq!((kinds[0], kinds[4]), ([11.0, 0.5], [3.0, 0.75]));
        assert!(super::mesh(&[], &[], 4.0).is_none());
    }

    #[test]
    fn the_shader_counts_as_many_kinds() {
        assert!(SOURCE.contains(&format!("const FALLING: u32 = {FALLING}u;")));
    }
}

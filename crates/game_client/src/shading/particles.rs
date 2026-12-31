//! How particles are drawn (ADR 0083): one mesh of [`MAX_DRAWN`] squares that never changes, whose
//! vertex shader finds each particle in a buffer written in place every frame. Two materials share the
//! buffer: those with holes at most, which hide what is behind them, then those seen through, sorted by
//! `particles::pool`. Being one thing to draw, the second is over every fluid it is in front of or not.

use bevy::asset::{AssetEventSystems, RenderAssetUsages, embedded_asset};
use bevy::camera::visibility::NoFrustumCulling;
use bevy::mesh::{Indices, MeshVertexBufferLayoutRef, PrimitiveTopology};
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, RenderPipelineDescriptor, SpecializedMeshPipelineError,
};
use bevy::render::storage::ShaderBuffer;
use bevy::shader::ShaderRef;
use game_content::particles::Facing;

use super::ShadingLook;
use super::frame_light::{FrameLightBuffer, frame_light_buffer};
use super::sky::objects::{Square, array_of};
use crate::block_textures::{BlockArray, UploadsBlocks};

const SHADER: &str = "embedded://game_client/shading/particles.wesl";

/// The particles the buffer holds: `particles::pool` never has more.
pub const MAX_DRAWN: usize = 4096;
/// What the buffer holds before the particles, and of each, in `u32`: `Particles` and `Particle` in
/// `particles.wesl`.
const HEADER: usize = 4;
const WORDS: usize = 12;

/// A square of a texture.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) struct Piece {
    /// The image of the array.
    pub layer: u16,
    /// Its first pixel, and how many a side it has.
    pub x: u8,
    pub y: u8,
    pub side: u8,
    /// Its alpha is not a hole.
    pub whole: bool,
}

/// A particle as it is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sprite {
    pub at: Vec3,
    pub size: f32,
    /// For [`Facing::Along`]: the way it is long, as long as it is stretched.
    pub axis: Vec3,
    /// In radians.
    pub turn: f32,
    /// Linear.
    pub color: Vec3,
    /// 0 to 1.
    pub opacity: f32,
    /// As `character::light::pack_light` has it.
    pub light: u32,
    /// The light it has of its own, 0 to 1.
    pub glow: f32,
    /// What it shows: of a block's texture when `true`, of a picture else.
    pub piece: Option<(bool, Piece)>,
    pub facing: Facing,
    /// Added to what is behind it.
    pub adds: bool,
}

/// What is drawn this frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    pub cut: Vec<Sprite>,
    /// The farthest first.
    pub blended: Vec<Sprite>,
}

/// `share` in 8 bits.
fn byte(share: f32) -> u32 {
    // A float past the range, or no number, saturates.
    u32::from((share * 255.0).round() as u8)
}

impl Sprite {
    fn words(&self) -> [u32; WORDS] {
        let [red, green, blue, _] = Color::linear_rgb(self.color.x, self.color.y, self.color.z)
            .to_srgba()
            .to_f32_array();
        let (source, piece) = match self.piece {
            None => (0, Piece::default()),
            Some((true, piece)) => (1, piece),
            Some((false, piece)) => (2, piece),
        };
        let facing = match self.facing {
            Facing::Camera => 0,
            Facing::Upright => 1,
            Facing::Flat => 2,
            Facing::Along => 3,
        };
        [
            self.at.x.to_bits(),
            self.at.y.to_bits(),
            self.at.z.to_bits(),
            self.size.to_bits(),
            self.axis.x.to_bits(),
            self.axis.y.to_bits(),
            self.axis.z.to_bits(),
            self.turn.to_bits(),
            byte(red) | byte(green) << 8 | byte(blue) << 16 | byte(self.opacity) << 24,
            (self.light & 0xffff) | byte(self.glow) << 16,
            u32::from(piece.layer)
                | source << 16
                | facing << 18
                | u32::from(self.adds) << 20
                | u32::from(piece.whole) << 21,
            u32::from(piece.x) | u32::from(piece.y) << 8 | u32::from(piece.side) << 16,
        ]
    }
}

impl Shown {
    pub fn is_empty(&self) -> bool {
        self.cut.is_empty() && self.blended.is_empty()
    }

    /// Writes the buffer: the counts, then the cut ones and the others. What is past the counts stays.
    fn write(&self, into: &mut [u32]) {
        let Some((header, rest)) = into.split_at_mut_checked(HEADER) else {
            return;
        };
        let room = rest.len() / WORDS;
        let cut = self.cut.len().min(room);
        let blended = self.blended.len().min(room - cut);
        // Too many to hold: the nearest are kept.
        let first = self.blended.len() - blended;
        header.copy_from_slice(&[cut as u32, blended as u32, 0, 0]);
        let sprites = self
            .cut
            .iter()
            .take(cut)
            .chain(self.blended.iter().skip(first));
        for (slot, sprite) in rest.as_chunks_mut::<WORDS>().0.iter_mut().zip(sprites) {
            slot.copy_from_slice(&sprite.words());
        }
    }
}

/// The images particles show, each picture's side by side; its layers are in the same order.
#[derive(Resource, Default, Debug)]
pub struct ParticlePictures(pub Vec<Square>);

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct ParticleMaterial {
    #[storage(0, read_only, visibility(vertex))]
    particles: Handle<ShaderBuffer>,
    /// The blocks' textures.
    #[texture(1, dimension = "2d_array")]
    blocks: Handle<Image>,
    #[texture(2, dimension = "2d_array")]
    pictures: Handle<Image>,
    /// 1: draws those seen through, not the others.
    #[uniform(3)]
    blended: u32,
    /// At `shading::lighting::SHADING_LOOK_BINDING`, written by `shading::lighting::sync_materials`.
    #[uniform(110)]
    pub shading: ShadingLook,
    #[storage(111, read_only, visibility(fragment))]
    frame_light: Handle<ShaderBuffer>,
}

impl Material for ParticleMaterial {
    fn vertex_shader() -> ShaderRef {
        SHADER.into()
    }

    fn fragment_shader() -> ShaderRef {
        SHADER.into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        if self.blended == 0 {
            AlphaMode::Mask(0.5)
        } else {
            AlphaMode::Premultiplied
        }
    }

    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }

    /// Seen from both sides: what lies flat is seen from under a clear floor.
    fn specialize(
        _: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        _: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        let corners = [Mesh::ATTRIBUTE_POSITION.at_shader_location(0)];
        descriptor.vertex.buffers = vec![layout.0.get_layout(&corners)?];
        descriptor.primitive.cull_mode = None;
        Ok(())
    }
}

/// What draws them, made when the app renders: the buffer, and the materials.
#[derive(Resource, Clone, Debug)]
pub struct ParticleDrawing {
    buffer: Handle<ShaderBuffer>,
    /// Those that are cut, then those seen through.
    pub materials: [Handle<ParticleMaterial>; 2],
}

/// One of the two things drawn: the number of its material.
#[derive(Component, Clone, Copy, Debug)]
pub struct Drawn(usize);

/// What is drawn this frame: `particles` writes it.
#[derive(Resource, Default, Debug)]
pub struct ShownParticles(pub Shown);

/// What gives the card the particles of this frame, and moves the squares they are drawn on.
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct ShowsParticles;

/// `count` squares: a corner is its two sides, -1 or 1, and the number of its square.
fn squares(count: usize) -> Mesh {
    let corners = (0..count).flat_map(|square| {
        [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y)| [x, y, square as f32])
    });
    let indices =
        (0..count as u32).flat_map(|square| [0, 1, 2, 0, 2, 3].map(|corner| square * 4 + corner));
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_indices(Indices::U32(indices.collect()))
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, corners.collect::<Vec<_>>())
}

/// After `frame_light::plugin`, which makes the buffer of the light.
pub fn plugin(app: &mut App) {
    embedded_asset!(app, "particles.wesl");
    app.add_plugins(MaterialPlugin::<ParticleMaterial>::default())
        .init_resource::<ParticlePictures>()
        .init_resource::<ShownParticles>()
        .add_systems(Startup, make.after(UploadsBlocks))
        .add_systems(
            PostUpdate,
            (show_pictures, draw)
                .chain()
                .in_set(ShowsParticles)
                .before(TransformSystems::Propagate)
                // Uploaded this frame.
                .before(AssetEventSystems)
                // Seen or not this frame.
                .before(bevy::camera::visibility::VisibilitySystems::VisibilityPropagate),
        );
}

fn make(
    mut commands: Commands<'_, '_>,
    blocks: Option<Res<'_, BlockArray>>,
    frame_light: Option<Res<'_, FrameLightBuffer>>,
    buffers: Option<ResMut<'_, Assets<ShaderBuffer>>>,
    mut images: ResMut<'_, Assets<Image>>,
    mut meshes: ResMut<'_, Assets<Mesh>>,
    mut materials: ResMut<'_, Assets<ParticleMaterial>>,
) {
    let (Some(blocks), Some(mut buffers)) = (blocks, buffers) else {
        error!("no block textures or no buffers: no particle can be drawn");
        return;
    };
    let empty = vec![0_u32; HEADER + MAX_DRAWN * WORDS];
    let buffer = buffers.add(ShaderBuffer::from(empty));
    let pictures = images.add(array_of(&[]));
    let materials = [0, 1].map(|blended| {
        materials.add(ParticleMaterial {
            particles: buffer.clone(),
            blocks: blocks.0.clone(),
            pictures: pictures.clone(),
            blended,
            shading: ShadingLook::default(),
            frame_light: frame_light_buffer(frame_light.as_deref()),
        })
    });
    let mesh = meshes.add(squares(MAX_DRAWN));
    for (number, material) in materials.iter().enumerate() {
        commands.spawn((
            Name::new("particles"),
            Drawn(number),
            Mesh3d(mesh.clone()),
            MeshMaterial3d(material.clone()),
            // Its corners are not where it is drawn.
            NoFrustumCulling,
            Transform::default(),
            Visibility::Hidden,
        ));
    }
    commands.insert_resource(ParticleDrawing { buffer, materials });
}

/// Gives the materials the pictures when they are read. A new image each time: a material keeps the
/// texture it was made with, whatever becomes of its image.
fn show_pictures(
    pictures: Res<'_, ParticlePictures>,
    drawing: Option<Res<'_, ParticleDrawing>>,
    mut images: ResMut<'_, Assets<Image>>,
    mut materials: ResMut<'_, Assets<ParticleMaterial>>,
) {
    let Some(drawing) = drawing else {
        return;
    };
    if !pictures.is_changed() && !drawing.is_added() {
        return;
    }
    let array = images.add(array_of(&pictures.0));
    for handle in &drawing.materials {
        if let Some(mut material) = materials.get_mut(handle) {
            material.pictures = array.clone();
        }
    }
}

/// Writes the buffer, and hides what draws nothing.
pub(crate) fn draw(
    shown: Res<'_, ShownParticles>,
    drawing: Option<Res<'_, ParticleDrawing>>,
    buffers: Option<ResMut<'_, Assets<ShaderBuffer>>>,
    mut drawn: Query<'_, '_, (&Drawn, &mut Visibility, &mut Transform)>,
    cameras: Query<'_, '_, &Transform, (With<Camera3d>, Without<Drawn>)>,
) {
    let (Some(drawing), Some(mut buffers)) = (drawing, buffers) else {
        return;
    };
    let shown = &shown.0;
    let eye = cameras.iter().next().map(|camera| camera.translation);
    for (&Drawn(number), mut visibility, mut place) in &mut drawn {
        let empty = [&shown.cut, &shown.blended]
            .get(number)
            .is_none_or(|sprites| sprites.is_empty());
        let wanted = if empty {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        };
        visibility.set_if_neq(wanted);
        // What is seen through is drawn from the farthest: at the camera, it comes last.
        if let Some(eye) = eye.filter(|_| !empty) {
            place.translation = eye;
        }
    }
    if !shown.is_empty()
        && let Some(mut buffer) = buffers.get_mut(&drawing.buffer)
        && let Some(words) = buffer.cast_slice_mut::<u32>()
    {
        shown.write(words);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shading::shader_struct_fields;

    const SOURCE: &str = include_str!("particles.wesl");

    fn sprite(x: f32) -> Sprite {
        Sprite {
            at: Vec3::new(x, 2.0, 3.0),
            size: 0.5,
            axis: Vec3::Y,
            turn: 0.0,
            color: Vec3::ONE,
            opacity: 0.5,
            light: 0xabcd,
            glow: 1.0,
            piece: None,
            facing: Facing::Along,
            adds: true,
        }
    }

    #[test]
    fn a_particle_is_packed_as_the_shader_reads_it() {
        assert_eq!(
            shader_struct_fields(SOURCE, "Particle"),
            [
                "place: vec4<f32>,",
                "axis: vec4<f32>,",
                "packed: vec4<u32>,"
            ]
        );
        let piece = Piece {
            layer: 300,
            x: 4,
            y: 5,
            side: 6,
            whole: true,
        };
        let packed = Sprite {
            piece: Some((true, piece)),
            ..sprite(1.0)
        };
        let words = packed.words();
        assert_eq!(f32::from_bits(words[0]), 1.0);
        assert_eq!(f32::from_bits(words[3]), 0.5);
        assert_eq!(words[8], 0x80ff_ffff);
        assert_eq!(words[9], 0x00ff_abcd);
        assert_eq!(words[10], 300 | 1 << 16 | 3 << 18 | 1 << 20 | 1 << 21);
        assert_eq!(words[11], 0x0006_0504);
    }

    #[test]
    fn a_colour_past_the_range_stays_in_its_bytes() {
        let bright = Sprite {
            color: Vec3::new(9.0, -1.0, f32::NAN),
            opacity: 7.0,
            ..sprite(0.0)
        };
        let [red, green, _, alpha] = bright.words()[8].to_le_bytes();
        assert_eq!((red, green, alpha), (255, 0, 255));
    }

    #[test]
    fn the_nearest_are_kept_when_they_are_too_many() {
        let mut buffer = vec![0; HEADER + 3 * WORDS];
        let shown = Shown {
            cut: vec![sprite(1.0)],
            blended: vec![sprite(2.0), sprite(3.0), sprite(4.0)],
        };
        shown.write(&mut buffer);
        assert_eq!(buffer[..2], [1, 2]);
        let places: Vec<f32> = buffer[HEADER..]
            .as_chunks::<WORDS>()
            .0
            .iter()
            .map(|words| f32::from_bits(words[0]))
            .collect();
        assert_eq!(places, [1.0, 3.0, 4.0]);
    }
}

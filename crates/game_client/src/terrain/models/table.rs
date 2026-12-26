//! The table the terrain's vertex shader puts the models in place with (ADR 0076): every corner of
//! every different quad ([`CORNERS_BINDING`]). It never changes size (a new size makes Bevy build
//! every bind group again).

use bevy::asset::AssetEventSystems;
use bevy::prelude::*;
use bevy::render::storage::ShaderBuffer;
use game_voxel::appearance::{MAX_MODEL_QUADS, ModelLooks};

use crate::terrain::chunks::Appearances;

/// The binding of `TerrainExtension::model_corners`, mirrored by `terrain.wesl` (checked by a
/// test).
#[cfg(test)]
pub const CORNERS_BINDING: u32 = 117;

/// Entries of the table.
pub const CORNER_ENTRIES: usize = 4 * MAX_MODEL_QUADS;

/// A corner: where it is in its cell, the point of its image and its quad's normal, two numbers of
/// 16 bits a word (`x y`, `z u`, `v nx`, `ny nz`, the first in the low bits).
pub type Entry = [u32; 4];

/// The table on its way to the GPU: the windowed client only.
#[derive(Resource, Debug)]
pub struct ModelCorners(pub Handle<ShaderBuffer>);

impl ModelCorners {
    pub fn new(buffers: &mut Assets<ShaderBuffer>) -> Self {
        let mut buffer = ShaderBuffer::from(vec![[0_u32; 4]; CORNER_ENTRIES]);
        buffer.label = "model corners".into();
        Self(buffers.add(buffer))
    }
}

pub fn view_plugin(app: &mut App) {
    let corners = app
        .world_mut()
        .get_resource_mut::<Assets<ShaderBuffer>>()
        .map(|mut buffers| ModelCorners::new(&mut buffers));
    if let Some(corners) = corners {
        app.insert_resource(corners);
    }
    app.add_systems(
        PostUpdate,
        // Uploaded this frame.
        follow_models
            .before(AssetEventSystems)
            .run_if(resource_exists::<ModelCorners>)
            .run_if(resource_exists_and_changed::<Appearances>),
    );
}

/// Writes the table when the looks change (a new server's registry), in place.
pub(crate) fn follow_models(
    appearances: Res<'_, Appearances>,
    corners: Res<'_, ModelCorners>,
    mut buffers: ResMut<'_, Assets<ShaderBuffer>>,
) {
    if let Some(mut buffer) = buffers.get_mut(&corners.0)
        && let Some(entries) = buffer.cast_slice_mut::<Entry>()
    {
        // The rest is named by no mesh made with these looks.
        for (entry, corner) in entries.iter_mut().zip(entries_of(appearances.0.models())) {
            *entry = corner;
        }
    }
}

/// The corners of every quad of `looks`, by number: those of quad `n` from `4 n`.
fn entries_of(looks: &ModelLooks) -> impl Iterator<Item = Entry> {
    let word = |low: i16, high: i16| {
        u32::from(low.cast_unsigned()) | u32::from(high.cast_unsigned()) << 16
    };
    looks.quads().iter().flat_map(move |quad| {
        let [nx, ny, nz] = quad.normal;
        quad.corners.map(|corner| {
            let ([x, y, z], [u, v]) = (corner.at, corner.uv);
            [word(x, y), word(z, u), word(v, nx), word(ny, nz)]
        })
    })
}

#[cfg(test)]
mod tests {
    use game_voxel::appearance::{
        FaceTexture, MODEL_NORMAL_UNITS, MODEL_UNITS, ModelCorner, ModelFace, ModelQuad, ModelState,
    };
    use game_voxel::registry::LinkSet;

    use super::*;

    #[test]
    fn each_corner_is_written_where_its_vertices_name_it() {
        let quad = |away: i16| ModelQuad {
            corners: [0_i16, 1, 2, 3].map(|n| ModelCorner {
                at: [-128 + n, 384 - n, away],
                uv: [n, 256 - n],
            }),
            normal: [-MODEL_NORMAL_UNITS, 0, 7],
        };
        let face = |away| ModelFace {
            quad: quad(away),
            texture: FaceTexture::default(),
            both_sides: false,
            linked: LinkSet::EVERY,
        };
        let looks = ModelLooks::new(vec![
            None,
            Some(ModelState {
                faces: vec![face(-1), face(5)],
                alone: true,
                until: None,
            }),
        ]);
        let entries: Vec<Entry> = entries_of(&looks).collect();
        assert_eq!(entries.len(), 8);
        // As the shader reads them.
        let halves = |word: u32| [word as u16, (word >> 16) as u16].map(u16::cast_signed);
        let read = entries[4 + 2].map(halves).concat();
        assert_eq!(read, [-126, 382, 5, 2, 254, -MODEL_NORMAL_UNITS, 0, 7]);
    }

    #[test]
    fn the_shader_reads_the_table_as_it_is_written() {
        let shader = include_str!("../terrain.wesl").replace("\r\n", "\n");
        for part in [
            format!(
                "@binding({CORNERS_BINDING})\nvar<storage, read> model_corners: array<vec4<u32>>;"
            ),
            format!("const MODEL_UNITS: f32 = {MODEL_UNITS}.0;"),
            format!("const MODEL_NORMAL_UNITS: f32 = {MODEL_NORMAL_UNITS}.0;"),
        ] {
            assert!(shader.contains(&part), "terrain.wesl lost `{part}`");
        }
    }
}

//! The meshes of a model drawn on the CPU, for a picture of it in the interface: the player's character
//! ([`super::portrait`]), an item that has a model ([`super::held`]). What each is and where it stands is the
//! caller's to say ([`Piece`]); how it is seen, [`View`]'s.

use std::sync::Arc;

use bevy::math::Affine3A;
use bevy::mesh::{MeshVertexAttribute, PrimitiveTopology, VertexAttributeValues};
use bevy::prelude::*;
use bevy::render::render_resource::Face;

use super::raster::{Canvas, brightness};
use super::skin::{LookRow, SkinData};
use crate::shading::ShadingLook;

/// Corners three by three: where each is, and where it reads its texture.
pub(super) type Triangles = Vec<[(Vec3, Vec2); 3]>;

/// How many triangles `mesh` has, before any is copied.
pub(super) fn count(mesh: &Mesh) -> usize {
    let corners = match mesh.try_indices_option().ok().flatten() {
        Some(indices) => indices.len(),
        None => (mesh.try_attribute_option(Mesh::ATTRIBUTE_POSITION).ok())
            .flatten()
            .map_or(0, VertexAttributeValues::len),
    };
    corners / 3
}

/// The triangles of `mesh`, moved by `place`, or by the `joints` each of its corners follows.
pub(super) fn triangles(
    mesh: &Mesh,
    place: Affine3A,
    joints: Option<&[Affine3A]>,
) -> Option<Triangles> {
    if mesh.primitive_topology() != PrimitiveTopology::TriangleList {
        return None;
    }
    // An error for what only the card holds now.
    let read = |attribute: MeshVertexAttribute| mesh.try_attribute_option(attribute).ok().flatten();
    let positions = read(Mesh::ATTRIBUTE_POSITION)?.as_float3()?;
    let VertexAttributeValues::Float32x2(uvs) = read(Mesh::ATTRIBUTE_UV_0)? else {
        return None;
    };
    let follows = match joints {
        None => None,
        Some(joints) => {
            let VertexAttributeValues::Uint16x4(bones) = read(Mesh::ATTRIBUTE_JOINT_INDEX)? else {
                return None;
            };
            let VertexAttributeValues::Float32x4(weights) = read(Mesh::ATTRIBUTE_JOINT_WEIGHT)?
            else {
                return None;
            };
            Some((joints, bones, weights))
        }
    };
    let corner = |vertex: usize| -> Option<(Vec3, Vec2)> {
        let at = Vec3::from(*positions.get(vertex)?);
        let uv = Vec2::from(*uvs.get(vertex)?);
        let Some((joints, bones, weights)) = follows else {
            return Some((place.transform_point3(at), uv));
        };
        let followed = bones.get(vertex)?.iter().zip(weights.get(vertex)?);
        let moved = followed.filter_map(|(&bone, &weight)| {
            Some(joints.get(usize::from(bone))?.transform_point3(at) * weight)
        });
        Some((moved.sum(), uv))
    };
    let order: Vec<usize> = match mesh.try_indices_option().ok()? {
        Some(indices) => indices.iter().collect(),
        None => (0..positions.len()).collect(),
    };
    let faces = order.as_chunks::<3>().0.iter();
    faces
        .map(|&[a, b, c]| Some([corner(a)?, corner(b)?, corner(c)?]))
        .collect()
}

/// A look laid flat: its layers and its ramps are read once for each texel, not for each point drawn.
pub(super) struct Skin {
    /// In texels.
    layout: (u32, u32),
    /// Row by row, in linear light; `None` where nothing covers it.
    texels: Vec<Option<Vec4>>,
}

impl Skin {
    /// `row`, a look of the body shape that `data` is of.
    pub(super) fn of(data: &SkinData, row: &LookRow) -> Self {
        let (width, height) = data.layout;
        let places = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
        let texels = places.map(|(x, y)| {
            let [r, g, b] = data.texel(row, x, y)?;
            Some(LinearRgba::from(Srgba::rgb_u8(r, g, b)).to_vec4())
        });
        Self {
            layout: (width.into(), height.into()),
            texels: texels.collect(),
        }
    }
}

/// What gives the colours of a mesh.
pub(super) enum Paint {
    Skin(Arc<Skin>),
    Texture {
        /// In linear light, its opacity last.
        colour: Vec4,
        texture: Option<Arc<Image>>,
        alpha: AlphaMode,
    },
}

impl Paint {
    /// What is there at `uv`, in linear light and its opacity; `None` where it is cut out.
    fn at(&self, uv: Vec2) -> Option<Vec4> {
        // The float casts stop at 0.
        let texel = |share: f32, side: u32| ((share * side as f32) as u32).min(side - 1);
        match self {
            Self::Skin(skin) => {
                let (width, height) = skin.layout;
                let place = texel(uv.y, height) * width + texel(uv.x, width);
                *skin.texels.get(place as usize)?
            }
            Self::Texture {
                colour,
                texture,
                alpha,
            } => {
                let read = match texture {
                    Some(texture) => {
                        let (x, y) = (uv.x.rem_euclid(1.0), uv.y.rem_euclid(1.0));
                        let (width, height) = (texture.width(), texture.height());
                        let read = texture.get_color_at(texel(x, width), texel(y, height));
                        read.ok()?.to_linear().to_vec4()
                    }
                    None => Vec4::ONE,
                };
                let there = read * *colour;
                match alpha {
                    AlphaMode::Opaque => Some(there.truncate().extend(1.0)),
                    AlphaMode::Mask(least) => {
                        (there.w >= *least).then(|| there.truncate().extend(1.0))
                    }
                    _ => (there.w > 0.0).then_some(there),
                }
            }
        }
    }

    /// Whether what is behind it may show through.
    fn is_clear(&self) -> bool {
        let Self::Texture { alpha, .. } = self else {
            return false;
        };
        !matches!(alpha, AlphaMode::Opaque | AlphaMode::Mask(_))
    }
}

/// A mesh of a model, in its place in it.
pub(super) struct Piece {
    pub(super) triangles: Triangles,
    /// Which side of its faces is not drawn.
    pub(super) culled: Option<Face>,
    pub(super) paint: Paint,
}

/// How a model is turned for the one who looks, along -Z.
#[derive(Clone, Copy)]
pub(super) struct View {
    pub(super) seen: Quat,
    /// The same, for the light: its top is the brightest once turned so.
    pub(super) lit: Quat,
}

/// Draws `pieces`, what is seen through last, each corner where `on_canvas` puts it.
pub(super) fn paint_all(
    canvas: &mut Canvas,
    pieces: &[Piece],
    view: View,
    on_canvas: impl Fn(Vec3) -> Vec3,
    look: &ShadingLook,
) {
    let (clear, whole): (Vec<_>, Vec<_>) = pieces.iter().partition(|piece| piece.paint.is_clear());
    for piece in whole.into_iter().chain(clear) {
        for corners in &piece.triangles {
            let [a, b, c] = corners.map(|(at, _)| at);
            let normal = (b - a).cross(c - a).normalize_or_zero();
            let towards = (view.seen * normal).z;
            let is_drawn = match piece.culled {
                Some(Face::Back) => towards > 0.0,
                Some(Face::Front) => towards < 0.0,
                None => true,
            };
            if !is_drawn {
                continue;
            }
            let normal = view.lit * normal;
            let light = brightness(if towards < 0.0 { -normal } else { normal }, look);
            let corners = corners.map(|(at, uv)| (on_canvas(at), uv));
            canvas.triangle(corners, true, |uv| {
                let there = piece.paint.at(uv)?;
                let lit = (there.truncate() * light).min(Vec3::ONE);
                Some(lit.extend(there.w))
            });
        }
    }
}

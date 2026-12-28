//! This client's player drawn in a screen, where its look says (`Figure`): its body, its colours and the
//! parts it wears, standing. On the CPU ([`super::raster`]), like the picture of a block: a second camera
//! would be taken for the player's, and would cost the card a pass.
//!
//! It is drawn when what it shows changes, never at each frame: another look, another way it is turned,
//! another size. The picture goes with its node, and as soon as its node is not shown.
//!
//! What it is drawn from is the player's model in the world, whose meshes and colours are held here too;
//! never the pose of that model ([`Standing`]), nor what is hidden of it for its own player's eyes.

use std::f32::consts::PI;

use bevy::ecs::system::SystemParam;
use bevy::image::ImageSampler;
use bevy::math::Affine3A;
use bevy::mesh::skinning::{SkinnedMesh, SkinnedMeshInverseBindposes};
use bevy::mesh::{MeshVertexAttribute, PrimitiveTopology, VertexAttributeValues};
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use bevy::render::render_resource::Face;

use super::animation::{Clips, PlaysOn, Standing};
use super::assets::CharacterKit;
use super::held::shape::image;
use super::looks::LookSlot;
use super::material::CharacterMaterial;
use super::parts::{Overlays, PartsOn, Worn};
use super::raster::{Canvas, POINTS, brightness};
use super::skin::{LookRow, SkinData};
use super::skin_material::{SkinLooks, SkinMaterial};
use super::spawn::{CharacterBones, CharacterModel};
use crate::player::control::LocalPlayer;
use crate::screens::Figure;
use crate::shading::{ShadingLook, ShadingSettings};

/// The longest side of a picture, in pixels: a larger place shows it larger.
const LONGEST: f32 = 320.0;
/// How far from above it is seen, in radians.
const FROM_ABOVE: f32 = 8.0 * PI / 180.0;

/// On a [`Figure`] that is drawn: what its picture shows.
#[derive(Component, Clone, PartialEq, Debug)]
struct Painted {
    meshes: Vec<Entity>,
    look: LookSlot,
    turn: f32,
    size: UVec2,
    shading: ShadingLook,
}

pub(super) fn plugin(app: &mut App) {
    app.add_systems(
        Update,
        paint
            .run_if(resource_exists::<CharacterKit>)
            .run_if(resource_exists::<SkinLooks>)
            .in_set(crate::schedule::ClientSet::Ui),
    );
}

/// A mesh and what it is drawn with.
type Drawn<'a> = (
    &'a Mesh3d,
    Option<&'a SkinnedMesh>,
    Option<&'a MeshMaterial3d<SkinMaterial>>,
    Option<&'a MeshMaterial3d<CharacterMaterial>>,
);

/// The models in the world, and what they are made of.
#[derive(SystemParam)]
struct Models<'w, 's> {
    children: Query<'w, 's, &'static Children>,
    parents: Query<'w, 's, &'static ChildOf>,
    places: Query<'w, 's, &'static Transform>,
    drawn: Query<'w, 's, Drawn<'static>>,
    meshes: Res<'w, Assets<Mesh>>,
    bind_poses: Res<'w, Assets<SkinnedMeshInverseBindposes>>,
    skins: Res<'w, Assets<SkinMaterial>>,
    lit: Res<'w, Assets<CharacterMaterial>>,
}

/// The models of the players, for the one of this client's.
type Own<'a> = (
    Entity,
    &'a ChildOf,
    &'a CharacterBones,
    &'a Overlays,
    &'a PartsOn,
    Option<&'a PlaysOn>,
);

fn paint(
    mut commands: Commands<'_, '_>,
    figures: Query<'_, '_, (Entity, &Figure, &ComputedNode, Option<&Painted>)>,
    players: Query<'_, '_, (&LookSlot, &Worn), With<LocalPlayer>>,
    owned: Query<'_, '_, Own<'_>, With<CharacterModel>>,
    models: Models<'_, '_>,
    (kit, looks, shading): (
        Res<'_, CharacterKit>,
        Res<'_, SkinLooks>,
        Res<'_, ShadingSettings>,
    ),
    mut images: ResMut<'_, Assets<Image>>,
) {
    for (node, figure, computed, painted) in &figures {
        let own = owned.iter().find_map(|own| {
            let (look, worn) = players.get(own.1.parent()).ok()?;
            Some((own, look, worn))
        });
        let (Some((own, look, worn)), Some(size)) = (own, size_of(computed.size())) else {
            if painted.is_some() {
                commands.entity(node).try_remove::<(ImageNode, Painted)>();
            }
            continue;
        };
        let (model, _, bones, overlays, parts, plays) = own;
        let now = Painted {
            meshes: models.shown(model, overlays, parts, worn),
            look: *look,
            turn: figure.turn,
            size,
            shading: ShadingLook::new(&shading),
        };
        if painted == Some(&now) {
            continue;
        }
        let skin = (looks.bodies.get(&worn.shape))
            .zip(looks.table.rows().get(usize::from(look.0)))
            .map(|(data, row)| Skin { data, row });
        let clips = plays.map(|own| own.0.as_ref()).or(kit.clips.as_ref());
        let held = Held::new(model, bones, clips);
        let pixels = {
            let pieces: Vec<Piece<'_>> = (now.meshes.iter())
                .filter_map(|&mesh| models.piece(mesh, &held, skin, &images))
                .collect();
            draw(&pieces, now.turn, size, &now.shading)
        };
        let mut picture = image(size.x, size.y, pixels);
        picture.sampler = ImageSampler::linear();
        // The picture before goes with the last that names it. The node may go in this frame.
        let picture = ImageNode::new(images.add(picture));
        commands.entity(node).try_insert((picture, now));
    }
}

/// The pixels of the picture of a node of `size`, those of the window; `None` for one not shown.
fn size_of(size: Vec2) -> Option<UVec2> {
    if size.min_element() < 1.0 {
        return None;
    }
    let share = (LONGEST / size.max_element()).min(1.0);
    Some((size * share).round().as_uvec2().max(UVec2::ONE))
}

/// Where the nodes of a model are when it stands.
struct Held<'a> {
    model: Entity,
    bones: HashMap<Entity, &'a str>,
    standing: Option<Standing<'a>>,
}

impl<'a> Held<'a> {
    fn new(model: Entity, bones: &'a CharacterBones, clips: Option<&'a Clips>) -> Self {
        Self {
            model,
            bones: (bones.0.iter())
                .map(|(name, &bone)| (bone, name.as_str()))
                .collect(),
            standing: clips.map(Standing::of),
        }
    }

    fn bone(&self, node: Entity) -> Option<Affine3A> {
        self.standing.as_ref()?.place(self.bones.get(&node)?)
    }
}

impl Models<'_, '_> {
    /// The meshes to draw of `model`: those of its body but the overlays that its look hides, then those of
    /// the parts it wears. What it holds is neither.
    fn shown(
        &self,
        model: Entity,
        overlays: &Overlays,
        parts: &PartsOn,
        worn: &Worn,
    ) -> Vec<Entity> {
        let hidden: Vec<Entity> = (overlays.0.iter())
            .filter(|(name, _)| worn.overlays_hidden.contains(*name))
            .map(|(_, &overlay)| overlay)
            .collect();
        let is_hidden = |mesh: Entity| {
            hidden.contains(&mesh)
                || (self.parents.iter_ancestors(mesh)).any(|above| hidden.contains(&above))
        };
        let of_body = |&mesh: &Entity| {
            let skin = self.drawn.get(mesh).is_ok_and(|drawn| drawn.2.is_some());
            skin && !is_hidden(mesh)
        };
        let of_part = |mesh: &Entity| (self.drawn.get(*mesh)).is_ok_and(|drawn| drawn.3.is_some());
        let body = self.children.iter_descendants(model).filter(of_body);
        let worn = (parts.entities())
            .flat_map(|part| self.children.iter_descendants(part))
            .filter(of_part);
        body.chain(worn).collect()
    }

    /// Where `node` is in the model when it stands.
    fn place(&self, node: Entity, held: &Held<'_>) -> Affine3A {
        if node == held.model {
            return Affine3A::IDENTITY;
        }
        if let Some(place) = held.bone(node) {
            return place;
        }
        let own = (self.places.get(node)).map_or(Affine3A::IDENTITY, Transform::compute_affine);
        match self.parents.get(node) {
            Ok(parent) => self.place(parent.parent(), held) * own,
            Err(_) => own,
        }
    }

    /// The mesh of `entity` in its place, with its colours. `None` for one this side does not hold.
    fn piece<'a>(
        &'a self,
        entity: Entity,
        held: &Held<'_>,
        skin: Option<Skin<'a>>,
        images: &'a Assets<Image>,
    ) -> Option<Piece<'a>> {
        let (mesh, skinned, body, part) = self.drawn.get(entity).ok()?;
        let (base, paint) = match (body, part) {
            (Some(body), _) => (&self.skins.get(&body.0)?.base, Paint::Skin(skin?)),
            (None, Some(part)) => {
                let base = &self.lit.get(&part.0)?.base;
                let texture = match &base.base_color_texture {
                    Some(texture) => Some(images.get(texture)?),
                    None => None,
                };
                let paint = Paint::Texture {
                    colour: base.base_color.to_linear().to_vec4(),
                    texture,
                    alpha: base.alpha_mode,
                };
                (base, paint)
            }
            (None, None) => return None,
        };
        let mesh = self.meshes.get(&mesh.0)?;
        let joints: Option<Vec<Affine3A>> = match skinned {
            None => None,
            Some(skinned) => {
                let binds = self.bind_poses.get(&skinned.inverse_bindposes)?;
                let joints = skinned.joints.iter().zip(binds.iter());
                Some(
                    joints
                        .map(|(&joint, bind)| self.place(joint, held) * Affine3A::from_mat4(*bind))
                        .collect(),
                )
            }
        };
        let place = self.place(entity, held);
        let triangles = triangles(mesh, place, joints.as_deref())?;
        Some(Piece {
            triangles,
            culled: base.cull_mode,
            paint,
        })
    }
}

/// The triangles of `mesh`, moved by `place`, or by the `joints` each of its corners follows.
fn triangles(
    mesh: &Mesh,
    place: Affine3A,
    joints: Option<&[Affine3A]>,
) -> Option<Vec<[(Vec3, Vec2); 3]>> {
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

/// A look, and the data of its body shape.
#[derive(Clone, Copy)]
struct Skin<'a> {
    data: &'a SkinData,
    row: &'a LookRow,
}

/// What gives the colours of a mesh.
enum Paint<'a> {
    Skin(Skin<'a>),
    Texture {
        /// In linear light, its opacity last.
        colour: Vec4,
        texture: Option<&'a Image>,
        alpha: AlphaMode,
    },
}

impl Paint<'_> {
    /// What is there at `uv`, in linear light and its opacity; `None` where it is cut out.
    fn at(&self, uv: Vec2) -> Option<Vec4> {
        // The float casts stop at 0.
        let texel = |share: f32, side: u32| ((share * side as f32) as u32).min(side - 1);
        match self {
            Self::Skin(skin) => {
                let (width, height) = skin.data.layout;
                let across =
                    |share: f32, side: u16| u16::try_from(texel(share, u32::from(side))).ok();
                let (x, y) = (across(uv.x, width)?, across(uv.y, height)?);
                let [r, g, b] = skin.data.texel(skin.row, x, y)?;
                Some(LinearRgba::from(Srgba::rgb_u8(r, g, b)).to_vec4())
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

/// A mesh of the character, in its place in the model.
struct Piece<'a> {
    triangles: Vec<[(Vec3, Vec2); 3]>,
    /// Which side of its faces is not drawn.
    culled: Option<Face>,
    paint: Paint<'a>,
}

/// `pieces` in a picture of `size`, as large as it holds them whichever way they are turned, `turn` away from
/// facing the one who looks. Models face -Z.
fn draw(pieces: &[Piece<'_>], turn: f32, size: UVec2, look: &ShadingLook) -> Vec<u8> {
    let (width, height) = (size.x as usize, size.y as usize);
    let mut canvas = Canvas::new(width, height);
    let corners = || {
        let triangles = pieces.iter().flat_map(|piece| &piece.triangles);
        triangles.flatten().map(|(at, _)| *at)
    };
    let low = corners().map(|at| at.y).fold(f32::INFINITY, f32::min);
    let high = corners().map(|at| at.y).fold(f32::NEG_INFINITY, f32::max);
    // The farthest from the line it turns round.
    let reach = corners().map(|at| at.xz().length()).fold(0.0, f32::max);
    if high <= low || reach <= 0.0 {
        return canvas.pixels();
    }
    let round = Quat::from_rotation_y(PI + turn);
    let above = Quat::from_rotation_x(FROM_ABOVE);
    let (sin, cos) = FROM_ABOVE.sin_cos();
    let half = Vec2::new(reach, (high - low) / 2.0 * cos + reach * sin);
    let room = size.as_vec2() * POINTS as f32 / 2.0;
    let scale = (room / half).min_element();
    let middle = Vec3::Y * (low + high) / 2.0;
    let on_canvas = |at: Vec3| {
        let seen = above * (round * (at - middle));
        Vec3::new(room.x + seen.x * scale, room.y - seen.y * scale, seen.z)
    };

    let (clear, whole): (Vec<_>, Vec<_>) = pieces.iter().partition(|piece| piece.paint.is_clear());
    for piece in whole.into_iter().chain(clear) {
        for corners in &piece.triangles {
            let [a, b, c] = corners.map(|(at, _)| at);
            // Lit from where the one who looks stands: turned, its face is as bright.
            let normal = round * (b - a).cross(c - a).normalize_or_zero();
            let towards = (above * normal).z;
            let is_drawn = match piece.culled {
                Some(Face::Back) => towards > 0.0,
                Some(Face::Front) => towards < 0.0,
                None => true,
            };
            if !is_drawn {
                continue;
            }
            let light = brightness(if towards < 0.0 { -normal } else { normal }, look);
            let corners = corners.map(|(at, uv)| (on_canvas(at), uv));
            canvas.triangle(corners, true, |uv| {
                let there = piece.paint.at(uv)?;
                let lit = (there.truncate() * light).min(Vec3::ONE);
                Some(lit.extend(there.w))
            });
        }
    }
    canvas.pixels()
}

#[cfg(test)]
mod tests;

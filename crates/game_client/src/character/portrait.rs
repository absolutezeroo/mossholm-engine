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
use bevy::platform::collections::HashMap;
use bevy::prelude::*;

use super::animation::{Clips, PlaysOn, Standing};
use super::assets::CharacterKit;
use super::held::shape::image;
use super::looks::LookSlot;
use super::material::CharacterMaterial;
use super::parts::{Overlays, PartsOn, Worn};
use super::pieces::{Paint, Piece, Skin, View, paint_all, triangles};
use super::raster::{Canvas, POINTS};
use super::skin_material::{SkinLooks, SkinMaterial};
use super::spawn::{CharacterBones, CharacterModel};
use crate::local_player::LocalPlayer;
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

    // Lit from where the one who looks stands: turned, its face is as bright.
    let view = View {
        seen: above * round,
        lit: round,
    };
    paint_all(&mut canvas, pieces, view, on_canvas, look);
    canvas.pixels()
}

#[cfg(test)]
mod tests;

//! The clouds of the world's sky (ADR 0080): one layer, a square of cells ([`pattern`]) repeated
//! around the camera and moved by the world's clock, so every client sees the same clouds in the
//! same place and nothing is sent. The square is built again when the cover changes, never when the
//! clouds move.

mod pattern;
mod shape;

pub(super) use self::pattern::scrambled;

use bevy::asset::AssetEventSystems;
use bevy::camera::visibility::{NoFrustumCulling, VisibilitySystems};
use bevy::prelude::*;
use game_content::skies::looks::CloudLook;
use game_sim::TICK_HZ;

use self::pattern::{Pattern, SIDE};
use super::biomes::follow_biomes;
use super::hour::Moment;
use crate::shading::sky::DrawnSky;
use crate::shading::sky::clouds::{CloudMaterial, CloudsMaterial};
use crate::shading::sky::options::{Clouds, SkySettings};
use crate::terrain::sight::hide_unseen_chunks;

/// The layer shown, `None` without clouds. Written by `skies::now`.
#[derive(Resource, Clone, Copy, Default, PartialEq, Debug)]
pub struct CloudsNow(pub Option<CloudLayer>);

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct CloudLayer {
    pub height: f32,
    /// 0 is a sheet.
    pub thickness: f32,
    /// The side of a cell, in blocks.
    pub cell: f32,
    pub seed: u32,
    /// How many cells of the square hold a cloud.
    filled: usize,
    /// How far the square went, on X and Z, less the whole squares.
    drift: Vec2,
}

impl CloudLayer {
    /// `look` at `moment`, covering `cover` of the sky.
    pub fn at(look: &CloudLook, cover: f32, moment: &Moment, drawn: Clouds) -> Option<Self> {
        let thickness = match drawn {
            Clouds::Off => return None,
            Clouds::Flat => 0.0,
            Clouds::Boxes => look.thickness,
        };
        let side = f64::from(look.cell) * SIDE as f64;
        let seconds = (moment.clock as f64 + f64::from(moment.between)) / f64::from(TICK_HZ);
        let (west, north) = f64::from(look.toward_degrees).to_radians().sin_cos();
        // In 64 bits until less than a square is left: months of clock keep their place.
        let along = |share: f64| {
            let left = (-share * f64::from(look.speed) * seconds).rem_euclid(side) as f32;
            // Rounded to a whole square, it is at its beginning.
            if left < side as f32 { left } else { 0.0 }
        };
        Some(Self {
            height: look.height.into(),
            thickness,
            cell: look.cell.into(),
            seed: look.seed,
            filled: Pattern::filled(cover),
            drift: Vec2::new(along(west), along(north)),
        })
    }

    /// Where the squares within `reach` of `eye` begin.
    fn squares(&self, eye: Vec3, reach: f32) -> Vec<Vec3> {
        let side = self.cell * SIDE as f32;
        let starts = |eye: f32, drift: f32| {
            let first = ((eye - reach - drift) / side).floor() as i32;
            let last = ((eye + reach - drift) / side).floor() as i32;
            (first..=last).map(move |index| drift + index as f32 * side)
        };
        starts(eye.x, self.drift.x)
            .flat_map(|x| starts(eye.z, self.drift.y).map(move |z| Vec3::new(x, self.height, z)))
            .take(SQUARES)
            .collect()
    }
}

/// The most squares the farthest clouds need: the smallest is as wide as they are far, so three on
/// each side.
const SQUARES: usize = 9;

#[derive(Component)]
pub(crate) struct CloudSquare;

/// The mesh of the squares, and what it was built of.
#[derive(Default)]
pub(crate) struct Built {
    pattern: Option<(u32, Pattern)>,
    /// The cells filled, and whether they are boxes.
    of: (usize, bool),
    mesh: Option<Handle<Mesh>>,
}

impl Built {
    /// The mesh of `layer`, built again if it changed; `None` when it holds no cloud.
    fn mesh(&mut self, layer: &CloudLayer, meshes: &mut Assets<Mesh>) -> Option<Handle<Mesh>> {
        let of = (layer.filled, layer.thickness > 0.0);
        let known = self.pattern.take().filter(|(seed, _)| *seed == layer.seed);
        let same = known.is_some() && self.of == of;
        let (_, pattern) = self
            .pattern
            .insert(known.unwrap_or_else(|| (layer.seed, Pattern::new(layer.seed))));
        if !same {
            self.of = of;
            let (filled, boxes) = of;
            self.mesh = shape::mesh(pattern, filled, boxes).map(|mesh| meshes.add(mesh));
        }
        self.mesh.clone()
    }
}

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<CloudsNow>().add_systems(
        PostUpdate,
        place
            .after(follow_biomes)
            // Never the same entities, which their queries cannot say.
            .after(hide_unseen_chunks)
            // The squares name the mesh built this frame.
            .before(AssetEventSystems)
            .before(TransformSystems::Propagate)
            .before(VisibilitySystems::VisibilityPropagate),
    );
}

/// Puts the squares around the camera, as many as it sees, and hides the others.
pub(crate) fn place(
    mut commands: Commands<'_, '_>,
    (now, sky, settings): (
        Res<'_, CloudsNow>,
        Option<Res<'_, DrawnSky>>,
        Option<Res<'_, SkySettings>>,
    ),
    material: Option<Res<'_, CloudsMaterial>>,
    meshes: Option<ResMut<'_, Assets<Mesh>>>,
    mut built: Local<'_, Built>,
    eyes: Query<'_, '_, &Transform, (With<DistanceFog>, Without<CloudSquare>)>,
    mut squares: Query<
        '_,
        '_,
        (&mut Transform, &mut Visibility, &mut Mesh3d),
        // Never a camera, which others read in `PostUpdate`.
        (
            With<CloudSquare>,
            With<MeshMaterial3d<CloudMaterial>>,
            Without<Camera3d>,
        ),
    >,
) {
    let (Some(material), Some(mut meshes)) = (material, meshes) else {
        return;
    };
    let seen = sky.is_none_or(|sky| sky.0.open);
    let layer = now.0.filter(|_| seen);
    let drawn = layer.zip(eyes.iter().next()).and_then(|(layer, eye)| {
        let mesh = built.mesh(&layer, &mut meshes)?;
        let reach = settings.map_or(SkySettings::MAX_CLOUD_DISTANCE, |settings| {
            settings.cloud_distance.min(SkySettings::MAX_CLOUD_DISTANCE)
        });
        let up = if layer.thickness > 0.0 {
            layer.thickness
        } else {
            1.0
        };
        let scale = Vec3::new(layer.cell, up, layer.cell);
        Some((mesh, scale, layer.squares(eye.translation, reach)))
    });
    let Some((mesh, scale, places)) = drawn else {
        for (_, mut visibility, _) in &mut squares {
            visibility.set_if_neq(Visibility::Hidden);
        }
        return;
    };
    if squares.is_empty() {
        for _ in 0..SQUARES {
            commands.spawn((
                CloudSquare,
                Mesh3d(mesh.clone()),
                MeshMaterial3d(material.0.clone()),
                Transform::default(),
                Visibility::Hidden,
                // The far plane follows the land drawn, and the clouds go on after it.
                NoFrustumCulling,
            ));
        }
        return;
    }
    let mut places = places.into_iter();
    for (mut transform, mut visibility, mut held) in &mut squares {
        let Some(translation) = places.next() else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        transform.set_if_neq(Transform::from_translation(translation).with_scale(scale));
        held.set_if_neq(Mesh3d(mesh.clone()));
        visibility.set_if_neq(Visibility::Inherited);
    }
}

#[cfg(test)]
mod tests;

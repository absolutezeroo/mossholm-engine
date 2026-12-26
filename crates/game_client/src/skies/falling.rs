//! What falls around the camera ([`FallingNow`], ADR 0081): upright strips, one a column, each from what
//! covers it ([`Covers`]) to as far above the camera as the player asks. They are built again when the
//! camera enters another block, when something is built or broken near, or when another thing falls;
//! never because it falls.

use bevy::asset::AssetEventSystems;
use bevy::camera::visibility::{NoFrustumCulling, VisibilitySystems};
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_content::skies::looks::changes::Falling;
use game_content::skies::{Precipitation, SkyRules};
use game_profiler::Measure;
use game_sim::{Blocks, Skies, VoxelWorld};
use game_voxel::BlockPos;

use super::biomes::BiomeMaps;
use super::clouds;
use super::cover::{Covers, SkyAbove};
use crate::shading::sky::DrawnSky;
use crate::shading::sky::falling::{FallingMaterial, FallsMaterial, Landing, Strip, mesh};
use crate::shading::sky::options::SkySettings;

/// What covers the columns around the camera, followed; then the strips built again and their mesh.
static COVERS: Measure = Measure::new("rain.covers");
static STRIPS: Measure = Measure::new("rain.strips");

/// A thing that falls, but for how much of it is seen: `SkyObjects` says that.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Kind {
    /// Its place in `AllFalling::kinds`.
    pub number: u8,
    /// How far it goes on X and Z for each block it falls.
    pub slant: Vec2,
    pub splash: bool,
}

/// What falls of one weather, where it is warm and where it is cold.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Fall {
    pub warm: Option<Kind>,
    pub cold: Option<Kind>,
}

/// What falls now, by weather. Written by `skies::now`.
#[derive(Resource, Clone, Default, PartialEq, Debug)]
pub struct FallingNow(pub Vec<Fall>);

/// The highest any slant leans over: one more column a side is known.
const MARGIN: i32 = 3;

#[derive(Component)]
pub(crate) struct Strips;

/// What the strips shown were built of.
#[derive(PartialEq)]
pub(crate) struct Built {
    eye: BlockPos,
    reach: i32,
    falls: Vec<Fall>,
    covers: u64,
}

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<FallingNow>()
        .init_resource::<SkyAbove>()
        .init_resource::<BiomeMaps>()
        .add_systems(
            PostUpdate,
            place
                .after(clouds::place)
                // The strips name the mesh built this frame.
                .before(AssetEventSystems)
                // Never the same entities, which their queries cannot say.
                .before(crate::shading::particles::draw)
                .before(TransformSystems::Propagate)
                .before(VisibilitySystems::VisibilityPropagate),
        );
}

/// The columns within `reach` blocks, but the camera's own: the farthest first.
fn around(reach: i32) -> Vec<(i32, i32)> {
    let side = -reach..=reach;
    let mut found: Vec<_> = (side.clone())
        .flat_map(|x| side.clone().map(move |z| (x, z)))
        .filter(|&(x, z)| (1..=reach * reach).contains(&(x * x + z * z)))
        .collect();
    found.sort_by_key(|&(x, z)| std::cmp::Reverse(x * x + z * z));
    found
}

/// A number from 0 to under 1, another for each column.
fn scattered(x: i32, z: i32) -> f32 {
    let mixed = (x.wrapping_mul(73_856_093) ^ z.wrapping_mul(19_349_663)) as u32;
    let mixed = (mixed ^ (mixed >> 15)).wrapping_mul(0x2c1b_3c6d);
    (mixed >> 16) as f32 / 65_536.0
}

/// How it falls on the column `(x, z)`, on what is `high`.
pub(crate) fn precipitation(
    rules: &SkyRules,
    maps: &BiomeMaps,
    x: i32,
    z: i32,
    high: f32,
) -> Precipitation {
    let sky = maps.at(x, z).and_then(|biome| rules.biome(biome));
    let Some((_, sky)) = sky else {
        return Precipitation::default();
    };
    let cold = sky.cold_above.is_some_and(|above| high >= f32::from(above));
    match sky.precipitation {
        Precipitation::Warm if cold => Precipitation::Cold,
        other => other,
    }
}

/// The strips and the landings around `eye`, their places from its corner.
fn strips(
    eye: BlockPos,
    reach: i32,
    falls: &[Fall],
    covers: &Covers,
    how: impl Fn(i32, i32, f32) -> Precipitation,
) -> (Vec<Strip>, Vec<Landing>) {
    let (mut strips, mut landings) = (Vec::new(), Vec::new());
    let (low, high) = ((eye.y - reach) as f32, (eye.y + reach) as f32);
    for (dx, dz) in around(reach) {
        let (x, z) = (eye.x + dx, eye.z + dz);
        let Some(cover) = covers.at(x, z) else {
            continue;
        };
        let foot = cover.max(low);
        if foot >= high {
            continue;
        }
        let how = how(x, z, foot);
        let phase = scattered(x, z);
        let middle = |y: f32| Vec3::new(dx as f32 + 0.5, y - eye.y as f32, dz as f32 + 0.5);
        for fall in falls {
            let kind = match how {
                Precipitation::Warm => fall.warm,
                Precipitation::Cold => fall.cold,
                Precipitation::Nothing => None,
            };
            let Some(kind) = kind else {
                continue;
            };
            let height = high - foot;
            // Its top comes from where it falls from; not from under a roof beside.
            let lean = -kind.slant * height;
            let steps = lean.length().ceil() as i32;
            let clear = (1..=steps).all(|step| {
                let over = lean.normalize_or_zero() * step as f32;
                let (x, z) = (x + over.x.round() as i32, z + over.y.round() as i32);
                covers.at(x, z).is_some_and(|other| other <= cover)
            });
            strips.push(Strip {
                foot: middle(foot),
                height,
                across: Vec2::new(-dz as f32, dx as f32).normalize_or_zero() / 2.0,
                lean: if clear { lean } else { Vec2::ZERO },
                kind: kind.number,
                // Of the world, not of the camera: it does not jump as the camera goes up.
                picture: Vec2::new(
                    (x.rem_euclid(BLOCKS) as f32) / BLOCKS as f32,
                    phase - foot.rem_euclid(BLOCKS as f32) / BLOCKS as f32,
                ),
                phase,
            });
            if kind.splash && cover >= low {
                landings.push(Landing {
                    at: middle(cover + 0.02),
                    kind: kind.number,
                    phase,
                });
            }
        }
    }
    (strips, landings)
}

const BLOCKS: i32 = Falling::BLOCKS as i32;

/// What tells where it falls, and how.
#[derive(SystemParam)]
pub(crate) struct Land<'w> {
    world: Option<Res<'w, VoxelWorld>>,
    blocks: Option<Res<'w, Blocks>>,
    skies: Option<Res<'w, Skies>>,
    above: Res<'w, SkyAbove>,
    maps: Res<'w, BiomeMaps>,
}

/// Puts the strips around the camera, or hides them.
pub(crate) fn place(
    mut commands: Commands<'_, '_>,
    (now, sky, settings): (
        Res<'_, FallingNow>,
        Option<Res<'_, DrawnSky>>,
        Option<Res<'_, SkySettings>>,
    ),
    land: Land<'_>,
    (material, meshes): (
        Option<Res<'_, FallsMaterial>>,
        Option<ResMut<'_, Assets<Mesh>>>,
    ),
    (mut covers, mut built): (Local<'_, Covers>, Local<'_, Option<Built>>),
    eyes: Query<'_, '_, &Transform, (With<DistanceFog>, Without<Strips>)>,
    mut shown: Query<
        '_,
        '_,
        (&mut Transform, &mut Visibility, &mut Mesh3d),
        // Never a camera, which others read in `PostUpdate`.
        (
            With<Strips>,
            With<MeshMaterial3d<FallingMaterial>>,
            Without<Camera3d>,
        ),
    >,
) {
    let (Some(material), Some(mut meshes)) = (material, meshes) else {
        return;
    };
    let reach = settings.and_then(|settings| settings.precipitation.reach());
    let open = sky.is_none_or(|sky| sky.0.open);
    let rules = land.skies.as_deref().and_then(|skies| skies.world());
    let all = (
        reach.filter(|_| open && !now.0.is_empty()),
        eyes.iter().next(),
        land.world.as_deref(),
        land.blocks.as_deref(),
        rules,
    );
    let (Some(reach), Some(eye), Some(world), Some(blocks), Some((_, rules))) = all else {
        covers.forget();
        *built = None;
        for (_, mut visibility, _) in &mut shown {
            visibility.set_if_neq(Visibility::Hidden);
        }
        return;
    };
    // Far past the world whatever the camera's place, and no sum goes over.
    let [x, y, z] = (eye.translation.floor())
        .to_array()
        .map(|part| part.clamp(-1e6, 1e6) as i32);
    let eye = BlockPos::new(x, y, z);
    {
        let _scope = COVERS.scope();
        covers.follow(eye, reach + MARGIN, world, &land.above, &blocks.0);
    }
    let of = Built {
        eye,
        reach,
        falls: now.0.clone(),
        covers: covers.version(),
    };
    if built.as_ref() == Some(&of) {
        return;
    }
    let _scope = STRIPS.scope();
    let how = |x, z, high| precipitation(rules, &land.maps, x, z, high);
    let (strips, landings) = strips(eye, reach, &now.0, &covers, how);
    let drawn = mesh(&strips, &landings, BLOCKS as f32);
    let place = Transform::from_xyz(x as f32, y as f32, z as f32);
    if let Some((mut transform, mut visibility, mut held)) = shown.iter_mut().next() {
        if let Some(drawn) = drawn {
            *transform = place;
            held.0 = meshes.add(drawn);
            visibility.set_if_neq(Visibility::Inherited);
        } else {
            visibility.set_if_neq(Visibility::Hidden);
        }
    } else if let Some(drawn) = drawn {
        commands.spawn((
            Strips,
            Mesh3d(meshes.add(drawn)),
            MeshMaterial3d(material.0.clone()),
            place,
            Visibility::default(),
            // Around the camera, whatever it looks at.
            NoFrustumCulling,
        ));
    }
    *built = Some(of);
}

#[cfg(test)]
mod tests;

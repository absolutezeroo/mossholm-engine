//! What happens to blocks, as particles: broken and placed, from the cells the world's changes wrote
//! ([`BlocksWritten`]); struck, walked on, fallen on and got into, from what the players do. The server
//! tells nothing of these, which the client sees anyway; what a rule or a command has start, it does
//! ([`ParticlesTold`]).

use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
use game_content::particles::BlockEvent;
use game_protocol::ParticlesAt;
use game_sim::{
    Blocks, Bodies, BodyState, MoveState, Posture, SimPos, SimVel, Tick, VoxelWorld, fluid_contact,
};
use game_voxel::spatial::raycast_cells;
use game_voxel::{BlockId, BlockPos, BlockRegistry, Cell, Face};

use super::Starts;
use super::looks::Looks;
use super::options::ParticleSettings;
use super::pool::{Place, Start};
use crate::coords::{block_at, block_min, sub_block_to_vec3};
use crate::net::ParticlesTold;
use crate::net::players::smoothing::{Body, OtherPlayer};
use crate::player::aim::TargetedBlock;
use crate::player::control::{LocalPlayer, Mining};
use crate::terrain::chunks::ray_cell;
use crate::terrain::fall::StructureFell;
use crate::terrain::light::BlocksWritten;
use crate::terrain::moving::passages::CellWritten;
use crate::units::{BLOCKS_PER_SECOND_PER_UNIT, to_blocks_f32};

/// The most blocks broken or placed in a frame that give particles: the nearest.
const MOST_BLOCKS: usize = 24;
/// How far from the camera a player's steps and strikes are looked at, in blocks.
const PLAYERS_WITHIN: f32 = 32.0;
/// How far a player strikes, in blocks: past any body's reach nothing is drawn.
const REACH: f32 = 8.0;

/// The space `block` fills when it stands at `pos`: around its boxes, its whole cell without any.
pub(super) fn space_of(blocks: &BlockRegistry, block: BlockId, pos: BlockPos) -> (Vec3, Vec3) {
    let corner = block_min(pos);
    let boxes = blocks.selection(block).boxes();
    let bounds = boxes.iter().map(|one| (one.min, one.max));
    let Some((low, high)) = bounds.reduce(|(low, high), (other_low, other_high)| {
        let axes = [0, 1, 2];
        (
            axes.map(|axis| low[axis].min(other_low[axis])),
            axes.map(|axis| high[axis].max(other_high[axis])),
        )
    }) else {
        return (corner, corner + Vec3::ONE);
    };
    let at = |sixteenths: [u8; 3]| corner + Vec3::from_array(sixteenths.map(f32::from)) / 16.0;
    (at(low), at(high))
}

/// What `written` did to blocks: broken or placed, and where. A block that only changed its state is
/// neither, nor one that went elsewhere in the same frame: it was pushed, or it fell.
fn changes(
    written: &[CellWritten],
    apart: &HashSet<BlockPos>,
    blocks: &BlockRegistry,
) -> Vec<(BlockPos, BlockId, BlockEvent)> {
    // Each cell as it was first and as it is last.
    let mut order = Vec::new();
    let mut cells: HashMap<BlockPos, (Cell, Cell)> = HashMap::default();
    for one in written {
        let cell = cells.entry(one.pos).or_insert_with(|| {
            order.push(one.pos);
            (one.old, one.new)
        });
        cell.1 = one.new;
    }
    let mut found = Vec::new();
    let mut moved: HashMap<u16, (usize, usize)> = HashMap::default();
    for pos in order {
        let Some((old, new)) = cells.get(&pos) else {
            continue;
        };
        let types = |cell: Cell| -> Vec<(BlockId, u16)> {
            (cell.parts())
                .filter(|&part| part != BlockId::AIR)
                .filter_map(|part| Some((part, blocks.block_type(part)?.0)))
                .collect()
        };
        let (old, new) = (types(*old), types(*new));
        for (list, other, event) in [
            (&old, &new, BlockEvent::Broken),
            (&new, &old, BlockEvent::Placed),
        ] {
            for &(part, kind) in list {
                if other.iter().any(|&(_, other)| other == kind) {
                    continue;
                }
                let count = moved.entry(kind).or_default();
                if event == BlockEvent::Broken {
                    count.0 += 1;
                } else {
                    count.1 += 1;
                }
                found.push((pos, part, kind, event));
            }
        }
    }
    found
        .into_iter()
        .filter(|(pos, ..)| !apart.contains(pos))
        .filter(|(_, _, kind, _)| {
            moved
                .get(kind)
                .is_none_or(|&(gone, come)| gone == 0 || come == 0)
        })
        .map(|(pos, part, _, event)| (pos, part, event))
        .collect()
}

/// Starts what the server told, in the block there, or its whole cell where there is none.
pub(super) fn server_told(
    mut told: ResMut<'_, ParticlesTold>,
    (blocks, world, looks): (Res<'_, Blocks>, Res<'_, VoxelWorld>, Res<'_, Looks>),
    mut starts: ResMut<'_, Starts>,
) {
    for one in told.take() {
        let Some(effect) = looks.particles.effects.get(one.effect.as_str()) else {
            debug!(
                effect = one.effect.as_str(),
                "the server started particles no pack here has"
            );
            continue;
        };
        let (place, block) = match one.at {
            ParticlesAt::Point(at) => (Place::point(sub_block_to_vec3(at)), None),
            ParticlesAt::Block(pos) => {
                let block = world.block(pos).filter(|&block| block != BlockId::AIR);
                let (low, high) = space_of(&blocks.0, block.unwrap_or(BlockId::AIR), pos);
                (Place::space(low, high), block)
            }
        };
        starts.push(Start::new(effect, place, block));
    }
}

pub(super) fn blocks_changed(
    mut written: ResMut<'_, BlocksWritten>,
    mut fell: MessageReader<'_, '_, StructureFell>,
    blocks: Res<'_, Blocks>,
    looks: Res<'_, Looks>,
    cameras: Query<'_, '_, &GlobalTransform, With<Camera3d>>,
    mut starts: ResMut<'_, Starts>,
) {
    // Those of a structure are seen falling.
    let apart: HashSet<BlockPos> = (fell.read())
        .flat_map(|fall| fall.cells.iter().map(|(pos, _)| *pos))
        .collect();
    if written.is_empty() {
        return;
    }
    let written = written.take();
    let Some(eye) = cameras.iter().next().map(GlobalTransform::translation) else {
        return;
    };
    let mut all = changes(&written, &apart, &blocks.0);
    let away = |pos: BlockPos| (block_min(pos) + Vec3::splat(0.5)).distance_squared(eye);
    if all.len() > MOST_BLOCKS {
        all.sort_by(|(a, ..), (b, ..)| away(*a).total_cmp(&away(*b)));
        all.truncate(MOST_BLOCKS);
    }
    for (pos, block, event) in all {
        let (low, high) = space_of(&blocks.0, block, pos);
        for effect in looks.particles.of_state(&blocks.0, block, event) {
            starts.push(Start::new(effect, Place::space(low, high), Some(block)));
        }
    }
}

/// What a player did when last looked at.
#[derive(Component, Default, Debug)]
pub(super) struct Followed {
    feet: Option<Vec3>,
    /// The blocks gone on the ground since its last step.
    gone: f32,
    on_ground: bool,
    /// How fast it fell in the air, in blocks a second.
    fell: f32,
    in_fluid: bool,
    /// The seconds since it struck, and the strike it was of.
    struck_s: f32,
}

/// What a player starts now, from what it did before.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Did {
    Steps,
    /// With the speed it fell at.
    Lands(f32),
    /// With the speed it fell at.
    Enters(f32),
}

/// What a player is doing.
#[derive(Clone, Copy, Debug)]
struct Doing {
    feet: Vec3,
    /// In blocks a second.
    speed: Vec3,
    on_ground: bool,
    sneaks: bool,
    in_fluid: bool,
}

impl Followed {
    fn follow(&mut self, now: Doing, settings: &ParticleSettings) -> Vec<Did> {
        let mut did = Vec::new();
        let way = self.feet.map_or(Vec3::ZERO, |feet| now.feet - feet);
        let first = self.feet.is_none();
        self.feet = Some(now.feet);
        // Taken elsewhere: it did not walk there.
        let taken = way.length() > 4.0;
        if first || taken {
            self.on_ground = now.on_ground;
            self.in_fluid = now.in_fluid;
            (self.gone, self.fell) = (0.0, 0.0);
            return did;
        }
        if now.in_fluid && !self.in_fluid {
            did.push(Did::Enters(self.fell.max(-now.speed.y).max(0.0)));
        }
        if now.on_ground {
            if !self.on_ground && self.fell >= settings.landing_speed && !now.in_fluid {
                did.push(Did::Lands(self.fell));
                self.gone = 0.0;
            } else if self.on_ground && !now.sneaks {
                self.gone += way.xz().length();
                if self.gone >= settings.step_blocks {
                    self.gone = 0.0;
                    did.push(Did::Steps);
                }
            }
            self.fell = 0.0;
        } else {
            self.fell = self.fell.max(-now.speed.y);
        }
        self.on_ground = now.on_ground;
        self.in_fluid = now.in_fluid;
        did
    }
}

/// The block under feet at `feet`: the one they are on, or the one a thin thing on it stands on.
fn under(world: &VoxelWorld, blocks: &BlockRegistry, feet: Vec3) -> Option<BlockId> {
    [0.05, 0.6].into_iter().find_map(|down| {
        let cell = world.cell(block_at(feet - Vec3::Y * down))?;
        cell.parts()
            .find(|&part| !blocks.collision(part).boxes().is_empty())
    })
}

type Players<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static SimPos,
        &'static SimVel,
        &'static MoveState,
        Option<&'static BodyState>,
        Option<&'static OtherPlayer>,
        Has<LocalPlayer>,
        Option<&'static mut Followed>,
    ),
>;

pub(super) fn players_move(
    (time, settings, looks): (Res<'_, Time>, Res<'_, ParticleSettings>, Res<'_, Looks>),
    (world, blocks, bodies): (Res<'_, VoxelWorld>, Res<'_, Blocks>, Res<'_, Bodies>),
    (aimed, mining, tick): (
        Option<Res<'_, TargetedBlock>>,
        Option<Res<'_, Mining>>,
        Option<Res<'_, Tick>>,
    ),
    cameras: Query<'_, '_, &GlobalTransform, With<Camera3d>>,
    mut players: Players<'_, '_>,
    mut starts: ResMut<'_, Starts>,
    mut commands: Commands<'_, '_>,
) {
    let Some(eye) = cameras.iter().next().map(GlobalTransform::translation) else {
        return;
    };
    let blocks = &blocks.0;
    for (entity, &pos, &vel, &movement, held, other, local, followed) in &mut players {
        let Some(mut followed) = followed else {
            commands.entity(entity).try_insert(Followed::default());
            continue;
        };
        let simulated = Body {
            pos,
            vel,
            movement,
            held: held.copied(),
        };
        let now = other.and_then(OtherPlayer::drawn).unwrap_or(simulated);
        let feet = sub_block_to_vec3(now.pos.0);
        if feet.distance(eye) > PLAYERS_WITHIN {
            followed.feet = None;
            continue;
        }
        let body = bodies.of(now.held.as_ref());
        let aabb = body.aabb(now.pos.0);
        let contact = fluid_contact(&world, blocks, aabb).flatten();
        let doing = Doing {
            feet,
            speed: Vec3::new(now.vel.0.x as f32, now.vel.0.y as f32, now.vel.0.z as f32)
                * BLOCKS_PER_SECOND_PER_UNIT,
            on_ground: now.movement.on_ground && !now.movement.flying(),
            sneaks: (now.held).is_some_and(|held| held.posture == Posture::Sneaking),
            in_fluid: contact.is_some(),
        };
        let side = to_blocks_f32(aabb.max.x - aabb.min.x) / 2.0;
        let flat = Vec3::new(side, 0.0, side);
        for did in followed.follow(doing, &settings) {
            let (event, block, at, amount) = match did {
                Did::Steps => (BlockEvent::Stepped, under(&world, blocks, feet), feet, 1.0),
                Did::Lands(speed) => {
                    let amount = (speed / settings.landing_speed.max(1.0)).min(4.0);
                    (
                        BlockEvent::Landed,
                        under(&world, blocks, feet),
                        feet,
                        amount,
                    )
                }
                Did::Enters(speed) => {
                    let (fluid, at) = surface(&world, blocks, feet);
                    (
                        BlockEvent::Entered,
                        fluid,
                        at,
                        (speed / 6.0).clamp(0.25, 3.0),
                    )
                }
            };
            let Some(block) = block else {
                continue;
            };
            let place = Place {
                face: Some(Face::PosY),
                ..Place::space(at - flat + Vec3::Y * 0.03, at + flat + Vec3::Y * 0.03)
            };
            for effect in looks.particles.of_state(blocks, block, event) {
                starts.push(Start {
                    carried: doing.speed,
                    amount,
                    ..Start::new(effect, place, Some(block))
                });
            }
        }

        // Struck again and again, and at once when it begins.
        let hit = if local {
            let mined = (mining.as_deref().zip(tick.as_deref()))
                .and_then(|(mining, tick)| mining.progress(*tick));
            let aimed = aimed.as_ref().and_then(|aimed| aimed.0);
            aimed.filter(|hit| mined.is_some_and(|(block, _)| block == hit.block))
        } else {
            other
                .filter(|other| other.mining().is_some())
                .and_then(OtherPlayer::gaze)
                .and_then(|gaze| {
                    let eyes = feet + Vec3::Y * to_blocks_f32(body.eyes);
                    let look = Quat::from_euler(EulerRot::YXZ, gaze.yaw, gaze.pitch, 0.0);
                    let way = look * Vec3::NEG_Z;
                    raycast_cells(eyes.to_array(), way.to_array(), REACH, |pos| {
                        ray_cell(&world, blocks, pos)
                    })
                })
        };
        let every_s = settings.struck_ms.max(1) as f32 / 1000.0;
        let Some(hit) = hit else {
            followed.struck_s = every_s;
            continue;
        };
        followed.struck_s += time.delta_secs();
        if followed.struck_s < every_s {
            continue;
        }
        followed.struck_s = 0.0;
        let Some(block) = world.cell(hit.block).and_then(|cell| {
            let mut parts = cell.parts().filter(|&part| part != BlockId::AIR);
            parts.next()
        }) else {
            continue;
        };
        let (low, high) = space_of(blocks, block, hit.block);
        let place = match hit.face {
            Some(face) => {
                // Around where it is struck, on the face.
                let around = Vec3::splat(0.2);
                let point = Vec3::from_array(hit.point);
                let whole = Place::on(low, high, face);
                Place {
                    low: (point - around).max(whole.low).min(whole.high),
                    high: (point + around).min(whole.high).max(whole.low),
                    ..whole
                }
            }
            None => Place::space(low, high),
        };
        for effect in looks.particles.of_state(blocks, block, BlockEvent::Struck) {
            starts.push(Start::new(effect, place, Some(block)));
        }
    }
}

/// The fluid at `feet`, and the place of its surface above them.
fn surface(world: &VoxelWorld, blocks: &BlockRegistry, feet: Vec3) -> (Option<BlockId>, Vec3) {
    let mut found = (None, feet);
    for up in 0..3 {
        let pos = block_at(feet + Vec3::Y * up as f32);
        let fluid = world.fluid(pos);
        let Some((fluid, state)) = fluid.and_then(|id| Some((id, blocks.fluid(id)?))) else {
            break;
        };
        let top = block_min(pos).y + f32::from(state.surface()) / 16.0;
        found = (Some(fluid), Vec3::new(feet.x, top, feet.z));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::particles::tests::{BLOCK, FLUID, OTHER, registry};

    fn wrote(x: i32, old: BlockId, new: BlockId) -> CellWritten {
        CellWritten {
            pos: BlockPos::new(x, 0, 0),
            old: Cell::single(old),
            new: Cell::single(new),
        }
    }

    fn told(written: &[CellWritten]) -> Vec<(i32, BlockId, BlockEvent)> {
        changes(written, &HashSet::default(), &registry())
            .into_iter()
            .map(|(pos, block, event)| (pos.x, block, event))
            .collect()
    }

    #[test]
    fn a_block_that_goes_or_comes() {
        assert_eq!(
            told(&[wrote(0, BLOCK, BlockId::AIR), wrote(1, BlockId::AIR, OTHER),]),
            [
                (0, BLOCK, BlockEvent::Broken),
                (1, OTHER, BlockEvent::Placed)
            ]
        );
        // One in the place of another.
        assert_eq!(
            told(&[wrote(0, BLOCK, OTHER)]),
            [
                (0, BLOCK, BlockEvent::Broken),
                (0, OTHER, BlockEvent::Placed)
            ]
        );
    }

    /// Written there and back in a frame (a prediction the server refused), it did not change; pushed,
    /// or fallen, it is the same block elsewhere.
    #[test]
    fn what_did_not_go_gives_nothing() {
        assert!(told(&[wrote(0, BLOCK, BlockId::AIR), wrote(0, BlockId::AIR, BLOCK),]).is_empty());
        assert!(told(&[wrote(0, BLOCK, BlockId::AIR), wrote(1, BlockId::AIR, BLOCK),]).is_empty());
        let apart = HashSet::from_iter([BlockPos::new(0, 0, 0)]);
        assert!(changes(&[wrote(0, BLOCK, BlockId::AIR)], &apart, &registry()).is_empty());
    }

    fn walks(x: f32) -> Doing {
        Doing {
            feet: Vec3::new(x, 1.0, 0.0),
            speed: Vec3::X * 4.0,
            on_ground: true,
            sneaks: false,
            in_fluid: false,
        }
    }

    #[test]
    fn a_step_every_so_many_blocks_on_the_ground() {
        let settings = ParticleSettings {
            step_blocks: 1.0,
            ..default()
        };
        let mut followed = Followed::default();
        let steps = |followed: &mut Followed, now: &dyn Fn(f32) -> Doing| {
            (0..=40)
                .flat_map(|step| followed.follow(now(step as f32 * 0.125), &settings))
                .count()
        };
        assert_eq!(steps(&mut followed, &walks), 5);
        // Back to the start: taken there, it did not walk.
        let sneaks = |x| Doing {
            sneaks: true,
            ..walks(x)
        };
        assert_eq!(steps(&mut followed, &sneaks), 0);
        let flies = |x| Doing {
            on_ground: false,
            ..walks(x)
        };
        assert_eq!(steps(&mut followed, &flies), 0);
    }

    #[test]
    fn it_lands_when_it_falls_fast_enough() {
        let settings = ParticleSettings::default();
        let falls = |speed: f32| Doing {
            on_ground: false,
            speed: Vec3::NEG_Y * speed,
            ..walks(0.0)
        };
        let lands = |speed: f32| {
            let mut followed = Followed::default();
            followed.follow(walks(0.0), &settings);
            followed.follow(falls(speed), &settings);
            followed.follow(walks(0.0), &settings)
        };
        assert_eq!(lands(settings.landing_speed + 5.0), [Did::Lands(12.0)]);
        assert!(lands(settings.landing_speed - 1.0).is_empty());
        // Into a fluid, and once.
        let mut followed = Followed::default();
        followed.follow(falls(9.0), &settings);
        followed.follow(falls(9.0), &settings);
        let wet = Doing {
            in_fluid: true,
            ..falls(8.0)
        };
        assert_eq!(followed.follow(wet, &settings), [Did::Enters(9.0)]);
        assert!(followed.follow(wet, &settings).is_empty());
    }

    /// The ground under feet, a thin thing on it that stops nobody left out.
    #[test]
    fn the_ground_is_what_stops_the_feet() {
        let blocks = registry();
        let mut world = VoxelWorld::default();
        let (chunk, _) = BlockPos::new(0, 0, 0).split();
        world.insert_chunk(chunk, game_voxel::ChunkStorage::Uniform(BlockId::AIR));
        world.set_block(BlockPos::new(0, 0, 0), BLOCK);
        let feet = Vec3::new(0.5, 1.0, 0.5);
        assert_eq!(under(&world, &blocks, feet), Some(BLOCK));
        assert_eq!(under(&world, &blocks, feet + Vec3::Y * 2.0), None);
        world.set_fluid(BlockPos::new(0, 1, 0), FLUID);
        let (fluid, at) = surface(&world, &blocks, feet);
        assert_eq!(fluid, Some(FLUID));
        assert!(at.y > 1.5 && at.y <= 2.0, "{at}");
    }
}

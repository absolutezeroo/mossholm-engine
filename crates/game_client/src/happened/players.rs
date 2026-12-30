//! What the players around do, one's own and the others: each is where this frame draws them, so what is
//! told goes with what is seen.

use bevy::prelude::*;
use game_sim::{
    Blocks, Bodies, BodyMotion, BodyState, Modes, MoveState, Posture, SimPos, SimVel, Tick,
    VoxelWorld, climbs_at, fluid_contact,
};
use game_voxel::spatial::{RayHit, raycast_cells};
use game_voxel::{BlockId, BlockRegistry};

use super::Happened;
use crate::coords::{block_at, block_min, sub_block_to_vec3};
use crate::local_player::LocalPlayer;
use crate::net::players::smoothing::{Body, OtherPlayer};
use crate::particles::options::ParticleSettings;
use crate::player::aim::TargetedBlock;
use crate::player::control::Mining;
use crate::terrain::chunks::ray_cell;
use crate::units::{BLOCKS_PER_SECOND_PER_UNIT, to_blocks_f32};

/// How far from the camera a player is looked at, in blocks.
const PLAYERS_WITHIN: f32 = 32.0;
/// How far a player strikes, in blocks: past any body's reach nothing is told.
const REACH: f32 = 8.0;
/// How fast one goes up when they leave the ground for it to be a jump, in blocks a second.
const JUMPS: f32 = 2.0;
/// The seconds between two times the head goes in or out of a fluid: at the surface it bobs.
const HEAD_S: f32 = 0.6;

/// What a player does now.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Did {
    /// On the ground.
    Steps {
        sneaks: bool,
    },
    Jumps,
    /// With the speed they fell at, in blocks a second.
    Lands(f32),
    /// Along what they climb.
    Climbs,
    /// Into a fluid, with the speed they fell at.
    Enters(f32),
    /// Out of a fluid.
    Leaves,
    Swims,
    /// The head goes under a fluid (`true`) or comes out of it.
    Head(bool),
    /// On a block they mine: once at once, then again and again.
    Strikes(RayHit),
}

/// Something a player did, or a creature, and with what.
#[derive(Clone, Copy, Debug)]
pub struct PlayerDid {
    pub did: Did,
    /// It is this client's own player.
    pub own: bool,
    /// What it is done to: the ground, what is climbed, the fluid, the block struck.
    pub block: BlockId,
    /// What stops nobody and is gone through, for a step or a landing: a thin block without a body.
    pub through: Option<BlockId>,
    /// The fluid the feet are in.
    pub fluid: Option<BlockId>,
    /// Between the feet; at the surface of the fluid, or where the block is struck.
    pub at: Vec3,
    /// Half the width of the body.
    pub half: f32,
    /// In blocks a second.
    pub speed: Vec3,
    /// How loud and how high its feet are, beside a player's.
    pub heard: (f32, f32),
}

const AS_A_PLAYER: (f32, f32) = (1.0, 1.0);

/// What a player, or a creature, did when last looked at.
#[derive(Component, Default, Debug)]
pub struct Followed {
    feet: Option<Vec3>,
    /// The blocks gone since the last step, stroke or hold.
    gone: f32,
    on_ground: bool,
    /// How fast it fell in the air, in blocks a second.
    fell: f32,
    in_fluid: bool,
    head_in: bool,
    /// The seconds since its head went in or out.
    head_s: f32,
    /// The seconds since it struck.
    struck_s: f32,
    /// The fluid it is in: told once it is left.
    wet: Option<BlockId>,
}

/// What a player is doing.
#[derive(Clone, Copy, Debug)]
struct Doing {
    feet: Vec3,
    /// In blocks a second.
    speed: Vec3,
    on_ground: bool,
    sneaks: bool,
    flies: bool,
    glides: bool,
    climbs: bool,
    in_fluid: bool,
    head_in: bool,
}

/// Half the width of `body`, in blocks.
fn half_of(body: &BodyMotion) -> f32 {
    to_blocks_f32(body.half_width)
}

/// In blocks a second.
fn speed_of(now: &Body) -> Vec3 {
    let vel = now.vel.0;
    Vec3::new(vel.x as f32, vel.y as f32, vel.z as f32) * BLOCKS_PER_SECOND_PER_UNIT
}

impl Followed {
    /// What `now`, whose body is `body`, did in the last `seconds`.
    pub(super) fn watch(
        &mut self,
        (now, body): (&Body, &BodyMotion),
        (world, blocks): (&VoxelWorld, &BlockRegistry),
        (seconds, settings): (f32, &ParticleSettings),
    ) -> Vec<PlayerDid> {
        let feet = sub_block_to_vec3(now.pos.0);
        let contact = fluid_contact(world, blocks, body.aabb(now.pos.0)).flatten();
        let flies = now.movement.flying();
        let on_ground = now.movement.on_ground && !flies;
        let climbs = !on_ground
            && !flies
            && body.can.has(Modes::CLIMB)
            && climbs_at(world, blocks, now.pos.0).flatten().is_some();
        let doing = Doing {
            feet,
            speed: speed_of(now),
            on_ground,
            sneaks: (now.held).is_some_and(|held| held.posture == Posture::Sneaking),
            flies,
            glides: now.movement.gliding(),
            climbs,
            in_fluid: contact.is_some(),
            head_in: contact.is_some_and(|contact| contact.height > body.eyes),
        };
        let (fluid, top) = surface(world, blocks, feet);
        let fluid = fluid.or(contact.map(|contact| contact.fluid));
        let was_wet = std::mem::replace(&mut self.wet, fluid.filter(|_| doing.in_fluid));
        let with = |did: Did| {
            let (block, at) = match did {
                Did::Steps { .. } | Did::Lands(_) | Did::Jumps => {
                    (under(world, blocks, feet), feet)
                }
                Did::Climbs => {
                    let cell = world.cell(now.pos.0.block());
                    let mut parts = cell.into_iter().flat_map(|cell| cell.parts());
                    (parts.find(|&part| blocks.climb(part).is_some()), feet)
                }
                Did::Enters(_) | Did::Swims | Did::Head(_) => (fluid, top),
                Did::Leaves => (was_wet, feet),
                Did::Strikes(_) => (None, feet),
            };
            Some(PlayerDid {
                did,
                own: false,
                block: block?,
                through: through(world, blocks, feet),
                fluid: fluid.filter(|_| doing.in_fluid),
                at,
                half: half_of(body),
                speed: doing.speed,
                heard: AS_A_PLAYER,
            })
        };
        let did = self.follow(doing, seconds, settings);
        did.into_iter().filter_map(with).collect()
    }

    /// It is too far to be looked at.
    pub(super) fn forget(&mut self) {
        self.feet = None;
    }

    fn follow(&mut self, now: Doing, seconds: f32, settings: &ParticleSettings) -> Vec<Did> {
        let mut did = Vec::new();
        let way = self.feet.map_or(Vec3::ZERO, |feet| now.feet - feet);
        let first = self.feet.is_none();
        self.feet = Some(now.feet);
        self.head_s += seconds;
        // Taken elsewhere: it did not walk there.
        let taken = way.length() > 4.0;
        if first || taken {
            self.on_ground = now.on_ground;
            (self.in_fluid, self.head_in) = (now.in_fluid, now.head_in);
            (self.gone, self.fell) = (0.0, 0.0);
            return did;
        }
        if now.in_fluid && !self.in_fluid {
            did.push(Did::Enters(self.fell.max(-now.speed.y).max(0.0)));
            // What it fell of is told.
            self.fell = 0.0;
        } else if self.in_fluid && !now.in_fluid {
            did.push(Did::Leaves);
        } else if now.head_in != self.head_in && self.head_s >= HEAD_S {
            did.push(Did::Head(now.head_in));
        }
        if now.head_in != self.head_in {
            self.head_s = 0.0;
        }
        let mut goes = |way: f32, each: f32, what: Did, did: &mut Vec<Did>| {
            self.gone += way;
            if self.gone >= each {
                self.gone = 0.0;
                did.push(what);
            }
        };
        if now.on_ground {
            if !self.on_ground && self.fell >= settings.landing_speed && !now.in_fluid {
                did.push(Did::Lands(self.fell));
                self.gone = 0.0;
            } else if self.on_ground {
                let sneaks = now.sneaks;
                let step = Did::Steps { sneaks };
                goes(way.xz().length(), settings.step_blocks, step, &mut did);
            }
            self.fell = 0.0;
        } else {
            if self.on_ground && now.speed.y >= JUMPS && !now.in_fluid && !now.flies {
                did.push(Did::Jumps);
            }
            if now.climbs {
                goes(
                    way.y.abs(),
                    settings.step_blocks / 2.0,
                    Did::Climbs,
                    &mut did,
                );
                self.fell = 0.0;
            } else if now.in_fluid && !now.flies {
                goes(
                    way.length(),
                    settings.step_blocks * 1.5,
                    Did::Swims,
                    &mut did,
                );
                self.fell = 0.0;
            } else if now.glides {
                // Held up: it lands as softly as it comes down now.
                self.fell = (-now.speed.y).max(0.0);
            } else {
                self.fell = self.fell.max(-now.speed.y);
            }
        }
        self.on_ground = now.on_ground;
        (self.in_fluid, self.head_in) = (now.in_fluid, now.head_in);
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

/// What stops nobody and stands where the feet are.
fn through(world: &VoxelWorld, blocks: &BlockRegistry, feet: Vec3) -> Option<BlockId> {
    let cell = world.cell(block_at(feet + Vec3::Y * 0.1))?;
    cell.parts()
        .find(|&part| part != BlockId::AIR && blocks.collision(part).boxes().is_empty())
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

pub(super) fn watch(
    (time, settings): (Res<'_, Time>, Res<'_, ParticleSettings>),
    (world, blocks, bodies): (Res<'_, VoxelWorld>, Res<'_, Blocks>, Res<'_, Bodies>),
    (aimed, mining, tick): (
        Option<Res<'_, TargetedBlock>>,
        Option<Res<'_, Mining>>,
        Option<Res<'_, Tick>>,
    ),
    cameras: Query<'_, '_, &GlobalTransform, With<Camera3d>>,
    mut players: Players<'_, '_>,
    mut happened: ResMut<'_, Happened>,
    mut commands: Commands<'_, '_>,
) {
    if !happened.players.is_empty() {
        happened.players.clear();
    }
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
            followed.forget();
            continue;
        }
        let body = bodies.of(now.held.as_ref());
        let seen = (time.delta_secs(), &*settings);
        let did = followed.watch((&now, &body), (&world, blocks), seen);
        let did = did.into_iter().map(|did| PlayerDid { own: local, ..did });
        happened.players.extend(did);
        let half = half_of(&body);
        let speed = speed_of(&now);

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
        let block = world.cell(hit.block).and_then(|cell| {
            let mut parts = cell.parts().filter(|&part| part != BlockId::AIR);
            parts.next()
        });
        let Some(block) = block else {
            continue;
        };
        happened.players.push(PlayerDid {
            did: Did::Strikes(hit),
            own: local,
            block,
            through: None,
            fluid: None,
            at: Vec3::from_array(hit.point),
            half,
            speed,
            heard: AS_A_PLAYER,
        });
    }
}

#[cfg(test)]
mod tests {
    use game_voxel::BlockPos;

    use super::*;
    use crate::particles::tests::{BLOCK, FLUID, registry};

    fn walks(x: f32) -> Doing {
        Doing {
            feet: Vec3::new(x, 1.0, 0.0),
            speed: Vec3::X * 4.0,
            on_ground: true,
            sneaks: false,
            flies: false,
            glides: false,
            climbs: false,
            in_fluid: false,
            head_in: false,
        }
    }

    /// 40 frames along `now`, an eighth of a block each.
    fn did(followed: &mut Followed, now: &dyn Fn(f32) -> Doing) -> Vec<Did> {
        let settings = ParticleSettings {
            step_blocks: 1.0,
            ..default()
        };
        (0..=40)
            .flat_map(|step| followed.follow(now(step as f32 * 0.125), 0.05, &settings))
            .collect()
    }

    #[test]
    fn a_step_every_so_many_blocks_on_the_ground() {
        let mut followed = Followed::default();
        let step = |sneaks| Did::Steps { sneaks };
        assert_eq!(did(&mut followed, &walks), [step(false); 5]);
        // Back to the start: taken there, it did not walk.
        let sneaks = |x| Doing {
            sneaks: true,
            ..walks(x)
        };
        assert_eq!(did(&mut followed, &sneaks), [step(true); 5]);
        let flies = |x| Doing {
            on_ground: false,
            flies: true,
            ..walks(x)
        };
        assert!(did(&mut followed, &flies).is_empty());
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
            followed.follow(walks(0.0), 0.05, &settings);
            followed.follow(falls(speed), 0.05, &settings);
            followed.follow(walks(0.0), 0.05, &settings)
        };
        assert_eq!(lands(settings.landing_speed + 5.0), [Did::Lands(12.0)]);
        assert!(lands(settings.landing_speed - 1.0).is_empty());
        // One held up on its way lands as slowly as it then comes down.
        let glides = Doing {
            glides: true,
            ..falls(1.5)
        };
        let mut followed = Followed::default();
        followed.follow(falls(40.0), 0.05, &settings);
        followed.follow(falls(40.0), 0.05, &settings);
        followed.follow(glides, 0.05, &settings);
        assert!(followed.follow(walks(0.0), 0.05, &settings).is_empty());
        // Into a fluid, and once; then out of it.
        let mut followed = Followed::default();
        followed.follow(falls(9.0), 0.05, &settings);
        followed.follow(falls(9.0), 0.05, &settings);
        let wet = Doing {
            in_fluid: true,
            ..falls(8.0)
        };
        assert_eq!(followed.follow(wet, 0.05, &settings), [Did::Enters(9.0)]);
        assert!(followed.follow(wet, 0.05, &settings).is_empty());
        assert_eq!(followed.follow(falls(0.0), 0.05, &settings), [Did::Leaves]);
    }

    /// Up from the ground: a jump; along what is climbed, in a fluid: as far as it goes.
    #[test]
    fn it_jumps_climbs_and_swims() {
        let settings = ParticleSettings::default();
        let rises = Doing {
            on_ground: false,
            speed: Vec3::Y * 8.0,
            ..walks(0.0)
        };
        let mut followed = Followed::default();
        followed.follow(walks(0.0), 0.05, &settings);
        assert_eq!(followed.follow(rises, 0.05, &settings), [Did::Jumps]);
        assert!(followed.follow(rises, 0.05, &settings).is_empty());

        let climbs = |y| Doing {
            feet: Vec3::Y * y,
            on_ground: false,
            climbs: true,
            ..walks(0.0)
        };
        assert_eq!(did(&mut Followed::default(), &climbs), [Did::Climbs; 10]);
        let swims = |x| Doing {
            on_ground: false,
            in_fluid: true,
            ..walks(x)
        };
        assert_eq!(did(&mut Followed::default(), &swims), [Did::Swims; 3]);
    }

    /// Bobbing at the surface, the head is told now and then.
    #[test]
    fn the_head_goes_under_once_in_a_while() {
        let settings = ParticleSettings::default();
        let mut followed = Followed::default();
        let swims = |head_in| Doing {
            on_ground: false,
            in_fluid: true,
            head_in,
            ..walks(0.0)
        };
        followed.follow(swims(false), 1.0, &settings);
        assert_eq!(
            followed.follow(swims(true), 1.0, &settings),
            [Did::Head(true)]
        );
        assert!(followed.follow(swims(false), 0.1, &settings).is_empty());
        assert!(followed.follow(swims(true), 0.1, &settings).is_empty());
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

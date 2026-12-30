//! The small life that only makes a place alive (ADR 0103): what the packs' `assets/critters/` say ([`files`]) appears
//! around the camera as particles do, by the place, the hour and the weather, then goes about ([`life`]), until the
//! player is far or its moment is over. Drawn by `character::creatures`, by the looks of creatures.
//!
//! Only seen and heard: nothing is sent nor told, nothing here changes the world, and each client has its own.

pub(crate) mod files;
mod life;

use std::collections::BTreeSet;
use std::sync::Arc;

use bevy::prelude::*;
use game_content::critters::Critter;
use game_content::particles::Kinds as BlockKinds;
use game_protocol::CreatureName;
use game_sim::{Blocks, SimPos, VoxelWorld};
use game_voxel::{BlockId, BlockPos};

use self::files::Kinds;
use self::life::{Life, Surroundings};
use crate::coords::sub_block_to_vec3;
use crate::creatures::CreatureSettings;
use crate::particles::air::{MOST_DRAWN, Skyward, Somewhere};
use crate::particles::pool::{Ground, Land, any_way};
use crate::particles::{Dice, StartsParticles};
use crate::schedule::ClientSet;

/// Past so many times as far as they appear, they go.
const KEPT_WITHIN: f32 = 1.5;
/// The part of the way out they appear from: not under the player's nose.
const APPEARS_FROM: f32 = 0.35;
/// How high over its feet somebody is minded, in blocks.
const MIDDLE: f32 = 0.9;
/// Players farther than this from the camera scare none, in blocks.
const MINDED_WITHIN: f32 = 96.0;

/// A kind in this world.
struct Kind {
    says: Arc<Critter>,
    look: CreatureName,
    places: Vec<Somewhere>,
    /// What it rests on or in; on any ground when `None`.
    rests: Option<Arc<BTreeSet<BlockId>>>,
    /// The farthest any of its places is looked for.
    within: f32,
}

struct One {
    id: u32,
    /// What tells it from the others of its kind: its coat and its size go by it.
    own: u8,
    kind: usize,
    life: Life,
}

/// Those there are.
#[derive(Resource, Default)]
pub(crate) struct Critters {
    kinds: Vec<Kind>,
    all: Vec<One>,
    /// How many there ever were.
    count: u32,
    dice: Dice,
}

/// One as it is drawn in this frame.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Shown<'a> {
    pub id: u32,
    pub own: u8,
    pub look: &'a CreatureName,
    pub at: Vec3,
    /// In blocks a second.
    pub vel: Vec3,
    /// In radians.
    pub yaw: f32,
    /// How much of itself there is, 0 to 1.
    pub size: f32,
    pub flies: bool,
    pub crawls: bool,
    /// Its feet are up.
    pub hangs: bool,
}

impl Critters {
    pub fn shown(&self) -> impl Iterator<Item = Shown<'_>> {
        self.all.iter().filter_map(|one| {
            let kind = self.kinds.get(one.kind)?;
            Some(Shown {
                id: one.id,
                own: one.own,
                look: &kind.look,
                at: one.life.drawn(&kind.says),
                vel: one.life.vel(),
                yaw: one.life.yaw(),
                size: one.life.shown(),
                flies: one.life.flies(),
                crawls: one.life.crawls(),
                hangs: kind.says.hangs,
            })
        })
    }
}

/// The land as one of a kind meets it.
struct Meets<'a> {
    land: Land<'a>,
    rests: Option<&'a BTreeSet<BlockId>>,
}

impl Surroundings for Meets<'_> {
    fn solid(&self, at: Vec3) -> bool {
        self.land.solid(at)
    }

    fn fluid(&self, at: Vec3) -> bool {
        self.land.fluid(at)
    }

    fn rests_in(&self, cell: BlockPos) -> Option<f32> {
        let rests = self.rests?;
        let part = (self.land.world.cell(cell)?.parts()).find(|part| rests.contains(part))?;
        let shape = self.land.blocks.selection(part);
        let top = shape.boxes().iter().map(|one| one.max[1]).max()?;
        Some(f32::from(top) / 16.0)
    }
}

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<Kinds>()
        .init_resource::<files::Reading>()
        .init_resource::<Critters>()
        .add_systems(
            Update,
            (files::ask_again, files::take_again)
                .chain()
                .in_set(ClientSet::Controls),
        )
        .add_systems(
            Update,
            live.run_if(resource_exists::<Blocks>)
                .in_set(ClientSet::Scene)
                // What tells the hour is read there too.
                .after(StartsParticles),
        );
    crate::session::reset_on_leave::<Critters>(app);
}

/// The kinds there may be in this world: those whose names it has.
fn found(kinds: &Kinds, blocks: &Blocks, sky: &Skyward<'_>) -> Vec<Kind> {
    let mut states = BlockKinds::new(&blocks.0);
    let all = kinds.0.iter().filter(|(_, says)| says.most > 0);
    all.filter_map(|(name, says)| {
        let Some(look) = CreatureName::new(&says.look) else {
            warn!("the critter `{name}`: `{}` names no look", says.look);
            return None;
        };
        let places: Vec<_> = (says.appears.iter())
            .map(|appears| Somewhere::found(appears, &mut states, sky.rules()))
            .collect();
        let rests = (says.rests.as_ref()).filter(|rests| !rests.on.is_empty());
        let within = says.appears.iter().map(|appears| appears.within);
        Some(Kind {
            look,
            places,
            rests: rests.map(|rests| states.of(&rests.on)),
            within: within.fold(0.0, f32::max),
            says: Arc::clone(says),
        })
    })
    .collect()
}

/// Has them go about, takes away those that are gone, and brings others.
pub(crate) fn live(
    (time, blocks, world, kinds, settings): (
        Res<'_, Time>,
        Res<'_, Blocks>,
        Res<'_, VoxelWorld>,
        Res<'_, Kinds>,
        Res<'_, CreatureSettings>,
    ),
    sky: Skyward<'_>,
    cameras: Query<'_, '_, &GlobalTransform, With<Camera3d>>,
    players: Query<'_, '_, &SimPos>,
    mut critters: ResMut<'_, Critters>,
) {
    if kinds.is_changed() || blocks.is_changed() || sky.renamed() {
        critters.all.clear();
        critters.kinds = found(&kinds, &blocks, &sky);
    }
    let (Some(eye), Some(maps)) = (cameras.iter().next(), sky.maps()) else {
        return;
    };
    if critters.kinds.is_empty() {
        return;
    }
    let eye = eye.translation();
    let (now, seconds) = (sky.now(), time.delta_secs().min(0.1));
    let land = Land {
        world: &world,
        blocks: &blocks.0,
        light: sky.light(),
    };
    let players: Vec<Vec3> = (players.iter())
        .map(|feet| sub_block_to_vec3(feet.0) + Vec3::Y * MIDDLE)
        .filter(|at| at.distance_squared(eye) < MINDED_WITHIN * MINDED_WITHIN)
        .collect();
    let Critters {
        kinds,
        all,
        count,
        dice,
    } = &mut *critters;

    let mut there = vec![0_usize; kinds.len()];
    all.retain_mut(|one| {
        let Some(kind) = kinds.get(one.kind) else {
            return false;
        };
        let at = one.life.at();
        let far = at.distance(eye);
        if far > KEPT_WITHIN * kind.within || !kind.places.iter().any(|place| place.now(now)) {
            one.life.leave();
        }
        let nearest = (players.iter().copied())
            .min_by(|a, b| (a.distance_squared(at)).total_cmp(&b.distance_squared(at)));
        let meets = Meets {
            land,
            rests: kind.rests.as_deref(),
        };
        one.life.go_on(seconds, &kind.says, &meets, nearest, dice);
        // One left far behind is not seen to go.
        let gone = one.life.gone() || far > 2.0 * KEPT_WITHIN * kind.within;
        if let Some(there) = there.get_mut(one.kind).filter(|_| !gone) {
            *there += 1;
        }
        !gone
    });
    // Fewer are wanted: the last to come go first.
    all.truncate(settings.critters);

    for (number, kind) in kinds.iter().enumerate() {
        let mut there = there.get(number).copied().unwrap_or_default();
        for place in kind.places.iter().filter(|place| place.now(now)) {
            let says = place.says();
            for _ in 0..dice.whole(says.per_s * seconds).min(MOST_DRAWN) {
                if there >= usize::from(kind.says.most) || all.len() >= settings.critters {
                    break;
                }
                let out = APPEARS_FROM + (1.0 - APPEARS_FROM) * dice.share();
                let at = eye + any_way(dice) * says.within * out;
                let light = |pos| land.light?.light(pos);
                if place.may_be(at, now, land, light, maps).is_none() {
                    continue;
                }
                let meets = Meets {
                    land,
                    rests: kind.rests.as_deref(),
                };
                *count = count.wrapping_add(1);
                there += 1;
                all.push(One {
                    id: *count,
                    own: (dice.share() * 256.0) as u8,
                    kind: number,
                    life: Life::new(at, &kind.says, &meets, dice),
                });
            }
        }
    }
}

#[cfg(test)]
mod tests;

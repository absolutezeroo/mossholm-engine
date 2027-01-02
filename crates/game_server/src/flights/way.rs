//! One tick of what flies: its way against the blocks, by the function its watchers draw it with
//! ([`game_sim::step_flight`]), then the bodies on that way, those the mods' scripts have it go through apart, and what
//! becomes of it.

use std::collections::BTreeMap;
use std::num::NonZeroU8;

use bevy::ecs::query::QueryData;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_content::projectiles::{OnBlock, OnBody};
use game_protocol::{
    CreatureId, FlightEnd, FlightId, LyingId, ParticlesStarted, PlayerId, Points, SoundStarted,
    StartsAt,
};
use game_sim::{
    Blocks, Blow, Bodies, FlightBody, FlightMet, Items, LYING_HALF, LyingBody, TICK_HZ, Tick,
    VoxelWorld, flown_into, step_flight, struck,
};
use game_voxel::{Aabb, ChunkPos, SubBlockPos};

use super::asked::{FlightJudge, Meeting, MeetsBody};
use super::rules::{Around, Does, Gives, Harms, Impact};
use super::{Flies, FlightLimits, FlightMetSomething, FlightRules, Flights, Hits, Over};
use crate::creatures::{CreatureJudge, Creatures, Kinds};
use crate::effects::{ParticlesAsked, SoundsAsked};
use crate::gauges::{BodyRules, Source};
use crate::inventory::{Answer, Inventory, ItemSystem, PlayerNow};
use crate::lying::Stuck;
use crate::protected::{Areas, SafeIn, SafePlaces};
use crate::realm::{RealmBlocks, Realms, Turns};
use crate::session::Sessions;
use crate::striking::{Hit, Met, Struck, is_spared, strikes_creature};
use game_persistence::RealmId;

/// The ticks during which what is thrown goes through who throws it: it leaves from their eyes.
const LEAVES_THROWER: u32 = TICK_HZ / 5;

/// The players, by the columns of chunks their boxes are in: whom a flight may meet, without a look at the others.
struct Near(BTreeMap<(i32, i32), Vec<(PlayerId, Entity, Aabb)>>);

impl Near {
    fn of(players: Vec<(PlayerId, Entity, Aabb)>) -> Self {
        let mut near: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for one in players {
            for column in columns(one.2) {
                near.entry(column).or_default().push(one);
            }
        }
        Self(near)
    }

    /// Those in the columns that `region` is in, each once or more.
    fn within(&self, region: Aabb) -> impl Iterator<Item = &(PlayerId, Entity, Aabb)> {
        columns(region)
            .filter_map(|column| self.0.get(&column))
            .flatten()
    }
}

/// The columns of chunks that `region` is in.
fn columns(region: Aabb) -> impl Iterator<Item = (i32, i32)> {
    let (low, high): (ChunkPos, ChunkPos) =
        (region.min.block().chunk(), region.max.block().chunk());
    (low.x..=high.x).flat_map(move |x| (low.z..=high.z).map(move |z| (x, z)))
}

/// What a flight does things to.
struct Reach<'a, 'w, 's> {
    realm: RealmId,
    world: &'a mut VoxelWorld,
    blocks: &'a Blocks,
    bodies: &'a Bodies,
    harms: &'a BodyRules,
    now: Tick,
    areas: Option<&'a Areas>,
    safe: SafeIn<'a>,
    creatures: &'a mut Creatures,
    kinds: &'a Kinds,
    judge: Option<&'a mut CreatureJudge>,
    /// Who is asked before one strikes, if something of it is decided.
    strikes: Option<&'a mut FlightJudge>,
    /// What a player holds: read for who is asked.
    holds: &'a dyn Fn(Entity) -> Option<&'a Inventory>,
    sessions: Option<&'a Sessions>,
    players: &'a mut Struck<'w, 's>,
    particles: &'a mut ParticlesAsked,
    sounds: &'a mut SoundsAsked,
}

/// What flies in a realm, and what it meets and does there.
#[derive(QueryData)]
#[query_data(mutable)]
pub(crate) struct FlownLand {
    flights: &'static mut Flights,
    world: Option<&'static mut RealmBlocks>,
    areas: Option<&'static Areas>,
    creatures: &'static mut Creatures,
    particles: &'static mut ParticlesAsked,
    sounds: &'static mut SoundsAsked,
}

/// What they go by, the same in every realm.
#[derive(SystemParam)]
pub(crate) struct FliesBy<'w> {
    tick: Res<'w, Tick>,
    blocks: Option<Res<'w, Blocks>>,
    items: Option<Res<'w, Items>>,
    bodies: Res<'w, Bodies>,
    harms: Res<'w, BodyRules>,
    rules: Res<'w, FlightRules>,
    creature_kinds: Res<'w, Kinds>,
    sessions: Option<Res<'w, Sessions>>,
}

/// Who is asked of what they do.
type Judges<'w> = (
    Option<ResMut<'w, CreatureJudge>>,
    Option<ResMut<'w, FlightJudge>>,
);

/// One tick of what flies, in each realm.
pub(super) fn fly(
    mut realms: Realms<'_, '_, FlownLand>,
    by: FliesBy<'_>,
    (limits, safe): (Res<'_, FlightLimits>, SafePlaces<'_, '_>),
    mut judges: Judges<'_>,
    mut items: ItemSystem<'_, '_>,
    mut players: Struck<'_, '_>,
    mut commands: Commands<'_, '_>,
    mut turns: Local<'_, Turns>,
) {
    // No more fly than move in a tick, unless the setting came down since.
    let mut room = limits.moved_per_tick;
    for realm in turns.of(&realms) {
        let Some(land) = realms.get_mut(realm) else {
            continue;
        };
        if land.flights.flying.is_empty() {
            continue;
        }
        let with = (&mut items, &mut players, &mut commands);
        // The scripts are asked and told of the main realm alone.
        let mut nobody = (None, None);
        let judges = if realm == RealmId::MAIN {
            &mut judges
        } else {
            &mut nobody
        };
        fly_in(
            (land, realm),
            &by,
            (safe.of(realm), judges),
            with,
            &mut room,
        );
    }
}

/// [`fly`] in one realm, `room` being how many the tick may still move.
fn fly_in(
    (land, realm): (FlownLandItem<'_, '_>, RealmId),
    by: &FliesBy<'_>,
    (safe, (judge, strikes)): (SafeIn<'_>, &mut Judges<'_>),
    (items, players, commands): (
        &mut ItemSystem<'_, '_>,
        &mut Struck<'_, '_>,
        &mut Commands<'_, '_>,
    ),
    room: &mut usize,
) {
    let FlownLandItem {
        mut flights,
        world,
        areas,
        mut creatures,
        mut particles,
        mut sounds,
    } = land;
    let FliesBy {
        tick,
        blocks,
        items: kinds,
        bodies,
        harms,
        rules,
        creature_kinds,
        sessions,
    } = by;
    let (Some(mut world), Some(blocks), Some(kinds)) = (world, blocks, kinds) else {
        return;
    };
    let near = Near::of(players.all(realm, bodies));
    let mut there = Reach {
        realm,
        // Lent to who is asked, and given back as it was: nothing of it changes.
        world: world.bypass_change_detection(),
        blocks,
        bodies,
        harms,
        now: **tick,
        areas,
        safe,
        creatures: &mut creatures,
        kinds: creature_kinds,
        judge: judge.as_deref_mut(),
        strikes: (strikes.as_deref_mut()).filter(|judge| {
            judge
                .0
                .as_ref()
                .is_some_and(|judge| judge.decides_strikes())
        }),
        holds: &|player| items.inventory_of(player),
        sessions: sessions.as_deref(),
        players,
        particles: &mut particles,
        sounds: &mut sounds,
    };
    let flights = &mut *flights;
    let mut turned: Vec<Turned> = Vec::new();
    for (&id, flies) in flights.flying.iter_mut().take(*room) {
        *room -= 1;
        let projectile = flies.launch.projectile;
        let known = kinds.flights().get(projectile).zip(rules.does(projectile));
        let Some(((_, flight), does)) = known else {
            let end = Some((flies.body.at, FlightEnd::Late, None));
            turned.push(Turned {
                id,
                told: Vec::new(),
                end,
            });
            continue;
        };
        flies.age = flies.age.saturating_add(1);
        let (from, chunk) = (flies.body, flies.chunk());
        let turn = step_flight(there.world, blocks, &from, flight);
        let to = turn.map_or(from, |turn| turn.body);
        let mut told = Vec::new();
        let on_body = there.meets_bodies(
            flies,
            (from.at, to.at),
            (flight.size, does),
            &near,
            &mut told,
        );
        let over = u64::from(flies.age) * 1000 / u64::from(TICK_HZ) >= u64::from(flight.lasts_ms);
        let end = if let Some(at) = on_body {
            Some((at, FlightEnd::Body, Some(Ends::of_body(does.on_body))))
        } else if let Some(met) = turn.and_then(|turn| turn.met) {
            there.does(flies, &does.at_block, (to.at, None), &near);
            told.push((to.at, Hits::Block(met.cell, met.face), met.ends));
            met.ends.then(|| {
                (
                    to.at,
                    FlightEnd::Block,
                    Some(Ends::of_block(does.on_block, met)),
                )
            })
        } else if turn.is_none() || over {
            told.push((to.at, Hits::Nothing, true));
            Some((to.at, FlightEnd::Late, Some(Ends::Falls)))
        } else {
            None
        };
        flies.body = to;
        flies.moved_chunk |= flies.chunk() != chunk;
        if !told.is_empty() || end.is_some() {
            turned.push(Turned { id, told, end });
        }
    }
    // Once all of them moved: what the players hold was lent to who is asked until then.
    for Turned { id, told, end } in turned {
        let Some(flies) = flights.flying.get(&id) else {
            continue;
        };
        let launch = flies.launch;
        let lies = end.and_then(|(at, _, ends)| put_down(items, &world, flies, (at, ends?)));
        for (at, what, ends) in told.into_iter().filter(|_| realm == RealmId::MAIN) {
            commands.trigger(FlightMetSomething {
                projectile: launch.projectile,
                item: launch.item,
                by: launch.by.map(|by| by.player),
                at,
                what,
                ends,
                lies: lies.filter(|_| ends),
            });
        }
        if let Some((at, how, _)) = end
            && let Some(flies) = flights.flying.remove(&id)
        {
            flights.over.push(Over { id, flies, at, how });
        }
    }
}

/// What a flight met in the tick, where, each with whether it ended there.
type Told = Vec<(SubBlockPos, Hits, bool)>;

/// What came of the tick of a flight that met something, or is over.
struct Turned {
    id: FlightId,
    told: Told,
    /// Where and how it ended, if it did, and what becomes of its stack: nothing is done to that of one that no pack
    /// knows any more.
    end: Option<(SubBlockPos, FlightEnd, Option<Ends>)>,
}

/// What becomes of the stack that flew.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ends {
    Gone,
    Falls,
    Stays(FlightMet),
}

impl Ends {
    fn of_block(rule: OnBlock, met: FlightMet) -> Self {
        match rule {
            OnBlock::Gone => Self::Gone,
            OnBlock::Falls | OnBlock::Bounces { .. } => Self::Falls,
            OnBlock::Stays => Self::Stays(met),
        }
    }

    /// One that went through as many as it may is gone.
    fn of_body(rule: OnBody) -> Self {
        match rule {
            OnBody::Falls => Self::Falls,
            OnBody::Gone | OnBody::GoesThrough(_) => Self::Gone,
        }
    }
}

/// The stack of `flies` lies at `at`, or is no more, as `ends` says: its number among what lies.
fn put_down(
    items: &mut ItemSystem<'_, '_>,
    world: &VoxelWorld,
    flies: &Flies,
    (at, ends): (SubBlockPos, Ends),
) -> Option<LyingId> {
    let (aloft, by) = flies.launch.aloft.zip(flies.launch.by)?;
    let (middle, stuck) = match ends {
        Ends::Gone => {
            items.spent(&aloft);
            return None;
        }
        Ends::Falls => (at, None),
        Ends::Stays(met) => {
            // Its box touches the block it is stuck in, whatever the size of what flew.
            let [x, y, z] = met.face.offset().map(|along| along * LYING_HALF);
            let middle = SubBlockPos::new(at.x + x, at.y + y, at.z + z);
            let stuck = Stuck {
                cell: met.cell,
                points: points(met.vel),
            };
            (middle, Some(stuck))
        }
    };
    let body = LyingBody::still(SubBlockPos::new(middle.x, middle.y - LYING_HALF, middle.z));
    items.lands(&aloft, (body, stuck), by.player, world)
}

/// The way `vel` goes, as a look: the angles of [`game_sim::FlightBody::thrown`].
fn points(vel: SubBlockPos) -> Points {
    let level = i64::from(vel.x).pow(2) + i64::from(vel.z).pow(2);
    let level = i32::try_from(level.isqrt()).unwrap_or(i32::MAX);
    // Yaw 0 goes to -Z, and grows to -X.
    let yaw = angle(-vel.x, -vel.z);
    // From the level to straight up or down is 127 of a pitch, and a quarter of a turn.
    let up = i32::from(angle(vel.y, level).cast_signed());
    let pitch = i8::try_from((up * 127 / 16_384).clamp(-127, 127)).unwrap_or(0);
    Points { yaw, pitch }
}

/// The angle whose sine is as `up` and whose cosine is as `ahead`, in 1/65536 of a turn: the nearest of those that the
/// integer sines tell apart.
fn angle(up: i32, ahead: i32) -> u16 {
    if (up, ahead) == (0, 0) {
        return 0;
    }
    // The sine of the difference with each angle tried says on which side it is.
    let side = |tried: u16| {
        i64::from(up) * i64::from(game_sim::cos_q16(tried))
            - i64::from(ahead) * i64::from(game_sim::sin_q16(tried))
    };
    let ahead_of = |tried: u16| {
        i64::from(up) * i64::from(game_sim::sin_q16(tried))
            + i64::from(ahead) * i64::from(game_sim::cos_q16(tried))
    };
    // The quarter it is in, then half of what is left at each step.
    let mut low = [0, 1 << 14, 1 << 15, 3 << 14]
        .into_iter()
        .find(|&quarter| side(quarter) >= 0 && ahead_of(quarter) > 0)
        .unwrap_or(0_u16);
    let mut step = 1_u16 << 13;
    while step >= 16 {
        let tried = low.wrapping_add(step);
        if side(tried) >= 0 {
            low = tried;
        }
        step /= 2;
    }
    low
}

impl Reach<'_, '_, '_> {
    /// Strikes the bodies that `flies` meets from one place to another, the nearest first, and says where it stops, if it
    /// does. Each is told once.
    fn meets_bodies(
        &mut self,
        flies: &mut Flies,
        (from, to): (SubBlockPos, SubBlockPos),
        (size, does): (i32, &Does),
        near: &Near,
        told: &mut Told,
    ) -> Option<SubBlockPos> {
        let by = flies.launch.by;
        let own = |player: PlayerId| by.is_some_and(|by| by.player == player);
        // Of nobody, it harms as a trap does; of a player, as their blows do.
        let players = by.is_none() || self.players.harm_each_other(self.realm);
        let region = hull(from, to, size);
        let found = (near.within(region).copied())
            .filter(|&(player, ..)| {
                (players || own(player)) && !(own(player) && flies.age <= LEAVES_THROWER)
            })
            .map(|(player, entity, body)| (Met::Player(player, entity), body));
        let middle = SubBlockPos::new(
            i32::midpoint(from.x, to.x),
            i32::midpoint(from.y, to.y),
            i32::midpoint(from.z, to.z),
        );
        let reach = [(from.x, to.x), (from.y, to.y), (from.z, to.z)]
            .map(|(from, to)| (to - from).abs())
            .into_iter()
            .max()
            .unwrap_or(0);
        let there = self
            .creatures
            .boxes_back((middle, reach + size), 0, (self.kinds, self.bodies))
            // It leaves from the eyes of who threw it, and never comes back to harm it.
            .filter(|(id, _)| !threw(flies, *id))
            .map(|(id, body)| (Met::Creature(id), body));
        let mut met = flown_into((from, to), size, found.chain(there));
        // One in two columns is there twice.
        met.dedup_by_key(|(who, _)| *who);
        for (who, at) in met {
            if flies.through.contains(&who) || flies.let_by.contains(&who) {
                continue;
            }
            match self.lets_strike(flies, (who, at)) {
                Answer::Lets => {
                    flies.through.insert(who);
                }
                Answer::Refuses => {
                    flies.let_by.insert(who);
                    continue;
                }
                // Asked again if it is still in them at the next tick.
                Answer::NotAsked => continue,
            }
            let through = match does.on_body {
                OnBody::GoesThrough(most) => flies.through.len() <= usize::from(most),
                OnBody::Gone | OnBody::Falls => false,
            };
            self.strikes(flies, does.strikes, (who, at), 100);
            self.gives(flies, &does.at_body.gives, who);
            self.does(flies, &does.at_body, (at, Some(who)), near);
            let hits = match who {
                Met::Player(_, player) => Hits::Player(player),
                Met::Creature(id) => Hits::Creature(id),
            };
            told.push((at, hits, !through));
            if !through {
                return Some(at);
            }
        }
        None
    }

    /// What the mods' scripts say of `flies` striking `who`, met at `at`.
    fn lets_strike(&mut self, flies: &Flies, (who, at): (Met, SubBlockPos)) -> Answer {
        let Some(judge) = (self.strikes.as_mut()).and_then(|judge| judge.0.as_mut()) else {
            return Answer::Lets;
        };
        let by = flies.launch.by.map(|by| by.player);
        let (body, struck) = match who {
            Met::Player(player, entity) => (MeetsBody::Player(player), Some(entity)),
            Met::Creature(id) => (MeetsBody::Creature(id), None),
        };
        let thrower = by.and_then(|by| self.sessions?.entity_of(by));
        let read = [thrower, struck.filter(|_| struck != thrower)];
        let players: Vec<PlayerNow<'_>> = (read.into_iter().flatten())
            .filter_map(|player| self.players.now(player, (self.holds)(player)))
            .collect();
        let meeting = Meeting {
            projectile: flies.launch.projectile,
            item: flies.launch.item,
            by,
            at: at.block(),
            body,
            players: &players,
        };
        judge.lets_strike(self.world, self.creatures, &meeting)
    }

    /// Whether where `who` is keeps `flies` from doing anything to them.
    fn spares(&self, flies: &Flies, who: Met) -> bool {
        let feet = match who {
            Met::Player(_, player) => self.players.feet(player),
            Met::Creature(id) => self.creatures.feet(id),
        };
        let Some(feet) = feet else {
            return true;
        };
        match &flies.launch.by {
            // Its own thrower is spared by nothing but a place where nothing harms.
            Some(by) if matches!(who, Met::Player(player, _) if player == by.player) => {
                self.safe.hold(feet)
            }
            Some(by) => is_spared(self.areas, self.safe, by, (who, feet)),
            None => {
                // As the world is now, not as it was when it was thrown.
                let calm = flies.launch.thrower.is_some() && self.creatures.strikes_players == 0;
                self.safe.hold(feet) || calm && matches!(who, Met::Player(..))
            }
        }
    }

    /// Does `harms` to `who`, met at `at`, `percent` of it.
    fn strikes(
        &mut self,
        flies: &Flies,
        harms: Option<Harms>,
        (who, at): (Met, SubBlockPos),
        percent: i64,
    ) {
        let Some(Harms { harm, amount, push }) = harms else {
            return;
        };
        if self.spares(flies, who) {
            return;
        }
        let thrower = flies.launch.thrower;
        let danger = match who {
            Met::Player(..) => thrower.map_or(100, |_| i64::from(self.creatures.strikes_players)),
            Met::Creature(_) => 100,
        };
        let amount =
            i64::from(amount) * i64::from(flies.launch.strength) * percent / 10_000 * danger / 100;
        let amount = i32::try_from(amount).unwrap_or(i32::MAX);
        let Some(kind) = self.harms.kind(harm).filter(|_| amount > 0) else {
            return;
        };
        let push = u16::try_from(i64::from(push) * percent / 100).unwrap_or(push);
        // It pushes the way it flies: away from where it was.
        let vel = flies.body.vel;
        let behind = SubBlockPos::new(
            at.x.saturating_sub(vel.x),
            at.y.saturating_sub(vel.y),
            at.z.saturating_sub(vel.z),
        );
        let yaw = points(vel).yaw;
        let by = flies.launch.by;
        match who {
            Met::Player(_, player) => {
                let source = match (by, thrower) {
                    (Some(by), _) => Source::Player {
                        by: by.player,
                        with: by.with,
                    },
                    (None, Some(_)) => Source::Creature,
                    (None, None) => Source::Script,
                };
                let hit = Hit {
                    harm,
                    amount,
                    source,
                    from: (behind, yaw),
                    push,
                };
                self.players.strike(player, &hit, self.harms, self.now);
            }
            Met::Creature(id) => {
                let taken = match by {
                    Some(by) => {
                        // Long after any request: whose blow it is alone is read, as they are now.
                        let thrower = (self.sessions).and_then(|all| all.entity_of(by.player));
                        let read = thrower.and_then(|one| self.players.now(one, (self.holds)(one)));
                        strikes_creature(
                            self.world,
                            (self.creatures, self.kinds, self.judge.as_deref_mut()),
                            (id, by, Some(read.as_slice())),
                            (kind, amount),
                        )
                    }
                    None => match thrower {
                        Some(by) => (self.creatures).harm_thrown(
                            id,
                            (kind, amount),
                            by,
                            (self.kinds, self.bodies),
                        ),
                        None => (self.creatures)
                            .harm_asked(id, (kind, amount), None, self.kinds)
                            .is_ok(),
                    },
                };
                if taken {
                    self.creatures
                        .push_from(id, (behind, yaw), push, self.kinds);
                }
            }
        }
    }

    /// What `flies` does besides at `at`, where it met `who` if anyone.
    fn does(
        &mut self,
        flies: &Flies,
        impact: &Impact,
        (at, who): (SubBlockPos, Option<Met>),
        near: &Near,
    ) {
        let point = StartsAt::Point(at);
        if let Some(effect) = impact.particles.clone() {
            self.particles.ask(ParticlesStarted { effect, at: point });
        }
        if let Some(sound) = impact.sound.clone() {
            self.sounds.ask(SoundStarted { sound, at: point });
        }
        if let Some(around) = &impact.around {
            self.felt_around(flies, around, (at, who), near);
        }
    }

    /// Those around `at` with nothing between feel `around`: less as they are further.
    fn felt_around(
        &mut self,
        flies: &Flies,
        around: &Around,
        (at, who): (SubBlockPos, Option<Met>),
        near: &Near,
    ) {
        let by = flies.launch.by;
        let players = by.is_none() || self.players.harm_each_other(self.realm);
        let blow = Blow {
            eyes: at,
            yaw: 0,
            pitch: 0,
            reach: around.within,
            arc: 360,
        };
        // One in two columns is there twice: once by their name.
        let everyone: BTreeMap<PlayerId, (Entity, Aabb)> =
            (near.within(hull(at, at, around.within.saturating_mul(2))))
                .filter(|(player, ..)| players || by.is_some_and(|by| by.player == *player))
                .map(|&(player, entity, body)| (player, (entity, body)))
                .collect();
        let everyone = (everyone.into_iter())
            .map(|(player, (entity, body))| (Met::Player(player, entity), body));
        let there = self
            .creatures
            .boxes_back((at, around.within), 0, (self.kinds, self.bodies))
            .filter(|(id, _)| !threw(flies, *id))
            .map(|(id, body)| (Met::Creature(id), body));
        let felt = struck(
            self.world,
            self.blocks,
            &blow,
            everyone.chain(there),
            NonZeroU8::MAX,
        );
        for one in felt {
            // Who it struck is against it, whatever the block behind.
            let far = if Some(one.who) == who { 0 } else { one.far };
            let within = i64::from(around.within.max(1));
            let percent = (within - i64::from(far)).max(0) * 100 / within;
            if percent == 0 {
                continue;
            }
            self.strikes(flies, around.strikes, (one.who, at), percent);
            self.gives(flies, &around.gives, one.who);
        }
    }

    /// Gives `gives` to `who`, if it is a player whom nothing spares.
    fn gives(&mut self, flies: &Flies, gives: &Gives, who: Met) {
        if let Met::Player(_, player) = who
            && !gives.is_empty()
            && !self.spares(flies, who)
        {
            self.players.give(player, gives, self.harms, self.now);
        }
    }
}

/// Whether the creature `id` threw `flies`.
fn threw(flies: &Flies, id: CreatureId) -> bool {
    flies.launch.thrower == Some(id)
}

/// The box that one `size` wide goes through from one place to another.
fn hull(from: SubBlockPos, to: SubBlockPos, size: i32) -> Aabb {
    let body = |at: SubBlockPos| FlightBody {
        at,
        ..FlightBody::default()
    };
    let (one, other) = (body(from).aabb(size), body(to).aabb(size));
    Aabb {
        min: SubBlockPos::new(
            one.min.x.min(other.min.x),
            one.min.y.min(other.min.y),
            one.min.z.min(other.min.z),
        ),
        max: SubBlockPos::new(
            one.max.x.max(other.max.x),
            one.max.y.max(other.max.y),
            one.max.z.max(other.max.z),
        ),
    }
}

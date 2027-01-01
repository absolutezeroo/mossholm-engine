//! The particles there are ([`Pool`]), moved a frame at a time on the main thread. Everything that may
//! grow is bounded: the particles, the emitters that go on, and what contacts and ends start in a frame.
//! What comes past a bound does not come. Particles meet blocks as points, by the blocks' own shapes.

use std::f32::consts::TAU;
use std::sync::Arc;

use bevy::prelude::*;
use game_content::particles::{
    AtBlocks, AtFluids, Blending, ColoredBy, Effect, EffectPlace, Emitter, Facing, FramesPlayed,
    Matters, ParticleLook, Sway,
};
use game_sim::VoxelWorld;
use game_voxel::light::{Light, MAX_LIGHT_LEVEL, SKY};
use game_voxel::{BlockId, BlockPos, BlockRegistry, Face};

use super::dice::Dice;
use super::lately::Lately;
use super::looks::Looks;
use super::paint::{Means, Paint, linear};
use super::tally::{Lap, Row, Tally, Why};
use crate::coords::{block_at, block_min};
use crate::particle_options::{MOST, ParticleSettings, Shine};
use crate::shading::particles::{Piece, Shown, Sprite};
use crate::terrain::light::{TerrainLight, pack_light};

/// The most emitters that wait or go on.
const MOST_SOURCES: usize = 1024;
/// The most effects contacts and ends start in a frame.
const MOST_STARTED: usize = 128;
/// How many particles of a warning that starts may come where the other warnings left no room: enough to be seen, and
/// few enough for twenty that start at once.
const FIRST_SIGN: usize = 6;
/// The longest step, in seconds: past it (a frame that took long) they go slower than time.
const LONGEST: f32 = 0.1;
/// The farthest a particle goes without looking for a block, and how often it looks in a frame.
const REACH: f32 = 0.3;
const LOOKS: usize = 8;
/// The light of a particle that stays in its cell is read again every so many frames.
const LIGHT_FRAMES: u32 = 16;

/// The light of `cell`, given `light_of` a cell. A block that has just been broken still has the light of
/// something solid, none, until the light is worked out again: what flies out of it would be black. So a
/// cell without any has what an open one would have from those around it, which is none too in the dark.
fn light_in(cell: BlockPos, light_of: impl Fn(BlockPos) -> Option<Light>) -> Option<Light> {
    let own = light_of(cell)?;
    if own != Light::default() {
        return Some(own);
    }
    let brightest = Face::ALL.iter().fold(own, |found, &face| {
        let around = light_of(face.neighbor(cell)).unwrap_or_default();
        let mut from = around.map(|level| level.saturating_sub(1));
        if face == Face::PosY && around[SKY] == MAX_LIGHT_LEVEL {
            // The open sky's goes down whole.
            from[SKY] = MAX_LIGHT_LEVEL;
        }
        std::array::from_fn(|channel| found[channel].max(from[channel]))
    });
    Some(brightest)
}

/// Where an effect starts.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Place {
    pub low: Vec3,
    pub high: Vec3,
    /// What `outward` goes away from.
    pub core: Vec3,
    /// The face of the block it is about; any when `None`.
    pub face: Option<Face>,
}

impl Place {
    pub fn point(at: Vec3) -> Self {
        Self::space(at, at)
    }

    pub fn space(low: Vec3, high: Vec3) -> Self {
        Self {
            low,
            high,
            core: low.midpoint(high),
            face: None,
        }
    }

    /// The face `face` of the space from `low` to `high`, just out of it.
    pub fn on(low: Vec3, high: Vec3, face: Face) -> Self {
        const OUT: f32 = 0.02;
        let core = low.midpoint(high);
        let (mut low, mut high) = (low, high);
        let way = Vec3::from_array(face.offset().map(|part| part as f32));
        for axis in 0..3 {
            if way[axis] > 0.0 {
                low[axis] = high[axis] + OUT;
                high[axis] = low[axis];
            } else if way[axis] < 0.0 {
                high[axis] = low[axis] - OUT;
                low[axis] = high[axis];
            }
        }
        Self {
            low,
            high,
            core,
            face: Some(face),
        }
    }

    fn middle(&self) -> Vec3 {
        self.low.midpoint(self.high)
    }

    fn any(&self, dice: &mut Dice) -> Vec3 {
        let share = Vec3::new(dice.share(), dice.share(), dice.share());
        self.low + (self.high - self.low) * share
    }
}

/// An effect that starts.
#[derive(Clone, Debug)]
pub(crate) struct Start {
    pub effect: Arc<Effect>,
    pub place: Place,
    /// The block it is about.
    pub block: Option<BlockId>,
    /// How fast what starts it goes, in blocks a second.
    pub carried: Vec3,
    /// What its counts are multiplied by.
    pub amount: f32,
}

impl Start {
    pub fn new(effect: &Arc<Effect>, place: Place, block: Option<BlockId>) -> Self {
        Self {
            effect: effect.clone(),
            place,
            block,
            carried: Vec3::ZERO,
            amount: 1.0,
        }
    }
}

/// What a particle meets.
pub(crate) trait Ground {
    fn solid(&self, at: Vec3) -> bool;
    fn fluid(&self, at: Vec3) -> bool;
    /// As `character::light::pack_light` has it.
    fn light(&self, cell: BlockPos) -> u32;
}

/// The world the client holds.
#[derive(Clone, Copy)]
pub(crate) struct Land<'a> {
    pub world: &'a VoxelWorld,
    pub blocks: &'a BlockRegistry,
    pub light: Option<&'a TerrainLight>,
}

impl Ground for Land<'_> {
    fn solid(&self, at: Vec3) -> bool {
        let pos = block_at(at);
        let Some(cell) = self.world.cell(pos) else {
            return false;
        };
        let inside = (at - block_min(pos)) * 16.0;
        cell.parts().any(|part| {
            let shape = self.blocks.collision(part);
            if let Some(ramp) = shape.ramp() {
                let [x, _, z] = ramp.toward().offset().map(|axis| axis as f32);
                let (from, to) = ramp.heights();
                let middle = inside - Vec3::splat(8.0);
                let along = (middle.x * x + middle.z * z + 8.0) / 16.0;
                return inside.y <= f32::from(from) + f32::from(to - from) * along;
            }
            shape.boxes().iter().any(|one| {
                (0..3).all(|axis| {
                    let (low, high) = (f32::from(one.min[axis]), f32::from(one.max[axis]));
                    (low..=high).contains(&inside[axis])
                })
            })
        })
    }

    fn fluid(&self, at: Vec3) -> bool {
        let pos = block_at(at);
        self.world
            .fluid(pos)
            .and_then(|fluid| Some((fluid, self.blocks.fluid(fluid)?)))
            .is_some_and(|(fluid, state)| {
                let up = (at.y - at.y.floor()) * 16.0;
                up <= f32::from(state.surface()) || {
                    let over = self.world.fluid(Face::PosY.neighbor(pos));
                    over.and_then(|over| self.blocks.block_type(over))
                        == self.blocks.block_type(fluid)
                }
            })
    }

    fn light(&self, cell: BlockPos) -> u32 {
        pack_light(light_in(cell, |cell| self.light?.light(cell)))
    }
}

/// What particles are made and moved with.
pub(crate) struct Around<'a, G> {
    pub ground: &'a G,
    pub looks: &'a Looks,
    pub paint: Paint<'a>,
    pub settings: &'a ParticleSettings,
    pub eye: Vec3,
}

/// What a particle shows.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Shows {
    Plain,
    Piece(Piece),
    /// The first image of a picture, how many it has, and how many pixels a side they have.
    Picture {
        first: u16,
        images: u16,
        side: u8,
    },
}

/// The rows of the tally: its own effect's, and that of the effect whose particles started it, itself
/// otherwise.
#[derive(Clone, Copy, Debug)]
struct Of {
    own: usize,
    first: usize,
}

/// What is kept, the rest set aside, for who looks at one of them.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Only {
    /// By its name; any when `None`.
    pub effect: Option<String>,
    /// What starts around a point, within so many blocks.
    pub near: Option<(Vec3, f32)>,
}

impl Only {
    pub fn effect(name: String) -> Self {
        Self {
            effect: Some(name),
            near: None,
        }
    }

    fn keeps(&self, start: &Start) -> bool {
        let named = (self.effect.as_ref()).is_none_or(|name| *name == start.effect.name);
        let there = self
            .near
            .is_none_or(|(at, within)| start.place.middle().distance(at) <= within);
        named && there
    }
}

impl std::fmt::Display for Only {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.effect.as_deref().unwrap_or("what starts"))?;
        match self.near {
            Some((at, within)) => write!(
                f,
                " within {within} blocks of {:.1} {:.1} {:.1}",
                at.x, at.y, at.z
            ),
            None => Ok(()),
        }
    }
}

/// An effect, what it came to, and what there is of it now.
#[derive(Clone, Debug)]
pub(crate) struct There {
    pub row: Row,
    pub now: usize,
    /// Those that wait or go on.
    pub emitters: usize,
}

#[derive(Clone, Debug)]
struct Particle {
    of: Of,
    effect: Arc<Effect>,
    emitter: usize,
    block: Option<BlockId>,
    at: Vec3,
    /// In blocks a second, without its sway.
    speed: Vec3,
    age: f32,
    life: f32,
    size: f32,
    /// In radians, and radians a second.
    turn: f32,
    spin: f32,
    color: Vec3,
    shows: Shows,
    /// Its own share of what differs between them: 0 to 1.
    own: f32,
    /// On the ground, or on a fluid.
    rests: bool,
    met: bool,
    /// Whether it was in a fluid.
    wet: bool,
    light: u32,
}

impl Particle {
    fn emitter(&self) -> Option<&Emitter> {
        self.effect.emitters.get(self.emitter)
    }
}

/// An emitter that waits, or goes on.
#[derive(Clone, Debug)]
struct Source {
    of: Of,
    start: Start,
    emitter: usize,
    wait: f32,
    begun: bool,
    left: f32,
    /// How many of its first particles may still come where there is no room for more ([`FIRST_SIGN`]).
    sign: usize,
}

/// What becomes of a particle at a step.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Fate {
    Goes,
    Meets,
    Ends,
}

/// The particles, and what still gives some off.
#[derive(Resource, Default)]
pub(crate) struct Pool {
    all: Vec<Particle>,
    sources: Vec<Source>,
    means: Means,
    dice: Dice,
    frames: u32,
    pub tally: Tally,
    lately: Lately,
    only: Option<Only>,
}

impl Pool {
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.all.len()
    }

    pub fn clear(&mut self) {
        self.all.clear();
        self.sources.clear();
        self.lately.clear();
    }

    /// The blocks are painted otherwise.
    pub fn repaint(&mut self) {
        self.means.forget();
    }

    /// What there is of each effect that was to start in this world, those with the most particles first.
    pub fn there(&self) -> Vec<There> {
        let mut there: Vec<There> = (self.tally.rows().iter())
            .map(|row| There {
                row: row.clone(),
                now: 0,
                emitters: 0,
            })
            .collect();
        for one in &self.all {
            if let Some(there) = there.get_mut(one.of.own) {
                there.now += 1;
            }
        }
        for source in &self.sources {
            if let Some(there) = there.get_mut(source.of.own) {
                there.emitters += 1;
            }
        }
        there.sort_by(|a, b| (b.now, &a.row.name).cmp(&(a.now, &b.row.name)));
        there
    }

    pub fn only(&self) -> Option<&Only> {
        self.only.as_ref()
    }

    /// Sets the others aside, or none. Those there are go: they are of any effect.
    pub fn keep_only(&mut self, only: Option<Only>) {
        if self.only != only {
            self.clear();
            self.only = only;
        }
    }

    /// The effect that gave the particle nearest to where one looks from `eye` toward `ahead`, if one is there.
    pub fn looked_at(&self, eye: Vec3, ahead: Vec3) -> Option<String> {
        /// How far from there it may be: the cosine of ten degrees.
        const NEAR: f32 = 0.985;
        let how = |one: &Particle| (one.at - eye).normalize_or_zero().dot(ahead);
        let nearest = (self.all.iter())
            .map(|one| (how(one), one.of.first))
            .filter(|(how, _)| *how > NEAR)
            .max_by(|(a, _), (b, _)| a.total_cmp(b));
        let row = self.tally.rows().get(nearest?.1)?;
        Some(row.name.clone())
    }

    /// `count` starts of `effect` that did not come so far as here.
    pub fn crowded_out(&mut self, effect: &Effect, count: usize) {
        let row = self.tally.row(effect);
        self.tally.refuse(row, Why::Crowd, count);
    }

    pub fn start<G: Ground>(&mut self, start: &Start, around: &Around<'_, G>) {
        let row = self.tally.row(&start.effect);
        if self.only.as_ref().is_some_and(|only| !only.keeps(start)) {
            self.tally.refuse(row, Why::SetAside, 1);
            return;
        }
        let of = Of {
            own: row,
            first: row,
        };
        self.begin(start, of, around);
    }

    fn begin<G: Ground>(&mut self, start: &Start, of: Of, around: &Around<'_, G>) {
        let away = start.place.middle().distance(around.eye);
        // No number is refused too.
        if !(0.0..=start.effect.seen_from).contains(&away) {
            self.tally.refuse(of.own, Why::TooFar, 1);
            return;
        }
        if around.settings.amount.share() <= 0.0 {
            self.tally.refuse(of.own, Why::Off, 1);
            return;
        }
        let at = start.place.middle();
        if (start.effect.apart).is_some_and(|apart| !self.lately.takes(of.own, at, apart)) {
            self.tally.refuse(of.own, Why::Beside, 1);
            return;
        }
        self.tally.starts(of.own);
        let room = (around.settings).room(MOST_SOURCES, &start.effect, away);
        // Not for what its own particles start, which comes after it.
        let signs = start.effect.matters == Matters::Warning && of.own == of.first;
        let sign = if signs {
            FIRST_SIGN.div_ceil(start.effect.emitters.len().max(1))
        } else {
            0
        };
        for (i, emitter) in start.effect.emitters.iter().enumerate() {
            let wait = emitter.delay_s.at(self.dice.share());
            if wait <= 0.0 && emitter.per_s <= 0.0 {
                self.burst(start, of, i, sign, around);
            } else if self.sources.len() >= room {
                self.tally.refuse(of.own, Why::Emitters, 1);
            } else {
                self.sources.push(Source {
                    of,
                    start: start.clone(),
                    emitter: i,
                    wait,
                    begun: false,
                    left: emitter.lasts_s.at(self.dice.share()),
                    sign,
                });
            }
        }
    }

    /// Those an emitter gives off at once; how many came.
    fn burst<G: Ground>(
        &mut self,
        start: &Start,
        of: Of,
        emitter: usize,
        sign: usize,
        around: &Around<'_, G>,
    ) -> usize {
        let Some(says) = start.effect.emitters.get(emitter) else {
            return 0;
        };
        let count = says.count.at(self.dice.share());
        self.give(start, of, emitter, (count, sign), around)
    }

    /// Gives `count` of them, of which `sign` may come in the places kept for first signs; how many came.
    fn give<G: Ground>(
        &mut self,
        start: &Start,
        of: Of,
        i: usize,
        (count, sign): (f32, usize),
        around: &Around<'_, G>,
    ) -> usize {
        let (settings, effect) = (around.settings, &start.effect);
        let count = (self.dice).whole(count * start.amount * settings.share(effect.matters));
        if count == 0 {
            return 0;
        }
        let away = start.place.middle().distance(around.eye);
        let most = settings.most.min(MOST);
        let last = settings.room(most, effect, away);
        // The last places are for the first sign of each warning: those that came first would else take them all.
        let room = if effect.matters == Matters::Warning {
            last.saturating_sub(settings.first_signs(most))
        } else {
            last
        };
        let left = |room: usize| room.saturating_sub(self.all.len());
        let comes = count.min(left(room)).max(count.min(sign).min(left(last)));
        let before = self.all.len();
        for _ in 0..comes {
            if let Some(one) = self.make(start, of, i, around) {
                self.all.push(one);
            }
        }
        let born = self.all.len() - before;
        self.tally.born(of.own, born);
        self.tally.refuse(of.own, Why::Room, count - comes);
        self.tally.refuse(of.own, Why::Nothing, comes - born);
        born
    }

    fn make<G: Ground>(
        &mut self,
        start: &Start,
        of: Of,
        i: usize,
        around: &Around<'_, G>,
    ) -> Option<Particle> {
        let says = start.effect.emitters.get(i)?;
        let dice = &mut self.dice;
        let (place, middle) = (&start.place, start.place.middle());
        let from = match says.from {
            EffectPlace::Place => place.any(dice),
            EffectPlace::Middle => middle,
            EffectPlace::Ball { radius, hollow } => {
                let far = if hollow { 1.0 } else { dice.share().cbrt() };
                middle + any_way(dice) * radius * far
            }
            EffectPlace::Box { size: (x, y, z) } => {
                let away = Vec3::new(dice.either(), dice.either(), dice.either());
                middle + away * Vec3::new(x, y, z) / 2.0
            }
            EffectPlace::Ring { radius } => {
                let (z, x) = (dice.share() * TAU).sin_cos();
                middle + Vec3::new(x, 0.0, z) * radius
            }
        };
        let at = from + Vec3::from_array(says.offset);
        let way = match says.toward {
            Some(toward) => about(toward.into(), says.spread_degrees.to_radians(), dice),
            None => any_way(dice),
        };
        let away = (from - place.core).try_normalize();
        let away = away.unwrap_or_else(|| any_way(dice));
        let speed = way * says.speed.at(dice.share())
            + away * says.outward.at(dice.share())
            + start.carried * says.keeps;

        let mut color = Vec3::ONE;
        if !says.colors.is_empty() {
            color = linear(says.colors[dice.below(says.colors.len())]);
        }
        if let Some(block) = start.block {
            color *= match says.colored_by {
                ColoredBy::Itself => Vec3::ONE,
                ColoredBy::Tint => around.paint.tint(block),
                ColoredBy::Block => self.means.of(block, around.paint),
            };
        }
        let shows = match &says.look {
            ParticleLook::Square => Shows::Plain,
            ParticleLook::Block { pixels } => {
                // Of no block: there is nothing to show.
                let (piece, tint) = around.paint.piece(start.block?, place.face, *pixels, dice);
                color *= tint;
                Shows::Piece(piece)
            }
            ParticleLook::Picture {
                texture, frames, ..
            } => {
                let &(first, side) = around.looks.pictures.get(texture)?;
                Shows::Picture {
                    first,
                    images: (*frames).max(1),
                    side,
                }
            }
        };
        Some(Particle {
            of,
            effect: start.effect.clone(),
            emitter: i,
            block: start.block,
            at,
            speed,
            age: 0.0,
            life: says.life_s.at(dice.share()),
            size: says.size.at(dice.share()),
            turn: says.turn_degrees.at(dice.share()).to_radians(),
            spin: says.spin_degrees.at(dice.share()).to_radians(),
            color,
            shows,
            own: dice.share(),
            rests: false,
            met: false,
            wet: says.at_fluids != AtFluids::Through && around.ground.fluid(at),
            light: around.ground.light(block_at(at)),
        })
    }

    /// Goes on by `seconds`.
    pub fn advance<G: Ground>(&mut self, seconds: f32, around: &Around<'_, G>) {
        let seconds = seconds.min(LONGEST);
        self.frames = self.frames.wrapping_add(1);
        self.tally.frame(seconds);
        self.lately.pass(seconds);
        self.go_on(seconds, around);

        let frames = self.frames;
        let tally = &mut self.tally;
        let mut lap = tally.timed.then(Lap::begin);
        let mut started: Vec<(Start, usize)> = Vec::new();
        let mut all = std::mem::take(&mut self.all);
        let mut number = 0_u32;
        all.retain_mut(|one| {
            number = number.wrapping_add(1);
            if let Some(lap) = &mut lap {
                tally.lap(lap, Some(one.of.own));
            }
            let before = block_at(one.at);
            let fate = step(one, seconds, around.ground);
            let cell = block_at(one.at);
            if cell != before || number.wrapping_add(frames).is_multiple_of(LIGHT_FRAMES) {
                one.light = around.ground.light(cell);
            }
            let Some(says) = one.emitter() else {
                return false;
            };
            let mut start = |names: &[String]| {
                for name in names {
                    let Some(effect) = around.looks.particles.effects.get(name) else {
                        continue;
                    };
                    if started.len() < MOST_STARTED {
                        let start = Start::new(effect, Place::point(one.at), one.block);
                        started.push((start, one.of.first));
                    } else {
                        let row = tally.row(effect);
                        tally.refuse(row, Why::Crowd, 1);
                    }
                }
            };
            let first = fate != Fate::Goes && !one.met;
            if first {
                start(&says.at_contact);
            }
            let ended = one.age >= one.life || fate == Fate::Ends;
            if ended {
                start(&says.at_end);
            }
            one.met |= first;
            !ended
        });
        if let Some(lap) = &mut lap {
            tally.lap(lap, None);
        }
        self.all = all;
        for (start, first) in &started {
            // Of the effect that began it: kept with it when the others are set aside.
            let own = self.tally.row(&start.effect);
            self.begin(start, Of { own, first: *first }, around);
        }
    }

    /// The emitters that wait or go on.
    fn go_on<G: Ground>(&mut self, seconds: f32, around: &Around<'_, G>) {
        let mut sources = std::mem::take(&mut self.sources);
        sources.retain_mut(|source| {
            source.wait -= seconds;
            if source.wait > 0.0 {
                return true;
            }
            if !source.begun {
                source.begun = true;
                let (start, of) = (&source.start, source.of);
                let born = self.burst(start, of, source.emitter, source.sign, around);
                source.sign = source.sign.saturating_sub(born);
            }
            let says = source.start.effect.emitters.get(source.emitter);
            let per_s = says.map_or(0.0, |says| says.per_s);
            let time = seconds.min(source.left);
            let count = per_s * time;
            let count = (count, source.sign);
            let born = self.give(&source.start, source.of, source.emitter, count, around);
            source.sign = source.sign.saturating_sub(born);
            source.left -= seconds;
            per_s > 0.0 && source.left > 0.0
        });
        self.sources = sources;
    }

    /// What is drawn of them, seen from `eye`.
    pub fn shown(&self, eye: Vec3, shine: Shine) -> Shown {
        let mut shown = Shown::default();
        let mut blended: Vec<(f32, Sprite)> = Vec::new();
        for one in &self.all {
            let Some(says) = one.emitter() else {
                continue;
            };
            let sprite = sprite(one, says, shine);
            if says.drawn == Blending::Cut {
                shown.cut.push(sprite);
            } else {
                blended.push((one.at.distance_squared(eye), sprite));
            }
        }
        // The farthest first: each is drawn over those behind it.
        blended.sort_unstable_by(|(a, _), (b, _)| b.total_cmp(a));
        shown.blended = blended.into_iter().map(|(_, sprite)| sprite).collect();
        shown
    }
}

/// Any way at all, evenly.
pub(crate) fn any_way(dice: &mut Dice) -> Vec3 {
    let up = dice.either();
    let (z, x) = (dice.share() * TAU).sin_cos();
    let flat = (1.0 - up * up).max(0.0).sqrt();
    Vec3::new(x * flat, up, z * flat)
}

/// Any way within `spread` radians of the unit vector `toward`, evenly.
fn about(toward: Vec3, spread: f32, dice: &mut Dice) -> Vec3 {
    let along = 1.0 - dice.share() * (1.0 - spread.cos());
    let (sin, cos) = (dice.share() * TAU).sin_cos();
    let across = (1.0 - along * along).max(0.0).sqrt();
    let (one, other) = toward.any_orthonormal_pair();
    toward * along + (one * cos + other * sin) * across
}

/// The speed of its movement from side to side, `own` being its share of the ways and of the time.
fn sways(sway: Sway, age: f32, own: f32) -> Vec3 {
    let turns = TAU / sway.every_s;
    // Its ends are `blocks` apart.
    let speed = sway.blocks / 2.0 * turns * (turns * age + own * TAU).cos();
    let (z, x) = (own * TAU * 7.0).sin_cos();
    Vec3::new(x, 0.0, z) * speed
}

/// Moves `one` by `seconds`, unless it rests.
fn step(one: &mut Particle, seconds: f32, ground: &impl Ground) -> Fate {
    one.age += seconds;
    let Some(says) = one.effect.emitters.get(one.emitter) else {
        return Fate::Ends;
    };
    if one.rests {
        return Fate::Goes;
    }
    one.turn += one.spin * seconds;
    one.speed.y -= says.gravity * seconds;
    one.speed *= (-says.drag * seconds).exp();
    let sway = says
        .sway
        .map_or(Vec3::ZERO, |sway| sways(sway, one.age, one.own));
    let way = (one.speed + sway) * seconds;
    let long = way.length();
    if !long.is_finite() {
        return Fate::Ends;
    }
    // Faster than it can look at, it goes less far.
    let looks = ((long / REACH).ceil() as usize).clamp(1, LOOKS);
    let part = way.clamp_length_max(REACH * LOOKS as f32) / looks as f32;
    let through = says.at_blocks == AtBlocks::Through;
    let mut fate = Fate::Goes;
    let mut left = part;
    for _ in 0..looks {
        // What starts inside a block goes out of it.
        if through || !ground.solid(one.at + left) || ground.solid(one.at) {
            one.at += left;
        } else {
            fate = Fate::Meets;
            if says.at_blocks == AtBlocks::Ends {
                return Fate::Ends;
            }
            // Down first: what comes at a slant onto the ground lies on it.
            for axis in [1, 0, 2] {
                let mut only = Vec3::ZERO;
                only[axis] = left[axis];
                if !ground.solid(one.at + only) {
                    one.at += only;
                    continue;
                }
                // Up to it, not from where it saw it.
                for _ in 0..4 {
                    only /= 2.0;
                    if !ground.solid(one.at + only) {
                        one.at += only;
                    }
                }
                match says.at_blocks {
                    AtBlocks::Bounces(share) => {
                        one.speed[axis] *= -share;
                        left[axis] *= -share;
                        if axis == 1 && one.speed.y.abs() < 0.4 && only.y < 0.0 {
                            one.rests = true;
                        }
                    }
                    _ => {
                        one.speed[axis] = 0.0;
                        left[axis] = 0.0;
                        one.rests |= axis == 1 && only.y < 0.0;
                    }
                }
            }
        }
        if one.rests {
            break;
        }
    }
    if says.at_fluids != AtFluids::Through {
        let wet = ground.fluid(one.at);
        if wet != one.wet {
            one.wet = wet;
            if says.at_fluids == AtFluids::Ends {
                return Fate::Ends;
            }
            one.rests = true;
            fate = Fate::Meets;
        }
    }
    fate
}

/// How `one` is drawn now.
fn sprite(one: &Particle, says: &Emitter, shine: Shine) -> Sprite {
    let life = (one.age / one.life).clamp(0.0, 1.0);
    let size = one.size
        * says
            .size_over_life
            .as_ref()
            .map_or(1.0, |size| size.at(life));
    let mut color = one.color;
    if let Some((from, to, share)) =
        (says.color_over_life.as_ref()).and_then(|all| all.around(life))
    {
        color *= linear(from).lerp(linear(to), share);
    }
    let opacity = says
        .opacity_over_life
        .as_ref()
        .map_or(1.0, |all| all.at(life));
    let piece = match one.shows {
        Shows::Plain => None,
        Shows::Piece(piece) => Some((true, piece)),
        Shows::Picture {
            first,
            images,
            side,
        } => {
            let plays = match says.look {
                ParticleLook::Picture { plays, .. } => plays,
                _ => FramesPlayed::One,
            };
            let shown = match plays {
                FramesPlayed::OverLife => life * f32::from(images),
                FramesPlayed::One => one.own * f32::from(images),
                FramesPlayed::PerSecond(rate) => (one.age * shine.images(rate)) % f32::from(images),
            };
            let shown = (shown as u16).min(images - 1);
            let piece = Piece {
                layer: first + shown,
                side,
                ..Piece::default()
            };
            Some((false, piece))
        }
    };
    let axis = match says.facing {
        Facing::Along => {
            let long = one.speed.length();
            let way = one.speed.try_normalize().unwrap_or(Vec3::Y);
            way * (1.0 + long / 4.0).min(8.0)
        }
        _ => Vec3::Y,
    };
    // What comes to lie on the ground stands on it.
    let up = match says.facing {
        Facing::Camera | Facing::Upright
            if says.gravity > 0.0 && says.at_blocks != AtBlocks::Through =>
        {
            size / 2.0
        }
        Facing::Flat => 0.01,
        _ => 0.0,
    };
    let adds = says.drawn == Blending::Add;
    Sprite {
        at: one.at + Vec3::Y * up,
        size,
        axis,
        turn: one.turn,
        color,
        opacity: if adds {
            opacity * shine.added()
        } else {
            opacity
        },
        light: one.light,
        glow: shine.glow(says.glow),
        piece,
        facing: says.facing,
        adds: adds && shine != Shine::Steady,
    }
}

#[cfg(test)]
mod tests;

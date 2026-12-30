//! How one critter goes about ([`Life`]): it flies from place to place, comes down to rest, crawls a little, or hangs
//! where it is, as its file says ([`Critter`]). Seconds and blocks, and chance: nothing of it is the simulation's.

use std::f32::consts::{PI, TAU};

use bevy::math::Vec3;
use game_content::critters::{Between, Crawls, Critter, Flies, Rests};
use game_voxel::BlockPos;

use crate::coords::block_at;
use crate::particles::Dice;

/// How many places it looks at before it gives up finding one.
const LOOKS: usize = 24;
/// How far above it the ground is looked for from, and how far down from there, in blocks.
const LOOKS_FROM: f32 = 3.0;
const LOOKS_DOWN: f32 = 24.0;
/// How long it makes for one place at most, in seconds: something it does not see is in its way.
const GIVES_UP: f32 = 15.0;
/// How long it makes off once somebody came too near, in seconds, and how much faster.
const MAKES_OFF: f32 = 2.5;
const FASTER: f32 = 1.8;
/// How soon it goes the way it wants, turns to it, and is thrown about as it flies, by second.
const TURNS_TO: f32 = 3.0;
const FACES: f32 = 8.0;
const THROWN: f32 = 2.5;
/// How long it takes to come and to go, in seconds: it grows, and shrinks away.
const COMES: f32 = 0.8;
const GOES: f32 = 1.2;
/// How far over what it rests on it is, and how near something holds it, in blocks.
const OVER: f32 = 0.01;
const NEAR: f32 = 0.1;
/// How fast one that has nothing under it comes down, in blocks a second.
const FALLS: f32 = 4.0;
/// How long one rests whose file does not say, in seconds.
const RESTS: Between = Between::new(0.5, 3.0);

/// What a critter meets.
pub(super) trait Surroundings {
    fn solid(&self, at: Vec3) -> bool;
    fn fluid(&self, at: Vec3) -> bool;
    /// How high in `cell` it may rest, from its bottom, when its file names the block there.
    fn rests_in(&self, cell: BlockPos) -> Option<f32>;
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Doing {
    /// To a place, where it rests or goes on.
    Flies {
        to: Vec3,
        rests: bool,
    },
    Crawls {
        to: Vec3,
    },
    Rests,
    Hangs,
}

/// One critter.
#[derive(Clone, Debug)]
pub(super) struct Life {
    at: Vec3,
    /// In blocks a second.
    vel: Vec3,
    /// Where it is turned to, in radians.
    yaw: f32,
    doing: Doing,
    /// Seconds left of what it does.
    left: f32,
    /// Seconds left of its making off.
    makes_off: f32,
    /// How much of itself there is, 0 to 1.
    shown: f32,
    leaves: bool,
    /// How much it is thrown about, 0 to 1, and how long it has been.
    thrown: f32,
    time: f32,
    /// Its own among its kind, 0 to 1.
    own: f32,
}

impl Life {
    /// One that comes to be at `at`, a point of a cell with nothing solid there.
    pub fn new(at: Vec3, says: &Critter, around: &impl Surroundings, dice: &mut Dice) -> Self {
        let mut life = Self {
            at,
            vel: Vec3::ZERO,
            yaw: dice.share() * TAU,
            doing: Doing::Rests,
            left: 0.0,
            makes_off: 0.0,
            shown: 0.0,
            leaves: false,
            thrown: 0.0,
            time: dice.share() * 60.0,
            own: dice.share(),
        };
        if says.hangs {
            // Its feet are at what it hangs from.
            life.at.y = at.y.floor() + 1.0;
            life.doing = Doing::Hangs;
        } else if says.flies.is_some() {
            life.goes_on(says, around, dice);
        } else if let Some(floor) = floor_under(around, at, LOOKS_DOWN) {
            life.at.y = floor + OVER;
        } else {
            life.leaves = true;
        }
        life
    }

    /// Goes on by `seconds`. `from`: the nearest player.
    pub fn go_on(
        &mut self,
        seconds: f32,
        says: &Critter,
        around: &impl Surroundings,
        from: Option<Vec3>,
        dice: &mut Dice,
    ) {
        self.time += seconds;
        self.left -= seconds;
        self.makes_off = (self.makes_off - seconds).max(0.0);
        self.shown = if self.leaves {
            self.shown - seconds / GOES
        } else {
            (self.shown + seconds / COMES).min(1.0)
        };
        if let (Some(from), Some(flies)) = (from, &says.flies)
            && self.makes_off <= 0.0
            && from.distance_squared(self.at) < says.shy * says.shy
        {
            self.make_off(from, flies, dice);
        }
        let mut free = false;
        match self.doing {
            Doing::Flies { to, rests } => {
                if let Some(flies) = &says.flies {
                    free = !rests || self.at.distance_squared(to) > 1.0;
                    self.fly(seconds, (to, rests), (says, flies), around, dice);
                }
            }
            Doing::Crawls { to } => {
                if let Some(crawls) = &says.crawls {
                    self.crawl(seconds, to, (says, crawls), around, dice);
                }
            }
            Doing::Rests => self.rest(seconds, says, around, dice),
            Doing::Hangs => {
                if !around.solid(self.at + Vec3::Y * NEAR) {
                    self.leaves = true;
                }
            }
        }
        let wanted = f32::from(u8::from(free));
        self.thrown += (wanted - self.thrown) * (1.0 - (-THROWN * seconds).exp());
        if self.vel.x.hypot(self.vel.z) > 1e-3 {
            let turn = (self.vel.x.atan2(self.vel.z) + PI - self.yaw + PI).rem_euclid(TAU) - PI;
            self.yaw += turn * (1.0 - (-FACES * seconds).exp());
        }
    }

    /// It goes, and is no more once it is [`Self::gone`].
    pub fn leave(&mut self) {
        self.leaves = true;
    }

    pub fn gone(&self) -> bool {
        self.leaves && self.shown <= 0.0
    }

    pub fn at(&self) -> Vec3 {
        self.at
    }

    /// Where it is drawn, thrown about as `says` says.
    pub fn drawn(&self, says: &Critter) -> Vec3 {
        let sways = says.flies.map_or(0.0, |flies| flies.sways) * self.thrown;
        let t = self.time;
        // Sines that come together only now and then: it is never seen to go round the same way.
        let side = (t * 2.3).sin() + 0.5 * (t * 4.1).sin();
        let up = (t * 5.3).sin() + 0.6 * (t * 3.1).cos();
        let (sin, cos) = self.yaw.sin_cos();
        self.at + Vec3::new(cos * side, up, -sin * side) * (sways * 0.6)
    }

    pub fn vel(&self) -> Vec3 {
        self.vel
    }

    pub fn yaw(&self) -> f32 {
        self.yaw
    }

    /// How much of itself there is, 0 to 1.
    pub fn shown(&self) -> f32 {
        self.shown.clamp(0.0, 1.0)
    }

    pub fn flies(&self) -> bool {
        matches!(self.doing, Doing::Flies { .. })
    }

    pub fn crawls(&self) -> bool {
        matches!(self.doing, Doing::Crawls { .. })
    }

    /// The next thing it does.
    fn goes_on(&mut self, says: &Critter, around: &impl Surroundings, dice: &mut Dice) {
        let on_foot = !self.flies() && around.solid(self.at - Vec3::Y * NEAR);
        if !self.flies() {
            self.vel = Vec3::ZERO;
        }
        if let Some(crawls) = &says.crawls
            && on_foot
            && (says.flies.is_none() || dice.share() < 0.65)
        {
            let far = crawls.far * (0.3 + 0.7 * dice.share());
            let (sin, cos) = (dice.share() * TAU).sin_cos();
            self.doing = Doing::Crawls {
                to: self.at + Vec3::new(sin, 0.0, cos) * far,
            };
            return;
        }
        let Some(flies) = &says.flies else {
            self.stay(says, dice);
            return;
        };
        self.left = GIVES_UP;
        // As often down as on: where nothing is found to rest on, on.
        let down = (says.rests.as_ref()).filter(|_| dice.share() < 0.5);
        if let Some(to) = down.and_then(|rests| self.resting_place(rests, flies, around, dice)) {
            self.doing = Doing::Flies { to, rests: true };
            return;
        }
        for _ in 0..LOOKS {
            let beside = self.beside(flies.far, dice);
            let Some(floor) = floor_under(around, beside + Vec3::Y * LOOKS_FROM, LOOKS_DOWN) else {
                continue;
            };
            let to = Vec3::new(beside.x, floor + flies.up.at(dice.share()), beside.z);
            if !around.solid(to) {
                self.doing = Doing::Flies { to, rests: false };
                return;
            }
        }
        // Shut in, or over nothing known.
        self.leaves = true;
        self.stay(says, dice);
    }

    /// It stays where it is a while.
    fn stay(&mut self, says: &Critter, dice: &mut Dice) {
        let for_s = says.rests.as_ref().map_or(RESTS, |rests| rests.for_s);
        self.left = for_s.at(dice.share());
        self.vel = Vec3::ZERO;
        self.doing = Doing::Rests;
    }

    /// A point `far` blocks away at most, at its height.
    fn beside(&self, far: f32, dice: &mut Dice) -> Vec3 {
        let (sin, cos) = (dice.share() * TAU).sin_cos();
        self.at + Vec3::new(sin, 0.0, cos) * far * (0.25 + 0.75 * dice.share())
    }

    /// Somewhere near it where its file has it rest.
    fn resting_place(
        &self,
        rests: &Rests,
        flies: &Flies,
        around: &impl Surroundings,
        dice: &mut Dice,
    ) -> Option<Vec3> {
        (0..LOOKS).find_map(|_| {
            let beside = self.beside(flies.far, dice);
            let from = beside + Vec3::Y * LOOKS_FROM;
            let y = floor_under(around, from, LOOKS_DOWN)?;
            let floor = Vec3::new(beside.x, y + OVER, beside.z);
            if around.fluid(floor - Vec3::Y * NEAR) {
                return None;
            }
            if rests.on.is_empty() {
                return Some(floor);
            }
            let cell = block_at(floor);
            if let Some(up) = around.rests_in(cell) {
                // What stands there and holds nothing back: on its top, in its middle.
                let top = cell.y as f32 + up + OVER;
                return Some(Vec3::new(floor.x.floor() + 0.5, top, floor.z.floor() + 0.5));
            }
            let under = block_at(floor - Vec3::Y * NEAR);
            around.rests_in(under).map(|_| floor)
        })
    }

    /// Away from `from`, and up.
    fn make_off(&mut self, from: Vec3, flies: &Flies, dice: &mut Dice) {
        let away = Vec3::new(self.at.x - from.x, 0.0, self.at.z - from.z);
        let (sin, cos) = (dice.share() * TAU).sin_cos();
        // Not straight away, nor two of them the same way.
        let away = away.normalize_or_zero() + Vec3::new(sin, 0.0, cos) * 0.6;
        self.makes_off = MAKES_OFF;
        self.left = MAKES_OFF;
        self.doing = Doing::Flies {
            to: self.at + away * flies.far + Vec3::Y * (1.0 + flies.up.most),
            rests: false,
        };
    }

    fn fly(
        &mut self,
        seconds: f32,
        (to, rests): (Vec3, bool),
        (says, flies): (&Critter, &Flies),
        around: &impl Surroundings,
        dice: &mut Dice,
    ) {
        let way = to - self.at;
        let far = way.length();
        let near = if rests { 0.06 } else { 0.4 };
        if far < near {
            if rests {
                self.at = to;
                self.stay(says, dice);
            } else {
                self.goes_on(says, around, dice);
            }
            return;
        }
        if self.left <= 0.0 {
            self.goes_on(says, around, dice);
            return;
        }
        let faster = if self.makes_off > 0.0 { FASTER } else { 1.0 };
        let speed = flies.speed.at(self.own) * faster;
        // It comes down slower and slower.
        let speed = if rests {
            speed.min(0.25 + 1.5 * far)
        } else {
            speed
        };
        let part = 1.0 - (-TURNS_TO * seconds).exp();
        // Near where it comes down, straight there: it would go round it.
        let part = if rests && far < 1.0 { 1.0 } else { part };
        self.vel += (way / far * speed - self.vel) * part;
        let next = self.at + self.vel * seconds;
        if around.solid(next) {
            self.vel *= -0.4;
            self.goes_on(says, around, dice);
            return;
        }
        self.at = next;
    }

    fn crawl(
        &mut self,
        seconds: f32,
        to: Vec3,
        (says, crawls): (&Critter, &Crawls),
        around: &impl Surroundings,
        dice: &mut Dice,
    ) {
        let way = Vec3::new(to.x - self.at.x, 0.0, to.z - self.at.z);
        let step = crawls.speed.at(self.own) * seconds;
        if way.length() <= step {
            self.stay(says, dice);
            return;
        }
        let ahead = way.normalize_or_zero();
        let next = self.at + ahead * step;
        // It neither climbs nor drops.
        if around.solid(next + Vec3::Y * NEAR) || !around.solid(next - Vec3::Y * NEAR) {
            self.stay(says, dice);
            return;
        }
        self.at = next;
        self.vel = ahead * crawls.speed.at(self.own);
    }

    fn rest(&mut self, seconds: f32, says: &Critter, around: &impl Surroundings, dice: &mut Dice) {
        if self.leaves {
            return;
        }
        let held =
            around.solid(self.at - Vec3::Y * NEAR) || around.rests_in(block_at(self.at)).is_some();
        if !held && says.flies.is_none() {
            // What was under it is gone.
            self.at.y -= FALLS * seconds;
            self.leaves = self.left < -LOOKS_DOWN / FALLS;
        } else if !held || self.left <= 0.0 {
            self.goes_on(says, around, dice);
        }
    }
}

/// How high the first solid thing under `from` ends, `down` blocks under it at most, or the surface of the first fluid;
/// `None` when `from` is in something solid, or nothing is under it.
fn floor_under(around: &impl Surroundings, from: Vec3, down: f32) -> Option<f32> {
    const STEP: f32 = 0.25;
    let meets = |y: f32| {
        let at = Vec3::new(from.x, y, from.z);
        around.solid(at) || around.fluid(at)
    };
    if around.solid(from) {
        return None;
    }
    if around.fluid(from) {
        return Some(from.y);
    }
    let steps = (down / STEP) as u16;
    let (mut free, mut met) = (from.y, None);
    for step in 1..=steps {
        let y = from.y - f32::from(step) * STEP;
        if meets(y) {
            met = Some(y);
            break;
        }
        free = y;
    }
    let mut met = met?;
    // To a hundredth of a block.
    for _ in 0..6 {
        let middle = f32::midpoint(free, met);
        if meets(middle) {
            met = middle;
        } else {
            free = middle;
        }
    }
    Some(free)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Flat ground at 0, a roof at 40, something to rest on in one cell of `every`.
    struct Field {
        every: i32,
        ground: bool,
    }

    /// How high what one rests on stands.
    const TOP: f32 = 0.75;

    impl Surroundings for Field {
        fn solid(&self, at: Vec3) -> bool {
            self.ground && at.y <= 0.0 || at.y >= 40.0
        }

        fn fluid(&self, _: Vec3) -> bool {
            false
        }

        fn rests_in(&self, cell: BlockPos) -> Option<f32> {
            let there = cell.y == 0 && (cell.x + 7 * cell.z).rem_euclid(self.every) == 0;
            there.then_some(TOP)
        }
    }

    const FIELD: Field = Field {
        every: 5,
        ground: true,
    };

    fn flies() -> Critter {
        Critter {
            look: "t:it".to_owned(),
            appears: Vec::new(),
            most: 8,
            flies: Some(Flies {
                speed: Between::new(1.0, 2.0),
                up: Between::new(0.5, 2.0),
                far: 6.0,
                sways: 0.3,
            }),
            crawls: None,
            rests: Some(Rests {
                on: vec!["t:some".to_owned()],
                for_s: Between::new(1.0, 3.0),
            }),
            hangs: false,
            shy: 2.5,
        }
    }

    const FRAME: f32 = 1.0 / 60.0;

    /// It goes from one to the next, rests on their tops, never goes through the ground, and does not jump.
    #[test]
    fn it_flies_from_one_to_the_next_and_rests() {
        let (says, mut dice) = (flies(), Dice::new(5));
        for _ in 0..8 {
            let mut life = Life::new(Vec3::new(0.5, 1.5, 0.5), &says, &FIELD, &mut dice);
            let (mut rested, mut flown) = (0, 0.0);
            for _ in 0..60 * 120 {
                let (was, seen) = (life.at(), life.drawn(&says));
                let flew = life.flies();
                life.go_on(FRAME, &says, &FIELD, None, &mut dice);
                flown += was.distance(life.at());
                assert!(was.distance(life.at()) < 0.12, "{life:?}");
                assert!(seen.distance(life.drawn(&says)) < 0.3, "{life:?}");
                assert!(life.at().y > 0.0 && !life.leaves, "{life:?}");
                if flew && !life.flies() {
                    rested += 1;
                    assert!((life.at().y - TOP).abs() < 0.05, "{life:?}");
                    assert!(FIELD.rests_in(block_at(life.at())).is_some());
                }
            }
            assert!(rested >= 5, "{rested}");
            assert!(flown > 40.0, "{flown}");
            assert!((life.shown() - 1.0).abs() < 1e-6);
        }
    }

    #[test]
    fn it_makes_off_from_who_comes_near() {
        let (says, mut dice) = (flies(), Dice::new(9));
        let mut life = Life::new(Vec3::new(0.5, 1.5, 0.5), &says, &FIELD, &mut dice);
        life.at = Vec3::new(0.5, TOP + OVER, 0.5);
        life.stay(&says, &mut dice);
        let who = Vec3::new(2.0, 1.0, 0.5);
        life.go_on(FRAME, &says, &FIELD, Some(who + Vec3::X * 4.0), &mut dice);
        assert!(!life.flies(), "too far to mind");
        for _ in 0..60 * 2 {
            life.go_on(FRAME, &says, &FIELD, Some(who), &mut dice);
        }
        assert!(life.at().distance(who) > says.shy, "{life:?}");
    }

    /// On the ground alone, slowly, and it stays there when nothing is told of where to rest.
    #[test]
    fn one_that_crawls_stays_on_the_ground() {
        let says = Critter {
            flies: None,
            crawls: Some(Crawls {
                speed: Between::one(0.2),
                far: 1.0,
            }),
            rests: None,
            ..flies()
        };
        let mut dice = Dice::new(3);
        let mut life = Life::new(Vec3::new(0.5, 6.5, 0.5), &says, &FIELD, &mut dice);
        let (begun, mut crawled) = (life.at(), 0);
        assert!((0.0..0.03).contains(&begun.y), "{begun}");
        for _ in 0..60 * 60 {
            life.go_on(FRAME, &says, &FIELD, Some(life.at()), &mut dice);
            crawled += u32::from(life.crawls());
            assert!((life.at().y - begun.y).abs() < 1e-4 && !life.flies());
        }
        assert!(crawled > 600, "{crawled}");
    }

    #[test]
    fn one_that_hangs_goes_with_what_held_it() {
        let says = Critter {
            flies: None,
            rests: None,
            hangs: true,
            ..flies()
        };
        let mut dice = Dice::new(3);
        let mut life = Life::new(Vec3::new(0.5, 39.3, 0.5), &says, &FIELD, &mut dice);
        for _ in 0..60 * 5 {
            life.go_on(FRAME, &says, &FIELD, Some(life.at()), &mut dice);
        }
        assert_eq!(life.at(), Vec3::new(0.5, 40.0, 0.5));
        assert!(!life.gone());
        // As if what is over it were dug away.
        life.at.y = 20.0;
        for _ in 0..60 * 2 {
            life.go_on(FRAME, &says, &FIELD, None, &mut dice);
        }
        assert!(life.gone());
    }

    /// Over nothing known it goes, as one that is told to.
    #[test]
    fn it_leaves_where_it_finds_nothing() {
        let nothing = Field {
            every: 5,
            ground: false,
        };
        let (says, mut dice) = (flies(), Dice::new(4));
        let mut lost = Life::new(Vec3::new(0.5, 9.5, 0.5), &says, &nothing, &mut dice);
        let mut told = Life::new(Vec3::new(0.5, 1.5, 0.5), &says, &FIELD, &mut dice);
        told.leave();
        for _ in 0..60 * 3 {
            lost.go_on(FRAME, &says, &nothing, None, &mut dice);
            told.go_on(FRAME, &says, &FIELD, None, &mut dice);
        }
        assert!(lost.gone() && told.gone());
    }

    #[test]
    fn the_floor_is_found_to_a_hundredth() {
        for from in [0.4, 1.3, 7.77, 19.0] {
            let floor = floor_under(&FIELD, Vec3::new(0.5, from, 0.5), LOOKS_DOWN).unwrap();
            assert!((0.0..0.01).contains(&floor), "{from}: {floor}");
        }
        assert_eq!(floor_under(&FIELD, Vec3::Y * 30.0, LOOKS_DOWN), None);
        assert_eq!(floor_under(&FIELD, Vec3::NEG_Y, LOOKS_DOWN), None);
    }
}

//! From what a pack says of a body ([`Body`], outcomes) to what it does in a tick
//! ([`BodyMotion`]): once, when content is installed, by the same integers on the client and the
//! server (ADR 0055).
//!
//! A speed the body reaches, `v`, and the share `m` of it kept each tick give the acceleration
//! that settles nearest to it ([`accel_to`]). It is a whole number of units, so the speed is met
//! to half of `1 / (1 - m)` units: a percent for a body as quick as the engine's, a few for a
//! very slow one. A value left out is the engine's integer, never one derived again: the
//! speeds it stands for are what those integers settle at.

use game_content::bodies::{Body, BodyCan, BodyPosture, BodyRangeError};
use game_voxel::{
    SUB_BLOCK_UNITS,
    fluid::MAX_FLUID_SPEED,
    motion::{MAX_DRAG_SPEED, MAX_MOTION_SPEED},
    surface::{MAX_SLIP, MAX_SURFACE_FACTOR, Surface},
};

use crate::TICK_HZ;
use crate::physics::body::{
    AirMotion, BodyMotion, ClimbMotion, ClingMotion, FallMotion, Feels, FlyMotion, GlideMotion,
    JumpMotion, Modes, PostureBox, Postures, SwimMotion, WalkMotion,
};
use crate::physics::cling::CLING_REACH;
use crate::physics::player::{
    FLY_SPEED_MAX, FLY_SPEED_MIN, INV_SQRT_2, TERMINAL_FALL_SPEED, VERTICAL_DRAG, damp,
    fly_speed_factor, mul_q16, share_of,
};
use crate::physics::surface::{GroundMotion, after_a_tick, apex, per_tick, velocity_to};
use crate::physics::swim::retention;
use crate::physics::trig::Q16_ONE;

/// The most cells one move of a body may read ([`BodyMotion::worst_sweep`]). Of a move, not of a
/// tick: a step up, the ground followed down, a ledge and the room a posture asks for each read
/// some of the same cells again. Provisional, until benched.
pub const MAX_BODY_SWEEP: i32 = 512;

/// Blocks, for a message.
fn to_blocks(units: i32) -> f64 {
    f64::from(units) / f64::from(SUB_BLOCK_UNITS)
}

/// Why a body cannot be.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
pub enum BodyError {
    #[error(transparent)]
    Range(#[from] BodyRangeError),
    /// In 1/4096 of a block (shown in blocks), the engine's own value where the body gives none.
    #[error(
        "`{field}` ({:.3}) is not below the height it goes with ({:.3})",
        to_blocks(*value),
        to_blocks(*height)
    )]
    NotBelowHeight {
        field: &'static str,
        value: i32,
        height: i32,
    },
    /// From rest, it never gets near the speed asked.
    #[error(
        "`{field}` never builds up: too slow for its half-life; raise it, or shorten the half-life"
    )]
    NeverBuildsUp { field: &'static str },
    #[error("one move reads up to {cells} cells, over {MAX_BODY_SWEEP}: smaller, or slower to fly")]
    TooLarge { cells: i32 },
}

impl BodyMotion {
    /// What `body` does in a tick, or everything that is wrong with it.
    pub fn of(body: &Body) -> Result<Self, Vec<BodyError>> {
        // First: the arithmetic below relies on the ranges.
        let mut errors: Vec<BodyError> = body.out_of_range().into_iter().map(Into::into).collect();
        if !errors.is_empty() {
            return Err(errors);
        }
        let (derived, asked) = derive(body);
        let mut lowest = derived.height;
        for (field, one) in [
            ("eyes", Some(derived.standing())),
            ("postures.sneaking.eyes", derived.postures.sneaking),
            ("postures.swimming.eyes", derived.postures.swimming),
            ("postures.flying.eyes", derived.postures.flying),
        ] {
            let Some(PostureBox { height, eyes, .. }) = one else {
                continue;
            };
            lowest = lowest.min(height);
            if eyes >= height {
                errors.push(BodyError::NotBelowHeight {
                    field,
                    value: eyes,
                    height,
                });
            }
        }
        // The engine's own jump where the body gives no height.
        let height = body
            .jump
            .height
            .unwrap_or_else(|| apex(derived.jump.velocity, &derived.fall));
        if let Some(value) = body.jump.min_height.filter(|&least| least > height) {
            errors.push(BodyError::NotBelowHeight {
                field: "jump.min_height",
                value,
                height,
            });
        }
        let step = derived.walk.step_height;
        if step >= lowest {
            errors.push(BodyError::NotBelowHeight {
                field: "walk.step_up",
                value: step,
                height: lowest,
            });
        }
        let slowest = |value| mul_q16(value, fly_speed_factor(FLY_SPEED_MIN));
        let (walk, air, fly) = (&derived.walk, &derived.air, &derived.fly);
        for (field, speed, accel, momentum) in [
            ("walk.speed", asked.walk, walk.accel, walk.momentum),
            (
                "walk.sprint",
                walk.sprint_speed,
                walk.sprint_accel,
                walk.momentum,
            ),
            ("walk.sneak", asked.sneak, walk.sneak_accel, walk.momentum),
            ("air.speed", asked.air, air.accel, air.momentum),
            (
                "fly.speed",
                slowest(asked.fly),
                slowest(fly.accel),
                fly.momentum,
            ),
            (
                "fly.vertical",
                slowest(asked.fly_vertical),
                slowest(fly.vertical_accel),
                fly.momentum,
            ),
            (
                "glide.speed",
                asked.glide,
                derived.glide.accel,
                derived.glide.momentum,
            ),
        ] {
            if !reaches(speed, accel, momentum) {
                errors.push(BodyError::NeverBuildsUp { field });
            }
        }
        // Those that only change another value: asked when they do.
        for (field, share) in [
            ("walk.backward", walk.backward),
            ("walk.sideways", walk.sideways),
        ] {
            let paced = |value| mul_q16(value, share);
            let slow = [(asked.walk, walk.accel), (asked.sneak, walk.sneak_accel)]
                .into_iter()
                .any(|(speed, accel)| !reaches(paced(speed), paced(accel), walk.momentum));
            if share != Q16_ONE && slow {
                errors.push(BodyError::NeverBuildsUp { field });
            }
        }
        for (field, speed, accel) in [
            ("air.sprint", asked.air_sprint, air.sprint_accel),
            ("air.sneak", asked.air_sneak, air.sneak_accel),
        ] {
            if accel != air.accel && !reaches(speed, accel, air.momentum) {
                errors.push(BodyError::NeverBuildsUp { field });
            }
        }
        // From rest, [`damp`] would hold it at its first tick's speed.
        if damp(derived.fall.falling, VERTICAL_DRAG) == 0 {
            errors.push(BodyError::NeverBuildsUp {
                field: "fall.falling",
            });
        }
        let cells = derived.worst_sweep();
        if cells > MAX_BODY_SWEEP {
            errors.push(BodyError::TooLarge { cells });
        }
        if errors.is_empty() {
            Ok(derived)
        } else {
            Err(errors)
        }
    }

    /// The most cells one move of the body reads, whatever its speed, the way it goes and where it
    /// stands in its cells: flying at the fastest level, or walking on the fastest floor with
    /// everything that carries and blows it.
    pub fn worst_sweep(&self) -> i32 {
        let fastest = |accel| mul_q16(accel, fly_speed_factor(FLY_SPEED_MAX));
        let in_flight = top(fastest(self.fly.sprint_accel), self.fly.momentum);
        let blocks = per_tick(MAX_MOTION_SPEED);
        let AirMotion {
            momentum,
            accel,
            sprint_accel,
            sneak_accel,
        } = self.air;
        let in_air = top(accel.max(sprint_accel).max(sneak_accel), momentum)
            .max(top(self.glide.accel, self.glide.momentum));
        // On foot, a floor may carry it too. In a fluid: its stroke, its current and a floor that
        // carries.
        let swims = |share| per_tick(share_of(MAX_FLUID_SPEED, share));
        let stroke = swims(self.swim.speed.max(self.swim.sprint));
        let own = (self.fastest_on_foot() + self.jump.sprint_boost + blocks)
            .max(in_air)
            .max(stroke + swims(self.swim.current) + blocks);
        // Two lifts at right angles.
        let holding_on = self.cling.speed.max(self.cling.sprint) + CLING_REACH;
        let sideways = in_flight.max(own + 2 * blocks).max(holding_on);
        let vertical = top(fastest(self.fly.vertical_accel), self.fly.momentum)
            .max(per_tick(MAX_DRAG_SPEED))
            .max(self.fall.max_speed)
            .max(self.jump.velocity)
            .max(holding_on);
        let Postures {
            sneaking,
            swimming,
            flying,
        } = self.postures;
        [Some(self.standing()), sneaking, swimming, flying]
            .into_iter()
            .flatten()
            // And the row under it, for the boxes rising out of their cells.
            .map(|one| across(2 * one.half_width, sideways) * (cells(one.height + vertical) + 1))
            .max()
            .unwrap_or(0)
    }

    /// A speed it never passes walking by itself, whatever the floor.
    fn fastest_on_foot(&self) -> i32 {
        let speed = self.walk.sprint_speed * i32::from(MAX_SURFACE_FACTOR) / 1000;
        let slipperiest = Surface {
            slip: MAX_SLIP,
            ..Surface::DEFAULT
        };
        let momentum = GroundMotion::on(&self.walk, slipperiest).momentum;
        // A slippery floor settles up to 2 % over (`surface.rs`), and an acceleration rounded up
        // to a whole unit further still: the most on the floor that keeps the most.
        speed + speed / 32 + top(1, momentum)
    }

    const fn standing(&self) -> PostureBox {
        PostureBox {
            half_width: self.half_width,
            height: self.height,
            eyes: self.eyes,
        }
    }
}

/// The speeds a body asks for, in units per tick, that its derived values do not hold.
struct Asked {
    walk: i32,
    sneak: i32,
    air: i32,
    air_sprint: i32,
    air_sneak: i32,
    fly: i32,
    fly_vertical: i32,
    glide: i32,
}

fn derive(body: &Body) -> (BodyMotion, Asked) {
    let own = BodyMotion::DEFAULT;
    let engine_walk = settled(own.walk.accel, own.walk.momentum);
    let walk_speed = body.walk.speed.map_or(engine_walk, per_tick);
    let (walk, sneak_speed) = {
        let momentum = body.walk.half_life_ms.map_or(own.walk.momentum, retention);
        let share = |part, accel| {
            let engine = settled(accel, own.walk.momentum);
            share_of_speed(walk_speed, part, engine, engine_walk)
        };
        let sprint_speed = share(body.walk.sprint, own.walk.sprint_accel);
        let sneak_speed = share(body.walk.sneak, own.walk.sneak_accel);
        let step_height = body.walk.step_up.unwrap_or(own.walk.step_height);
        let walk = WalkMotion {
            momentum,
            accel: accel_to(walk_speed, momentum),
            sprint_accel: accel_to(sprint_speed, momentum),
            sneak_accel: accel_to(sneak_speed, momentum),
            sprint_speed,
            stop_momentum: body.walk.stop_half_life_ms.map_or(momentum, retention),
            backward: body.walk.backward.map_or(own.walk.backward, share_q16),
            sideways: body.walk.sideways.map_or(own.walk.sideways, share_q16),
            step_height,
            // A floor exactly as low as the author says is followed too: a sweep is stopped only by
            // what is nearer than its end. The engine's own stays the integer it always was.
            step_down: body.walk.step_down.or(body.walk.step_up).map_or(
                own.walk.step_down,
                |drop| if drop > 0 { drop + 1 } else { 0 },
            ),
            edge_guard: body.walk.edge_guard.unwrap_or(own.walk.edge_guard),
        };
        (walk, sneak_speed)
    };
    let (air, [air_speed, air_sprint, air_sneak]) = {
        let momentum = body.air.half_life_ms.map_or(own.air.momentum, retention);
        let engine = settled(own.air.accel, own.air.momentum);
        let speed = share_of_speed(walk_speed, body.air.speed, engine, engine_walk);
        let share = |part: Option<u16>| share_of_speed(speed, part, 1, 1);
        let (sprint, sneak) = (share(body.air.sprint), share(body.air.sneak));
        let air = AirMotion {
            momentum,
            accel: accel_to(speed, momentum),
            sprint_accel: accel_to(sprint, momentum),
            sneak_accel: accel_to(sneak, momentum),
        };
        (air, [speed, sprint, sneak])
    };
    let gravity = body.fall.gravity.map_or(own.fall.gravity, gravity_of);
    let fall = FallMotion {
        gravity,
        falling: share_of_speed(gravity, body.fall.falling, 1, 1),
        max_speed: body.fall.max_speed.map_or(own.fall.max_speed, per_tick),
    };
    // The fastest anything moves: 8 blocks need less under the strongest gravity.
    let rising_to = |height: i32| {
        velocity_to(i64::from(height), TERMINAL_FALL_SPEED, |velocity| {
            apex(velocity, &fall)
        })
    };
    let velocity = body.jump.height.map_or(own.jump.velocity, rising_to);
    let jump = JumpMotion {
        velocity,
        // Released on the next tick at the soonest: the jump's own tick is made. Never above the
        // speed the jump then has.
        release: body.jump.min_height.map_or(velocity, |least| {
            rising_to((least - velocity).max(0)).min(after_a_tick(velocity, &fall).max(0))
        }),
        coyote_ticks: body.jump.coyote_ms.map_or(own.jump.coyote_ticks, ticks),
        // The press's own tick counts: at 0 a press on the ground still jumps.
        buffer_ticks: body
            .jump
            .buffer_ms
            .map_or(own.jump.buffer_ticks, |ms| ticks(ms).max(1)),
        sprint_boost: body
            .jump
            .sprint_boost
            .map_or(own.jump.sprint_boost, per_tick),
    };
    let (fly, fly_speed, fly_vertical) = {
        let momentum = body.fly.half_life_ms.map_or(own.fly.momentum, retention);
        let settles = |accel| settled(accel, own.fly.momentum);
        let speed = body
            .fly
            .speed
            .map_or_else(|| settles(own.fly.accel), per_tick);
        let sprint = share_of_speed(
            speed,
            body.fly.sprint,
            settles(own.fly.sprint_accel),
            settles(own.fly.accel),
        );
        let vertical = body
            .fly
            .vertical
            .map_or_else(|| settles(own.fly.vertical_accel), per_tick);
        let fly = FlyMotion {
            momentum,
            accel: accel_to(speed, momentum),
            sprint_accel: accel_to(sprint, momentum),
            vertical_accel: accel_to(vertical, momentum),
        };
        (fly, speed, vertical)
    };
    let (glide, glide_speed) = {
        let momentum = body
            .glide
            .half_life_ms
            .map_or(own.glide.momentum, retention);
        let engine = || settled(own.glide.accel, own.glide.momentum);
        let speed = body.glide.speed.map_or_else(engine, per_tick);
        let glide = GlideMotion {
            momentum,
            accel: accel_to(speed, momentum),
            fall: body.glide.fall.map_or(own.glide.fall, per_tick),
        };
        (glide, speed)
    };
    let cling = {
        let speed = body.cling.speed.map_or(own.cling.speed, per_tick);
        let (sprint, walk) = (own.cling.sprint, own.cling.speed);
        ClingMotion {
            speed,
            sprint: share_of_speed(speed, body.cling.sprint, sprint, walk),
        }
    };
    let filled = |one: BodyPosture, standing: PostureBox| PostureBox {
        half_width: one.half_width.unwrap_or(standing.half_width),
        height: one.height.unwrap_or(standing.height),
        eyes: one.eyes.unwrap_or(standing.eyes),
    };
    let standing = filled(
        BodyPosture {
            half_width: body.half_width,
            height: body.height,
            eyes: body.eyes,
        },
        own.standing(),
    );
    let posture = |one: Option<BodyPosture>| one.map(|one| filled(one, standing));
    let derived = BodyMotion {
        half_width: standing.half_width,
        height: standing.height,
        eyes: standing.eyes,
        reach: body.reach.unwrap_or(own.reach),
        postures: Postures {
            sneaking: posture(body.postures.sneaking),
            swimming: posture(body.postures.swimming),
            flying: posture(body.postures.flying),
        },
        walk,
        air,
        jump,
        fall,
        swim: SwimMotion {
            speed: body.swim.speed.unwrap_or(own.swim.speed),
            sprint: body.swim.sprint.unwrap_or(own.swim.sprint),
            rise: body.swim.rise.unwrap_or(own.swim.rise),
            current: body.swim.current.unwrap_or(own.swim.current),
            sink: body.swim.sink.unwrap_or(own.swim.sink),
            wade_depth: body.swim.wade_depth.unwrap_or(own.swim.wade_depth),
            ledge_reach: body.swim.ledge_reach.unwrap_or(own.swim.ledge_reach),
            ledge_kick: body.swim.ledge_kick.map_or(own.swim.ledge_kick, per_tick),
        },
        climb: ClimbMotion {
            up: body.climb.up.unwrap_or(own.climb.up),
            down: body.climb.down.unwrap_or(own.climb.down),
            sideways: body.climb.sideways.unwrap_or(own.climb.sideways),
            sneak_down: body.climb.sneak_down.unwrap_or(own.climb.sneak_down),
        },
        cling,
        fly,
        glide,
        feels: Feels {
            slip: body.feels.slip.unwrap_or(own.feels.slip),
            bounce: body.feels.bounce.unwrap_or(own.feels.bounce),
            drag: body.feels.drag.unwrap_or(own.feels.drag),
            carries: body.feels.carries.unwrap_or(own.feels.carries),
            lift: body.feels.lift.unwrap_or(own.feels.lift),
        },
        can: modes(&body.can),
        // By what lasts on it alone.
        lent: Modes::NONE,
    };
    let asked = Asked {
        walk: walk_speed,
        sneak: sneak_speed,
        air: air_speed,
        air_sprint,
        air_sneak,
        fly: fly_speed,
        fly_vertical,
        glide: glide_speed,
    };
    (derived, asked)
}

/// Every mode but those `can` says no to, and [`Modes::CLING`] only if it says yes.
fn modes(can: &BodyCan) -> Modes {
    let BodyCan {
        walk,
        sprint,
        sneak,
        jump,
        climb,
        swim,
        fly,
        noclip,
        glide,
        cling,
    } = *can;
    let every = if cling == Some(true) {
        Modes::ALL
    } else {
        Modes::ALL.without(Modes::CLING)
    };
    [
        (walk, Modes::WALK),
        (sprint, Modes::SPRINT),
        (sneak, Modes::SNEAK),
        (jump, Modes::JUMP),
        (climb, Modes::CLIMB),
        (swim, Modes::SWIM),
        (fly, Modes::FLY),
        (noclip, Modes::NOCLIP),
        (glide, Modes::GLIDE),
    ]
    .into_iter()
    .filter(|(answer, _)| *answer == Some(false))
    .fold(every, |modes, (_, mode)| modes.without(mode))
}

/// `part` thousandths of `speed`; the engine's own share, `other` to `base`, when it is left
/// out. To the nearest.
fn share_of_speed(speed: i32, part: Option<u16>, other: i32, base: i32) -> i32 {
    let (part, whole) = part.map_or((other, base), |part| (i32::from(part), 1000));
    // Speeds are at most 36 blocks per second: far from overflowing in 64 bits.
    let (part, whole) = (i64::from(part), i64::from(whole));
    i32::try_from((2 * i64::from(speed) * part + whole) / (2 * whole)).unwrap_or(i32::MAX)
}

/// The speed a body starting at rest settles at when it gains `accel` and keeps `momentum` (Q16)
/// of it each tick, [`damp`]'s rounding included, its floor not ([`builds_up`]): the lowest `v`
/// with `v = v × momentum + accel`.
fn settled(accel: i32, momentum: i32) -> i32 {
    if accel <= 0 {
        return 0;
    }
    let one = i64::from(Q16_ONE);
    let speed = i64::from(accel - 1) * one / (one - i64::from(momentum)) + 1;
    i32::try_from(speed).unwrap_or(i32::MAX)
}

/// A speed no body gaining `accel` a tick passes, whatever way it goes.
fn top(accel: i32, momentum: i32) -> i32 {
    let one = i64::from(Q16_ONE);
    let speed = i64::from(accel) * one / (one - i64::from(momentum)) + 1;
    i32::try_from(speed).unwrap_or(i32::MAX)
}

/// The acceleration that settles nearest to `speed`.
fn accel_to(speed: i32, momentum: i32) -> i32 {
    // `speed` stays itself with this one, so it settles there or a little under; the next one,
    // over.
    let under = speed - mul_q16(speed, momentum);
    let short = speed - settled(under, momentum);
    let past = settled(under + 1, momentum) - speed;
    if speed > 0 && past < short {
        under + 1
    } else {
        under
    }
}

/// Whether a body at rest gaining `accel` gets to about the speed `asked`: [`damp`] stops what is
/// under its floor, so a small gain may be all the speed it ever has, and a gain is a whole number
/// of units, so the nearest one may settle far from a slow speed. None asked for is no fault.
fn builds_up(asked: i32, accel: i32, momentum: i32) -> bool {
    let reached = if damp(accel, momentum) == 0 {
        accel
    } else {
        settled(accel, momentum)
    };
    4 * i64::from(reached) >= 3 * i64::from(asked)
}

/// [`builds_up`] along an axis, and between two.
fn reaches(asked: i32, accel: i32, momentum: i32) -> bool {
    let between = |value| mul_q16(value, INV_SQRT_2);
    builds_up(asked, accel, momentum) && builds_up(between(asked), between(accel), momentum)
}

/// Thousandths as Q16, to the nearest.
fn share_q16(share: u16) -> i32 {
    (i32::from(share) * Q16_ONE + 500) / 1000
}

/// A gravity in thousandths of a block per second each second as units per tick², to the nearest.
fn gravity_of(gravity: u32) -> i32 {
    let per_second = u64::from(gravity) * u64::from(SUB_BLOCK_UNITS.unsigned_abs());
    let ticks = 1000 * u64::from(TICK_HZ).pow(2);
    i32::try_from((2 * per_second + ticks) / (2 * ticks)).unwrap_or(i32::MAX)
}

/// `ms` in ticks, to the nearest.
fn ticks(ms: u16) -> u8 {
    u8::try_from((u32::from(ms) * TICK_HZ + 500) / 1000).unwrap_or(u8::MAX)
}

/// The most cells a length of `units` touches, wherever it starts.
fn cells(units: i32) -> i32 {
    (units + SUB_BLOCK_UNITS - 2) / SUB_BLOCK_UNITS + 1
}

/// The most cells a square of side `width` touches while it moves by `speed`, in the worst
/// direction. For each count along one axis, the least speed reaching it leaves the most for the
/// other: halfway between the axes is not always the worst.
fn across(width: i32, speed: i32) -> i32 {
    let square = |value: i32| i64::from(value) * i64::from(value);
    (cells(width)..=cells(width + speed))
        .map(|along| {
            let needed = ((along - 2) * SUB_BLOCK_UNITS + 2 - width).clamp(0, speed);
            let left = (square(speed) - square(needed)).isqrt();
            along * cells(width + i32::try_from(left).unwrap_or(speed))
        })
        .max()
        .unwrap_or(0)
}

#[cfg(test)]
mod tests;

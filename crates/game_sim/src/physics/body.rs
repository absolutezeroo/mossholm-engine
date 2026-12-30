//! What a body is to the simulation (ADR 0055): its box, its eyes and its reach, and what it does
//! in one tick, in the integers of `player.rs`. Every movement function takes the [`BodyMotion`] it
//! moves, and everything else that measures a player asks [`Bodies`] for the one its [`BodyState`]
//! names, so that a pack's bodies will go through the code that serves the engine's own, [`BodyMotion::DEFAULT`]. `derive.rs`
//! makes one from what a pack says of it.
//!
//! What the vertical velocity loses in a tick is not here (`VERTICAL_DRAG` in `player.rs`): it is
//! no body's own.

use bevy::prelude::*;
use game_content::bodies::{EdgeGuard, PackBodies};
use game_voxel::{Aabb, SubBlockPos};
use serde::{Deserialize, Serialize};

use crate::physics::cling::{CLING_SPEED, CLING_SPRINT};
use crate::physics::derive::BodyError;
use crate::physics::player::{
    AIR_ACCEL, AIR_MOMENTUM, COYOTE_TICKS, FLY_ACCEL, FLY_MOMENTUM, FLY_SPRINT_ACCEL,
    FLY_VERTICAL_ACCEL, GLIDE_ACCEL, GLIDE_FALL, GLIDE_MOMENTUM, GRAVITY, GROUND_MOMENTUM,
    JUMP_BUFFER_TICKS, JUMP_VELOCITY, PLAYER_EYES, PLAYER_HALF_WIDTH, PLAYER_HEIGHT, PLAYER_REACH,
    SNEAK_ACCEL, SPRINT_ACCEL, SPRINT_SPEED, STEP_HEIGHT, TERMINAL_FALL_SPEED, WALK_ACCEL,
};
use crate::physics::swim::{LEDGE_KICK, LEDGE_REACH, WADE_DEPTH};
use crate::physics::trig::Q16_ONE;

/// A body as the simulation moves it. Lengths in 1/4096 of a block, velocities in units per tick,
/// accelerations in units per tick², factors in Q16.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct BodyMotion {
    /// Half of its box's width, on X and on Z: standing, as the two after it, or in the posture
    /// it is held in ([`BodyMotion::held`]).
    pub half_width: i32,
    /// Its box's height.
    pub height: i32,
    /// Its eyes above its feet: its reach starts there, and so does what its player sees.
    pub eyes: i32,
    /// The farthest it edits, from its eyes to the closest point of a block. The client aims
    /// within it; the server adds a slack for latency.
    pub reach: i32,
    pub postures: Postures,
    pub walk: WalkMotion,
    pub air: AirMotion,
    pub jump: JumpMotion,
    pub fall: FallMotion,
    pub swim: SwimMotion,
    pub climb: ClimbMotion,
    pub cling: ClingMotion,
    pub fly: FlyMotion,
    pub glide: GlideMotion,
    pub feels: Feels,
    pub can: Modes,
    /// The modes something else gives it for a time ([`crate::BodyChange::can`]), which its player may
    /// then use without the server's grant: to fly or to glide. Never of a pack's file, and nothing
    /// where `can` has not the mode.
    pub lent: Modes,
}

/// A box a body takes, and its eyes in it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PostureBox {
    pub half_width: i32,
    pub height: i32,
    pub eyes: i32,
}

/// The postures a body has a box for; without one it keeps the standing box, and the posture is
/// never taken.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Postures {
    /// Holding SNEAK, on foot.
    pub sneaking: Option<PostureBox>,
    /// In a fluid, unless it stands in one shallow enough to wade.
    pub swimming: Option<PostureBox>,
    pub flying: Option<PostureBox>,
}

/// On the ground: what a floor's surface then scales (ADR 0051).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct WalkMotion {
    /// The share of its horizontal velocity it keeps in a tick on ordinary ground; a slippery
    /// floor lengthens its half-life in proportion (`surface.rs`).
    pub momentum: i32,
    pub accel: i32,
    pub sprint_accel: i32,
    pub sneak_accel: i32,
    /// The speed its sprint reaches on ordinary ground, which a block's drag leaves a share of.
    pub sprint_speed: i32,
    /// `momentum` while it asks for no direction.
    pub stop_momentum: i32,
    /// The share of its wish it goes backward at, and sideways, Q16; in the air too.
    pub backward: i32,
    pub sideways: i32,
    /// The highest rise it steps onto without jumping; 0: none.
    pub step_height: i32,
    /// The deepest drop it follows without falling; 0: none.
    pub step_down: i32,
    pub edge_guard: EdgeGuard,
}

/// Off the ground, by its own effort.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct AirMotion {
    /// The share of its horizontal velocity it keeps in a tick.
    pub momentum: i32,
    pub accel: i32,
    pub sprint_accel: i32,
    pub sneak_accel: i32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct JumpMotion {
    /// Its upward velocity in the tick it jumps, from ordinary ground.
    pub velocity: i32,
    /// The fastest it still rises once JUMP is released; at `velocity`, letting go changes nothing.
    pub release: i32,
    /// Ticks after leaving the ground during which it may still jump.
    pub coyote_ticks: u8,
    /// Ticks a press is remembered while it cannot jump, the press's own included.
    pub buffer_ticks: u8,
    /// What a sprinting jump adds to its velocity the way it goes, up to that much over its sprint
    /// that way: jumps in a row do not add up, whatever way they turn.
    pub sprint_boost: i32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FallMotion {
    pub gravity: i32,
    /// `gravity` once it goes down, or stands.
    pub falling: i32,
    /// The fastest it falls.
    pub max_speed: i32,
}

/// In a fluid, whose own motion sets the speeds (ADR 0047).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SwimMotion {
    /// The shares of the fluid's own speeds, in thousandths: its stroke, sprinting, rising, and
    /// what the current carries it at.
    pub speed: u16,
    pub sprint: u16,
    pub rise: u16,
    pub current: u16,
    /// The share of the speed it sinks at by itself; below 0, it floats up.
    pub sink: i16,
    /// The deepest fluid it jumps from as on dry ground, standing on the floor.
    pub wade_depth: i32,
    /// How far up it looks for a way out of the fluid.
    pub ledge_reach: i32,
    /// The upward velocity it leaves the fluid with.
    pub ledge_kick: i32,
}

/// The shares of a block's own climbing speeds, in thousandths.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ClimbMotion {
    pub up: u16,
    pub down: u16,
    pub sideways: u16,
    pub sneak_down: u16,
}

/// Holding on to a solid block (`cling.rs`): the speed it has at once, any way along it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ClingMotion {
    pub speed: i32,
    pub sprint: i32,
}

/// How much of what blocks do to it a body feels, in thousandths (`feels.rs`); 0: nothing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Feels {
    pub slip: u16,
    pub bounce: u16,
    pub drag: u16,
    pub carries: u16,
    pub lift: u16,
}

impl Feels {
    /// Everything, whole.
    pub const ALL: Self = Self {
        slip: 1000,
        bounce: 1000,
        drag: 1000,
        carries: 1000,
        lift: 1000,
    };
}

/// The modes a body is capable of, a bit each.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Modes(u16);

impl Modes {
    pub const NONE: Self = Self(0);
    pub const ALL: Self = Self(u16::MAX);
    pub const WALK: Self = Self(1);
    pub const SPRINT: Self = Self(1 << 1);
    pub const SNEAK: Self = Self(1 << 2);
    pub const JUMP: Self = Self(1 << 3);
    pub const CLIMB: Self = Self(1 << 4);
    pub const SWIM: Self = Self(1 << 5);
    pub const FLY: Self = Self(1 << 6);
    pub const NOCLIP: Self = Self(1 << 7);
    pub const GLIDE: Self = Self(1 << 8);
    /// Holds on to any solid block: the one mode a body has only if its file says so.
    pub const CLING: Self = Self(1 << 9);

    /// These, and `mode`.
    #[must_use]
    pub const fn with(self, mode: Self) -> Self {
        Self(self.0 | mode.0)
    }

    /// These, but for `mode`.
    #[must_use]
    pub const fn without(self, mode: Self) -> Self {
        Self(self.0 & !mode.0)
    }

    pub const fn has(self, mode: Self) -> bool {
        self.0 & mode.0 == mode.0
    }
}

/// Flying at the base speed level, which the others scale.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FlyMotion {
    /// The share of its velocity it keeps in a tick, on every axis.
    pub momentum: i32,
    pub accel: i32,
    pub sprint_accel: i32,
    pub vertical_accel: i32,
}

/// Gliding: going down slowly, and across at a speed of its own.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct GlideMotion {
    /// The share of its horizontal velocity it keeps in a tick.
    pub momentum: i32,
    pub accel: i32,
    /// The fastest it comes down, once it is slowed to it.
    pub fall: i32,
}

impl BodyMotion {
    /// The engine's own body: the ordinary player's.
    pub const DEFAULT: Self = Self {
        half_width: PLAYER_HALF_WIDTH,
        height: PLAYER_HEIGHT,
        eyes: PLAYER_EYES,
        reach: PLAYER_REACH,
        postures: Postures {
            sneaking: None,
            swimming: None,
            flying: None,
        },
        walk: WalkMotion {
            momentum: GROUND_MOMENTUM,
            accel: WALK_ACCEL,
            sprint_accel: SPRINT_ACCEL,
            sneak_accel: SNEAK_ACCEL,
            sprint_speed: SPRINT_SPEED,
            stop_momentum: GROUND_MOMENTUM,
            backward: Q16_ONE,
            sideways: Q16_ONE,
            step_height: STEP_HEIGHT,
            step_down: STEP_HEIGHT,
            edge_guard: EdgeGuard::Never,
        },
        air: AirMotion {
            momentum: AIR_MOMENTUM,
            accel: AIR_ACCEL,
            sprint_accel: AIR_ACCEL,
            sneak_accel: AIR_ACCEL,
        },
        jump: JumpMotion {
            velocity: JUMP_VELOCITY,
            release: JUMP_VELOCITY,
            coyote_ticks: COYOTE_TICKS,
            buffer_ticks: JUMP_BUFFER_TICKS,
            sprint_boost: 0,
        },
        fall: FallMotion {
            gravity: GRAVITY,
            falling: GRAVITY,
            max_speed: TERMINAL_FALL_SPEED,
        },
        swim: SwimMotion {
            speed: 1000,
            sprint: 1000,
            rise: 1000,
            current: 1000,
            sink: 1000,
            wade_depth: WADE_DEPTH,
            ledge_reach: LEDGE_REACH,
            ledge_kick: LEDGE_KICK,
        },
        climb: ClimbMotion {
            up: 1000,
            down: 1000,
            sideways: 1000,
            sneak_down: 1000,
        },
        cling: ClingMotion {
            speed: CLING_SPEED,
            sprint: CLING_SPRINT,
        },
        fly: FlyMotion {
            momentum: FLY_MOMENTUM,
            accel: FLY_ACCEL,
            sprint_accel: FLY_SPRINT_ACCEL,
            vertical_accel: FLY_VERTICAL_ACCEL,
        },
        glide: GlideMotion {
            momentum: GLIDE_MOMENTUM,
            accel: GLIDE_ACCEL,
            fall: GLIDE_FALL,
        },
        feels: Feels::ALL,
        // Any wall would be a way up for a player.
        can: Modes::ALL.without(Modes::CLING),
        lent: Modes::NONE,
    };

    /// Its box, standing at `feet`: the centre of the bottom face.
    pub const fn aabb(&self, feet: SubBlockPos) -> Aabb {
        Aabb::from_feet(feet, self.half_width, self.height)
    }

    /// The box of `posture`; `None`: the standing one.
    const fn posture_box(&self, posture: Posture) -> Option<PostureBox> {
        match posture {
            Posture::Standing => None,
            Posture::Sneaking => self.postures.sneaking,
            Posture::Swimming => self.postures.swimming,
            Posture::Flying => self.postures.flying,
        }
    }

    /// The body with the box and the eyes of `posture`. Of a body as [`Bodies::motion`] gives it,
    /// not of one already held: a missing box is the standing one's.
    #[must_use]
    pub fn held(&self, posture: Posture) -> Self {
        self.posture_box(posture).map_or(*self, |one| Self {
            half_width: one.half_width,
            height: one.height,
            eyes: one.eyes,
            ..*self
        })
    }

    /// The posture for what the body does; standing when it has no box for it.
    pub(crate) fn wanted(&self, flying: bool, swimming: bool, sneaking: bool) -> Posture {
        let posture = if flying {
            Posture::Flying
        } else if swimming {
            Posture::Swimming
        } else if sneaking {
            Posture::Sneaking
        } else {
            Posture::Standing
        };
        if self.posture_box(posture).is_some() {
            posture
        } else {
            Posture::Standing
        }
    }

    /// Whether it jumps where the blocks leave `share` thousandths of its height.
    pub(crate) const fn jumps(&self, share: u16) -> bool {
        share > 0 && self.jump.velocity > 0 && self.can.has(Modes::JUMP)
    }
}

/// Which body a player has and how it holds it (ADR 0055). The body is set by the server and the
/// posture by the simulation; replicated to every client and predicted by its owner, so a rollback
/// replays with the body the server had.
///
/// Wire format: postcard, field order is part of the protocol.
#[derive(Component, Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
pub struct BodyState {
    pub body: BodyId,
    pub posture: Posture,
}

/// A body's place in [`Bodies`], the same on the client and the server: 0, the default, is always
/// the engine's own.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
pub struct BodyId(pub u16);

/// How a body is held: each may have its own box and eyes ([`Postures`]). The simulation takes a
/// larger box only where it is free (`step_player`).
///
/// Wire format: the variant's index; a new one goes at the end.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
pub enum Posture {
    #[default]
    Standing,
    Sneaking,
    Swimming,
    Flying,
}

impl Posture {
    /// Those that may have a box of their own ([`Postures`]).
    pub const OTHERS: [Self; 3] = [Self::Sneaking, Self::Swimming, Self::Flying];
}

/// Every body there is, by [`BodyId`]. The client and the server must hold the same ones, as they
/// must the same blocks: both make them of the content they share ([`Self::of_packs`]).
#[derive(Resource, Clone, PartialEq, Eq, Debug)]
pub struct Bodies {
    engine: BodyMotion,
    /// Those after it, from the id 1.
    others: Vec<BodyMotion>,
    /// Their names (`pack:name`), in the same order.
    names: Vec<String>,
    /// The one players get.
    players: BodyId,
}

impl Default for Bodies {
    fn default() -> Self {
        Self {
            engine: BodyMotion::DEFAULT,
            others: Vec::new(),
            names: Vec::new(),
            players: BodyId::default(),
        }
    }
}

/// A body of a pack that no body can be, with everything wrong with it.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
#[error("body `{name}`: {}", self.problems())]
pub struct PackBodyError {
    pub name: String,
    pub errors: Vec<BodyError>,
}

impl PackBodyError {
    /// What is wrong with it, on one line.
    pub fn problems(&self) -> String {
        let problems: Vec<String> = self.errors.iter().map(ToString::to_string).collect();
        problems.join("; ")
    }
}

/// Every body of the packs that cannot be, at least one. Shown by the first alone: a server may
/// have sent many.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
#[error("{}", self.shown())]
pub struct PackBodyErrors(pub Vec<PackBodyError>);

impl PackBodyErrors {
    fn shown(&self) -> String {
        match self.0.as_slice() {
            [] => String::new(),
            [one] => one.to_string(),
            [first, others @ ..] => format!("{first} (and {} more)", others.len()),
        }
    }
}

impl Bodies {
    /// The engine's body, then those of `packs` in their order, so with the same ids wherever the
    /// same content is loaded; else every one of them that cannot be.
    pub fn of_packs(packs: &PackBodies) -> Result<Self, PackBodyErrors> {
        let mut others = Vec::with_capacity(packs.iter().len());
        let mut bad = Vec::new();
        for (name, body) in packs.iter() {
            match BodyMotion::of(body) {
                Ok(motion) => others.push(motion),
                Err(errors) => bad.push(PackBodyError {
                    name: name.to_owned(),
                    errors,
                }),
            }
        }
        if !bad.is_empty() {
            return Err(PackBodyErrors(bad));
        }
        Ok(Self {
            others,
            names: packs.iter().map(|(name, _)| name.to_owned()).collect(),
            // `MAX_BODIES` is far below the last id.
            players: packs
                .players()
                .map_or_else(BodyId::default, |index| BodyId(index.saturating_add(1))),
            ..Self::default()
        })
    }

    /// The engine's body and `body`, which players get.
    pub fn with_players(body: BodyMotion) -> Self {
        Self {
            others: vec![body],
            players: BodyId(1),
            ..Self::default()
        }
    }

    /// The body `name` names: its full name, or the part after the pack when one body alone has it.
    pub fn named(&self, name: &str) -> Option<BodyId> {
        let mut found = (1_u16..).zip(&self.names).filter(|(_, full)| {
            *full == name || full.split_once(':').is_some_and(|(_, path)| path == name)
        });
        let (id, _) = found.next()?;
        found.next().is_none().then_some(BodyId(id))
    }

    /// The state of a player entering the world.
    pub fn players(&self) -> BodyState {
        BodyState {
            body: self.players,
            posture: Posture::Standing,
        }
    }

    /// The body `state` names, standing, its postures beside: what the simulation moves. The one
    /// players get without a state, the engine's for an id nobody gave (the content hash makes it
    /// the same table on both sides, so this names no index that a peer chose).
    pub fn motion(&self, state: Option<&BodyState>) -> &BodyMotion {
        let BodyId(id) = state.map_or(self.players, |state| state.body);
        usize::from(id)
            .checked_sub(1)
            .and_then(|index| self.others.get(index))
            .unwrap_or(&self.engine)
    }

    /// The body as `state` holds it: what everything that measures a player asks (its box, its
    /// eyes, its reach).
    pub fn of(&self, state: Option<&BodyState>) -> BodyMotion {
        let posture = state.map_or_else(Posture::default, |state| state.posture);
        self.motion(state).held(posture)
    }
}

impl FallMotion {
    /// The slowest upward velocity a bouncing floor gives the body (ADR 0051), a rebound of about
    /// 3 cm under the engine's gravity: below it the body lands instead of trembling on the floor.
    pub const fn min_rebound(&self) -> i32 {
        2 * self.gravity
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Numbered from 1 in the packs' order, the engine's own at 0; one that cannot be is named.
    #[test]
    fn the_bodies_of_packs_are_numbered_after_the_engines() {
        use game_content::bodies::{Body, BodyWalk};
        let slow = Body {
            walk: BodyWalk {
                speed: Some(2000),
                ..BodyWalk::default()
            },
            ..Body::default()
        };
        let list = |last| {
            vec![
                ("a:a".to_owned(), Body::default()),
                ("a:b".to_owned(), last),
            ]
        };
        let packs = PackBodies::new(list(slow), Some(1)).unwrap();
        let bodies = Bodies::of_packs(&packs).unwrap();
        let named = |id| {
            *bodies.motion(Some(&BodyState {
                body: BodyId(id),
                posture: Posture::Standing,
            }))
        };
        assert_eq!(bodies.players().body, BodyId(2));
        assert_eq!(named(0), BodyMotion::DEFAULT);
        // One that says nothing is the engine's, exactly.
        assert_eq!(named(1), BodyMotion::DEFAULT);
        assert_eq!(named(2), BodyMotion::of(&slow).unwrap());
        for (name, id) in [
            ("a:b", Some(2)),
            ("b", Some(2)),
            ("a", Some(1)),
            ("c", None),
        ] {
            assert_eq!(bodies.named(name), id.map(BodyId), "{name}");
        }
        // The end of two names is neither.
        let twice = ["a:x", "b:x"].map(|name| (name.to_owned(), Body::default()));
        let twice = Bodies::of_packs(&PackBodies::new(twice.to_vec(), None).unwrap()).unwrap();
        assert_eq!(twice.named("x"), None);
        assert_eq!(twice.named("b:x"), Some(BodyId(2)));
        assert_eq!(
            Bodies::of_packs(&PackBodies::default()).unwrap(),
            Bodies::default()
        );
        let blind = Body {
            eyes: Some(16_384),
            ..Body::default()
        };
        let packs = PackBodies::new(list(blind), None).unwrap();
        let PackBodyErrors(errors) = Bodies::of_packs(&packs).unwrap_err();
        let [error] = errors.as_slice() else {
            panic!("{errors:?}");
        };
        assert_eq!(error.name, "a:b");
        assert!(
            error
                .to_string()
                .starts_with("body `a:b`: `eyes` (4.000) is not below"),
            "{error}"
        );
    }

    /// The id 0 is the engine's body whatever players get, and an id past the table is no panic.
    #[test]
    fn a_state_names_its_body_and_a_missing_one_is_the_players() {
        let mut tall = BodyMotion::DEFAULT;
        tall.height *= 2;
        let bodies = Bodies::with_players(tall);
        let named = |id| BodyState {
            body: BodyId(id),
            ..BodyState::default()
        };
        assert_eq!(bodies.of(None), tall);
        assert_eq!(bodies.of(Some(&bodies.players())), tall);
        assert_eq!(bodies.of(Some(&named(0))), BodyMotion::DEFAULT);
        for unknown in [2, u16::MAX] {
            assert_eq!(bodies.of(Some(&named(unknown))), BodyMotion::DEFAULT);
        }
        let ordinary = Bodies::default();
        assert_eq!(ordinary.players(), BodyState::default());
        assert_eq!(ordinary.of(None), BodyMotion::DEFAULT);
    }

    /// A posture's box and eyes replace the standing ones, and nothing else; one without a box is
    /// never wanted.
    #[test]
    fn a_posture_changes_the_box_only_where_there_is_one() {
        let low = PostureBox {
            half_width: 1000,
            height: 4000,
            eyes: 3000,
        };
        let mut body = BodyMotion::DEFAULT;
        body.postures.sneaking = Some(low);
        let held = body.held(Posture::Sneaking);
        assert_eq!(
            (held.half_width, held.height, held.eyes),
            (1000, 4000, 3000)
        );
        assert_eq!((held.walk, held.reach), (body.walk, body.reach));
        for posture in [Posture::Standing, Posture::Swimming, Posture::Flying] {
            assert_eq!(body.held(posture), body, "{posture:?}");
        }
        assert_eq!(body.wanted(false, false, true), Posture::Sneaking);
        assert_eq!(body.wanted(true, false, true), Posture::Standing);
        assert_eq!(body.wanted(false, true, true), Posture::Standing);
        let engine = BodyMotion::DEFAULT;
        for keys in 0..8 {
            let wanted = engine.wanted(keys & 1 != 0, keys & 2 != 0, keys & 4 != 0);
            assert_eq!(wanted, Posture::Standing);
        }

        let mut state = Bodies::with_players(body).players();
        state.posture = Posture::Sneaking;
        assert_eq!(Bodies::with_players(body).of(Some(&state)), held);
        assert_eq!(Bodies::with_players(body).motion(Some(&state)), &body);
    }
}

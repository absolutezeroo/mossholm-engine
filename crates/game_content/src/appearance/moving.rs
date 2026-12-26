//! `moving` in an appearance file (ADR 0059): the parts of a block's look that turn, slide or
//! grow, by its state and as time goes. Checked here like the rest of the file, then resolved for
//! each state into the plain numbers of [`game_voxel::appearance::MovingLooks`]; nothing of it is known to the
//! server, which only knows states.

mod check;
mod placed;

use std::collections::BTreeMap;

use game_voxel::appearance::{
    EaseCurve, MAX_MOVING_PARTS, MOVING_UNITS, MovingRender, PoseClip, PoseKey, Stance,
};
use serde::Deserialize;

use super::{FaceName, Textures, Tint};
use crate::blocks::Condition;

pub(super) use check::{check, check_block};
pub(super) use placed::{Part, parts};

/// Most boxes of a moving part.
pub const MAX_PART_BOXES: usize = 8;
/// Most motions of a moving part.
pub const MAX_PART_MOTIONS: usize = 4;
/// Most keys of a motion.
pub const MAX_MOTION_KEYS: usize = 32;
/// How far out of its cell a moving part's box or pivot may be written, in sixteenths of a block.
pub const PART_RANGE: std::ops::RangeInclusive<f64> = -48.0..=64.0;
/// Farthest a moving part slides along an axis, in sixteenths of a block.
pub const MAX_PART_SLIDE: f64 = 48.0;
/// Most a moving part turns about an axis, in degrees.
pub const MAX_PART_TURN: f64 = 3600.0;
/// Most a moving part grows.
pub const MAX_PART_SCALE: f64 = 8.0;
/// Farthest a moving part may ever be from the middle of its cell, in sixteenths of a block.
pub const MAX_PART_REACH: f64 = 128.0;
/// The least and the most time a motion lasts, in milliseconds.
pub const MOTION_MS_RANGE: std::ops::RangeInclusive<u32> = 50..=600_000;
/// The longest way from one state's pose to another's, in milliseconds.
pub const MAX_EASE_MS: u32 = 10_000;
// The validation messages spell them out (`&'static str`).
const _: () = assert!(MAX_MOVING_PARTS == 8 && MAX_PART_BOXES == 8 && MAX_PART_MOTIONS == 4);
const _: () = assert!(MAX_MOTION_KEYS == 32 && MAX_EASE_MS == 10_000);

/// How much farther than its poses say an `ease` of [`PartCurve::Overshoot`] may bring a part, at
/// most, interrupted however often.
const OVERSHOOT: f64 = 1.25;
/// The same of one such key of a motion.
const PAST_A_KEY: f64 = 1.11;

/// One moving part of a block's look, an entry of [`AppearanceEntry::moving`](super::AppearanceEntry::moving). Lengths and
/// places are in sixteenths of a block from the lowest corner of the block's cell, in the
/// block's own frame (its front to the north, ADR 0034), and may have decimals. Its `boxes` are
/// written as they stand unmoved; `turn`, `slide` and `scale` then say how the part is held, the
/// `poses` how in some states, and the `motions` what it does there without an end.
///
/// ```ron
/// moving: [
///     (
///         name: "panel",
///         boxes: [(from: (0, 0, 0), to: (16, 32, 3), textures: all("panel"))],
///         pivot: (14.5, 0, 1.5),
///         poses: [(when: { "open": true }, turn: (0, 90, 0))],
///         ease: (ms: 250),
///     ),
///     (
///         name: "blades",
///         boxes: [(from: (1, 1, -1), to: (15, 15, -1), textures: all("blades"))],
///         render: cutout,
///         motions: [(does: turn(axis: z, ms: 400), scattered: true)],
///     ),
/// ]
/// ```
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MovingPart {
    /// What `on` calls it: `[a-z0-9_]+`, once in a file.
    pub name: String,
    /// The states that have it (as a permutation's condition); every one, without it.
    #[serde(default)]
    pub when: BTreeMap<String, Condition>,
    /// The boxes it is made of, as they stand before it is turned, slid or scaled.
    pub boxes: Vec<PartBox>,
    /// The textures of the boxes that write none; the block's own in that state, without it.
    #[serde(default)]
    pub textures: Option<Textures>,
    /// How its textures' alpha is read; as the block's own look, without it.
    #[serde(default)]
    pub render: Option<PartRender>,
    /// What it turns and grows about: the middle of the cell, without it.
    #[serde(default = "middle")]
    pub pivot: [f64; 3],
    /// Degrees about the block's own x (to its right), y (up) and z (to its back), each
    /// counter-clockwise seen from where the axis points to: about z first, then x, then y.
    #[serde(default)]
    pub turn: [f64; 3],
    /// How far it is moved from where its boxes are written, along the block's own x, y and z.
    #[serde(default)]
    pub slide: [f64; 3],
    /// Times its size, along each axis; 0 flattens it.
    #[serde(default = "own_size")]
    pub scale: [f64; 3],
    /// How it is held in some states: the first entry whose condition a state meets.
    #[serde(default)]
    pub poses: Vec<PartPose>,
    /// How it goes from one state's pose to the next one's; at once, without it.
    #[serde(default)]
    pub ease: PartEase,
    /// What it does as time goes, added to its pose.
    #[serde(default)]
    pub motions: Vec<PartMotion>,
    /// The part, written before it, that carries it: it goes where that one does, its own pose
    /// and motions on top, and is only there with it.
    #[serde(default)]
    pub on: Option<String>,
    /// `false`: it is drawn as written whichever way the block faces. A carried part goes as its
    /// carrier.
    #[serde(default = "yes")]
    pub oriented: bool,
    /// `false`: its faces are all as bright as one that looks up, whichever way they look: for
    /// thin sheets, which no light falls on more from one side than from the other.
    #[serde(default = "yes")]
    pub shaded: bool,
}

/// A box of a [`MovingPart`]; it may be flat along one axis.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartBox {
    /// Its lowest corner.
    pub from: [f64; 3],
    /// Its highest corner. On one axis at most, it may be level with `from`: the box is then a flat
    /// sheet.
    pub to: [f64; 3],
    /// Its own textures; the part's, without it.
    #[serde(default)]
    pub textures: Option<Textures>,
    /// The faces drawn, all six without it: leave out those that never show.
    #[serde(default)]
    pub faces: Option<Vec<FaceName>>,
    /// Where its lowest corner would be for its faces to show the part of their images wanted: as
    /// any face, one shows what of its image lies over it, the image filling the cell. Where it
    /// is, without it.
    #[serde(default)]
    pub painted_from: Option<[f64; 3]>,
    /// As a block's `tint`, for the textures it or its part writes.
    #[serde(default)]
    pub tint: Option<Tint>,
}

/// How the alpha of a moving part's textures is read.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartRender {
    /// Not at all.
    Opaque,
    /// As holes.
    Cutout,
    /// As how opaque each texel is.
    Translucent,
}

/// How a part is held in the states `when` names; what it leaves out is the part's own.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartPose {
    pub when: BTreeMap<String, Condition>,
    #[serde(default)]
    pub turn: Option<[f64; 3]>,
    #[serde(default)]
    pub slide: Option<[f64; 3]>,
    #[serde(default)]
    pub scale: Option<[f64; 3]>,
}

/// `ease: (ms: 250, curve: ease_out)`, see [`MovingPart::ease`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartEase {
    pub ms: u32,
    #[serde(default)]
    pub curve: PartCurve,
}

/// How the way from one place to the next is covered.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartCurve {
    Linear,
    /// Ever faster.
    EaseIn,
    /// Ever slower.
    EaseOut,
    /// Faster, then slower.
    #[default]
    EaseInOut,
    /// At once, at the end.
    Step,
    /// A little past the end, then back.
    Overshoot,
    /// Falling back from the end a few times.
    Bounce,
}

/// What a part does as time goes, an entry of [`MovingPart::motions`].
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartMotion {
    /// The states it does it in; every one, without it.
    #[serde(default)]
    pub when: BTreeMap<String, Condition>,
    /// The movement itself: `turn`, `swing`, `slide`, `grow`, or `keys` for any other.
    pub does: PartMove,
    /// How far into it it starts.
    #[serde(default)]
    pub ahead_ms: u32,
    /// Each block is at its own place in it, by its position.
    #[serde(default)]
    pub scattered: bool,
}

/// The motions there are ([`PartMotion::does`]), each `ms` long, then again.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum PartMove {
    /// `turn(axis: y, ms: 2000)`: round and round. `degrees: -360` turns the other way; one that
    /// is no whole number of turns starts again from the beginning.
    Turn {
        axis: PartAxis,
        ms: u32,
        #[serde(default = "whole_turn")]
        degrees: f64,
        #[serde(default = "steadily")]
        curve: PartCurve,
    },
    /// `swing(axis: x, degrees: 15, ms: 1200)`: from that much one way to as much the other, and
    /// back.
    Swing {
        axis: PartAxis,
        degrees: f64,
        ms: u32,
        #[serde(default)]
        curve: PartCurve,
    },
    /// `slide(by: (0, 2, 0), ms: 800)`: there and back.
    Slide {
        by: [f64; 3],
        ms: u32,
        #[serde(default)]
        curve: PartCurve,
    },
    /// `grow(by: (1.1, 1.1, 1.1), ms: 800)`: to that many times its size, and back.
    Grow {
        by: [f64; 3],
        ms: u32,
        #[serde(default)]
        curve: PartCurve,
    },
    /// `keys(ms: 1000, keys: [(at: 0), (at: 400, turn: (0, 0, 30)), ..])`: any other.
    Keys { ms: u32, keys: Vec<PartKey> },
}

/// How a part is held at a time of [`PartMove::Keys`]. What it leaves out is the key's before it, the
/// first's being no move at all.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartKey {
    /// Milliseconds from the motion's start.
    pub at: u32,
    /// Degrees turned at that time, as the part's own `turn`.
    #[serde(default)]
    pub turn: Option<[f64; 3]>,
    /// How far it is moved at that time, as the part's own `slide`.
    #[serde(default)]
    pub slide: Option<[f64; 3]>,
    /// Times its size at that time, as the part's own `scale`.
    #[serde(default)]
    pub scale: Option<[f64; 3]>,
    /// The way to the next key; the last one's leads to the first, unless it is at the very end.
    #[serde(default = "steadily")]
    pub curve: PartCurve,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartAxis {
    X,
    Y,
    Z,
}

// Compared as the files wrote them; a NaN is refused before anything compares it.
impl Eq for MovingPart {}
impl Eq for PartBox {}
impl Eq for PartPose {}
impl Eq for PartMotion {}
impl Eq for PartMove {}
impl Eq for PartKey {}

fn middle() -> [f64; 3] {
    [8.0; 3]
}

fn own_size() -> [f64; 3] {
    [1.0; 3]
}

fn yes() -> bool {
    true
}

fn whole_turn() -> f64 {
    360.0
}

fn steadily() -> PartCurve {
    PartCurve::Linear
}

impl PartCurve {
    fn curve(self) -> EaseCurve {
        match self {
            Self::Linear => EaseCurve::Linear,
            Self::EaseIn => EaseCurve::EaseIn,
            Self::EaseOut => EaseCurve::EaseOut,
            Self::EaseInOut => EaseCurve::EaseInOut,
            Self::Step => EaseCurve::Step,
            Self::Overshoot => EaseCurve::Overshoot,
            Self::Bounce => EaseCurve::Bounce,
        }
    }
}

impl PartRender {
    fn render(self) -> MovingRender {
        match self {
            Self::Opaque => MovingRender::Opaque,
            Self::Cutout => MovingRender::Cutout,
            Self::Translucent => MovingRender::Translucent,
        }
    }
}

impl PartAxis {
    /// `degrees` about it alone.
    fn turn(self, degrees: f64) -> [f64; 3] {
        let mut turn = [0.0; 3];
        turn[self as usize] = degrees;
        turn
    }
}

/// A held part as its file writes it.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Held {
    turn: [f64; 3],
    slide: [f64; 3],
    scale: [f64; 3],
}

impl Held {
    const STILL: Self = Self {
        turn: [0.0; 3],
        slide: [0.0; 3],
        scale: [1.0; 3],
    };

    fn is_in_range(&self) -> bool {
        // Never true of a NaN.
        self.turn.iter().all(|turn| turn.abs() <= MAX_PART_TURN)
            && self.slide.iter().all(|by| by.abs() <= MAX_PART_SLIDE)
            && self
                .scale
                .iter()
                .all(|scale| (0.0..=MAX_PART_SCALE).contains(scale))
    }

    /// The checked numbers, whole.
    fn stance(&self) -> Stance {
        let thousandths = |value: f64| (value * 1000.0).round() as i32;
        Stance {
            turn: self.turn.map(thousandths),
            slide: self.slide.map(|by| i32::from(units(by))),
            scale: self.scale.map(thousandths),
        }
    }
}

/// A length in sixteenths of a block in the units of the moving parts (checked: it fits).
fn units(sixteenths: f64) -> i16 {
    (sixteenths * f64::from(MOVING_UNITS) / 16.0).round() as i16
}

fn length(of: [f64; 3]) -> f64 {
    of.iter().map(|c| c * c).sum::<f64>().sqrt()
}

fn between(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [b[0] - a[0], b[1] - a[1], b[2] - a[2]]
}

impl PartMotion {
    /// Its length and its keys, each with how far it moves the part.
    fn keys(&self) -> (u32, Vec<(u32, Held, PartCurve)>) {
        // Out to `there`, and back to `here`.
        let back_and_forth = |ms: u32, here: Held, there: Held, curve: PartCurve| {
            let keys = vec![(0, here, curve), (ms / 2, there, curve), (ms, here, curve)];
            (ms, keys)
        };
        let still = Held::STILL;
        match &self.does {
            &PartMove::Turn {
                axis,
                ms,
                degrees,
                curve,
            } => {
                let turned = Held {
                    turn: axis.turn(degrees),
                    ..still
                };
                (ms, vec![(0, still, curve), (ms, turned, curve)])
            }
            &PartMove::Swing {
                axis,
                degrees,
                ms,
                curve,
            } => {
                let [here, there] = [-degrees, degrees].map(|degrees| Held {
                    turn: axis.turn(degrees),
                    ..still
                });
                back_and_forth(ms, here, there, curve)
            }
            &PartMove::Slide { by, ms, curve } => {
                back_and_forth(ms, still, Held { slide: by, ..still }, curve)
            }
            &PartMove::Grow { by, ms, curve } => {
                back_and_forth(ms, still, Held { scale: by, ..still }, curve)
            }
            PartMove::Keys { ms, keys } => {
                let mut held = still;
                let keys = keys.iter().map(|key| {
                    held = Held {
                        turn: key.turn.unwrap_or(held.turn),
                        slide: key.slide.unwrap_or(held.slide),
                        scale: key.scale.unwrap_or(held.scale),
                    };
                    (key.at, held, key.curve)
                });
                (*ms, keys.collect())
            }
        }
    }

    /// What is wrong with it, if anything.
    fn problem(&self) -> Option<&'static str> {
        let (ms, keys) = self.keys();
        if !MOTION_MS_RANGE.contains(&ms) || self.ahead_ms > *MOTION_MS_RANGE.end() {
            return Some("an `ms` of 50 to 600000, an `ahead_ms` of at most 600000");
        }
        if matches!(self.does, PartMove::Keys { .. })
            && (!(2..=MAX_MOTION_KEYS).contains(&keys.len())
                || !keys.is_sorted_by(|a, b| a.0 < b.0)
                || keys.last().is_some_and(|last| last.0 > ms))
        {
            return Some("2 to 32 `keys`, one after the other, none after `ms`");
        }
        (!keys.iter().all(|(_, held, _)| held.is_in_range())).then_some(OUT_OF_RANGE)
    }

    /// The checked motion as the client plays it.
    fn clip(&self) -> PoseClip {
        let (ms, keys) = self.keys();
        PoseClip {
            ms,
            keys: keys
                .into_iter()
                .map(|(at, held, curve)| PoseKey {
                    at,
                    stance: held.stance(),
                    curve: curve.curve(),
                })
                .collect(),
            ahead_ms: self.ahead_ms % ms.max(1),
            scattered: self.scattered,
        }
    }
}

const OUT_OF_RANGE: &str = "at most 3600 degrees, 48 sixteenths of a block, and a scale of 0 to 8";

impl MovingPart {
    /// How it is held in the states no entry of `poses` names.
    fn own(&self) -> Held {
        Held {
            turn: self.turn,
            slide: self.slide,
            scale: self.scale,
        }
    }

    fn posed(&self, pose: &PartPose) -> Held {
        Held {
            turn: pose.turn.unwrap_or(self.turn),
            slide: pose.slide.unwrap_or(self.slide),
            scale: pose.scale.unwrap_or(self.scale),
        }
    }

    /// The textures it writes.
    pub(super) fn written(&self) -> impl Iterator<Item = &Textures> {
        let boxes = self.boxes.iter().filter_map(|one| one.textures.as_ref());
        boxes.chain(&self.textures)
    }

    pub(super) fn written_mut(&mut self) -> impl Iterator<Item = &mut Textures> {
        let boxes = self
            .boxes
            .iter_mut()
            .filter_map(|one| one.textures.as_mut());
        boxes.chain(&mut self.textures)
    }

    /// Whether some box of it shows the block's own textures.
    fn shows_the_blocks(&self) -> bool {
        self.textures.is_none() && self.boxes.iter().any(|one| one.textures.is_none())
    }

    /// Every condition it holds, with where: its own, its poses', its motions'.
    pub(super) fn conditions(
        &self,
    ) -> impl Iterator<Item = (String, &BTreeMap<String, Condition>)> {
        let poses = self.poses.iter().enumerate();
        let motions = self.motions.iter().enumerate();
        std::iter::once(("when".to_owned(), &self.when))
            .chain(poses.map(|(i, pose)| (format!("poses[{i}].when"), &pose.when)))
            .chain(motions.map(|(i, motion)| (format!("motions[{i}].when"), &motion.when)))
    }

    /// The farthest from the middle of the cell, in sixteenths, that a point `radius` away from
    /// its pivot is brought, in any state and at any time.
    fn sweeps(&self, radius: f64) -> f64 {
        let poses = self.poses.iter().map(|pose| self.posed(pose));
        let (mut slide, mut scale) = (0.0_f64, 0.0_f64);
        for held in poses.chain([self.own()]) {
            slide = slide.max(length(held.slide));
            scale = held.scale.into_iter().fold(scale, f64::max);
        }
        for motion in &self.motions {
            let (_, keys) = motion.keys();
            let overshoots = (keys.iter()).any(|(_, _, curve)| *curve == PartCurve::Overshoot);
            let farther = if overshoots { PAST_A_KEY } else { 1.0 };
            let slid = keys.iter().map(|(_, held, _)| length(held.slide));
            slide += farther * slid.fold(0.0, f64::max);
            let scaled = keys.iter().flat_map(|(_, held, _)| held.scale);
            scale *= farther * scaled.fold(1.0, f64::max);
        }
        let overshoots = self.ease.curve == PartCurve::Overshoot;
        let farther = if overshoots { OVERSHOOT } else { 1.0 };
        length(between(middle(), self.pivot)) + farther * (slide + scale * radius)
    }

    /// The farthest a corner of its boxes is from its pivot, as they are written.
    fn radius(&self) -> f64 {
        let corners = self.boxes.iter().flat_map(|one| {
            (0..8_usize).map(move |corner| {
                std::array::from_fn(|axis| {
                    if corner >> axis & 1 == 0 {
                        one.from[axis]
                    } else {
                        one.to[axis]
                    }
                })
            })
        });
        corners
            .map(|corner| length(between(self.pivot, corner)))
            .fold(0.0, f64::max)
    }
}

/// The place of the part that carries `parts[index]`, among those before it.
fn carrier(parts: &[MovingPart], index: usize) -> Option<usize> {
    let on = parts.get(index)?.on.as_ref()?;
    parts.iter().take(index).position(|part| part.name == *on)
}

/// The farthest `parts[index]` ever is from the middle of its cell, in sixteenths.
fn farthest(parts: &[MovingPart], index: usize) -> f64 {
    let Some(part) = parts.get(index) else {
        return 0.0;
    };
    let mut farthest = part.sweeps(part.radius());
    let mut at = index;
    // Each carrier is written before what it carries.
    while let Some((next, carrying)) =
        carrier(parts, at).and_then(|next| Some((next, parts.get(next)?)))
    {
        farthest = carrying.sweeps(farthest + length(between(middle(), carrying.pivot)));
        at = next;
    }
    farthest
}

impl PartBox {
    /// The textures it shows, those it or `part` writes; `None` for the block's own.
    fn shows<'a>(&'a self, part: &'a MovingPart) -> Option<&'a Textures> {
        self.textures.as_ref().or(part.textures.as_ref())
    }

    /// What is wrong with its places, if anything.
    fn problem(&self) -> Option<&'static str> {
        let written = [Some(self.from), Some(self.to), self.painted_from];
        // Never true of a NaN.
        let inside = written
            .into_iter()
            .flatten()
            .flatten()
            .all(|at| PART_RANGE.contains(&at));
        let sizes = between(self.from, self.to);
        let flat = sizes.iter().filter(|&&size| units(size) == 0).count();
        let backwards = sizes.iter().any(|&size| size < 0.0);
        (!inside || backwards || flat > 1).then_some(
            "`from` before `to`, or flat along one axis, and all from -48 to 64 sixteenths of a \
             block",
        )
    }
}

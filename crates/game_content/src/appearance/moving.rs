//! `moving` in an appearance file (ADR 0059): the parts of a block's look that turn, slide or
//! grow, by its state and as time goes. Checked here like the rest of the file, then resolved for
//! each state into the plain numbers of [`game_voxel::MovingLooks`]; nothing of it is known to the
//! server, which only knows states.

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::{
    BlockFlags, BlockId, BlockRegistry, CellTurn, Ease, EaseCurve, Face, MAX_MOVING_PARTS,
    MAX_POSES, MOVING_UNITS, MovingBox, MovingLooks, MovingRender, MovingState, Offset, Pose,
    PoseClip, PoseKey, Stance,
};
use serde::Deserialize;

use super::states::{Drawing, Extras};
use super::{
    AppearanceEntry, Drawn, EntryAt, FaceName, Layers, PackAppearances, TextureSet, Textures, Tint,
    file_name_of, meets, resolve, state_values,
};
use crate::{Condition, ContentError, parse_hex_color};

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

/// One moving part of a block's look, an entry of [`AppearanceEntry::moving`]. Lengths and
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
}

/// A box of a [`MovingPart`]; it may be flat along one axis.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartBox {
    pub from: [f64; 3],
    pub to: [f64; 3],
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
    #[serde(default)]
    pub turn: Option<[f64; 3]>,
    #[serde(default)]
    pub slide: Option<[f64; 3]>,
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

/// The rules of `moving` and `body` that serde cannot check.
pub(super) fn check(
    origin: &EntryAt<'_>,
    entry: &AppearanceEntry,
    textures: &TextureSet,
    errors: &mut Vec<ContentError>,
) {
    let mut wrong = |at: String, expected: &'static str| {
        errors.push(ContentError::OutOfRange { at, expected });
    };
    if entry.moving.len() > MAX_MOVING_PARTS {
        wrong(
            origin.at("moving:", "moving"),
            "at most 8 moving parts in a block",
        );
        return;
    }
    if !entry.body && entry.moving.is_empty() {
        wrong(
            origin.at("body:", "body"),
            "`body: false` with a part in `moving`: nothing else would be drawn",
        );
    }
    if entry.offset.is_some() && !entry.moving.is_empty() {
        wrong(
            origin.at("offset:", "offset"),
            "no `offset` beside `moving`: a part would leave its block",
        );
    }
    for (i, part) in entry.moving.iter().enumerate() {
        let at = |field: &str| {
            let name = format!("name: \"{}\"", part.name);
            origin.at_one(&name, &format!("moving[{i}].{field}"))
        };
        check_part(&entry.moving, i, &at, errors);
        check_paint(origin, entry, part, &at, textures, errors);
    }
}

/// The rules of `parts[index]` about its places and moves; `at` says where a field of it is.
fn check_part(
    parts: &[MovingPart],
    index: usize,
    at: &dyn Fn(&str) -> String,
    errors: &mut Vec<ContentError>,
) {
    let Some(part) = parts.get(index) else {
        return;
    };
    let mut wrong = |field: &str, expected: &'static str| {
        errors.push(ContentError::OutOfRange {
            at: at(field),
            expected,
        });
    };
    let named = |byte: u8| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_');
    let before = parts.iter().take(index);
    if part.name.is_empty()
        || !part.name.bytes().all(named)
        || before.clone().any(|other| other.name == part.name)
    {
        wrong("name", "a name of `[a-z0-9_]+` no other part has");
    }
    if part.on.is_some() && carrier(parts, index).is_none() {
        wrong("on", "the name of a part written before this one");
    }
    if part.on.is_some() && !part.oriented {
        wrong("oriented", "nothing with `on`: a part goes as its carrier");
    }
    if !(1..=MAX_PART_BOXES).contains(&part.boxes.len()) {
        wrong("boxes", "1 to 8 boxes");
    }
    let mut sound = true;
    for (i, one) in part.boxes.iter().enumerate() {
        if let Some(problem) = one.problem() {
            wrong(&format!("boxes[{i}]"), problem);
            sound = false;
        }
        if one.faces.as_ref().is_some_and(Vec::is_empty) {
            wrong(&format!("boxes[{i}].faces"), "at least one face");
        }
    }
    if !part.pivot.iter().all(|at| PART_RANGE.contains(at)) {
        wrong("pivot", "from -48 to 64 sixteenths of a block");
        sound = false;
    }
    if !part.own().is_in_range() {
        wrong("turn", OUT_OF_RANGE);
        sound = false;
    }
    for (i, pose) in part.poses.iter().enumerate() {
        if pose.when.is_empty() || pose.when.values().any(|values| values.0.is_empty()) {
            wrong(
                &format!("poses[{i}].when"),
                "a condition in each entry, with a value for each property",
            );
        }
        if pose.turn.is_none() && pose.slide.is_none() && pose.scale.is_none() {
            wrong(&format!("poses[{i}]"), "a `turn`, a `slide` or a `scale`");
        }
        if !part.posed(pose).is_in_range() {
            wrong(&format!("poses[{i}]"), OUT_OF_RANGE);
            sound = false;
        }
    }
    if part.ease.ms > MAX_EASE_MS {
        wrong("ease", "an `ms` of at most 10000");
    }
    if part.motions.len() > MAX_PART_MOTIONS {
        wrong("motions", "at most 4 motions");
        sound = false;
    }
    for (i, motion) in part.motions.iter().enumerate() {
        if let Some(problem) = motion.problem() {
            wrong(&format!("motions[{i}]"), problem);
            sound = false;
        }
    }
    // A carrier out of range is told at its own line; the sum then says nothing of this part.
    let far = farthest(parts, index);
    if sound && far.is_finite() && far > MAX_PART_REACH {
        wrong(
            "boxes",
            "never farther than 8 blocks from the middle of its cell, slid, grown and carried",
        );
    }
}

/// The rules of what `part` is drawn with.
fn check_paint(
    origin: &EntryAt<'_>,
    entry: &AppearanceEntry,
    part: &MovingPart,
    at: &dyn Fn(&str) -> String,
    textures: &TextureSet,
    errors: &mut Vec<ContentError>,
) {
    for set in part.written() {
        for (_, name, _) in set.slots() {
            if !textures.contains(name) {
                let at = origin.at(&format!("\"{name}\""), "moving");
                errors.push(origin.unknown_texture(at, name));
            }
        }
    }
    // A tile is chosen by the blocks beside it, which a part leaves.
    let tiles = |set: &Textures| {
        set.slots()
            .iter()
            .any(|(_, name, _)| textures.has_tiles(name))
    };
    let own =
        part.shows_the_blocks() && (entry.drawings()).any(|look| look.all_textures().any(&tiles));
    if own || part.written().any(tiles) {
        errors.push(ContentError::OutOfRange {
            at: at("textures"),
            expected: "no texture with tiles on a moving part",
        });
    }
    for (i, one) in part.boxes.iter().enumerate() {
        let Some(tint) = &one.tint else {
            continue;
        };
        if one.shows(part).is_none() {
            errors.push(ContentError::OutOfRange {
                at: at(&format!("boxes[{i}].tint")),
                expected: "a `tint` beside `textures`: the block's own have the block's",
            });
        }
        if tint.faces.is_empty() {
            errors.push(ContentError::EmptyTable(at(&format!(
                "boxes[{i}].tint.faces"
            ))));
        }
        if parse_hex_color(&tint.color).is_none() {
            errors.push(ContentError::InvalidColor {
                at: at(&format!("boxes[{i}].tint.color")),
                value: tint.color.clone(),
            });
        }
    }
}

/// The rules of `moving` and `body` against the block they are the look of.
pub(super) fn check_block(
    origin: &EntryAt<'_>,
    entry: &AppearanceEntry,
    registry: &BlockRegistry,
    errors: &mut Vec<ContentError>,
) {
    let states = || {
        registry
            .ids()
            .filter(|&id| file_name_of(registry, id) == origin.block)
    };
    if !entry.moving.is_empty() && states().any(|id| registry.fluid(id).is_some()) {
        errors.push(ContentError::OutOfRange {
            at: origin.at("moving:", "moving"),
            expected: "no moving part on a fluid",
        });
    }
    if !entry.body && states().any(|id| registry.occluded_faces(id) != 0) {
        errors.push(ContentError::OutOfRange {
            at: origin.at("body:", "body"),
            expected: "`body: false` only on a block that hides none of its neighbours' faces \
                       (`opaque: false`)",
        });
    }
}

/// A checked [`MovingPart`], its textures as layers.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Part {
    when: BTreeMap<String, Condition>,
    boxes: Vec<PlacedBox>,
    render: Option<MovingRender>,
    pivot: [i16; 3],
    own: Stance,
    poses: Vec<(BTreeMap<String, Condition>, Stance)>,
    ease: Ease,
    clips: Vec<(BTreeMap<String, Condition>, PoseClip)>,
    /// Its carrier's place among the parts, a lower one.
    on: Option<usize>,
    oriented: bool,
    reach: u16,
}

#[derive(Clone, PartialEq, Eq, Debug)]
struct PlacedBox {
    min: [i16; 3],
    max: [i16; 3],
    painted_min: [i16; 3],
    /// `None`: the block's own, in each state.
    paint: Option<Drawn>,
    /// The local faces drawn, a bit each (`1 << Face as u8`).
    shown: u8,
}

/// The checked parts of `entry`, in order.
pub(super) fn parts(entry: &AppearanceEntry, layers: &Layers<'_>) -> Vec<Part> {
    let parts = &entry.moving;
    let mut resolved: Vec<Part> = Vec::with_capacity(parts.len());
    for (i, part) in parts.iter().enumerate() {
        let on = carrier(parts, i);
        let oriented = on
            .and_then(|on| resolved.get(on))
            .map_or(part.oriented, |carrying| carrying.oriented);
        resolved.push(Part {
            when: part.when.clone(),
            boxes: part
                .boxes
                .iter()
                .map(|one| one.placed(part, layers))
                .collect(),
            render: part.render.map(PartRender::render),
            pivot: part.pivot.map(units),
            own: part.own().stance(),
            poses: part
                .poses
                .iter()
                .map(|pose| (pose.when.clone(), part.posed(pose).stance()))
                .collect(),
            ease: Ease {
                ms: part.ease.ms,
                curve: part.ease.curve.curve(),
            },
            clips: part
                .motions
                .iter()
                .map(|motion| (motion.when.clone(), motion.clip()))
                .collect(),
            on,
            oriented,
            // Checked: at most `MAX_PART_REACH`.
            reach: farthest(parts, i).ceil().min(MAX_PART_REACH) as u16,
        });
    }
    resolved
}

impl PartBox {
    fn placed(&self, part: &MovingPart, layers: &Layers<'_>) -> PlacedBox {
        let paint = self.shows(part).map(|textures| {
            let look = Drawing {
                textures,
                extras: Extras {
                    tint: self.tint.as_ref(),
                    ..Extras::NONE
                },
                translucent: false,
            };
            Drawn {
                whole: resolve(look, textures, layers),
                parts: None,
                fluid: None,
                translucent: false,
            }
        });
        let shown = match &self.faces {
            Some(faces) => faces
                .iter()
                .fold(0, |bits, face| bits | 1 << face.face() as u8),
            None => 0b11_1111,
        };
        PlacedBox {
            min: self.from.map(units),
            max: self.to.map(units),
            painted_min: self.painted_from.unwrap_or(self.from).map(units),
            paint,
            shown,
        }
    }
}

impl Part {
    /// The layers it draws blended, on a block whose own looks are `looks`.
    pub(super) fn blended(&self, looks: &[Drawn]) -> BTreeSet<u16> {
        let blends = match self.render {
            Some(render) => render == MovingRender::Translucent,
            None => looks.iter().any(|look| look.translucent),
        };
        let own = looks.iter().copied();
        self.boxes
            .iter()
            .filter(|_| blends)
            .flat_map(|one| match one.paint {
                Some(paint) => vec![paint],
                None => own.clone().collect(),
            })
            .flat_map(|paint| paint.whole.faces.map(|face| face.layer))
            .collect()
    }

    /// How it is held in the state whose values are `values`, `carried_by` that pose.
    fn pose(
        &self,
        values: &BTreeMap<&str, &str>,
        carried_by: Option<u16>,
        (turn, sixteenths): (CellTurn, i8),
    ) -> Pose {
        let stance = self.poses.iter().find(|(when, _)| meets(when, values));
        let clips = self.clips.iter().filter(|(when, _)| meets(when, values));
        Pose {
            carried_by,
            pivot: self.pivot,
            stance: stance.map_or(self.own, |&(_, stance)| stance),
            clips: clips.map(|(_, clip)| clip.clone()).collect(),
            ease: self.ease,
            turn,
            sixteenths,
        }
    }
}

/// The different poses of every state, each once.
#[derive(Default)]
struct PoseTable {
    poses: Vec<Pose>,
    numbers: BTreeMap<Pose, u16>,
}

impl PoseTable {
    /// The number of `pose`; `None` past [`MAX_POSES`].
    fn number(&mut self, pose: Pose) -> Option<u16> {
        if let Some(&number) = self.numbers.get(&pose) {
            return Some(number);
        }
        if self.poses.len() >= MAX_POSES {
            return None;
        }
        // Below `MAX_POSES`.
        let number = self.poses.len() as u16;
        self.numbers.insert(pose.clone(), number);
        self.poses.push(pose);
        Some(number)
    }
}

impl PackAppearances {
    /// What moves of each state's look, from its block's file.
    pub(super) fn moving(&self, registry: &BlockRegistry) -> MovingLooks {
        let mut poses = PoseTable::default();
        let states = registry
            .ids()
            .map(|id| self.moving_of(registry, id, &mut poses))
            .collect();
        MovingLooks::new(poses.poses, states)
    }

    /// What moves of the look of `id`; `None` when there is no room left for its poses.
    fn moving_of(
        &self,
        registry: &BlockRegistry,
        id: BlockId,
        poses: &mut PoseTable,
    ) -> Option<MovingState> {
        let look = self
            .by_name
            .get(file_name_of(registry, id))
            .filter(|look| !look.moving.is_empty() && registry.fluid(id).is_none());
        let (Some(look), Some(own)) = (look, self.look_of(registry, id)) else {
            return Some(MovingState::default());
        };
        let values = state_values(registry, id);
        let drawn_as_block = if registry.is(id, BlockFlags::CUTOUT) {
            MovingRender::Cutout
        } else if own.translucent {
            MovingRender::Translucent
        } else {
            MovingRender::Opaque
        };
        let sixteenths = if Offset::suits(registry, id) {
            crate::blocks::fine_turn_of(&values)
        } else {
            0
        };
        let turned = crate::blocks::turn_of(&values);
        let image_turn = crate::blocks::orientation_of(&values);
        let mut boxes = Vec::new();
        // The pose of each part, `None` for one this state does not have.
        let mut held: Vec<Option<u16>> = Vec::with_capacity(look.moving.len());
        for (place, part) in (0_u8..).zip(&look.moving) {
            let carried_by = part.on.map(|on| held.get(on).copied().flatten());
            // On a part that is not there, or not there itself.
            if carried_by == Some(None) || !meets(&part.when, &values) {
                held.push(None);
                continue;
            }
            let (turn, image_turn, sixteenths) = if part.oriented {
                (turned, image_turn, sixteenths)
            } else {
                (CellTurn::IDENTITY, CellTurn::IDENTITY, 0)
            };
            let pose = part.pose(&values, carried_by.flatten(), (turn, sixteenths));
            let pose = poses.number(pose)?;
            held.push(Some(pose));
            boxes.extend(part.boxes.iter().map(|one| {
                let paint = one
                    .paint
                    .map_or(own, |paint| self.played(look, paint, &values));
                let [min, max] = turn.spread([one.min, one.max], MOVING_UNITS);
                let size: [i16; 3] = std::array::from_fn(|axis| one.max[axis] - one.min[axis]);
                let painted_max = std::array::from_fn(|axis| one.painted_min[axis] + size[axis]);
                let [painted, _] = turn.spread([one.painted_min, painted_max], MOVING_UNITS);
                let drawn = paint.whole.turned(turn, image_turn);
                MovingBox {
                    min,
                    max,
                    painted: std::array::from_fn(|axis| painted[axis] - min[axis]),
                    faces: drawn.faces,
                    tint: drawn.tint,
                    shown: Face::ALL
                        .into_iter()
                        .filter(|&local| one.shown & 1 << local as u8 != 0)
                        .fold(0, |bits, local| bits | 1 << turn.face(local) as u8),
                    render: part.render.unwrap_or(drawn_as_block),
                    part: place,
                    // A lower place: at most `MAX_MOVING_PARTS`.
                    on: part.on.and_then(|on| u8::try_from(on).ok()),
                    pose,
                    reach: part.reach,
                }
            }));
        }
        Some(MovingState {
            boxes,
            // A server's block may be another than the one the file draws.
            alone: !look.body && registry.occluded_faces(id) == 0,
        })
    }
}

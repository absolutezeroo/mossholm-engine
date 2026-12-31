//! What a pack says of a body (ADR 0055): the outcomes an author reads in the game, not the
//! per-tick values `game_sim` derives from them (`BodyMotion::of`). A value left out is the
//! engine's own, exactly. A pack writes one in `bodies/<name>.ron` (`load`), in blocks, blocks per
//! second and shares (`units`), and changes those of the packs it depends on in
//! `body_changes/<name>.ron` (`load::changes`).
//!
//! In integers, as they travel in the snapshot: lengths in 1/4096 of a block, speeds in
//! thousandths of a block per second, shares in thousandths, durations in milliseconds.

mod load;
pub(crate) mod units;

use std::collections::BTreeMap;

use game_voxel::SUB_BLOCK_UNITS;
use serde::{Deserialize, Serialize};

pub use load::{
    BodySource, LoadedBodies, MAX_BODIES, MAX_BODY_FILE_BYTES, PackBodies, PackBodiesError,
    load_bodies,
};
use units::{blocks, half_blocks, thousandths};

/// A body, by what it does. `Body::default()` is the engine's own.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Body {
    /// Its box's width, on X and on Z.
    #[serde(rename = "width", deserialize_with = "half_blocks")]
    pub half_width: Option<i32>,
    /// Its box's height, from its feet.
    #[serde(deserialize_with = "blocks")]
    pub height: Option<i32>,
    /// Its eyes above its feet, inside its box.
    #[serde(deserialize_with = "blocks")]
    pub eyes: Option<i32>,
    /// How far from its eyes it edits.
    #[serde(deserialize_with = "blocks")]
    pub reach: Option<i32>,
    /// Its box and its eyes while it sneaks, swims or flies.
    pub postures: BodyPostures,
    /// How it moves on the ground.
    pub walk: BodyWalk,
    /// How it moves off the ground, neither swimming, climbing nor flying.
    pub air: BodyAir,
    /// How it jumps.
    pub jump: BodyJump,
    /// How it falls.
    pub fall: BodyFall,
    /// How it moves in a fluid.
    pub swim: BodySwim,
    /// How it moves on a block that is climbed.
    pub climb: BodyClimb,
    /// How it moves flying.
    pub fly: BodyFly,
    /// How it moves gliding, which only a status allows it.
    pub glide: BodyGlide,
    /// How much of what blocks do to a body it feels.
    pub feels: BodyFeels,
    /// What it is capable of.
    pub can: BodyCan,
    /// How it moves holding on to solid blocks, where `can` says it does.
    pub cling: BodyCling,
}

/// The postures it has a box for; in the others it keeps the standing one.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BodyPostures {
    pub sneaking: Option<BodyPosture>,
    pub swimming: Option<BodyPosture>,
    pub flying: Option<BodyPosture>,
}

/// A posture's box and eyes: a value left out is the standing one's.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BodyPosture {
    #[serde(rename = "width", deserialize_with = "half_blocks")]
    pub half_width: Option<i32>,
    #[serde(deserialize_with = "blocks")]
    pub height: Option<i32>,
    #[serde(deserialize_with = "blocks")]
    pub eyes: Option<i32>,
}

/// On ordinary ground: a floor's surface scales it (ADR 0051).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BodyWalk {
    /// The speed it reaches.
    #[serde(deserialize_with = "thousandths")]
    pub speed: Option<u16>,
    /// The share of `speed` its sprint reaches.
    #[serde(deserialize_with = "thousandths")]
    pub sprint: Option<u16>,
    /// The share of `speed` it reaches sneaking; 0: it stands still.
    #[serde(deserialize_with = "thousandths")]
    pub sneak: Option<u16>,
    /// How long it takes to lose half of the difference with the speed it aims for.
    pub half_life_ms: Option<u16>,
    /// The highest rise it steps onto; 0: none.
    #[serde(deserialize_with = "blocks")]
    pub step_up: Option<i32>,
    /// The deepest drop it follows on its feet instead of falling; 0: none. As `step_up`.
    #[serde(deserialize_with = "blocks")]
    pub step_down: Option<i32>,
    /// The share of its speeds it reaches going backward.
    #[serde(deserialize_with = "thousandths")]
    pub backward: Option<u16>,
    /// The share of its speeds it reaches going sideways.
    #[serde(deserialize_with = "thousandths")]
    pub sideways: Option<u16>,
    /// `half_life_ms` while it asks for no direction: how long it takes to stop.
    pub stop_half_life_ms: Option<u16>,
    /// When it refuses a step that would leave nothing under it: `never`, `sneaking` or `always`.
    pub edge_guard: Option<EdgeGuard>,
}

/// When a body on its feet refuses a move that would leave nothing under it within its
/// `step_down`. A jump is not refused, nor is what is no walk (swimming, climbing); a floor or a
/// wind carrying it over an edge is.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EdgeGuard {
    #[default]
    Never,
    Sneaking,
    Always,
}

/// Off the ground.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BodyAir {
    /// The share of its walk's speed it reaches by its own effort; 0: it does not steer.
    #[serde(deserialize_with = "thousandths")]
    pub speed: Option<u16>,
    /// The share of `speed` it reaches holding its sprint; the whole of it when left out.
    #[serde(deserialize_with = "thousandths")]
    pub sprint: Option<u16>,
    /// The share of `speed` it reaches sneaking; the whole of it when left out.
    #[serde(deserialize_with = "thousandths")]
    pub sneak: Option<u16>,
    /// How long it takes to lose half of the difference with the speed it aims for.
    pub half_life_ms: Option<u16>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BodyJump {
    /// How high it rises from ordinary ground; 0: it does not jump.
    #[serde(deserialize_with = "blocks")]
    pub height: Option<i32>,
    /// How long after leaving the ground it may still jump.
    pub coyote_ms: Option<u16>,
    /// How long a press is remembered while it cannot jump.
    pub buffer_ms: Option<u16>,
    /// How high it rises when JUMP is released at once; as `height` when left out.
    #[serde(deserialize_with = "blocks")]
    pub min_height: Option<i32>,
    /// The speed a sprinting jump adds, the way it goes, over its sprint on that floor.
    #[serde(deserialize_with = "thousandths")]
    pub sprint_boost: Option<u16>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BodyFall {
    /// In thousandths of a block per second, each second.
    #[serde(deserialize_with = "thousandths")]
    pub gravity: Option<u32>,
    /// The share of `gravity` that pulls it on its way down: above 1, a jump rises as before and
    /// ends sooner.
    #[serde(deserialize_with = "thousandths")]
    pub falling: Option<u16>,
    /// The fastest it falls.
    #[serde(deserialize_with = "thousandths")]
    pub max_speed: Option<u16>,
}

/// In a fluid, whose own motion sets the speeds (ADR 0047).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BodySwim {
    /// The share of the fluid's own swimming speed its stroke reaches.
    #[serde(deserialize_with = "thousandths")]
    pub speed: Option<u16>,
    /// The share of the fluid's own sprinting speed it reaches.
    #[serde(deserialize_with = "thousandths")]
    pub sprint: Option<u16>,
    /// The share of the fluid's own rising speed it reaches.
    #[serde(deserialize_with = "thousandths")]
    pub rise: Option<u16>,
    /// The share of the current's speed it is carried at; 0: the current does not move it.
    #[serde(deserialize_with = "thousandths")]
    pub current: Option<u16>,
    /// The share of the speed it sinks at by itself; below 0, it floats up.
    #[serde(deserialize_with = "thousandths")]
    pub sink: Option<i16>,
    /// The deepest fluid it jumps from as on dry ground.
    #[serde(deserialize_with = "blocks")]
    pub wade_depth: Option<i32>,
    /// How far up it looks for a way out of the fluid.
    #[serde(deserialize_with = "blocks")]
    pub ledge_reach: Option<i32>,
    /// The upward speed it leaves the fluid with.
    #[serde(deserialize_with = "thousandths")]
    pub ledge_kick: Option<u16>,
}

/// The shares of a block's own climbing speeds (ADR 0051).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BodyClimb {
    /// The share of the block's `up`.
    #[serde(deserialize_with = "thousandths")]
    pub up: Option<u16>,
    /// The share of the block's `down`.
    #[serde(deserialize_with = "thousandths")]
    pub down: Option<u16>,
    /// The share of the block's `sideways`.
    #[serde(deserialize_with = "thousandths")]
    pub sideways: Option<u16>,
    /// The share of the block's `sneak_down`; 0: it holds on.
    #[serde(deserialize_with = "thousandths")]
    pub sneak_down: Option<u16>,
}

/// How much of what blocks do to a body it feels (ADR 0051); 0: nothing of it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BodyFeels {
    /// How much the ground's `slip` changes how it holds on: 1 all of it, 0 as on ordinary ground.
    #[serde(deserialize_with = "thousandths")]
    pub slip: Option<u16>,
    /// How much of a block's `bounce` it keeps: 1 all of it, 0 it lands.
    #[serde(deserialize_with = "thousandths")]
    pub bounce: Option<u16>,
    /// How much a block's `drag` slows it: 1 all of it, 0 it goes through as through air.
    #[serde(deserialize_with = "thousandths")]
    pub drag: Option<u16>,
    /// The share of the speed at which a block that `carries` takes it along; 0: it stays.
    #[serde(deserialize_with = "thousandths")]
    pub carries: Option<u16>,
    /// The share of the speed at which a block's `lift` pushes it; 0: it is not pushed.
    #[serde(deserialize_with = "thousandths")]
    pub lift: Option<u16>,
}

/// The modes it is capable of, every one but `cling` when left out. What a player may do is asked too: a body
/// that can fly gives nobody the right to.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BodyCan {
    pub walk: Option<bool>,
    pub sprint: Option<bool>,
    pub sneak: Option<bool>,
    pub jump: Option<bool>,
    pub climb: Option<bool>,
    pub swim: Option<bool>,
    pub fly: Option<bool>,
    pub noclip: Option<bool>,
    pub glide: Option<bool>,
    /// Holds on to any solid block: up its sides, along them, and under it. The only one that is no when
    /// left out.
    pub cling: Option<bool>,
}

/// Flying at the base speed level, which the others scale (ADR 0026).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BodyFly {
    /// The speed it reaches across, in blocks per second.
    #[serde(deserialize_with = "thousandths")]
    pub speed: Option<u16>,
    /// The share of `speed` its sprint reaches.
    #[serde(deserialize_with = "thousandths")]
    pub sprint: Option<u16>,
    /// The speed it reaches going up or down, in blocks per second.
    #[serde(deserialize_with = "thousandths")]
    pub vertical: Option<u16>,
    /// How long it takes to lose half of the difference with the speed it aims for.
    pub half_life_ms: Option<u16>,
}

/// Gliding (ADR 0086): holding JUMP off the ground, where a status allows it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BodyGlide {
    /// The speed it reaches across, in blocks per second.
    #[serde(deserialize_with = "thousandths")]
    pub speed: Option<u16>,
    /// The fastest it comes down, in blocks per second. One that falls faster is slowed to it, over
    /// about half a second from the fastest fall.
    #[serde(deserialize_with = "thousandths")]
    pub fall: Option<u16>,
    /// How long it takes to lose half of the difference with the speed it aims for: the longer, the
    /// wider it turns.
    pub half_life_ms: Option<u16>,
}

/// Holding on to solid blocks (ADR 0097): up their sides, along them, and under them.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BodyCling {
    /// How fast it goes, any way, in blocks per second.
    #[serde(deserialize_with = "thousandths")]
    pub speed: Option<u16>,
    /// The share of `speed` its sprint reaches.
    #[serde(deserialize_with = "thousandths")]
    pub sprint: Option<u16>,
}

/// How far what a body does is heard, in blocks, by a creature that hears at 1 (`senses`, in its file): 0 to 48, 0 being
/// never. The body of a creature says it as that of a player. It is as loud on any ground, and makes no noise
/// while it sneaks, stands or is off the ground.
///
/// Read by the server alone, whose creatures hear: neither in the content hash nor sent, and so no field of [`Body`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BodyNoise {
    /// Its steps; 8 when left out.
    #[serde(deserialize_with = "blocks")]
    pub step: Option<i32>,
    /// Its steps while it sprints; 16 when left out.
    #[serde(deserialize_with = "blocks")]
    pub run: Option<i32>,
    /// A block that a player of this body breaks or places; 24 when left out.
    #[serde(deserialize_with = "blocks")]
    pub work: Option<i32>,
}

/// What the bodies of a set of packs say of their noise, by name (`pack:name`): only those that say something.
pub type BodyNoises = BTreeMap<String, BodyNoise>;

impl BodyNoise {
    /// Every value outside its range.
    fn out_of_range(self) -> impl Iterator<Item = BodyRangeError> {
        self.values().filter_map(|one| one.out_of_range())
    }

    /// What it says, as its author writes it.
    fn said(self) -> impl Iterator<Item = (String, String)> {
        self.values().filter_map(|one| one.said())
    }

    /// Every number it may say, said or not: 0 to 48 blocks each. A creature that hears well hears them from further,
    /// up to a bound of the server's own.
    fn values(self) -> impl Iterator<Item = BodyValue> {
        let Self { step, run, work } = self;
        [
            ("noise.step", step),
            ("noise.run", run),
            ("noise.work", work),
        ]
        .into_iter()
        .map(|(field, value)| BodyValue {
            field,
            value: value.map(i64::from),
            min: 0,
            max: i64::from(48 * SUB_BLOCK_UNITS),
            units: SUB_BLOCK_UNITS,
        })
    }
}

/// A value of a body outside what the engine takes, in the units of [`Body`]; shown in those of its
/// author.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[error(
    "`{field}` is {}, outside {} to {}",
    shown(*value, *units),
    shown(*min, *units),
    shown(*max, *units)
)]
pub struct BodyRangeError {
    pub field: &'static str,
    pub value: i64,
    pub min: i64,
    pub max: i64,
    /// How many of these units its author's own one is.
    pub units: i32,
}

/// `value` in units of which there are `units` in the author's one: to the thousandth, or as many
/// digits as it takes to be that value again when read.
fn shown(value: i64, units: i32) -> String {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a value of a body, far below 2^52"
    )]
    let (exact, units) = (value as f64 / f64::from(units), f64::from(units));
    let written = |digits: usize| format!("{exact:.digits$}");
    let reads_back = |text: &String| {
        text.parse::<f64>().is_ok_and(|read| {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "the value above, or near it"
            )]
            let read = (read * units).round() as i64;
            read == value
        })
    };
    let text = (3..6)
        .map(written)
        .find(reads_back)
        .unwrap_or_else(|| written(6));
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// A number a body may say, its bounds included, in the units of [`Body`].
struct BodyValue {
    field: &'static str,
    value: Option<i64>,
    min: i64,
    max: i64,
    /// How many of these units its author's own one is.
    units: i32,
}

impl BodyValue {
    /// What is wrong with it, when it is said and outside its bounds.
    fn out_of_range(&self) -> Option<BodyRangeError> {
        let value = self.value?;
        (!(self.min..=self.max).contains(&value)).then_some(BodyRangeError {
            field: self.field,
            value,
            min: self.min,
            max: self.max,
            units: self.units,
        })
    }

    /// Its field and what is said of it, as its author writes it.
    fn said(&self) -> Option<(String, String)> {
        Some((self.field.to_owned(), shown(self.value?, self.units)))
    }
}

impl Body {
    /// Every value outside its range, in the fields' order. The ranges are those of
    /// `docs/specs/bodies.md`; widening one later breaks no pack, narrowing one does.
    pub fn out_of_range(&self) -> Vec<BodyRangeError> {
        (self.values())
            .filter_map(|one| one.out_of_range())
            .collect()
    }

    /// What it says that is not left to the engine, as its author writes it, in the fields' order.
    pub(crate) fn said(&self) -> Vec<(String, String)> {
        let numbers = self.values().filter_map(|one| one.said());
        let guard = self.walk.edge_guard.map(|guard| {
            let guard = match guard {
                EdgeGuard::Never => "never",
                EdgeGuard::Sneaking => "sneaking",
                EdgeGuard::Always => "always",
            };
            ("walk.edge_guard".to_owned(), guard.to_owned())
        });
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
        } = self.can;
        let can = [
            ("can.walk", walk),
            ("can.sprint", sprint),
            ("can.sneak", sneak),
            ("can.jump", jump),
            ("can.climb", climb),
            ("can.swim", swim),
            ("can.fly", fly),
            ("can.noclip", noclip),
            ("can.glide", glide),
            ("can.cling", cling),
        ]
        .into_iter()
        .filter_map(|(field, can)| Some((field.to_owned(), can?.to_string())));
        numbers.chain(guard).chain(can).collect()
    }

    /// Every number it may say, said or not. `walk.edge_guard` and `can` are none.
    fn values(&self) -> impl Iterator<Item = BodyValue> + use<> {
        let block = i64::from(SUB_BLOCK_UNITS);
        let tenth = block / 10;
        // Each value with how many of its units its author's one is.
        let length = |value: Option<i32>| (value.map(i64::from), SUB_BLOCK_UNITS);
        let width = |half: Option<i32>| (half.map(i64::from), SUB_BLOCK_UNITS / 2);
        let number = |value: Option<u16>| (value.map(i64::from), 1000);
        let ms = |value: Option<u16>| (value.map(i64::from), 1);
        let Self {
            half_width,
            height,
            eyes,
            reach,
            postures,
            walk,
            air,
            jump,
            fall,
            swim,
            climb,
            fly,
            glide,
            feels,
            // No number.
            can: _,
            cling,
        } = *self;
        let standing = BodyPosture {
            half_width,
            height,
            eyes,
        };
        let boxes = [
            (["width", "height", "eyes"], Some(standing)),
            (
                [
                    "postures.sneaking.width",
                    "postures.sneaking.height",
                    "postures.sneaking.eyes",
                ],
                postures.sneaking,
            ),
            (
                [
                    "postures.swimming.width",
                    "postures.swimming.height",
                    "postures.swimming.eyes",
                ],
                postures.swimming,
            ),
            (
                [
                    "postures.flying.width",
                    "postures.flying.height",
                    "postures.flying.eyes",
                ],
                postures.flying,
            ),
        ];
        let boxes = boxes.into_iter().flat_map(move |(names, posture)| {
            let [width_name, height_name, eyes_name] = names;
            let one = posture.unwrap_or_default();
            [
                (width_name, width(one.half_width), tenth, 2 * block),
                (height_name, length(one.height), 2 * tenth, 4 * block),
                (eyes_name, length(one.eyes), 1, 4 * block),
            ]
        });
        let others = [
            ("reach", length(reach), block / 2, 8 * block),
            ("walk.speed", number(walk.speed), 400, 12_000),
            ("walk.sprint", number(walk.sprint), 1000, 3000),
            ("walk.sneak", number(walk.sneak), 0, 1000),
            ("walk.half_life_ms", ms(walk.half_life_ms), 15, 1000),
            ("walk.step_up", length(walk.step_up), 0, 2 * block),
            ("walk.step_down", length(walk.step_down), 0, 2 * block),
            ("walk.backward", number(walk.backward), 100, 1000),
            ("walk.sideways", number(walk.sideways), 100, 1000),
            (
                "walk.stop_half_life_ms",
                ms(walk.stop_half_life_ms),
                15,
                1000,
            ),
            ("air.speed", number(air.speed), 0, 2000),
            ("air.sprint", number(air.sprint), 0, 3000),
            ("air.sneak", number(air.sneak), 0, 3000),
            ("air.half_life_ms", ms(air.half_life_ms), 50, 5000),
            ("jump.height", length(jump.height), 0, 8 * block),
            ("jump.min_height", length(jump.min_height), 0, 8 * block),
            ("jump.coyote_ms", ms(jump.coyote_ms), 0, 500),
            ("jump.buffer_ms", ms(jump.buffer_ms), 0, 500),
            ("jump.sprint_boost", number(jump.sprint_boost), 0, 10_000),
            (
                "fall.gravity",
                (fall.gravity.map(i64::from), 1000),
                2000,
                100_000,
            ),
            ("fall.falling", number(fall.falling), 500, 3000),
            ("fall.max_speed", number(fall.max_speed), 1000, 60_000),
            ("swim.speed", number(swim.speed), 0, 3000),
            ("swim.sprint", number(swim.sprint), 0, 3000),
            ("swim.rise", number(swim.rise), 0, 3000),
            ("swim.current", number(swim.current), 0, 3000),
            ("swim.sink", (swim.sink.map(i64::from), 1000), -1000, 3000),
            ("swim.wade_depth", length(swim.wade_depth), 0, 4 * block),
            ("swim.ledge_reach", length(swim.ledge_reach), 0, 2 * block),
            ("swim.ledge_kick", number(swim.ledge_kick), 0, 12_000),
            ("climb.up", number(climb.up), 0, 3000),
            ("climb.down", number(climb.down), 0, 3000),
            ("climb.sideways", number(climb.sideways), 0, 3000),
            ("climb.sneak_down", number(climb.sneak_down), 0, 3000),
            ("feels.slip", number(feels.slip), 0, 1000),
            ("feels.bounce", number(feels.bounce), 0, 1000),
            ("feels.drag", number(feels.drag), 0, 1000),
            ("feels.carries", number(feels.carries), 0, 1000),
            ("feels.lift", number(feels.lift), 0, 1000),
            ("fly.speed", number(fly.speed), 2500, 12_000),
            ("fly.sprint", number(fly.sprint), 1000, 2000),
            ("fly.vertical", number(fly.vertical), 2000, 7500),
            ("fly.half_life_ms", ms(fly.half_life_ms), 30, 2000),
            ("glide.speed", number(glide.speed), 1000, 20_000),
            ("glide.fall", number(glide.fall), 100, 20_000),
            ("glide.half_life_ms", ms(glide.half_life_ms), 30, 2000),
            ("cling.speed", number(cling.speed), 200, 8000),
            ("cling.sprint", number(cling.sprint), 1000, 3000),
        ];
        boxes
            .chain(others)
            .map(|(field, (value, units), min, max)| BodyValue {
                field,
                value,
                min,
                max,
                units,
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_engines_body_says_nothing_so_nothing_is_out_of_range() {
        assert_eq!(Body::default().out_of_range(), []);
    }

    /// Each bound is taken, and the first value past it is not; every fault is told at once.
    #[test]
    fn a_range_holds_its_bounds_and_nothing_past_them() {
        let with = |speed, sneak| Body {
            walk: BodyWalk {
                speed: Some(speed),
                sneak: Some(sneak),
                ..BodyWalk::default()
            },
            ..Body::default()
        };
        assert_eq!(with(400, 0).out_of_range(), []);
        assert_eq!(with(12_000, 1000).out_of_range(), []);
        let faults = with(399, 1001).out_of_range();
        assert_eq!(
            faults.iter().map(|fault| fault.field).collect::<Vec<_>>(),
            ["walk.speed", "walk.sneak"]
        );
        assert_eq!(
            faults.first().unwrap().to_string(),
            "`walk.speed` is 0.399, outside 0.4 to 12"
        );
    }

    /// What an author reads back is what the file gives when it is read, to the last unit.
    #[test]
    fn what_a_body_says_is_told_in_its_authors_units() {
        assert_eq!(Body::default().said(), []);
        let body = Body {
            half_width: Some(1229),
            height: Some(7373),
            reach: Some(4097),
            walk: BodyWalk {
                edge_guard: Some(EdgeGuard::Sneaking),
                ..BodyWalk::default()
            },
            can: BodyCan {
                fly: Some(false),
                ..BodyCan::default()
            },
            ..Body::default()
        };
        let said = body.said();
        let said: Vec<(&str, &str)> = said.iter().map(|(a, b)| (&**a, &**b)).collect();
        assert_eq!(
            said,
            [
                ("width", "0.6"),
                ("height", "1.8"),
                ("reach", "1.0002"),
                ("walk.edge_guard", "sneaking"),
                ("can.fly", "false"),
            ]
        );
    }

    /// A length has no upper type bound of its own: a hostile one is refused, not wrapped.
    #[test]
    fn extreme_lengths_are_refused() {
        for value in [i32::MIN, -1, i32::MAX] {
            let body = Body {
                half_width: Some(value),
                height: Some(value),
                eyes: Some(value),
                reach: Some(value),
                postures: BodyPostures {
                    flying: Some(BodyPosture {
                        eyes: Some(value),
                        ..BodyPosture::default()
                    }),
                    ..BodyPostures::default()
                },
                ..Body::default()
            };
            assert_eq!(body.out_of_range().len(), 5, "{value}");
        }
    }
}

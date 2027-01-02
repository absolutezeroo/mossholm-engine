//! Statuses (ADR 0086): what lasts on a body for a time, `rules/statuses/<name>.ron` ([`StatusRules`]) being
//! the status `pack:name`. It moves gauges, changes how the body moves and what the hands do, keeps the
//! body from doing some things and resists harms.
//!
//! Read by the server alone, once the harms are ([`load_statuses`](crate::pack_rules::load_statuses)), and
//! neither hashed nor sent: what a client predicts of a status comes with the player that has it.

use std::collections::BTreeMap;

use ron::value::RawValue;
use serde::Deserialize;

use game_voxel::SUB_BLOCK_UNITS;

use crate::changed_files::{Changeable, Said};
use crate::gauges::{thousandths, thousandths_or_none};
use crate::{ContentError, ParseError, parse_ron_borrowed};

mod swings;

/// The most statuses a set of packs may have.
pub const MAX_PACK_STATUSES: usize = 256;
/// The most bytes one status file may have, checked before it is parsed.
pub const MAX_STATUS_FILE_BYTES: usize = 16 * 1024;
/// The most bytes of a status's name, `pack:name`.
pub const MAX_STATUS_NAME_BYTES: usize = 64;
/// The longest a status may last, in milliseconds: eleven days.
pub const MAX_STATUS_MS: i32 = 1_000_000_000;
/// The most gauges a status may move.
pub const MAX_STATUS_GAUGES: usize = 16;
/// The furthest a status may change how a body moves, in percent more; 100 percent less is not at all.
pub const MAX_BODY_PERCENT: i16 = 400;
/// The furthest a status may lengthen or shorten a reach, in thousandths of a block.
pub const HANDS_REACH_RANGE: std::ops::RangeInclusive<i32> = -4_000..=8_000;

/// Contents of a `rules/statuses/<name>.ron` file.
///
/// ```ron
/// // content/mymod/rules/statuses/poison.ron: ten seconds, a quarter of a heart each, and a slower walk
/// (
///     lasts_s: 10,
///     gauges: [(gauge: "mymod:life", each_s: -0.5, harm: "mymod:poison")],
///     body: (walk: -20),
/// )
/// ```
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatusRules {
    /// How long it lasts, in seconds; until something ends it without this.
    #[serde(default, deserialize_with = "thousandths_or_none")]
    pub lasts_s: Option<i32>,
    /// What happens when it is given to a player who has it.
    #[serde(default)]
    pub again: Again,
    /// The gauges it moves.
    #[serde(default)]
    pub gauges: Vec<StatusGauge>,
    /// How it changes the way the body moves.
    #[serde(default)]
    pub body: StatusBody,
    /// How it changes what the hands do.
    #[serde(default)]
    pub hands: StatusHands,
    /// What it keeps the body from doing.
    #[serde(default)]
    pub cannot: Vec<Cannot>,
    /// What it lets the body do, which only the server or a mode lets it do otherwise, or nothing does.
    /// What a status keeps it from doing wins.
    #[serde(default)]
    pub allows: Vec<Allows>,
    /// The part of each harm it takes away, by the harm's name, from 1 to 100 percent; 100: the harm
    /// takes nothing. It counts for the kinds of that harm too (`kind_of`). Two statuses add up.
    #[serde(default)]
    pub resists: BTreeMap<String, u8>,
    /// The part of the push of blows it takes away, in percent: 100 for a body that no blow moves. Two statuses add
    /// up.
    #[serde(default)]
    pub resists_push: u8,
    /// Whether a player who dies still has it as it comes back.
    #[serde(default)]
    pub survives_death: bool,
    /// The status, `pack:name`, that follows once its time is over.
    #[serde(default)]
    pub then: Option<String>,
}

/// Contents of a `rules/status_changes/<name>.ron` file: what this pack changes of the statuses of the packs it depends on.
///
/// ```ron
/// // content/mymod/rules/status_changes/harsher.ron
/// (
///     statuses: ["other:poison"],
///     changes: (
///         without: ["then", "resists.other:cold"],
///         lasts_s: 20,
///         gauges: [(gauge: "other:life", each_s: -1)],
///         cannot: [sprint],
///     ),
/// )
/// ```
///
/// A list is added to: what it says joins what is there. In `gauges`, the entry of a `gauge` that is there is changed, a
/// field at a time, and another is added; each says its `gauge`. To have another list in place of one, take that away
/// (`without`) and say the new one.
///
/// Two files may change one status, as long as they do not say one thing of it otherwise: that is refused, unless the pack
/// of one depends on the pack of the other, and then has the last word. What the status comes to is held to the rules of
/// any status.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StatusChangeFile<'a> {
    /// Which it changes, 1 to 64 names: a status of a pack that this one depends on, `pack:name`. One of this pack says it in
    /// its own file.
    statuses: Vec<String>,
    /// What changes, in the words of a status's own file: each field said here, inside `body` and `hands` too, takes the
    /// place of that status's, and what is left out stays as it is. Before anything else, `without` takes away what it
    /// lists: `then` for a whole field, `body.walk` for one inside another, `gauges.pack:name` for an entry of a list. One of
    /// the statuses it changes has it at least.
    #[serde(borrow)]
    changes: &'a RawValue,
}

fn read_change(text: &str) -> Result<Said<'_>, ParseError> {
    let StatusChangeFile { statuses, changes } = parse_ron_borrowed(text)?;
    Ok((statuses, changes))
}

/// How statuses are changed.
pub(crate) const STATUS_FILES: Changeable = Changeable {
    what: "status",
    folder: "rules/status_changes",
    whom: "statuses",
    read: read_change,
    most_bytes: MAX_STATUS_FILE_BYTES,
    named: &[("gauges", "gauge")],
    short: &[],
    kept: &[],
    problem: |at, message| ContentError::Status {
        at: at.to_owned(),
        message,
    },
};

/// What happens when a status is given to a player who has it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Again {
    /// It starts again.
    #[default]
    Replace,
    /// It lasts that much longer.
    Extend,
    /// Nothing.
    Ignore,
    /// It starts again and counts once more, up to this many times (2 to 255).
    Stack(u8),
}

/// What a status does to a gauge.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatusGauge {
    /// Its name, `pack:name`: this pack's, or one it depends on.
    pub gauge: String,
    /// How much the gauge goes up in a second while the status lasts, or down under 0.
    #[serde(default, deserialize_with = "thousandths")]
    pub each_s: i32,
    /// How much it goes up at once as the status is given, or down under 0.
    #[serde(default, deserialize_with = "thousandths")]
    pub once: i32,
    /// How much the gauge's highest value goes up while the status lasts, or down under 0. The statuses of a
    /// player add up, and at least 1 stays between its lowest value and its highest. What becomes of what the
    /// player has is said by the gauge (`when_max_moves`).
    #[serde(default, deserialize_with = "thousandths")]
    pub max: i32,
    /// The kind of harm it is when the gauge goes down, `pack:name`, a file of `rules/harms/` that takes from
    /// this gauge: what may be resisted, and what is said of a death by it.
    #[serde(default)]
    pub harm: Option<String>,
}

/// How a status changes the way a body moves, each in percent: 20 for a fifth more, -100 for not at
/// all, 400 at most. The statuses of a player add up.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct StatusBody {
    /// Its speed on foot, sprinting and sneaking included, and in the air.
    pub walk: i16,
    /// Its speed while it sprints, on top of `walk`.
    pub sprint: i16,
    /// How high it jumps.
    pub jump: i16,
    /// How strongly it falls.
    pub gravity: i16,
    /// Its speed on what is climbed, and on the blocks a body that can (`can.cling`) holds on to.
    pub climb: i16,
    /// Its speed in a fluid.
    pub swim: i16,
    /// Its speed in flight; only down, from -100 to 0.
    pub fly: i16,
    /// Its speed across as it glides, where a status allows it.
    pub glide: i16,
    /// How fast it comes down as it glides, from -90: it always does.
    pub glide_fall: i16,
}

/// How a status changes what the hands do. The statuses of a player add up.
///
/// ```ron
/// // content/mymod/rules/statuses/deft.ron: a third faster at mining, and a block further
/// (lasts_s: 60, hands: (mine: 30, reach: 1))
/// // content/mymod/rules/statuses/tired.ron: blows that take less, and come slower
/// (lasts_s: 20, hands: (strike: -30, recover: -25))
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct StatusHands {
    /// How fast they mine, in percent: 30 for a third faster, -50 for twice as long, from -90 to 400. What
    /// takes no time still takes none, and what takes some always does.
    pub mine: i16,
    /// How much further they reach, in blocks, or less far under 0: from -4 to 8.
    #[serde(deserialize_with = "thousandths")]
    pub reach: i32,
    /// How much more their blows take, in percent: 50 for half as much again, -100 for nothing, from -100 to 400.
    /// With what they hold as with nothing in them.
    pub strike: i16,
    /// How fast their blows follow one another, in percent: 30 for a third faster, -50 for twice as long, from -90
    /// to 400. A blow then lands that much sooner, or later, too.
    pub recover: i16,
}

impl StatusHands {
    /// How much further they reach, in 1/4096 of a block.
    #[must_use]
    pub fn reach_units(self) -> i32 {
        self.reach.saturating_mul(SUB_BLOCK_UNITS) / 1000
    }
}

/// What a status keeps a body from doing.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cannot {
    /// It does not sprint.
    Sprint,
    /// It does not sneak.
    Sneak,
    /// It does not jump.
    Jump,
    /// It holds on to nothing: neither what is climbed nor, for a body that can (`can.cling`), any block.
    Climb,
    /// It does not swim: it sinks.
    Swim,
    /// It does not fly, even where its player may.
    Fly,
    /// It does not glide, even where another status allows it.
    Glide,
}

/// What a status lets a body do. In the air when it ends, the body falls, and is harmed as by any fall.
///
/// ```ron
/// // content/mymod/rules/statuses/winged.ron, given by an item worn on the back (`gives` of its `worn`)
/// (allows: [glide], body: (glide: 25))
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Allows {
    /// It flies, once its player asks for it (the jump key twice), at the base speed at most and never
    /// through blocks. It is no cheat.
    Fly,
    /// It glides while the jump key is held, off the ground: it comes down slowly and goes far, by the
    /// `glide` of its body's file. Opened while it falls fast, it takes a few blocks to be held up. What it
    /// fell before is forgotten once it is.
    Glide,
}

impl Allows {
    /// As files write it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Fly => "fly",
            Self::Glide => "glide",
        }
    }
}

/// The statuses of a set of packs, by name (`pack:name`).
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct PackStatuses(pub(crate) BTreeMap<String, StatusRules>);

impl PackStatuses {
    /// Each with its name, sorted by it.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, &StatusRules)> {
        self.0.iter().map(|(name, rules)| (name.as_str(), rules))
    }
}

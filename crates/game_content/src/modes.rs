//! Modes (ADR 0099): what a player may do and what the world does to them. `rules/modes/<name>.ron`
//! ([`ModeRules`]) is the mode `pack:name`.
//!
//! A mode is a set of values for a closed list of rules, each of one effect alone: a pack adds modes, the
//! engine alone adds rules, and nothing asks which mode a player is in, only what one of its rules says.
//! What a file leaves out is how a player lives without any mode: blocks are paid for, blocks take their
//! time, harm harms.
//!
//! Both sides know them all ([`ModeTable`], in the content hash and in the registry snapshot), numbered by
//! their place in it: a client predicts by the rules of the mode its player is said to be in.

use ron::value::RawValue;
use serde::{Deserialize, Serialize};

use crate::bodies::units::blocks;
use crate::changed_files::{Changeable, Said};
use crate::{ContentError, ParseError, parse_ron_borrowed};

mod load;
mod rule_set;

#[cfg(test)]
mod tests;

pub use load::{ModeSource, load_modes, modes_of};
pub use rule_set::RuleSet;

/// The most modes a set of packs may have.
pub const MAX_MODES: usize = 64;
/// The most bytes one mode file may have, checked before it is parsed.
pub const MAX_MODE_FILE_BYTES: usize = 16 * 1024;
/// The most bytes of the name of a mode or of a set of slots, `pack:name`.
pub const MAX_MODE_NAME_BYTES: usize = 64;
/// The most a mode adds to the reach of a body, in 1/4096 of a block.
pub const MAX_MORE_REACH: i32 = 8 * game_voxel::SUB_BLOCK_UNITS;
/// The levels a flight's speed may have (`game_sim::FLY_SPEED_MIN` to `FLY_SPEED_MAX`).
pub const FLY_SPEEDS: std::ops::RangeInclusive<i8> = -4..=6;

/// Contents of a `rules/modes/<name>.ron` file. Its name for players is the text `pack.mode.name` of the
/// language files.
///
/// ```ron
/// // content/mymod/rules/modes/builder.ron: blocks are free, and harm still harms
/// (
///     free_blocks: true,
///     fly: may,
///     inventory: "mymod:builder",
/// )
/// ```
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "a list of rules that hold or not, each apart from the others"
)]
pub struct ModeRules {
    /// Whether a block placed stays in the hand it came from. One that carries data, or stacks inside it, is taken
    /// all the same: it would be there twice.
    pub free_blocks: bool,
    /// Whether what is used or consumed stays in the hand, tools do not wear, and nothing is waited for before an
    /// item is used again.
    pub free_items: bool,
    /// Whether any block goes at once, whatever it takes and whatever is in hand, but for the items whose
    /// file says `spares_blocks`.
    pub breaks_at_once: bool,
    /// Whether the blocks the player breaks give what they give. What a container holds comes out of it all the
    /// same, and so does what a block leaves that goes by itself.
    pub drops: bool,
    /// Whether harm takes from the player's gauges.
    pub harmed: bool,
    /// Whether the player's gauges go down by themselves, and give their statuses.
    pub drained: bool,
    /// Whether creatures hunt the player, flee them or follow them; they only watch them otherwise.
    pub sensed: bool,
    /// Whether the player flies.
    pub fly: Flight,
    /// The fastest they may choose to fly, from -4 to 6: each step is about 1.4 times the one before, 0 the
    /// body's own speed. A player's role may give more.
    pub max_fly_speed: i8,
    /// Whether they pass through blocks while they fly.
    pub noclip: bool,
    /// How many blocks further than their body they reach, up to 8.
    #[serde(deserialize_with = "blocks")]
    pub more_reach: Option<i32>,
    /// Whether they place and break blocks, if their role lets them.
    pub builds: bool,
    /// Whether they use blocks and open them, if their role lets them.
    pub interacts: bool,
    /// Whether they pick up what lies in the world.
    pub picks_up: bool,
    /// Whether they throw what they hold.
    pub throws: bool,
    /// Whether they strike others, creatures included, with what they hold or a bare hand, if their role lets
    /// them use things.
    pub strikes: bool,
    /// Whether they take any item, as many as they want, and make stacks go.
    pub catalogue: bool,
    /// The set of slots they hold, `pack:name`: the modes that write the same one share it. Changing for a mode
    /// that has another puts the stacks aside, until the player is in one that has theirs.
    pub inventory: Option<String>,
    /// The screen their inventory opens, `pack:name`, a file of `screens/`; the game's own without.
    pub inventory_screen: Option<String>,
    /// Whether the form that makes a world proposes to allow cheats when this mode is chosen.
    pub proposes_cheats: bool,
}

/// Contents of a `rules/mode_changes/<name>.ron` file: what this pack changes of the modes of the packs it depends on.
///
/// ```ron
/// // content/mymod/rules/mode_changes/grounded.ron: nobody flies there any more, and blocks give nothing
/// (
///     modes: ["other:builder"],
///     changes: (without: ["fly"], drops: false),
/// )
/// ```
///
/// Two files may change one mode, as long as they do not say one field of it otherwise: that is refused, unless the pack of
/// one depends on the pack of the other, and then has the last word. What the mode comes to is held to the rules of any
/// mode.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ModeChangeFile<'a> {
    /// Which it changes, 1 to 64 names: a mode of a pack that this one depends on, `pack:name`. One of this pack says it in its
    /// own file.
    modes: Vec<String>,
    /// What changes, in the words of a mode's own file: each field said here takes the place of that mode's, and what is left
    /// out stays as it is. Before anything else, `without` takes away the fields it lists, which are then as when a mode's
    /// file leaves them out. One of the modes it changes has each at least. Not `proposes_cheats`: the form that makes a
    /// world reads it before any pack is chosen.
    #[serde(borrow)]
    changes: &'a RawValue,
}

fn read_change(text: &str) -> Result<Said<'_>, ParseError> {
    let ModeChangeFile { modes, changes } = parse_ron_borrowed(text)?;
    Ok((modes, changes))
}

/// How modes are changed.
const MODE_FILES: Changeable = Changeable {
    what: "mode",
    folder: "rules/mode_changes",
    whom: "modes",
    read: read_change,
    most_bytes: MAX_MODE_FILE_BYTES,
    named: &[],
    short: &[],
    kept: &[(
        "proposes_cheats",
        "the form that makes a world reads it before any pack is chosen",
    )],
    problem: |at, message| ContentError::Mode {
        at: at.to_owned(),
        message,
    },
};

impl ModeRules {
    /// How a player lives without any mode.
    pub const PLAIN: Self = Self {
        free_blocks: false,
        free_items: false,
        breaks_at_once: false,
        drops: true,
        harmed: true,
        drained: true,
        sensed: true,
        fly: Flight::No,
        max_fly_speed: 0,
        noclip: false,
        more_reach: None,
        builds: true,
        interacts: true,
        picks_up: true,
        throws: true,
        strikes: true,
        catalogue: false,
        inventory: None,
        inventory_screen: None,
        proposes_cheats: false,
    };
}

impl Default for ModeRules {
    fn default() -> Self {
        Self::PLAIN
    }
}

/// One rule of a mode that holds or not, by its place in [`HELD_RULES`]: what a display and a script ask.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ModeRule(usize);

/// A rule that holds or not: the name its field has in the file, and how it is read.
type HeldRule = (&'static str, fn(&ModeRules) -> bool);

const HELD_RULES: [HeldRule; 14] = [
    ("free_blocks", |rules| rules.free_blocks),
    ("free_items", |rules| rules.free_items),
    ("breaks_at_once", |rules| rules.breaks_at_once),
    ("drops", |rules| rules.drops),
    ("harmed", |rules| rules.harmed),
    ("drained", |rules| rules.drained),
    ("sensed", |rules| rules.sensed),
    ("noclip", |rules| rules.noclip),
    ("builds", |rules| rules.builds),
    ("interacts", |rules| rules.interacts),
    ("picks_up", |rules| rules.picks_up),
    ("throws", |rules| rules.throws),
    ("strikes", |rules| rules.strikes),
    ("catalogue", |rules| rules.catalogue),
];

impl ModeRule {
    /// The rule of this name; `None` when there is none, or it says more than yes or no.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        (HELD_RULES.iter())
            .position(|(known, _)| *known == name)
            .map(Self)
    }

    /// Every one.
    pub fn all() -> impl Iterator<Item = Self> {
        (0..HELD_RULES.len()).map(Self)
    }

    /// The name of its field.
    #[must_use]
    pub fn name(self) -> &'static str {
        HELD_RULES.get(self.0).map_or("", |(name, _)| name)
    }

    /// Whether it holds in a mode of these `rules`.
    #[must_use]
    pub fn holds(self, rules: &ModeRules) -> bool {
        HELD_RULES
            .get(self.0)
            .is_some_and(|(_, holds)| holds(rules))
    }
}

/// Whether the player of a mode flies.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Flight {
    /// Not by their mode: their role may let them.
    #[default]
    No,
    /// When they want to.
    May,
    /// All the time.
    Always,
}

impl ModeRules {
    /// What it adds to the reach of a body, in 1/4096 of a block.
    #[must_use]
    pub fn reach(&self) -> i32 {
        self.more_reach.unwrap_or(0)
    }

    /// What this one says that cannot be, by itself.
    pub(crate) fn problems(&self) -> Vec<String> {
        let mut found = Vec::new();
        if !FLY_SPEEDS.contains(&self.max_fly_speed) {
            found.push(format!(
                "`max_fly_speed: {}`, from {} to {}",
                self.max_fly_speed,
                FLY_SPEEDS.start(),
                FLY_SPEEDS.end()
            ));
        }
        if self.fly == Flight::No && (self.max_fly_speed != 0 || self.noclip) {
            found.push("`max_fly_speed` and `noclip` are for a mode that flies (`fly`)".to_owned());
        }
        if !(0..=MAX_MORE_REACH).contains(&self.reach()) {
            found.push("`more_reach`: from 0 to 8 blocks".to_owned());
        }
        for (field, name) in [
            ("inventory", &self.inventory),
            ("inventory_screen", &self.inventory_screen),
        ] {
            if let Some(name) = name
                && !is_mode_name(name)
            {
                found.push(format!(
                    "`{field}: \"{name}\"` is no `pack:name` of at most {MAX_MODE_NAME_BYTES} bytes"
                ));
            }
        }
        found
    }
}

/// Whether `name` may be the name of a mode or of a set of slots.
#[must_use]
pub fn is_mode_name(name: &str) -> bool {
    name.len() <= MAX_MODE_NAME_BYTES && game_voxel::registry::is_valid_name(name)
}

/// The modes both sides know: a mode's number is its place here.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct ModeTable {
    /// Each with its name, sorted by it.
    modes: Vec<(String, ModeRules)>,
    /// The one a new world proposes.
    first: Option<u8>,
}

/// Why a list of modes is none (a snapshot's, from a server that may be hostile).
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum ModeTableError {
    #[error("{0} modes, at most {MAX_MODES}")]
    TooMany(usize),
    #[error("`{0}` is no name of a mode")]
    Name(String),
    #[error("mode `{0}` is not after the one before it")]
    Order(String),
    #[error("mode `{name}`: {problem}")]
    Rules { name: String, problem: String },
    #[error("players start in mode {0}, which is not listed")]
    First(u8),
}

impl ModeTable {
    /// These modes if they are sorted, each named once and with rules that can be, and `first` is one of them.
    pub fn new(modes: Vec<(String, ModeRules)>, first: Option<u8>) -> Result<Self, ModeTableError> {
        if modes.len() > MAX_MODES {
            return Err(ModeTableError::TooMany(modes.len()));
        }
        let mut before: Option<&str> = None;
        for (name, rules) in &modes {
            if !is_mode_name(name) {
                return Err(ModeTableError::Name(name.clone()));
            }
            if before.is_some_and(|before| before >= name.as_str()) {
                return Err(ModeTableError::Order(name.clone()));
            }
            if let Some(problem) = rules.problems().into_iter().next() {
                let name = name.clone();
                return Err(ModeTableError::Rules { name, problem });
            }
            before = Some(name);
        }
        match first {
            Some(first) if usize::from(first) >= modes.len() => Err(ModeTableError::First(first)),
            _ => Ok(Self { modes, first }),
        }
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, &ModeRules)> {
        self.modes
            .iter()
            .map(|(name, rules)| (name.as_str(), rules))
    }

    /// The number of the mode a new world proposes; `None`: the packs say none.
    #[must_use]
    pub const fn first(&self) -> Option<u8> {
        self.first
    }

    /// The mode of that number.
    #[must_use]
    pub fn get(&self, number: u8) -> Option<(&str, &ModeRules)> {
        let (name, rules) = self.modes.get(usize::from(number))?;
        Some((name, rules))
    }

    /// The number of the mode `name`.
    #[must_use]
    pub fn number(&self, name: &str) -> Option<u8> {
        let place = (self.modes)
            .binary_search_by(|(other, _)| other.as_str().cmp(name))
            .ok()?;
        u8::try_from(place).ok()
    }

    /// The number of the mode `name` names: its full name, or the part after the pack when one mode alone
    /// has it.
    #[must_use]
    pub fn named(&self, name: &str) -> Option<u8> {
        if let Some(number) = self.number(name) {
            return Some(number);
        }
        let mut found = (0_u8..)
            .zip(&self.modes)
            .filter(|(_, (full, _))| full.split_once(':').is_some_and(|(_, short)| short == name));
        let (number, _) = found.next()?;
        found.next().is_none().then_some(number)
    }

    /// The mode of a world whose `world.ron` names none, being older than they are: where cheats were allowed
    /// blocks were free for all, so the first whose blocks are; the first of all otherwise.
    #[must_use]
    pub fn of_unnamed_world(&self, cheats: bool) -> Option<u8> {
        let free = (0_u8..)
            .zip(&self.modes)
            .find(|(_, (_, rules))| rules.free_blocks)
            .map(|(number, _)| number);
        free.filter(|_| cheats).or(self.first)
    }
}

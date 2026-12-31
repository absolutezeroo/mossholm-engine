//! `fluid`, `holds_fluid` and `floodable` (ADR 0047): how a fluid flows, moves a body and reacts,
//! and what is wrong with the names its reactions give.

use serde::{Deserialize, Serialize};

use super::Component;
use super::named::{Named, Turned};
use super::touch::HURTS_MS_RANGE;
use crate::ContentError;
use crate::blocks::BlockEntry;

/// How a fluid flows (ADR 0047), as Minecraft's rules read it: server data. A step moves the
/// fluid one cell, down first, else sideways toward the nearest way down within
/// `slope_search` cells, losing `drop_off` levels per cell sideways.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FluidSpread {
    /// The time between two steps of a spreading cell, in milliseconds (1 to
    /// [`MAX_FLUID_DELAY_MS`]).
    pub delay_ms: u32,
    /// The time before an unfed flowing cell thins, in milliseconds (1 to
    /// [`MAX_FLUID_DELAY_MS`]): shorter than `delay_ms` drains faster than it spreads.
    pub drain_delay_ms: u32,
    /// How many levels it loses per cell sideways (1 to 7): its reach is `7 / drop_off` cells.
    pub drop_off: u8,
    /// How far it looks for a way down before spreading evenly (0 to 8 cells; 0: it spreads
    /// evenly).
    pub slope_search: u8,
    /// Whether a new source forms between sources, and how.
    #[serde(default)]
    pub renewable: Option<FluidRenewal>,
}

/// When a flowing cell becomes a source (ADR 0047): `sources` horizontal neighbours are
/// sources (2 to 4) and, with `needs_support`, the cell below is a source or holds it up.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FluidRenewal {
    pub sources: u8,
    pub needs_support: bool,
}

/// How a fluid moves a body in it (ADR 0047), as a pack writes it: half-lives in
/// milliseconds, terminal speeds in blocks per second (0 to 20). Compiled into
/// [`game_voxel::fluid::FluidMotion`].
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FluidMotionSpec {
    pub half_life_ms: u16,
    pub sprint_half_life_ms: u16,
    pub swim: f64,
    pub sprint: f64,
    pub rise: f64,
    pub sink: f64,
    pub current: f64,
}

impl Eq for FluidMotionSpec {}

impl FluidMotionSpec {
    /// The compiled motion, or what is out of range.
    fn compile(&self) -> Result<game_voxel::fluid::FluidMotion, Vec<String>> {
        let mut problems = Vec::new();
        let max_speed = f64::from(game_voxel::fluid::MAX_FLUID_SPEED) / 1000.0;
        let mut speed = |name: &str, value: f64| {
            if value.is_finite() && (0.0..=max_speed).contains(&value) {
                // In range: at most 20,000 thousandths, exact for a u16.
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "checked to lie in 0 to 20,000 just above"
                )]
                let thousandths = (value * 1000.0).round() as u16;
                thousandths
            } else {
                problems.push(format!(
                    "`{name}: {value}` is not a speed from 0 to {max_speed} blocks per second"
                ));
                0
            }
        };
        let motion = game_voxel::fluid::FluidMotion {
            half_life_ms: self.half_life_ms,
            sprint_half_life_ms: self.sprint_half_life_ms,
            swim: speed("swim", self.swim),
            sprint: speed("sprint", self.sprint),
            rise: speed("rise", self.rise),
            sink: speed("sink", self.sink),
            current: speed("current", self.current),
        };
        for (name, ms) in [
            ("half_life_ms", self.half_life_ms),
            ("sprint_half_life_ms", self.sprint_half_life_ms),
        ] {
            if !(1..=game_voxel::fluid::MAX_FLUID_HALF_LIFE_MS).contains(&ms) {
                problems.push(format!(
                    "`{name}: {ms}` is not a time from 1 to {} milliseconds",
                    game_voxel::fluid::MAX_FLUID_HALF_LIFE_MS
                ));
            }
        }
        if problems.is_empty() {
            Ok(motion)
        } else {
            Err(problems)
        }
    }
}

/// What a fluid does to a body in it (ADR 0047, ADR 0086): server data.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FluidContact {
    /// A body whose eyes are in it can breathe.
    pub breathable: bool,
    /// How much its `harm` takes per second from a body in it (0 to 100).
    pub damage: u8,
    /// The status a body in it has, `pack:name`, a file of `rules/statuses/`: it starts again while the body
    /// is there, and lasts its time once it is out. One of a second at least, or without an end.
    #[serde(default)]
    pub gives: Option<String>,
    /// The statuses it ends, 16 at most, never the one it gives.
    #[serde(default)]
    pub ends: Vec<String>,
    /// Falling into it cancels the fall's damage.
    pub resets_fall: bool,
    /// The kind of harm its `damage` is, `pack:name`, a file of `rules/harms/`; needed with a `damage`.
    #[serde(default)]
    pub harm: Option<String>,
    /// How long goes by between two of its harms, in milliseconds, 100 to 600000: each takes at once what its
    /// `damage` comes to in that time, the first as a body comes in.
    #[serde(default = "contact_every_ms")]
    pub every_ms: u32,
}

/// How long goes by between two harms of a fluid that does not say, in milliseconds.
const fn contact_every_ms() -> u32 {
    500
}

/// What a fluid makes where it touches another fluid or a block (ADR 0047):
/// server data. The first of a fluid's reactions that applies acts.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FluidReaction {
    /// The other: a fluid or a block, a full name.
    pub with: String,
    /// Which cells of the other fluid count; left out with a block.
    #[serde(default)]
    pub with_state: FluidSourceState,
    /// Where the other must be.
    pub side: FluidSide,
    /// Which of this fluid's cells react.
    #[serde(default)]
    pub state: FluidSourceState,
    /// Whose cell is turned. A fluid's cell that a block shares is never turned, nor is a
    /// block's cell of two parts.
    #[serde(default)]
    pub turns: FluidTurns,
    /// What the cell becomes.
    pub gives: FluidOutcomes,
    /// How long the contact lasts before it acts, in milliseconds (0 to
    /// [`MAX_FLUID_DELAY_MS`]; 0: at once). The fluid goes on flowing meanwhile.
    #[serde(default)]
    pub delay_ms: u32,
}

/// Where a reaction looks for the other.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FluidSide {
    /// In one of the four cells around.
    Beside,
    Above,
    /// Under it: this fluid lies or fell on the other.
    Below,
    /// In any of the six.
    Any,
}

/// Which cells of a fluid react.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FluidSourceState {
    #[default]
    Any,
    Source,
    Flowing,
}

/// Which cell a reaction turns.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FluidTurns {
    /// This fluid's.
    #[default]
    Own,
    /// The one it touches.
    Other,
}

/// What a reaction gives: one name, or one of a list drawn by weight.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct FluidOutcomes(pub Vec<FluidOutcome>);

/// One of the things a reaction may give, `weight` times as often as one of weight 1.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FluidOutcome {
    /// A block, or a fluid (its source), a full name.
    pub name: String,
    /// How often it is drawn against the others, 1 to 10,000.
    pub weight: u32,
}

/// The most reactions a fluid has.
pub const MAX_FLUID_REACTIONS: usize = 16;

/// The most statuses a fluid ends.
pub const MAX_FLUID_ENDS: usize = 16;

/// The most things one reaction may give, and the greatest weight of one.
pub const MAX_FLUID_OUTCOMES: usize = 16;
pub const MAX_FLUID_OUTCOME_WEIGHT: u32 = 10_000;

/// The most fluids a `floodable` block names.
pub const MAX_FLOODING_FLUIDS: usize = 16;

/// Which fluids wash a block type away, from its `floodable` (ADR 0047), as the server reads
/// it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Flooding {
    /// These fluids (type names); every one when `None`.
    pub by: Option<Vec<String>>,
}

/// The longest delay of a fluid's step, in milliseconds.
pub const MAX_FLUID_DELAY_MS: u32 = 60_000;

/// A block type's `fluid` trait as the server reads it (ADR 0047): how it flows and what it
/// does to a body in it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct FluidRule {
    pub spread: FluidSpreadRule,
    pub contact: FluidContact,
    /// What it makes with other fluids, in order: the first that applies.
    pub reactions: Vec<FluidReaction>,
}

/// A fluid's spread, checked (the `Deserialize` form owns no `Copy`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FluidSpreadRule {
    pub delay_ms: u32,
    pub drain_delay_ms: u32,
    pub drop_off: u8,
    pub slope_search: u8,
    pub renewable: Option<FluidRenewal>,
}

/// What is wrong with a `fluid` component on its own.
pub(super) fn fluid_problems(
    spread: &FluidSpread,
    motion: &FluidMotionSpec,
    contact: &FluidContact,
    reactions: &[FluidReaction],
) -> Vec<String> {
    let mut problems = Vec::new();
    if contact.damage > 0 && contact.harm.is_none() {
        problems.push("a `contact` with a `damage` names its kind of `harm`".to_owned());
    }
    if let Some(harm) = &contact.harm
        && !game_voxel::registry::is_valid_name(harm)
    {
        problems.push(format!("`{harm}` is no name of a harm, `pack:name`"));
    }
    if contact.ends.len() > MAX_FLUID_ENDS {
        problems.push(format!(
            "`contact.ends` has {} statuses, past {MAX_FLUID_ENDS}",
            contact.ends.len()
        ));
    }
    if let Some(gives) = &contact.gives
        && contact.ends.contains(gives)
    {
        problems.push(format!("a `contact` that gives `{gives}` does not end it"));
    }
    if reactions.len() > MAX_FLUID_REACTIONS {
        problems.push(format!(
            "`reactions` has {} rows, past {MAX_FLUID_REACTIONS}",
            reactions.len()
        ));
    }
    for reaction in reactions {
        let FluidOutcomes(gives) = &reaction.gives;
        if gives.is_empty() || gives.len() > MAX_FLUID_OUTCOMES {
            problems.push(format!(
                "a reaction `gives` {} things: from 1 to {MAX_FLUID_OUTCOMES}",
                gives.len()
            ));
        }
        for outcome in gives {
            if !(1..=MAX_FLUID_OUTCOME_WEIGHT).contains(&outcome.weight) {
                problems.push(format!(
                    "a reaction gives `{}` with `weight: {}`: from 1 to \
                     {MAX_FLUID_OUTCOME_WEIGHT}",
                    outcome.name, outcome.weight
                ));
            }
        }
        if reaction.delay_ms > MAX_FLUID_DELAY_MS {
            problems.push(format!(
                "a reaction's `delay_ms: {}` is past {MAX_FLUID_DELAY_MS} milliseconds",
                reaction.delay_ms
            ));
        }
    }
    for (name, ms) in [
        ("delay_ms", spread.delay_ms),
        ("drain_delay_ms", spread.drain_delay_ms),
    ] {
        if !(1..=MAX_FLUID_DELAY_MS).contains(&ms) {
            problems.push(format!(
                "`spread.{name}: {ms}` is not a time from 1 to {MAX_FLUID_DELAY_MS} milliseconds"
            ));
        }
    }
    if !(1..=game_voxel::fluid::MAX_FLUID_LEVEL).contains(&spread.drop_off) {
        problems.push(format!(
            "`spread.drop_off: {}` is not a number of levels from 1 to {}",
            spread.drop_off,
            game_voxel::fluid::MAX_FLUID_LEVEL
        ));
    }
    if spread.slope_search > 8 {
        problems.push(format!(
            "`spread.slope_search: {}` is past 8 cells",
            spread.slope_search
        ));
    }
    if let Some(renewal) = spread.renewable
        && !(2..=4).contains(&renewal.sources)
    {
        problems.push(format!(
            "`spread.renewable.sources: {}` is not a number of sources from 2 to 4",
            renewal.sources
        ));
    }
    if let Err(more) = motion.compile() {
        problems.extend(more.into_iter().map(|problem| format!("motion: {problem}")));
    }
    if contact.damage > 100 {
        problems.push(format!(
            "`contact.damage: {}` is past 100 health points per second",
            contact.damage
        ));
    }
    if !HURTS_MS_RANGE.contains(&contact.every_ms) {
        let (min, max) = HURTS_MS_RANGE.into_inner();
        problems.push(format!(
            "`contact.every_ms: {}`, expected {min} to {max}",
            contact.every_ms
        ));
    }
    problems
}

/// Its `fluid` trait's shared motion (ADR 0047), `None` without it or when [`check`](super::check()) reports
/// it.
pub(in crate::blocks) fn type_fluid(block: &BlockEntry) -> Option<game_voxel::fluid::FluidMotion> {
    block
        .components
        .iter()
        .find_map(|placed| match &placed.component {
            Component::Fluid { motion, .. } => motion.compile().ok(),
            _ => None,
        })
}

/// Whether it declares `holds_fluid` (ADR 0047).
pub(in crate::blocks) fn type_holds_fluid(block: &BlockEntry) -> bool {
    block
        .components
        .iter()
        .any(|placed| matches!(placed.component, Component::HoldsFluid))
}

/// Its `fluid` trait's server data (ADR 0047), when it has one.
pub(in crate::blocks) fn type_fluid_rule(block: &BlockEntry) -> Option<FluidRule> {
    block
        .components
        .iter()
        .find_map(|placed| match &placed.component {
            Component::Fluid {
                spread,
                contact,
                reactions,
                ..
            } => Some(FluidRule {
                spread: FluidSpreadRule {
                    delay_ms: spread.delay_ms,
                    drain_delay_ms: spread.drain_delay_ms,
                    drop_off: spread.drop_off,
                    slope_search: spread.slope_search,
                    renewable: spread.renewable,
                },
                contact: contact.clone(),
                reactions: reactions.clone(),
            }),
            _ => None,
        })
}

/// Its `floodable` component (ADR 0047), when it has one.
pub(in crate::blocks) fn type_flooding(block: &BlockEntry) -> Option<Flooding> {
    block
        .components
        .iter()
        .find_map(|placed| match &placed.component {
            Component::Floodable { by } => Some(Flooding { by: by.clone() }),
            _ => None,
        })
}

/// What is wrong with the names `block`'s fluid reactions and `floodable` give, once every
/// pack is loaded (`named` answers what a name is, `None` for no block): a pack may name
/// another's blocks.
pub(in crate::blocks) fn fluid_name_problems<'a>(
    block: &BlockEntry,
    named: impl Fn(&str) -> Option<Named<'a>>,
    turned: &Turned,
) -> Vec<ContentError> {
    let is_fluid = |name: &str| named(name).map(|named| named.fluid);
    let mut errors = Vec::new();
    for placed in &block.components {
        let mut report = |message: String| {
            errors.push(ContentError::Component {
                file: block.file.clone(),
                line: placed.line,
                col: placed.col,
                at: placed.component.name().to_owned(),
                message,
            });
        };
        match &placed.component {
            Component::Fluid { reactions, .. } => {
                for reaction in reactions {
                    for message in reaction_problems(&block.name, reaction, &named, turned) {
                        report(message);
                    }
                }
            }
            Component::Floodable { by: Some(by) } => {
                if by.is_empty() || by.len() > MAX_FLOODING_FLUIDS {
                    report(format!(
                        "`by` names {} fluids: from 1 to {MAX_FLOODING_FLUIDS}, or left out for \
                         every one",
                        by.len()
                    ));
                }
                for name in by.iter().filter(|name| is_fluid(name) != Some(true)) {
                    report(format!(
                        "`by` names `{name}`, which is no fluid of the packs"
                    ));
                }
            }
            _ => {}
        }
    }
    errors
}

/// What is wrong with the names of one reaction of the fluid `own`.
fn reaction_problems<'a>(
    own: &str,
    reaction: &FluidReaction,
    named: &impl Fn(&str) -> Option<Named<'a>>,
    turned: &Turned,
) -> Vec<String> {
    let with = &reaction.with;
    let Some(other) = named(with).filter(|_| with != own) else {
        return vec![format!(
            "a reaction `with` `{with}`, which is no other fluid nor block of the packs"
        )];
    };
    let mut problems = Vec::new();
    if !other.fluid && reaction.with_state != FluidSourceState::Any {
        problems.push(format!(
            "a reaction's `with_state` is for a fluid, and `{with}` is a block"
        ));
    }
    let (from, turns_a_flow) = match reaction.turns {
        FluidTurns::Own => (own, reaction.state != FluidSourceState::Source),
        FluidTurns::Other => (
            with.as_str(),
            other.fluid && reaction.with_state != FluidSourceState::Source,
        ),
    };
    for FluidOutcome { name, .. } in &reaction.gives.0 {
        let Some(given) = named(name) else {
            problems.push(format!(
                "a reaction `gives` `{name}`, which is no block of the packs"
            ));
            continue;
        };
        // A fluid turned into nothing would stay as it is, and turn again for ever.
        if name == game_voxel::AIR_NAME && (reaction.turns == FluidTurns::Own || other.fluid) {
            problems.push(format!(
                "a reaction `gives` `{name}` in place of a fluid, which nothing takes the place \
                 of: only a block goes this way (`turns: other`)"
            ));
        }
        // A flow that became another fluid would run dry, the first flow in again, and so on
        // for ever.
        if given.fluid && turns_a_flow {
            problems.push(format!(
                "a reaction `gives` the fluid `{name}` in place of a flow: a fluid takes the \
                 place of a source (`{}: source`) or of a block",
                match reaction.turns {
                    FluidTurns::Own => "state",
                    FluidTurns::Other => "with_state",
                }
            ));
        }
        // Gone as soon as it is made, the reaction would come again for ever.
        if let Some(why) = given.fleeting {
            problems.push(format!(
                "a reaction `gives` `{name}`, which has `{why}`: the block a fluid makes stays \
                 by itself and keeps fluids out"
            ));
        }
        if turned.leads(name, from) {
            problems.push(format!(
                "a reaction turns `{from}` into `{name}`, which reactions turn back into \
                 `{from}`: they would go on for ever"
            ));
        }
    }
    problems
}

/// Whether `block` has the `fluid` trait.
pub(in crate::blocks) fn is_fluid(block: &BlockEntry) -> bool {
    block
        .components
        .iter()
        .any(|placed| matches!(placed.component, Component::Fluid { .. }))
}

//! The `falls` component (ADR 0045, amendment of 2026-12-22): a block that comes down when
//! nothing is left under it, its parameters checked and read as the server's own data
//! ([`FallRule`]).

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::{Face, shape::FaceSupport};
use serde::Deserialize;

use super::multi_cell::cells_of;
use super::{Chance, Component, is_fluid};
use crate::ContentError;
use crate::blocks::BlockEntry;
use crate::blocks::shapes::{SupportSpec, area_support};

/// The longest wait before a fall, a minute.
pub const MAX_FALL_DELAY_MS: u32 = 60_000;
/// The furthest one fall goes, in cells: the code ceiling of the server's own bound too.
pub const MAX_FALL_DISTANCE: u16 = 256;
/// The widest `span`, in cells: what one block looks at grows as its square.
pub const MAX_FALL_SPAN: u8 = 8;

/// What becomes of a block that comes down on something that cannot hold it (a post, a lower
/// half).
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BadLanding {
    /// It breaks.
    #[default]
    Breaks,
    /// It rests on it all the same.
    Rests,
    /// It turns into this block (a full name; its default state), which rests there.
    Becomes(String),
}

/// What a fluid does to a block that comes down on it.
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InFluid {
    /// It goes down through the fluid, and pushes it out of the cell it lands in.
    #[default]
    Sinks,
    /// It rests on the fluid, as on a floor.
    Floats,
    /// It goes down through the fluid, and turns into this block (a full name; its default state)
    /// where it lands in it.
    Becomes(String),
}

/// A type's `falls` component as the server reads it, by type name: never in the registry, its
/// snapshot or its hash (clients see the cells change).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct FallRule {
    /// The part of its underside the block it comes down on must offer.
    pub area: FaceSupport,
    /// Milliseconds between losing its hold and coming down.
    pub delay_ms: u32,
    /// The most cells it comes down, if fewer than the server allows: past them it breaks.
    pub max_distance: Option<u16>,
    pub bad_landing: BadLanding,
    pub in_fluid: InFluid,
    /// The block it is once landed (its default state); itself when `None`.
    pub becomes: Option<String>,
    /// How many cells sideways it may be from what holds it; 0: only what is under it does.
    pub span: u8,
    /// The times out of a thousand it comes down when found held by nothing, 1 to 1000.
    pub chance: u16,
}

/// `block`'s `falls` component, when it has a valid one.
pub(in crate::blocks) fn type_falls(block: &BlockEntry) -> Option<FallRule> {
    block
        .components
        .iter()
        .find_map(|placed| match &placed.component {
            Component::Falls {
                area,
                delay_ms,
                max_distance,
                bad_landing,
                in_fluid,
                becomes,
                span,
                chance,
            } => Some(FallRule {
                area: needed(area.as_ref()).ok()?,
                delay_ms: *delay_ms,
                max_distance: *max_distance,
                bad_landing: bad_landing.clone(),
                in_fluid: in_fluid.clone(),
                becomes: becomes.clone(),
                span: *span,
                chance: thousandths(*chance).ok()?,
            }),
            _ => None,
        })
}

/// The part of the underside `area` asks for: all of it when left out.
fn needed(area: Option<&SupportSpec>) -> Result<FaceSupport, String> {
    match area {
        None | Some(SupportSpec::Full) => Ok(FaceSupport::Full),
        Some(SupportSpec::None) => {
            Err("`falls` with `area: none` never falls: drop the component".to_owned())
        }
        Some(SupportSpec::Area(rects)) => {
            area_support(Face::NegY, rects).map_err(|why| format!("area: {why}"))
        }
    }
}

/// `chance` out of a thousand, 1000 when left out.
fn thousandths(chance: Option<Chance>) -> Result<u16, String> {
    let chance = chance.map_or(1.0, |chance| chance.0);
    // Refuses what is not a number too.
    if !(0.001..=1.0).contains(&chance) {
        return Err(format!("`chance: {chance}` is not between 0.001 and 1"));
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "checked to lie in 0.001 to 1 just above"
    )]
    let thousandths = (chance * 1000.0).round() as u16;
    Ok(thousandths)
}

/// What is wrong with a `falls` component on its own (the names it holds are
/// [`name_problems`]').
pub(super) fn problems(component: &Component) -> Vec<String> {
    let Component::Falls {
        area,
        delay_ms,
        max_distance,
        span,
        chance,
        ..
    } = component
    else {
        return Vec::new();
    };
    let mut problems = Vec::new();
    problems.extend(needed(area.as_ref()).err());
    if *delay_ms > MAX_FALL_DELAY_MS {
        problems.push(format!(
            "`delay_ms: {delay_ms}` is past {MAX_FALL_DELAY_MS} milliseconds"
        ));
    }
    if let Some(cells) = max_distance
        && !(1..=MAX_FALL_DISTANCE).contains(cells)
    {
        problems.push(format!(
            "`max_distance: {cells}` is not a number of cells from 1 to {MAX_FALL_DISTANCE}"
        ));
    }
    if *span > MAX_FALL_SPAN {
        problems.push(format!("`span: {span}` is past {MAX_FALL_SPAN} cells"));
    }
    problems.extend(thousandths(*chance).err());
    problems
}

/// The names the `falls` components of a pack's `blocks` hold: blocks of the pack, never a
/// fluid (it lies in its own layer). `becomes` never names the block itself, which it would
/// then be for nothing.
pub(in crate::blocks) fn name_problems(blocks: &[BlockEntry]) -> Vec<ContentError> {
    let known: BTreeMap<&str, &BlockEntry> = blocks
        .iter()
        .map(|block| (block.name.as_str(), block))
        .collect();
    let mut errors = Vec::new();
    for block in blocks {
        for placed in &block.components {
            let Component::Falls {
                bad_landing,
                in_fluid,
                becomes,
                ..
            } = &placed.component
            else {
                continue;
            };
            let landing = match bad_landing {
                BadLanding::Becomes(name) => Some(("bad_landing", name)),
                BadLanding::Breaks | BadLanding::Rests => None,
            };
            let wet = match in_fluid {
                InFluid::Becomes(name) => Some(("in_fluid", name)),
                InFluid::Sinks | InFluid::Floats => None,
            };
            let names = becomes
                .iter()
                .map(|name| ("becomes", name))
                .chain(landing)
                .chain(wet)
                .collect::<BTreeSet<_>>();
            for (field, name) in names {
                let problem = match known.get(name.as_str()) {
                    None => "which is no block of the pack",
                    Some(other) if is_fluid(other) => "a fluid, which lies in a layer of its own",
                    Some(other) if cells_of(other).is_some() => {
                        "a block of several cells, and a fall ends in one"
                    }
                    Some(_) if field == "becomes" && *name == block.name => "the block itself",
                    Some(_) => continue,
                };
                errors.push(ContentError::Component {
                    file: block.file.clone(),
                    line: placed.line,
                    col: placed.col,
                    at: "falls".to_owned(),
                    message: format!("`{field}` names `{name}`, {problem}"),
                });
            }
        }
    }
    errors
}
